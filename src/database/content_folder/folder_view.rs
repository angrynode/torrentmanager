use snafu::prelude::*;

use std::collections::HashMap;

use crate::components::alert::{Actions, Alert};
use crate::database::content_folder::ContentFolderError;
use crate::database::torrent::{Torrent, TorrentError, TorrentStatus};
use crate::presenters::content_presenter::ContentPresenter;
use crate::components::alert::{Actions, Alert};
use crate::components::row::Row;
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
    #[snafu(display("Failed to load the Content Folder lis "))]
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
    pub alerts: Vec<Alert>,
    pub rows: Vec<Row>,
}

impl FolderView {
    /// Loads the top-most folder view, which is not a folder and may not have parents.
    pub async fn index(operator: &ContentFolderOperator<'_>) -> Result<Self, ContentFolderError> {
        let rows = operator
            .list()
            .await?
            .into_iter()
            .filter_map(|x| match x.parent_id {
                Some(_) => None,
                None => Some(x),
            })
            .map(|child| Row::folder(child, ""))
            .collect();

        Ok(Self {
            ancestors: vec![],
            alerts: vec![],
            folder: None,
            children,
            torrents: vec![],
            moving_torrent: None,
            rows,
        })
    }

    fn compute_alerts(torrents: &Vec<Torrent>) -> Vec<Alert> {
        torrents
            .iter()
            .filter_map(|item| match item.status {
                TorrentStatus::PendingValidation => Some(Alert {
                    title: format!("{} waiting for download", item.name),
                    variant: "warning".to_string(),
                    actions: vec![
                        Actions::Button {
                            url: format!("/torrents/{}/download", item.id),
                            icon: "download".to_string(),
                            color: "btn-success text-white".to_string(),
                            tooltip: Some("Download".to_string()),
                        },
                        Actions::Button {
                            url: format!("?moving_id={}", item.id),
                            icon: "arrows-alt".to_string(),
                            color: "btn-light".to_string(),
                            tooltip: Some("Move in another folder".to_string()),
                        },
                    ],
                }),
                TorrentStatus::Resolving => Some(Alert {
                    title: format!("{} is resolving. It may take few minutes.", item.name),
                    variant: "success".to_string(),
                    actions: vec![],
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
        let mut torrent_content: HashMap<u64, Vec<TorrentContentFile>> = operator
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
            .map(|t| format!("?moving_torrent={}", t.id))
            .unwrap_or_default();

        let mut rows: Vec<Row> = folder
            .children_from_list(&list)
            .into_iter()
            .cloned()
            .map(|child| Row::folder(child, &query))
            .collect();

        for torrent in &torrents {
            if let Some(files) = torrent_content.remove(&torrent.id) {
                rows.extend(
                    files
                        .into_iter()
                        .map(|file| Row::torrent_file(file, torrent)),
                );
            }
        }

        Ok(Self {
            alerts: Self::compute_alerts(&torrents),
            torrents,
            ancestors: folder
                .ancestors_from_list(&list)
                .into_iter()
                .cloned()
                .collect(),
            folder: Some(folder.clone()),
            rows,
            moving_torrent,
        })
    }
}
