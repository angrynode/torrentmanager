use camino::Utf8PathBuf;
use snafu::prelude::*;

use std::path::{Path, PathBuf};

#[derive(Debug, Snafu)]
pub enum FSEntryError {
    #[snafu(display("Failed to read entries from dir `{path}`"))]
    ReadDir {
        path: Utf8PathBuf,
        source: std::io::Error,
    },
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

    pub async fn read_dir<T: AsRef<Path>>(path: T) -> Result<Vec<Self>, FSEntryError> {
        Self::read_dir_inner(path.as_ref()).await
    }

    async fn read_dir_inner(path: &Path) -> Result<Vec<Self>, FSEntryError> {
        let path = match Utf8PathBuf::from_path_buf(path.to_path_buf()) {
            Ok(p) => p,
            Err(p) => return Err(FSEntryError::Unicode { path: p }),
        };

        let mut read_dir = tokio::fs::read_dir(&path).await.context(ReadDirSnafu {
            path: path.to_path_buf(),
        })?;
        let mut entries = vec![];
        while let Some(entry) = read_dir.next_entry().await.context(ReadDirSnafu {
            path: path.to_path_buf(),
        })? {
            entries.push(Self::from(entry.path()).await?);
        }

        Ok(entries)
    }
}

#[derive(Debug)]
pub enum FSEntryInfo {
    Folder,
    File,
    SymlinkTo(Utf8PathBuf),
}
