use hightorrent_api::hightorrent::{MagnetLinkError, TorrentFileError, TorrentID};
use snafu::prelude::*;

use crate::{database::content_folder::ContentFolderError, state::logger::LoggerError};

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum TorrentError {
    #[snafu(display("Submitted torrent file is invalid"))]
    InvalidFile { source: TorrentFileError },
    #[snafu(display("The magnet is invalid"))]
    InvalidLink { source: MagnetLinkError },
    #[snafu(display("Database error"))]
    DB { source: toasty::Error },
    #[snafu(display("The torrent (ID: {id}) does not exist"))]
    NotFound { id: u64 },
    #[snafu(display("The torrent (torrent_id: {id}) does not exist"))]
    TorrentIDNotFound { id: TorrentID },
    #[snafu(display("The torrent (TorrentID: {id}) does not exist"))]
    NotFoundTorrentID { id: TorrentID },
    #[snafu(display("Failed to save the operation log"))]
    Logger { source: LoggerError },
    #[snafu(display("Requested content folder not found"))]
    NoSuchContentFolder { id: i32 },
    #[snafu(display("The torrent ID {torrent_id} is already imported"))]
    Duplicate { torrent_id: String },
    #[snafu(display("Extract failed"))]
    ExtractPath { source: ContentFolderError },
    #[snafu(display("Failed to read content from torrent"))]
    TorrentFileError {
        source: hightorrent_api::hightorrent::TorrentFileError,
    },
}

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum DownloaderError {
    #[snafu(display("Failed to download the torrent in the Bittorrent backend"))]
    Backend { source: hightorrent_api::ApiError },
    #[snafu(display("The magnet `{name}` hasn't been resolved yet"))]
    NotResolved { name: String },
    #[snafu(display("The torrent `{name}` has already been validated"))]
    AlreadyValidated { name: String },
    #[snafu(display("Failed to save torrent state to DB"))]
    Database { source: toasty::Error },
}
