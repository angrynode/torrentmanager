use camino::{Utf8Path, Utf8PathBuf};
use hightorrent_api::{
    Api,
    hightorrent::{Torrent as ApiTorrent, TorrentID},
};
use jiff::{ToSpan, ZonedDateTime};
use snafu::ErrorCompat;
use snafu::prelude::*;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::time::{Duration, sleep};
use tracing::{Level, span};

use crate::database::{
    content_folder::ContentFolderError,
    operator::DatabaseOperator,
    torrent::{Torrent as DBTorrent, TorrentError, TorrentStatus},
    torrent_content_file::{TorrentContentFile, TorrentContentFileError},
};

#[derive(Debug, Snafu)]
pub enum ImporterError {
    #[snafu(display("Failed to list torrents from the Bittorrent backend"))]
    Api { source: hightorrent_api::ApiError },
    #[snafu(display(
        "Failed to compute content folder destination path from the DB for folder `{name}` (ID {id})"
    ))]
    ComputeDest {
        id: u64,
        name: String,
        source: ContentFolderError,
    },
    #[snafu(display(
        "Failed to compute torrent content source path from the backend-declared path `{api_path}`; failed to read `{path}`"
    ))]
    ComputeSource {
        api_path: Utf8PathBuf,
        path: Utf8PathBuf,
        source: std::io::Error,
    },
    #[snafu(display(
        "Cannot import torrent content files from download directory `{path}` because it is empty"
    ))]
    ComputeSourceEmpty { path: Utf8PathBuf },
    #[snafu(display("Cannot import torrent content file `{}` because it's not valid UTT-8", path.display()))]
    ComputeSourceUnicode { path: PathBuf },
    #[snafu(display("Failed to list downloading torrents from the DB"))]
    ListTorrents { source: TorrentError },
    #[snafu(display("Failed to update torrent `{name}` (ID {id}) to `TorrentStatus::Imported`"))]
    UpdateStatus {
        id: u64,
        name: String,
        source: TorrentError,
    },
    #[snafu(display("Failed to create the symlinks for torrent `{name}` (ID {id})"))]
    RecursiveSymlink {
        name: String,
        id: u64,
        source: SymlinkError,
    },
    #[snafu(display("Failed to list TorrentContentFiles for torrent `{name}` (ID {id})"))]
    TorrentContentFilesList {
        name: String,
        id: u64,
        source: TorrentContentFileError,
    },
    #[snafu(display("The TorrentContentFiles for torrent `{name}` (ID {id}) is empty"))]
    TorrentContentFilesEmpty { name: String, id: u64 },
}

pub struct ImportTarget {
    api_torrent: ApiTorrent,
    db_torrent: DBTorrent,
}

pub struct Importer {
    db: DatabaseOperator,
    /// Keep track of when a torrent missing in the backend was last logged, to avoid log spam.
    not_in_api: HashMap<TorrentID, ZonedDateTime>,
    /// Likewise with torrents missing in the DB
    not_in_db: HashMap<TorrentID, ZonedDateTime>,
    /// Keep track of previous DB/backend error to avoid log spam
    ///
    /// This only lists "global" error preventing to compute the list
    /// of torrents to import.
    previous_error: Option<ZonedDateTime>,
    /// Keep track of failed imports so they are only tried once every hour,
    /// but can be in the future queried for diagnostics.
    failed_imports: HashMap<TorrentID, ZonedDateTime>,
}

impl Importer {
    pub fn new(db: DatabaseOperator) -> Self {
        Self {
            db,
            not_in_api: HashMap::new(),
            not_in_db: HashMap::new(),
            previous_error: None,
            failed_imports: HashMap::new(),
        }
    }

    fn set_previous_error(&mut self, e: ImporterError, now: ZonedDateTime) {
        let mut msg = e.to_string();
        for source in ErrorCompat::iter_chain(&e) {
            msg.push_str(&format!("\n  -> {source}"));
        }
        tracing::error!("{msg}");
        self.previous_error = Some(now);
    }

    pub async fn serve(&mut self) {
        loop {
            let import_targets = match self.list_import_targets().await {
                Ok(targets) => {
                    if self.previous_error.is_some() {
                        tracing::info!(
                            "DB and torrent backend are reachable again, resuming imports…"
                        );
                        self.previous_error = None;
                    }
                    targets
                }
                Err(e) => {
                    let now = ZonedDateTime::now();
                    match &self.previous_error {
                        Some(prev)
                            if Some(Ordering::Greater) == (&now - prev).compare(1.hours()).ok() =>
                        {
                            self.set_previous_error(e, now);
                        }
                        None => {
                            self.set_previous_error(e, now);
                        }
                        _ => {}
                    }

                    sleep(Duration::from_secs(10)).await;
                    continue;
                }
            };

            // Import specific torrents
            for target in import_targets {
                let now = ZonedDateTime::now();
                if let Some(prev) = self.failed_imports.get(&target.api_torrent.id)
                    && Some(Ordering::Less) == (&now - prev).compare(1.hours()).ok()
                {
                    // Already failed less than 1 hour ago
                    continue;
                }

                let torrent_id = target.api_torrent.id.clone();
                let torrent_name = target.db_torrent.name.clone();
                let torrent_db_id = target.db_torrent.id;
                match self.import_target(target).await {
                    Ok(()) => {
                        let _ = self.failed_imports.remove(&torrent_id);
                    }
                    Err(e) => {
                        let mut msg = format!(
                            "Failed to import torrent `{}` (ID {})",
                            torrent_name, torrent_db_id
                        );
                        for source in ErrorCompat::iter_chain(&e) {
                            msg.push_str(&format!("\n  -> {source}"));
                        }
                        tracing::error!("{msg}");
                        self.failed_imports.insert(torrent_id, now);
                    }
                }
            }

            sleep(Duration::from_secs(10)).await
        }
    }

    /// Compute the list of torrents to be imported, ignoring unfinished torrents.
    ///
    /// The lists of broken torrents which are in the API backend but not in the DB
    /// and vice-versa are updated.
    pub async fn list_import_targets(&mut self) -> Result<Vec<ImportTarget>, ImporterError> {
        let db_torrents = self.db.torrent().list().await.context(ListTorrentsSnafu)?;
        let api_torrents = self
            .db
            .state
            .torrent_client
            .list()
            .await
            .context(ApiSnafu)?;

        let not_in_api: Vec<DBTorrent> = db_torrents
            .iter()
            .filter(|db_torrent| {
                (&api_torrents)
                    .into_iter()
                    .find(|api_torrent| api_torrent.id.as_str() == db_torrent.torrent_id)
                    .is_none()
            })
            .cloned()
            .collect();
        self.update_not_in_api(not_in_api);
        let not_in_db: Vec<ApiTorrent> = (&api_torrents)
            .into_iter()
            .filter(|api_torrent| {
                db_torrents
                    .iter()
                    .find(|db_torrent| db_torrent.torrent_id == api_torrent.id.as_str())
                    .is_none()
            })
            .cloned()
            .collect();
        self.update_not_in_db(not_in_db);

        let targets = db_torrents.into_iter().filter_map(|db_torrent| {
            if let Some(api_torrent) = (&api_torrents).into_iter().find(|api_torrent| api_torrent.id.as_str() == db_torrent.torrent_id)
              // Ignore torrents which are not finished to download, or are not marked Downloading
              && api_torrent.progress == 100 && db_torrent.status == TorrentStatus::Downloading {
                Some(ImportTarget {
                    api_torrent: api_torrent.clone(),
                    db_torrent,
                })
            } else {
                None
            }
        }).collect();

        Ok(targets)
    }

    /// Compute the source path where the torrent content has been downloaded.
    ///
    /// This asusmes that the torrent backend will either:
    ///
    /// - store content files flat in the download folder
    /// - create a subfolder with the name of the torrent in the download folder
    ///
    /// This function will read the download folder, and if there's only one entry which
    /// is a folder, will assume that subfolder is the actual download folder where the
    /// content files are stored.
    ///
    /// TODO: This function may produce unreliable results if a torrent has content files in
    ///       a single subfolder (eg. `archive/...`). This could be arranged in the future
    ///       by matching the download folder entries with the torrent's declared content files.
    ///
    /// TODO: We should check that the torrent that's going to be imported respects the
    ///       `torrent_download_dir` config setting and has not placed content in some weird
    ///       place that will avoid backups.
    pub async fn torrent_content_source(
        api_torrent: &ApiTorrent,
    ) -> Result<Utf8PathBuf, ImporterError> {
        let src = Utf8PathBuf::from(&api_torrent.path);

        let mut read_dir = tokio::fs::read_dir(&src)
            .await
            .context(ComputeSourceSnafu {
                api_path: src.clone(),
                path: src.clone(),
            })?;

        let first_entry = read_dir
            .next_entry()
            .await
            .context(ComputeSourceSnafu {
                api_path: src.clone(),
                path: src.clone(),
            })?
            // No content (None) in the download folder. How can this be?
            .context(ComputeSourceEmptySnafu { path: src.clone() })?;

        if read_dir
            .next_entry()
            .await
            .context(ComputeSourceSnafu {
                api_path: src.clone(),
                path: src.clone(),
            })?
            .is_some()
        {
            // There's more than a single entry in this folder, so we'll assume it's a flat layout
            // until we implement more proper checks.
            return Ok(src);
        }

        //
        let subfolder = Utf8PathBuf::from_path_buf(first_entry.path()).unwrap();

        if first_entry
            .file_type()
            .await
            .context(ComputeSourceSnafu {
                api_path: src.clone(),
                path: subfolder.clone(),
            })?
            .is_dir()
        {
            // We have a single subfolder. Let's assume the content is in there!
            return Ok(subfolder);
        }

        // The single entry is not a folder. This is probably a single-file torrent.
        Ok(src)
    }

    pub fn update_not_in_api(&mut self, not_in_api: Vec<DBTorrent>) {
        let now = ZonedDateTime::now();
        let mut map = HashMap::new();

        for db_torrent in not_in_api {
            let torrent_id = db_torrent.torrent_id();
            map.insert(torrent_id.clone(), now.clone());

            if let Some(prev) = self.not_in_api.get(&torrent_id)
                && Some(Ordering::Less) == (&now - prev).compare(1.hours()).ok()
            {
                // Already been logged less than 1 hour ago, keep the previous timestamp
                map.insert(torrent_id.clone(), prev.clone());
                continue;
            }

            tracing::error!(
                "DB torrent `{}` (ID {}) is not in the torrent backend API.",
                db_torrent.name,
                db_torrent.id
            );
        }

        self.not_in_api = map;
    }

    pub fn update_not_in_db(&mut self, not_in_db: Vec<ApiTorrent>) {
        let now = ZonedDateTime::now();
        let mut map = HashMap::new();

        for api_torrent in not_in_db {
            map.insert(api_torrent.id.clone(), now.clone());

            if let Some(prev) = self.not_in_db.get(&api_torrent.id)
                && Some(Ordering::Less) == (&now - prev).compare(1.hours()).ok()
            {
                // Already been logged less than 1 hour ago, keep the previous timestamp
                map.insert(api_torrent.id.clone(), prev.clone());
                continue;
            }

            tracing::error!("API torrent `{}` is not in the database.", api_torrent.name);
        }

        self.not_in_db = map;
    }

    pub async fn import_target(&mut self, target: ImportTarget) -> Result<(), ImporterError> {
        let ImportTarget {
            api_torrent,
            db_torrent,
        } = target;

        let span = span!(
            Level::DEBUG,
            "import_target",
            api_id = api_torrent.id.to_string(),
            db_id = db_torrent.id.to_string()
        );
        let _span = span.enter();

        let src = Self::torrent_content_source(&api_torrent).await?;
        let dst = self
            .db
            .content_folder()
            .content_folder_path(&db_torrent.content_folder)
            .await
            .context(ComputeDestSnafu {
                id: db_torrent.content_folder.id,
                name: db_torrent.content_folder.name.to_string(),
            })?;

        // Before we process the import, we need to fetch the list of content files
        // associated with the torrent, so we can know which file has been selected,
        // or (TODO) renamed.
        let torrent_content_files = self
            .db
            .torrent_content_file()
            .list(db_torrent.id)
            .await
            .context(TorrentContentFilesListSnafu {
                id: db_torrent.id,
                name: db_torrent.name.to_string(),
            })?;

        if torrent_content_files.is_empty() {
            return Err(ImporterError::TorrentContentFilesEmpty {
                id: db_torrent.id,
                name: db_torrent.name.to_string(),
            });
        }

        symlink_recursive(&src, &dst, &torrent_content_files, &Utf8PathBuf::new())
            .await
            .context(RecursiveSymlinkSnafu {
                id: db_torrent.id,
                name: db_torrent.name.clone(),
            })?;

        self.db
            .torrent()
            .update_status(db_torrent.clone(), TorrentStatus::Imported)
            .await
            .context(UpdateStatusSnafu {
                id: db_torrent.id,
                name: db_torrent.name.to_string(),
            })?;

        tracing::info!(
            "Successfully imported torrent `{}` (ID {}) to {}",
            db_torrent.name,
            db_torrent.id,
            dst
        );

        Ok(())
    }
}

#[derive(Debug, Snafu)]
pub enum FSEntryError {
    #[snafu(display("Failed to read `{path}`"))]
    IO {
        path: Utf8PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("Invalid UTF-8 path: `{}`", path.display()))]
    Unicode { path: PathBuf },
    #[snafu(display("Invalid symlink `{path}` contains non-UTF-8 destination: `{}`", link.display()))]
    UnicodeSymlink { path: Utf8PathBuf, link: PathBuf },
}

#[derive(Debug)]
pub struct FSEntry {
    pub file_name: String,
    pub path: Utf8PathBuf,
    pub info: FSEntryInfo,
}

impl FSEntry {
    pub async fn from<T: AsRef<Path>>(path: T) -> Result<Self, FSEntryError> {
        Self::from_path(path.as_ref()).await
    }

    async fn from_path(path: &Path) -> Result<Self, FSEntryError> {
        let path = match Utf8PathBuf::from_path_buf(path.to_path_buf()) {
            Ok(p) => p,
            Err(p) => return Err(FSEntryError::Unicode { path: p }),
        };

        // Query metadata without traversing symlinks, because we're precisely
        // checking if we have a symlink.
        let metadata = tokio::fs::symlink_metadata(&path)
            .await
            .context(IOSnafu { path: path.clone() })?;

        // Since an FSEntry is built from iterating over a folder, i don't
        // think there could be a case where the name is None.
        let file_name = path.file_name().unwrap().to_string();

        if metadata.is_file() {
            return Ok(Self {
                file_name,
                path,
                info: FSEntryInfo::File,
            });
        }

        if metadata.is_dir() {
            return Ok(Self {
                file_name,
                path,
                info: FSEntryInfo::Folder,
            });
        }

        // `path` is a symlink at this point
        let link = tokio::fs::read_link(&path)
            .await
            .context(IOSnafu { path: path.clone() })?;

        let link = match Utf8PathBuf::from_path_buf(link.clone()) {
            Ok(p) => p,
            Err(p) => {
                return Err(FSEntryError::UnicodeSymlink { path, link: p });
            }
        };

        Ok(Self {
            file_name,
            path,
            info: FSEntryInfo::SymlinkTo(link),
        })
    }
}

#[derive(Debug)]
pub enum FSEntryInfo {
    Folder,
    File,
    SymlinkTo(Utf8PathBuf),
}

#[derive(Debug, Snafu)]
pub enum SymlinkError {
    #[snafu(display("Failed to list entries in the source directory `{path}`"))]
    SourceReadDir {
        path: Utf8PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("Failed to inspect source filesystem path"))]
    SourceEntry {
        source: FSEntryError,
    },
    #[snafu(display(
        "Failed to import file `{path}` because it's a symlink, which is not supported"
    ))]
    SourceIsSymlink {
        path: Utf8PathBuf,
    },
    #[snafu(display("Failed to check existence of destination file `{path}`"))]
    DestRead {
        path: Utf8PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("Failed to inspect destination filesystem path"))]
    DestEntry {
        source: FSEntryError,
    },
    #[snafu(display("The import would overwrite normal file `{path}`"))]
    DestIsFile {
        path: Utf8PathBuf,
    },
    #[snafu(display("Failed to create symlink `{path}` to `{link}`"))]
    Symlink {
        path: Utf8PathBuf,
        link: Utf8PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("Can't create symlink to `{link}` because `{path}` is already a folder"))]
    DestFileIsFolder {
        path: Utf8PathBuf,
        link: Utf8PathBuf,
    },
    #[snafu(display(
        "Can't create symlink to `{link}` because `{path}` is already a symlink to `{existing_link}`"
    ))]
    // NOTE: this is the kind of error that would be produced if `torrent_download_dir` is changed
    //       after a migration, and we can probably remediate automatically if for example
    //       `existing_link` contains a folder named after the torrent's TorrentID, and the rest
    //       of the link matches what's found in the torrent to import
    DestFileWrongLink {
        path: Utf8PathBuf,
        link: Utf8PathBuf,
        existing_link: Utf8PathBuf,
    },
    #[snafu(display(
        "Can't create subfolder `{path}` because it's already a symlink to `{existing_link}`"
    ))]
    DestFolderIsSymlink {
        path: Utf8PathBuf,
        existing_link: Utf8PathBuf,
    },
    #[snafu(display("Failed to create subfolder `{path}`"))]
    Folder {
        path: Utf8PathBuf,
        source: std::io::Error,
    },
    UnknownTorrentContentFile {
        path: Utf8PathBuf,
    },
}

/// Recursively create symlinks in `dst` to files in `src` and its subdirectories.
///
/// The `src` file hierarchy is respected, and the list of `TorrentContentFiles` provided
/// will be queried to know whether the files have been selected or not for import.
/// TODO: we should also check whether a custom destination/rename has been provided.
///
/// Subfolders in `src` are recreated as folders in `dst`, and only the files inside
/// are symlinked, to allow further manipulation of individual symlinks deep in the tree.
///
/// This method errors if there is general IO error, or a file/folder path conflict:
///
///   - if a symlink already exists but points to the wrong location (TODO: should it
///     update the symlink instead? in case we move the `torrent_download_dir`)
///   - if the destination path of a symlink is already a folder, or the destination path
///     of a folder is already a file/symlink
///   - if the source path is a symlink; the torrents we support only should have
///     files/folders, not symlinks!
///   - TODO: this method should also take all the content folders that have `src`
///     as an ancestor, so for such a subfolder `sub` we don't allow placing files
///     in there that will not be displayed in the UI when browsing `sub`
async fn symlink_recursive(
    src: &Utf8Path,
    dst: &Utf8Path,
    content_files: &[TorrentContentFile],
    accumulator: &Utf8Path,
) -> Result<(), SymlinkError> {
    let mut read_dir = tokio::fs::read_dir(src).await.context(SourceReadDirSnafu {
        path: src.to_path_buf(),
    })?;
    while let Some(src_path) = read_dir.next_entry().await.context(SourceReadDirSnafu {
        path: src.to_path_buf(),
    })? {
        let src_path = src_path.path();
        let src_path = FSEntry::from(&src_path).await.context(SourceEntrySnafu)?;

        let dst_path = dst.join(&src_path.file_name);
        let dst_path_entry = if tokio::fs::try_exists(&dst_path)
            .await
            .context(DestReadSnafu {
                path: dst_path.clone(),
            })? {
            Some(FSEntry::from(&dst_path).await.context(DestEntrySnafu)?)
        } else {
            None
        };

        // Now it can only be a symlink or a folder.  We retain dst_path_entry as an Option<FSEntry>
        // to know if the entry exists at all or not.
        let dst_path_link = match dst_path_entry.as_ref().map(|entry| &entry.info) {
            Some(FSEntryInfo::File) => {
                // If there is already a *file* (not a folder/symlink), that's always an error.
                return Err(SymlinkError::DestIsFile {
                    path: dst_path.clone(),
                });
            }
            Some(FSEntryInfo::SymlinkTo(p)) => Some(p.clone()),
            Some(FSEntryInfo::Folder) | None => None,
        };

        // Compute the relative path relative to the torrent root. Useful in the logs,
        // and in checking the DB `TorrentContentFile` entries.
        let src_rel_path = accumulator.join(&src_path.file_name);

        match &src_path.info {
            FSEntryInfo::File => {
                // Check if the file is selected in the provided `TorrentContentFile` list.
                // The content file should be in that list in all cases, with a `selected` field
                // changing depending on user choice.
                let Some(torrent_content_file) = content_files
                    .iter()
                    .find(|content_file| content_file.source.to_string() == src_rel_path)
                else {
                    // The `TorrentContentFile` table should always reference all files in a torrent.
                    // If we iterate in the torrent download directory over a file that's not in the table,
                    // it's probably a very wrong logic error somewhere and so it's a hard error.
                    return Err(SymlinkError::UnknownTorrentContentFile { path: src_rel_path });
                };

                // If the file has been manually marked as not-selected for import, let's skip it.
                if !torrent_content_file.selected {
                    tracing::debug!("Skipping non-selected file {src_rel_path}");
                    continue;
                }

                let Some(_existing_entry) = dst_path_entry else {
                    // The file does not exist yet, create a symlink
                    // if the matching TorrentContentFile was requested.
                    tokio::fs::symlink(&src_path.path, &dst_path)
                        .await
                        .context(SymlinkSnafu {
                            path: dst_path.clone(),
                            link: src_path.path.clone(),
                        })?;
                    tracing::debug!("Created symlink to {src_rel_path}");
                    continue;
                };

                let Some(existing_link) = dst_path_link else {
                    // The destination is already a folder, that's an error
                    return Err(SymlinkError::DestFileIsFolder {
                        path: dst_path.clone(),
                        link: src_path.path.clone(),
                    });
                };

                if existing_link != src_path.path {
                    return Err(SymlinkError::DestFileWrongLink {
                        path: dst_path.clone(),
                        link: src_path.path.clone(),
                        existing_link,
                    });
                }

                tracing::debug!("Reusing existing symlink to {src_rel_path}");
            }
            FSEntryInfo::Folder => {
                if let Some(existing_link) = dst_path_link {
                    return Err(SymlinkError::DestFolderIsSymlink {
                        path: dst_path.clone(),
                        existing_link,
                    });
                }

                // If there is no `TorrentContentFile` selected in the subfolder below, no need to create
                // the subfolder and recurse.
                if !content_files
                    .iter()
                    .find(|content_file| {
                        content_file.source.starts_with(&src_rel_path) && content_file.selected
                    })
                    .is_none()
                {
                    tracing::debug!(
                        "Skipping subfolder {src_rel_path} because no content file has been selected in there"
                    );
                    continue;
                }

                if dst_path_entry.is_none() {
                    // There's no existing entry on disk. If there's one, we've made sure it's not
                    // a file or a symlink, so we simply do nothing here.
                    tokio::fs::create_dir_all(&dst_path)
                        .await
                        .context(FolderSnafu {
                            path: dst_path.clone(),
                        })?;
                    tracing::debug!("Created subfolder {src_rel_path}");
                }

                // We recurse in the subfolders on both sides. We add the new subfolder name to the accumulator.
                // TODO: if we start allowing subfolders to be renamed, the accumulator should be changed here.
                Box::pin(symlink_recursive(
                    &src_path.path,
                    &dst_path,
                    content_files,
                    &src_rel_path,
                ))
                .await?;
            }
            FSEntryInfo::SymlinkTo(_) => {
                return Err(SymlinkError::SourceIsSymlink {
                    path: src_path.path,
                });
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use jiff::{ToSpan, ZonedDateTime};
    use std::assert_matches;
    use std::cmp::Ordering;

    #[test]
    fn friendly_jiff_reminder() {
        // Just a friendly reminder of how comparisons work with jiff
        let now = ZonedDateTime::now();
        let in_two_hours = &now + 2.hours();

        assert_matches!(
            (&in_two_hours - &now).compare(1.hours()),
            Ok(Ordering::Greater)
        );
    }
}
