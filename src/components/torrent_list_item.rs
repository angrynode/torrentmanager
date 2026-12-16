use askama::Template;

use crate::database::torrent::{ContentFile, Torrent, TorrentStatus};

#[derive(Template, Clone, Debug)]
#[template(path = "torrent/torrent-list-item.html")]
pub struct TorrentListItem {
    // Torrent id
    pub id: u64,
    // Name of torrent
    pub name: String,
    // Status of torrent
    pub status: TorrentStatus,
    // External ID of torrent
    pub torrent_id: String,
    // ID of content folder where we can find torrent
    pub content_folder_id: u64,
    // All Files inside Torrent from DB or Hightorrent according to TorrentStatus
    // TODO: optimization don't compute and send entire file list to the client for all torrents in DB
    pub files: Vec<ContentFile>,
}

impl From<Torrent> for TorrentListItem {
    fn from(torrent: Torrent) -> Self {
        Self {
            files: torrent.files(),
            id: torrent.id,
            name: torrent.name,
            status: torrent.status,
            torrent_id: torrent.torrent_id,
            content_folder_id: torrent.content_folder_id,
        }
    }
}
