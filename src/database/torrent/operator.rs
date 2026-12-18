use hightorrent_api::hightorrent::{MagnetLink, TorrentFile, TorrentID};
use snafu::prelude::*;

use std::ops::Deref;

use crate::database::content_folder::ContentFolder;
use crate::database::operation::Table;
use crate::database::operator::{DatabaseOperator, TableOperator};
use crate::resolver::ResolverAction;

use super::*;

#[derive(Clone, Debug)]
pub struct TorrentOperator<'a> {
    pub db: &'a DatabaseOperator,
}

impl Deref for TorrentOperator<'_> {
    type Target = DatabaseOperator;

    fn deref(&self) -> &DatabaseOperator {
        self.db
    }
}

impl TableOperator for TorrentOperator<'_> {
    fn table(&self) -> Table {
        Table::Torrent
    }
}

impl TorrentOperator<'_> {
    fn db(&self) -> toasty::Db {
        self.state.database.clone()
    }

    /// List torrents
    ///
    /// Should not fail, unless Turso was corrupted for some reason.
    pub async fn list(&self) -> Result<Vec<Torrent>, TorrentError> {
        Torrent::all().exec(&mut self.db()).await.context(DBSnafu)
    }

    /// List torrents for a given content folder
    ///
    /// Should not fail, unless Turso was corrupted for some reason.
    pub async fn list_for_folder(
        &self,
        folder: ContentFolder,
    ) -> Result<Vec<Torrent>, TorrentError> {
        // TODO: optimization
        Ok(self
            .list()
            .await?
            .into_iter()
            .filter(|x| x.content_folder_id == folder.id)
            .collect())
    }

    /// Update torrent
    ///
    /// Should not fail, unless Turso was corrupted for some reason.
    pub async fn update_status(
        &self,
        mut torrent: Torrent,
        status: TorrentStatus,
    ) -> Result<(), TorrentError> {
        toasty::update!(torrent { status })
            .exec(&mut self.db())
            .await
            .context(DBSnafu)?;

        Ok(())
    }

    /// List torrents for a given status
    ///
    /// Should not fail, unless Turso was corrupted for some reason.
    pub async fn filter_by_status(
        &self,
        status: TorrentStatus,
    ) -> Result<Vec<Torrent>, TorrentError> {
        Torrent::filter(Torrent::fields().status().eq(status))
            .exec(&mut self.db())
            .await
            .context(DBSnafu)
    }

    /// Count torrents
    ///
    /// Should not fail, unless Turso was corrupted for some reason.
    pub async fn count(&self) -> Result<u64, TorrentError> {
        Torrent::all()
            .count()
            .exec(&mut self.db())
            .await
            .context(DBSnafu)
    }

    pub async fn get(&self, id: u64) -> Result<Torrent, TorrentError> {
        Torrent::filter_by_id(id)
            .first()
            .exec(&mut self.db())
            .await
            .context(DBSnafu)?
            .ok_or(TorrentError::NotFound { id })
    }

    pub async fn get_by_torrent_id(&self, id: &TorrentID) -> Result<Torrent, TorrentError> {
        Torrent::filter(Torrent::fields().torrent_id().eq(id.to_string()))
            .first()
            .exec(&mut self.db())
            .await
            .context(DBSnafu)?
            .ok_or(TorrentError::TorrentIDNotFound { id: id.to_owned() })
    }

    /// Import a magnet link
    ///
    /// Fails if:
    ///
    /// - the torrent is already imported
    /// - the magnet file is invalid
    pub async fn import_magnet(
        &self,
        folder: ContentFolder,
        magnet: String,
    ) -> Result<Torrent, TorrentError> {
        let magnet = MagnetLink::new(&magnet).context(InvalidLinkSnafu)?;
        let torrent_id = magnet.id();

        // Check duplicates
        let list = self.list().await?;

        if list
            .iter()
            .find(|x| x.torrent_id == torrent_id.to_string())
            .is_some()
        {
            return Err(TorrentError::Duplicate {
                torrent_id: torrent_id.to_string(),
            });
        }

        let model = toasty::create!(Torrent {
            torrent_id: torrent_id.to_string().clone(),
            torrent_file: None,
            magnet_link: magnet.to_string().clone(),
            name: magnet.name().to_string(),
            status: TorrentStatus::Resolving,
            content_folder_id: folder.id
        })
        .exec(&mut self.db())
        .await
        .context(DBSnafu)?;

        // Should not fail
        self.log_create(TorrentOperation::ImportMagnet {
            id: model.id,
            name: magnet.name().to_string(),
            folder: (folder.id, folder.name.to_string()),
        })
        .await
        .context(LoggerSnafu)?;

        // Now that the magnet has been summoned into the DB,
        // we should let the resolver know about it.
        self.state
            .resolver
            .send(ResolverAction::Resolve(magnet))
            .expect("resolver sender channel has been closed");

        Ok(model)
    }

    /// Import a torrent file. If there was previously an unresolved magnet
    /// with the same torrent ID, the previously-selected `ContentFolder` will be overriden.
    ///
    /// Fails if:
    ///
    /// - the torrent is already resolved
    /// - the torrent file is invalid
    pub async fn import_torrent(
        &self,
        folder: ContentFolder,
        file: axum::body::Bytes,
    ) -> Result<Torrent, TorrentError> {
        let torrent = TorrentFile::from_slice(&file).context(InvalidFileSnafu)?;
        let torrent_id = torrent.id();

        // Check duplicates
        if let Some(already_torrent) =
            Torrent::filter(Torrent::fields().torrent_id().eq(torrent_id.to_string()))
                .first()
                .exec(&mut self.db())
                .await
                .context(DBSnafu)?
        {
            return self
                .resolve_manually(already_torrent, folder, torrent)
                .await;
        }

        let model = toasty::create!(Torrent {
            torrent_id: torrent.id().to_string(),
            torrent_file: Some(torrent.to_vec()),
            magnet_link: torrent.magnet_link().unwrap().to_string(),
            name: torrent.name().to_string(),
            status: TorrentStatus::PendingValidation,
            content_folder_id: folder.id,
        })
        .exec(&mut self.db())
        .await
        .context(DBSnafu)?;

        self.log_create(TorrentOperation::ImportTorrent {
            id: model.id,
            name: torrent.name,
            folder: (folder.id, folder.name.to_string()),
        })
        .await
        .context(LoggerSnafu)?;

        Ok(model)
    }

    /// Moves a torrent to a given content folder
    ///
    /// TODO: This should error if there are conflicting files over there,
    /// by checking torrent content.
    pub async fn move_folder(
        &self,
        mut torrent: Torrent,
        folder: &ContentFolder,
    ) -> Result<Torrent, TorrentError> {
        let previous_folder = self
            .content_folder()
            .find_by_id(torrent.content_folder_id)
            .await
            .unwrap();

        torrent
            .update()
            .content_folder_id(folder.id)
            .exec(&mut self.db())
            .await
            .context(DBSnafu)?;

        self.log_update(TorrentOperation::MoveTorrent {
            id: torrent.id,
            name: torrent.name.to_string(),
            previous_folder: (previous_folder.id, previous_folder.name.to_string()),
            new_folder: (folder.id, folder.name.to_string()),
        })
        .await
        .context(LoggerSnafu)?;

        Ok(torrent)
    }

    /// Internal method used by `import_torrent`:
    ///
    /// - updates a magnet link to a fully-resolved torrent file
    /// - cancels any background magnet resolution task
    /// - updates the requested destination `ContentFolder` with a new value
    ///
    /// Fails if the `Torrent` was already resolved (already has a `torrent_file`).
    async fn resolve_manually(
        &self,
        mut torrent: Torrent,
        folder: ContentFolder,
        file: TorrentFile,
    ) -> Result<Torrent, TorrentError> {
        if torrent.torrent_file.is_some() {
            // TODO: merge trackers found in magnet/torrent?
            return Err(TorrentError::Duplicate {
                torrent_id: torrent.torrent_id,
            });
        }

        let previous_folder = self
            .content_folder()
            .find_by_id(torrent.content_folder_id)
            .await
            .unwrap();

        let folder_operation_log =
            (previous_folder.id != folder.id).then(|| TorrentOperation::MoveTorrent {
                id: torrent.id,
                name: torrent.name.clone(),
                previous_folder: (previous_folder.id, previous_folder.name.to_string()),
                new_folder: (folder.id, folder.name.to_string()),
            });

        let mut update = torrent
            .update()
            .torrent_file(Some(file.to_vec()))
            .status(TorrentStatus::PendingValidation);

        // Override previous folder if needed
        if folder_operation_log.is_some() {
            update = update.content_folder_id(folder.id);
        }

        update
            .exec(&mut self.state.database.clone())
            .await
            .context(DBSnafu)?;

        // Cancel any pending resolution operation
        self.state
            .resolver
            .send(ResolverAction::Cancel(
                TorrentID::new(torrent.torrent_id.clone()).expect("Invalid TorrentID"),
            ))
            .expect("resolver sender channel has been closed");

        self.log_update(TorrentOperation::ResolveMagnet {
            id: torrent.id,
            name: torrent.name.to_string(),
        })
        .await
        .context(LoggerSnafu)?;

        if let Some(operation) = folder_operation_log {
            self.log_update(operation).await.context(LoggerSnafu)?;
        }

        Ok(torrent)
    }
}
