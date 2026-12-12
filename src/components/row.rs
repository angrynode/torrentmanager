use askama::Template;

use crate::database::{
    content_folder::ContentFolder,
    torrent::{Torrent, TorrentStatus},
    torrent_content_file::TorrentContentFile,
};

#[derive(Template, Clone, Debug)]
#[template(path = "shared/row.html")]
pub enum Row {
    ContentFolder {
        id: u64,
        name: String,
        href: String,
    },
    TorrentFile {
        id: u64,
        name: String,
        status: TorrentStatus,
        selected: bool,
        form_id: String,
        sse_key: String,
    },
}

pub enum Trailing {
    Progress { sse_key: String },
    Chevron,
    None,
}

impl Row {
    pub fn folder(folder: ContentFolder, query: &str) -> Self {
        Self::ContentFolder {
            id: folder.id,
            name: folder.name.to_string(),
            href: format!("/folders/{}{}", folder.id, query),
        }
    }

    pub fn torrent_file(file: TorrentContentFile, torrent: &Torrent) -> Self {
        Self::TorrentFile {
            id: file.id,
            name: file.dest.unwrap_or(file.source).to_string(),
            status: torrent.status.clone(),
            selected: file.selected,
            form_id: format!("torrent-{}", torrent.id),
            sse_key: torrent.torrent_id.to_string(),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::ContentFolder { name, .. } | Self::TorrentFile { name, .. } => name,
        }
    }

    pub fn icon(&self) -> &str {
        match self {
            Self::ContentFolder { .. } => "folder",
            Self::TorrentFile { .. } => "file-o",
        }
    }

    pub fn selected(&self) -> &'static str {
        match self {
            Self::TorrentFile {
                selected: false, ..
            } => "list-group-item-secondary",
            Self::TorrentFile { status, .. } => status.list_group_item_class(),
            Self::ContentFolder { .. } => "",
        }
    }

    pub fn trailing(&self) -> Trailing {
        match self {
            Self::TorrentFile {
                status: TorrentStatus::Downloading,
                sse_key,
                ..
            } => Trailing::Progress {
                sse_key: sse_key.to_string(),
            },
            Self::ContentFolder { .. } => Trailing::Chevron,
            Self::TorrentFile { .. } => Trailing::None,
        }
    }

    pub fn href(&self) -> Option<String> {
        match self {
            // todo ajouter la query_moving_torrent ici
            Self::ContentFolder { id, .. } => Some(format!("/folders/{}", id)),
            Self::TorrentFile { .. } => None,
        }
    }
}
