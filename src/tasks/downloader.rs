use camino::Utf8PathBuf;
use hightorrent_api::{Api, ApiError};
use snafu::ErrorCompat;
use snafu::prelude::*;
use tokio::time::{Duration, sleep};

use crate::{
    database::{
        operator::DatabaseOperator,
        torrent::{Torrent as DBTorrent, TorrentError, TorrentStatus},
    },
    helpers::debouncer::*,
    state::AppState,
};

#[derive(Debug, Snafu)]
pub enum BackgroundDownloaderError {
    #[snafu(display("Failed to list torrents from the DB"))]
    ListDB { source: TorrentError },
    #[snafu(display("Failed to list torrents from the backend API"))]
    ListAPI { source: ApiError },
    #[snafu(display("Failed to start torrent download for `{name}` (ID {id})"))]
    StartDownload {
        name: String,
        id: u64,
        source: ApiError,
    },
}

/// A background task adding torrents to the API backend.
///
/// In case [`crate::database::torrent::TorrentOperator::start_download`] failed because the API
/// backend was not running, or rejected the torrent for some reason, we want to try again later
/// in the background to remedy the problem automatically.
///
/// TODO: since we return an error message when "validating" the torrent in the UI, it may be
///       confusing that the operation is retried and may silently succeed. Once we have proper
///       diagnostics, we should probably keep track of stuff that later succeeded so that the
///       user can later acknowledge it.
pub struct BackgroundDownloader {
    db: DatabaseOperator,
    /// Keep track of failed downloads so they are only tried once every hour,
    /// but can be in the future queried for diagnostics.
    failed_downloads: DebouncedErrorMap<u64>,
    /// Keep track of the last DB/API list error to avoid spam
    previous_error: DebouncedError,
}

impl BackgroundDownloader {
    pub fn new(db: DatabaseOperator) -> Self {
        Self {
            db,
            failed_downloads: DebouncedErrorMap::hours(1),
            previous_error: DebouncedError::hours(1),
        }
    }

    pub async fn serve(&mut self) {
        tracing::info!("Starting to track torrent downloads");

        loop {
            let res = self.list_download_targets().await;
            let Some(download_targets) = debounce_error!(
                &mut self.previous_error,
                res,
                "DB and torrent backends reachable again. Resuming downloads..."
            ) else {
                sleep(Duration::from_secs(10)).await;
                continue;
            };

            // Download specific torrents
            for target in download_targets {
                let target_id = target.id;
                let res = self.download_target(target).await;
                debounce_error!(&mut self.failed_downloads, target_id, res);
            }

            sleep(Duration::from_secs(10)).await
        }
    }

    /// List torrents that are `TorrentStatus::Downloading` in DB but have not been added to the API backend.
    pub async fn list_download_targets(&self) -> Result<Vec<DBTorrent>, BackgroundDownloaderError> {
        let db_torrents = self.db.torrent().list().await.context(ListDBSnafu)?;
        let api_torrents = self
            .db
            .state
            .torrent_client
            .list()
            .await
            .context(ListAPISnafu)?;

        let not_in_api: Vec<DBTorrent> = db_torrents
            .iter()
            .filter(|db_torrent| {
                db_torrent.status == TorrentStatus::Downloading
                    && (&api_torrents)
                        .into_iter()
                        .find(|api_torrent| api_torrent.id.as_str() == db_torrent.torrent_id)
                        .is_none()
            })
            .cloned()
            .collect();

        Ok(not_in_api)
    }

    pub async fn download_target(
        &self,
        target: DBTorrent,
    ) -> Result<(), BackgroundDownloaderError> {
        // We have already checked that the status is downloading so that
        // we made sure the torrent file is populated.
        let torrent_file = target.parsed_torrent_file().unwrap();

        self.db
            .state
            .torrent_client
            .add()
            .save_path(torrent_path(&self.db.state, &target).as_str())
            .torrent(torrent_file)
            .send()
            .await
            .context(StartDownloadSnafu {
                name: target.name,
                id: target.id,
            })
    }
}

/// Create Torrent path from config and infohash
fn torrent_path(state: &AppState, torrent: &DBTorrent) -> Utf8PathBuf {
    state
        .config
        .torrent_download_dir
        .join(torrent.torrent_id().as_str())
}
