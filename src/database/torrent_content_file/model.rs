use crate::database::torrent::Torrent;
use crate::helpers::normalized_path::NormalizedPathRelative;

/// A content file downloaded from a torrent.
///
/// The content file is materialized as a symlink on disk, and has:
///
/// - a related torrent in which the file can be found
/// - a source path, relative to the torrent's download dir (TODO: QBittorrent may create an additional
///   intermediate folder downloads/HASH/NAME… maybe add this to the torrent model during import?)
/// - an indirectly-related content folder, which is related to the torrent
/// - an optional destination path, to move/rename the file in the content folder
/// - a `selected` marker, which indicates whether the file should be imported from the torrent
#[derive(Debug, Clone, toasty::Model)]
pub struct TorrentContentFile {
    #[key]
    #[auto]
    pub id: u64,
    pub selected: bool,
    #[column(type = json)]
    pub source: toasty::Json<NormalizedPathRelative>,
    #[column(type = json)]
    pub dest: Option<toasty::Json<NormalizedPathRelative>>,
    #[index]
    pub torrent_id: u64,
    #[belongs_to(key = torrent_id, references = id)]
    pub torrent: Torrent,
}
