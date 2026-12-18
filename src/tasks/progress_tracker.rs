use jiff::{ToSpan, ZonedDateTime};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::time::Duration;
use tokio::{sync::broadcast::Sender, time::sleep};

use hightorrent_api::{
    Api, QBittorrentClient,
    hightorrent::{Torrent, TorrentID},
};

pub type ProgressTrackerMessage = HashMap<TorrentID, u8>;

pub struct ProgressTracker {
    /// Client for qbittorrent
    client: QBittorrentClient,
    /// Last Response
    responses: HashMap<TorrentID, u8>,
    /// Broadcast channel to the connected HTTP clients
    tx: Sender<HashMap<TorrentID, u8>>,
    /// Time of the last logged backend error, to avoid spamming logs.
    previous_error: Option<ZonedDateTime>,
}

impl ProgressTracker {
    pub fn new(client: QBittorrentClient, sender: Sender<HashMap<TorrentID, u8>>) -> Self {
        Self {
            client,
            responses: HashMap::new(),
            tx: sender,
            previous_error: None,
        }
    }

    /// Refresh torrent list from torrent backend and send the diff to clients
    pub async fn serve(&mut self) {
        tracing::info!("Starting to track torrent progress…");

        loop {
            sleep(Duration::from_secs(3)).await;

            // Torrent progress diff compared to the last backend response
            let mut diff: HashMap<TorrentID, u8> = HashMap::new();
            let previously_empty = self.responses.is_empty();

            let torrent_list = match self.client.list().await {
                Ok(tl) => tl,
                Err(e) => {
                    let now = ZonedDateTime::now();
                    if let Some(prev) = &self.previous_error
                        && Some(Ordering::Less) == (&now - prev).compare(1.hours()).ok()
                    {
                        // Previous error log was less than 1 hour before
                        continue;
                    }

                    self.previous_error = Some(now);
                    tracing::error!("Failed to refresh torrents from backend: {e}");
                    continue;
                }
            };

            if self.previous_error.is_some() {
                tracing::info!(
                    "Torrent backend is now reachable again. Tracking torrent progress…"
                );
                self.previous_error = None;
            }

            for torrent_api in torrent_list {
                let Torrent { id, progress, .. } = torrent_api;

                // Update diff with different data
                if Some(&progress) != self.responses.get(&id) {
                    diff.insert(id.clone(), progress);
                    self.responses.insert(id, progress);
                }
            }

            if !diff.is_empty() {
                // An error on send means there is currently no client, and not that the channel is closed/broken
                // https://docs.rs/tokio/latest/tokio/sync/broadcast/struct.Sender.html#method.send
                let _ = self.tx.send(diff.clone());

                // If we previously had no results, and there's several torrents tracked,
                // it means we just restarted and should not spam the logs with hundreds of entries.
                if previously_empty && diff.len() > 3 {
                    tracing::debug!("Broadcasting progress on {} torrents", diff.len(),);
                } else {
                    tracing::debug!(
                        "Broadcasting progress on torrents: {}",
                        diff.keys()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                }
            }
        }
    }
}
