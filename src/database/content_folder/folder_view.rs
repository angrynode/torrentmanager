use snafu::prelude::*;

use std::collections::HashMap;

use crate::components::alert::{Actions, Alert, AlertButton};
use crate::components::entry::Entry;
use crate::components::theme::BootstrapVariant;
use crate::database::content_folder::ContentFolderError;
use crate::database::torrent::{Torrent, TorrentError, TorrentStatus};
use crate::database::torrent_content_file::{TorrentContentFile, TorrentContentFileError};

use super::*;

#[derive(Snafu, Debug)]
pub enum FolderViewError {
    #[snafu(display("Failed to load the torrent {id} requested to be moved"))]
    MovingTorrent { id: u64, source: TorrentError },
    #[snafu(display("Failed to load the Content Folder with {id}"))]
    FolderNotFound { id: u64 },
    #[snafu(display("Failed to load the Content Folder list"))]
    ContentFolderList { source: ContentFolderError },
    #[snafu(display("Failed to list torrents for folder"))]
    TorrentList { source: TorrentError },
    #[snafu(display("Failed to list torrent content files"))]
    TorrentContentList { source: TorrentContentFileError },
}

/// A loaded folder, with all surrounding entities loaded as well:
///
/// - parents/ancestors, from the topmost to the closest
/// - direct children (non-recursive)
///
/// On the index page, `folder` is not populated.
#[derive(Clone, Debug)]
pub struct FolderView {
    pub ancestors: Vec<ContentFolder>,
    pub folder: Option<ContentFolder>,
    pub torrents: Vec<Torrent>,
    pub moving_torrent: Option<Torrent>,
    // Alert components placed between the folder name, and the entries it contains.
    pub alerts: Vec<Alert>,
    // Entries inside the folder (children `ContentFolder` and `TorrentContentFile`), or which
    // could be imported inside the folder (`TorrentContent` pending validation).
    pub entries: Vec<Entry>,
}

impl FolderView {
    /// Loads the top-most folder view, which is not a folder and may not have parents.
    pub async fn index(
        operator: &ContentFolderOperator<'_>,
        moving_id: Option<u64>,
    ) -> Result<Self, FolderViewError> {
        let moving_torrent = match moving_id {
            Some(id) => Some(
                operator
                    .torrent()
                    .get(id)
                    .await
                    .context(MovingTorrentSnafu { id })?,
            ),
            None => None,
        };

        let query = moving_torrent
            .as_ref()
            .map(|t| format!("?moving_id={}", t.id))
            .unwrap_or_default();

        let entries = operator
            .list()
            .await
            .context(ContentFolderListSnafu)?
            .into_iter()
            .filter(|x| x.parent_id.is_none())
            .map(|child| Entry::folder(child, &query))
            .collect();

        Ok(Self {
            ancestors: vec![],
            torrents: vec![],
            alerts: vec![],
            folder: None,
            moving_torrent,
            entries,
        })
    }

    /// Compute all Alerts for torrents PedingValidation and Resoving
    fn torrent_alerts(torrents: &[Torrent]) -> Vec<Alert> {
        torrents
            .iter()
            .filter_map(|torrent| match torrent.status {
                TorrentStatus::PendingValidation => Some(Alert {
                    title: "waiting for download".to_string(),
                    strong: Some(torrent.name.clone()),
                    variant: BootstrapVariant::Warning,
                    icon: Some("fa-warning".to_string()),
                    actions: vec![
                        Actions::Button(AlertButton {
                            url: format!("/torrents/{}/download", torrent.id),
                            icon: "fa-download".to_string(),
                            color: BootstrapVariant::Success,
                            has_form: true,
                            form_id: Some(format!("torrent-{}", torrent.id)),
                            tooltip: Some("Download".to_string()),
                        }),
                        Actions::Button(AlertButton {
                            url: format!("?moving_id={}", torrent.id),
                            icon: "fa-arrows-alt".to_string(),
                            color: BootstrapVariant::Light,
                            tooltip: Some("Move in another folder".to_string()),
                            ..Default::default()
                        }),
                    ],
                }),
                TorrentStatus::Resolving => Some(Alert {
                    title: "is resolving. It may take few minutes.".to_string(),
                    variant: BootstrapVariant::Info,
                    icon: Some("fa-spinner fa-pulse".to_string()),
                    strong: Some(torrent.name.clone()),
                    ..Default::default()
                }),
                _ => None,
            })
            .collect()
    }

    /// Loads a folder view for a requested folder, if it exists.
    ///
    /// Fails when:
    ///
    /// - the requested ID does not exist
    // TODO: optimize with custom query
    pub async fn from_id(
        operator: &ContentFolderOperator<'_>,
        id: u64,
        moving_id: Option<u64>,
    ) -> Result<Self, FolderViewError> {
        let list = operator.list().await.context(ContentFolderListSnafu)?;

        let folder = list
            .iter()
            .find(|x| x.id == id)
            .context(FolderNotFoundSnafu { id })?;

        let torrents = operator
            .torrent()
            .list_for_folder(folder.to_owned())
            .await
            .context(TorrentListSnafu)?;

        let torrent_ids: Vec<u64> = torrents.iter().map(|t| t.id).collect();
        let torrent_content_files: HashMap<u64, Vec<TorrentContentFile>> = operator
            .torrent_content_file()
            .list_many(&torrent_ids)
            .await
            .context(TorrentContentListSnafu)?;

        let moving_torrent = match moving_id {
            Some(id) => Some(
                operator
                    .torrent()
                    .get(id)
                    .await
                    .context(MovingTorrentSnafu { id })?,
            ),
            None => None,
        };

        let query = moving_torrent
            .as_ref()
            .map(|t| format!("?moving_id={}", t.id))
            .unwrap_or_default();

        // Computes rows with all ContentFolder of current Folder
        let mut entries: Vec<Entry> = folder
            .children_from_list(&list)
            .into_iter()
            .cloned()
            .map(|child| Entry::folder(child, &query))
            .collect();

        for torrent in &torrents {
            // Add TorrentContentFile (From DB) to Row as TorrentFile
            if let Some(files) = torrent_content_files.get(&torrent.id) {
                entries.extend(
                    files
                        .iter()
                        .map(|file| Entry::torrent_content_file(file.clone(), torrent)),
                );
            }

            // Loop on all TorrentContent (from hightorrent) when torrent is PendingValidation
            if torrent.status == TorrentStatus::PendingValidation
                && let Some(Ok(files)) = torrent.parsed_torrent_file_files()
            {
                entries.extend(
                    files
                        .into_iter()
                        .enumerate()
                        .map(|(index, file)| Entry::torrent_content(index, file, torrent)),
                )
            }
        }

        Ok(Self {
            alerts: Self::torrent_alerts(&torrents),
            torrents,
            ancestors: folder
                .ancestors_from_list(&list)
                .into_iter()
                .cloned()
                .collect(),
            folder: Some(folder.clone()),
            entries,
            moving_torrent,
        })
    }
}
