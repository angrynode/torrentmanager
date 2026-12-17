use camino::Utf8PathBuf;
use snafu::prelude::*;

use std::ops::Deref;
use std::str::FromStr;

use crate::database::operation::Table;
use crate::database::operator::{DatabaseOperator, TableOperator};
use crate::helpers::normalized_path::NormalizedPathComponent;

use super::*;

#[derive(Clone, Debug)]
pub struct ContentFolderOperator<'a> {
    pub db: &'a DatabaseOperator,
}

impl Deref for ContentFolderOperator<'_> {
    type Target = DatabaseOperator;

    fn deref(&self) -> &DatabaseOperator {
        self.db
    }
}

impl TableOperator for ContentFolderOperator<'_> {
    fn table(&self) -> Table {
        Table::ContentFolder
    }
}

impl ContentFolderOperator<'_> {
    fn db(&self) -> toasty::Db {
        self.state.database.clone()
    }

    /// List content folders
    ///
    /// Should not fail, unless Turso was corrupted for some reason.
    pub async fn list(&self) -> Result<Vec<ContentFolder>, ContentFolderError> {
        ContentFolder::all()
            .exec(&mut self.db())
            .await
            .context(DBSnafu)
    }

    /// Find one content folder by ID
    ///
    /// Fails if:
    ///
    /// - the requested ID does not exist
    pub async fn find_by_id(&self, id: u64) -> Result<ContentFolder, ContentFolderError> {
        ContentFolder::filter_by_id(id)
            .first()
            .exec(&mut self.db())
            .await
            .context(DBSnafu)?
            .ok_or(ContentFolderError::NotFound { id })
    }

    /// Create a new content folder
    ///
    /// Fails if:
    ///
    /// - name is already taken (they should be unique in one folder)
    /// - path parent directory does not exist (to avoid completely wrong paths)
    pub async fn create(
        &self,
        parent: Option<ContentFolder>,
        name: String,
    ) -> Result<ContentFolder, ContentFolderError> {
        let name = NormalizedPathComponent::from_str(&name)
            .map_err(|_e| ContentFolderError::NameInvalid)?;

        let list = self.list().await?;

        let siblings = parent
            .as_ref()
            .map(|x| x.children_from_list(&list))
            .unwrap_or(vec![]);

        if siblings
            .iter()
            .any(|x| x.name == toasty::Json(name.clone()))
        {
            return Err(ContentFolderError::NameTaken {
                name: name.to_string(),
            });
        }

        let model = toasty::create!(ContentFolder {
            name: name,
            parent_id: parent.as_ref().map(|x| x.id)
        })
        .exec(&mut self.db())
        .await
        .context(DBSnafu)?;

        // If the folder already exists, it's not an error. Maybe it was
        // created manually before importing to TorrentManager.
        let real_path = model.path_from_list(&self.state.config.media_dir, &list);
        if !tokio::fs::try_exists(&real_path).await.context(IOSnafu)? {
            tokio::fs::create_dir_all(&real_path)
                .await
                .context(IOSnafu)?;
        }

        self.log_create(ContentFolderOperation::Create {
            id: model.id,
            name: model.name.to_string(),
            parent: parent.as_ref().map(|x| (x.id, x.name.to_string())),
        })
        .await
        .context(LoggerSnafu)?;

        Ok(model)
    }

    pub async fn content_folder_path(
        &self,
        content_folder: &ContentFolder,
    ) -> Result<Utf8PathBuf, ContentFolderError> {
        Ok(content_folder
            .path_from_list(self.state.config.media_dir.as_path(), &self.list().await?))
    }

    pub async fn top_level_folders(&self) -> Result<Vec<ContentFolder>, ContentFolderError> {
        Ok(self
            .list()
            .await?
            .into_iter()
            .filter(|folder| folder.parent_id.is_none())
            .collect())
    }
}
