use hightorrent_api::QBittorrentClient;
use tokio::sync::broadcast;
use tokio::sync::mpsc;

use crate::DatabaseOperator;
use crate::state::AppState;

pub mod downloader;
pub mod importer;
pub mod progress_tracker;
pub mod resolver;

/// Background channels which are not kept in the `AppState`, but returned
/// when creating the `AppState`.
///
/// This struct contains the channels that background tasks need to take ownership
/// of after `AppState` initialization.
pub struct DisjointBackgroundChannels {
    pub progress_tracker_tx: broadcast::Sender<progress_tracker::ProgressTrackerMessage>,
    pub resolver_rx: mpsc::UnboundedReceiver<resolver::ResolverAction>,
}

pub async fn start_background_tasks(state: &AppState, channels: DisjointBackgroundChannels) {
    let DisjointBackgroundChannels {
        progress_tracker_tx,
        resolver_rx,
    } = channels;
    let operator = DatabaseOperator::new(state.clone(), None);

    start_downloader(operator.clone()).await;
    start_importer(operator).await;
    start_progress_tracker(state.torrent_client.clone(), progress_tracker_tx).await;
    start_resolver(state.clone(), resolver_rx).await;
}

async fn start_importer(operator: DatabaseOperator) {
    tokio::task::spawn(async move { importer::Importer::new(operator).serve().await });
}

async fn start_downloader(operator: DatabaseOperator) {
    tokio::task::spawn(async move {
        downloader::BackgroundDownloader::new(operator)
            .serve()
            .await
    });
}

async fn start_progress_tracker(
    api_backend: QBittorrentClient,
    progress_tracker_tx: broadcast::Sender<progress_tracker::ProgressTrackerMessage>,
) {
    tokio::task::spawn(async move {
        progress_tracker::ProgressTracker::new(api_backend, progress_tracker_tx)
            .serve()
            .await
    });
}

async fn start_resolver(
    state: AppState,
    resolver_rx: mpsc::UnboundedReceiver<resolver::ResolverAction>,
) {
    tokio::task::spawn(async move {
        resolver::Resolver::new(state, resolver_rx)
            .await
            .serve()
            .await
    });
}
