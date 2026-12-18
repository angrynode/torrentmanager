use askama::Template;
use askama_web::WebTemplate;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use snafu::ErrorCompat;
use snafu::prelude::*;

use crate::database::content_folder::ContentFolderError;
use crate::database::torrent::TorrentError;
use crate::state::free_space::FreeSpaceError;
use crate::state::logger::LoggerError;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum AppStateError {
    #[snafu(display("Failed to initialize the torrent API"))]
    InitAPI { source: hightorrent_api::ApiError },
    #[snafu(display("Failed to communicate with the torrent client"))]
    API { source: hightorrent_api::ApiError },
    #[snafu(display("Failed to get free space information"))]
    FreeSpace { source: FreeSpaceError },
    #[snafu(display("Turso error"))]
    Turso { source: toasty::Error },
    #[snafu(display("Logger error"))]
    Logger { source: LoggerError },
    #[snafu(display("An other error occurred"))]
    Other {
        source: Box<dyn snafu::Error + Send + Sync + 'static>,
    },
    #[snafu(display("Error during migration"))]
    Migration { source: toasty::Error },
    #[snafu(display("Content folder error"))]
    ContentFolder { source: ContentFolderError },
    #[snafu(display("Torrent error"))]
    Torrent { source: TorrentError },
    #[snafu(display("IO error"))]
    IO { source: std::io::Error },
    #[snafu(display("{reason}"))]
    Static { reason: &'static str },
    #[snafu(display("Torrent client error"))]
    Client { source: hightorrent_api::ApiError },
    #[snafu(display("Content folde view error"))]
    ContentFolderView {
        source: crate::database::content_folder::folder_view::FolderViewError,
    },
    #[snafu(display("Downloading the torrent failed"))]
    TorrentDownload {
        source: crate::database::torrent::DownloaderError,
    },
    #[snafu(display("TorrentContentFile error"))]
    TorrentContentFile {
        source: crate::database::torrent_content_file::TorrentContentFileError,
    },
}

impl AppStateError {
    pub fn inner_errors(&self) -> Vec<Box<dyn std::error::Error + '_>> {
        let mut inner_errors = vec![];
        for error in self.iter_chain().skip(1) {
            inner_errors.push(Box::new(error).into());
        }
        inner_errors
    }

    // Format an error for the logs
    pub fn log(&self) {
        log::error!("{self}");
        for error in self.iter_chain().skip(1) {
            log::error!("-> {error}");
        }
    }
}

/// Global error page generated from an [AppStateError].
#[derive(Debug, Template, WebTemplate)]
#[template(path = "error.html")]
pub struct AppStateErrorTemplate {
    errors: Vec<AppStateError>,
}

impl From<AppStateError> for AppStateErrorTemplate {
    fn from(e: AppStateError) -> Self {
        // An error is being displayed to the user, make sure it's also written in the logs
        e.log();
        Self { errors: vec![e] }
    }
}

impl IntoResponse for AppStateError {
    fn into_response(self) -> Response {
        let error_context = AppStateErrorTemplate::from(self);
        (StatusCode::INTERNAL_SERVER_ERROR, error_context).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_extract_from_any_error() {
        let res: Result<_, AppStateError> =
            std::fs::read("/tmp/qsjlkdjsqlkdsqfsqhsjklfhalkjfkjh.toml")
                .boxed()
                .context(OtherSnafu);

        assert!(res.is_err());
        assert_eq!(&res.unwrap_err().to_string(), "An other error occurred");
    }
}
