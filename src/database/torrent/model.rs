use hightorrent_api::hightorrent::{MagnetLink, TorrentFile, TorrentID};

use crate::database::content_folder::ContentFolder;
use crate::{
    components::theme::BootstrapVariant, database::torrent_content_file::TorrentContentFile,
};

/// A category to store associated files.
///
/// Each category has a name and an associated path on disk, where
/// symlinks to the content will be created.

#[derive(Debug, Clone, toasty::Model)]
pub struct Torrent {
    #[key]
    #[auto]
    pub id: u64,
    pub torrent_id: String,
    #[unique]
    pub torrent_file: Option<Vec<u8>>,
    pub magnet_link: String,
    pub name: String,
    #[index]
    pub content_folder_id: u64,
    #[belongs_to]
    pub content_folder: ContentFolder,
    pub status: TorrentStatus,
    #[has_many]
    pub torrent_content_files: toasty::Deferred<Vec<TorrentContentFile>>,
}

impl Torrent {
    pub fn torrent_id(&self) -> TorrentID {
        TorrentID::new(&self.torrent_id).expect("invalid TorrentID")
    }

    pub fn magnet_link(&self) -> MagnetLink {
        MagnetLink::new(&self.torrent_id).expect("invalid TorrentID")
    }

    pub fn parsed_torrent_file(&self) -> Option<TorrentFile> {
        self.torrent_file
            .as_deref()
            .and_then(|b| TorrentFile::from_slice(b).ok())
    }

    pub fn parsed_torrent_file_files(
        &self,
    ) -> Option<
        Result<
            Vec<hightorrent_api::hightorrent::TorrentContent>,
            hightorrent_api::hightorrent::TorrentFileError,
        >,
    > {
        self.parsed_torrent_file().map(|t| t.files())
    }

    /// get files according to TorrentStatus (from backend before downloading and then from DB)
    pub fn files(&self) -> Vec<ContentFile> {
        match self.status {
            // when resolving, no files yet
            TorrentStatus::Resolving => vec![],
            // when Pending, it's file from hightorrent
            TorrentStatus::PendingValidation => {
                if let Some(Ok(files)) = self.parsed_torrent_file_files() {
                    files.into_iter().map(ContentFile::from).collect()
                } else {
                    vec![]
                }
            }
            // In other status, it's file from DB (TorrentContentFile)
            TorrentStatus::Downloading | TorrentStatus::Imported => self
                .torrent_content_files
                .get()
                .iter()
                .map(|file| ContentFile::from(file.clone()))
                .collect(),
        }
    }
}

/// The status of a torrent during the import pipeline, from
/// first upload until files are imported.
#[derive(Clone, Debug, PartialEq, toasty::Embed)]
pub enum TorrentStatus {
    /// Magnet is resolving to a torrent
    Resolving,
    /// Torrent is Pending validation
    PendingValidation,
    /// Torrent is downloading data
    Downloading,
    /// Torrent is finished and imported.
    Imported,
}

impl TorrentStatus {
    pub fn list_group_item_class(&self) -> &'static str {
        match self {
            Self::Resolving => "list-group-item-danger",
            Self::PendingValidation => "list-group-item-success",
            Self::Downloading => "list-group-item-warning",
            Self::Imported => "",
        }
    }

    pub fn bootstrap_variant(&self) -> BootstrapVariant {
        match self {
            Self::Resolving => BootstrapVariant::Light,
            Self::PendingValidation => BootstrapVariant::Dark,
            Self::Downloading => BootstrapVariant::Info,
            Self::Imported => BootstrapVariant::Success,
        }
    }
}

impl std::fmt::Display for TorrentStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self)
    }
}

#[derive(Clone, Debug)]
/// All Files inside Torrent from DB or Hightorrent according to TorrentStatus
pub enum ContentFile {
    /// File from backend (Qbittorrent or other client)
    Backend(hightorrent_api::hightorrent::TorrentContent),
    /// File from DB
    DB(Box<TorrentContentFile>),
}

impl From<TorrentContentFile> for ContentFile {
    fn from(torrent_content_file: TorrentContentFile) -> Self {
        Self::DB(Box::new(torrent_content_file))
    }
}

impl From<hightorrent_api::hightorrent::TorrentContent> for ContentFile {
    fn from(torrent_content: hightorrent_api::hightorrent::TorrentContent) -> Self {
        Self::Backend(torrent_content)
    }
}
