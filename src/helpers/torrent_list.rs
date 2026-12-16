use serde::Deserialize;
use snafu::prelude::*;

use crate::{
    components::torrent_list_item::TorrentListItem,
    database::torrent::{Torrent, TorrentOperator, TorrentStatus},
    state::{
        AppStateContext,
        error::{AppStateError, TorrentSnafu},
    },
};

#[derive(Clone, Debug)]
pub struct TorrentListView {
    pub filtered_list: Vec<TorrentListItem>,
    pub counter: TorrentListCounter,
}

impl TorrentListView {
    pub async fn load(
        req: TorrentListFilter,
        context: &AppStateContext,
    ) -> Result<Self, AppStateError> {
        let operator = TorrentOperator { db: &context.db };

        let list_with_files = operator
            .list_with_torrent_content_file()
            .await
            .context(TorrentSnafu)?;

        // TODO: optimization, filtering and incrementing the counter can be performed
        // in a single iteration / allocation
        let counter = TorrentListCounter::from_torrent_list(&list_with_files);

        // Filter by Status cast to TorrentListItem struct
        let list: Vec<TorrentListItem> = list_with_files
            .into_iter()
            .filter(|t| req.clone().matches(&t.status))
            .map(TorrentListItem::from)
            .collect();

        Ok(Self {
            counter,
            filtered_list: list,
        })
    }
}

/// A specific filter applied to the torrent list.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum TorrentListFilter {
    /// All torrents.
    Everything,
    PendingValidation,
    Resolving,
    Imported,
    Downloading,
}

impl TorrentListFilter {
    /// None is everything
    pub fn status(self) -> Option<TorrentStatus> {
        match self {
            Self::Everything => None,
            Self::PendingValidation => Some(TorrentStatus::PendingValidation),
            Self::Resolving => Some(TorrentStatus::Resolving),
            Self::Imported => Some(TorrentStatus::Imported),
            Self::Downloading => Some(TorrentStatus::Downloading),
        }
    }

    pub fn matches(self, status: &TorrentStatus) -> bool {
        self.status().as_ref().is_none_or(|s| s == status)
    }
}

/// Number of torrents in each state
#[derive(Clone, Debug, Default)]
pub struct TorrentListCounter {
    /// All torrents combined.
    pub everything: u32,
    pub resolving: u32,
    pub pending_validation: u32,
    pub downloading: u32,
    pub imported: u32,
}

impl TorrentListCounter {
    pub fn from_torrent_list(list: &Vec<Torrent>) -> Self {
        let mut counter = Self::default();

        for torrent in list {
            counter.everything += 1;

            match torrent.status {
                TorrentStatus::Resolving => counter.resolving += 1,
                TorrentStatus::PendingValidation => counter.pending_validation += 1,
                TorrentStatus::Downloading => counter.downloading += 1,
                TorrentStatus::Imported => counter.imported += 1,
            }
        }

        counter
    }
}
