use askama::Template;
use askama_web::WebTemplate;
use axum::extract::Form;
use axum::extract::Path;
use axum::extract::Query;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};
use serde_with::serde_as;
use snafu::prelude::*;

use crate::components::alert::Alert;
use crate::components::entry::Entry;
use crate::database::content_folder;
use crate::database::content_folder::ContentFolder;
use crate::database::torrent::Torrent;
use crate::state::AppStateContext;
use crate::state::error::*;
use crate::state::flash_message::{
    FallibleTemplate, FlashRedirect, FlashTemplate, OperationStatus, StatusCookie,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ContentFolderForm {
    pub name: String,
}

/// A request to move a torrent around in the categories/folders.
///
/// When validate is set, the requested folder is set to the database.
#[derive(Clone, Debug, Deserialize)]
#[serde_as]
pub struct MoveTorrentQuery {
    #[serde(default)]
    #[serde_as(as = "DeserializeFromStr")]
    pub moving_id: Option<u64>,
    #[serde(default)]
    pub moving_validate: bool,
}

#[derive(Template, WebTemplate)]
#[template(path = "content_folders/show.html")]
pub struct ContentFolderShowTemplate {
    /// Global application state
    pub state: AppStateContext,
    /// Current folder, unless we're on the index page
    pub folder: Option<ContentFolder>,
    /// Torrents associated with the content folder (empty on index page)
    pub torrents: Vec<Torrent>,
    /// Ancestors leading to this page (breadcrumb)
    pub ancestors: Vec<ContentFolder>,
    /// Operation status for UI confirmation (Cookie)
    pub flash: Option<OperationStatus>,
    /// Torrent being moved (if any)
    pub moving_torrent: Option<Torrent>,
    /// All alert used by torrents
    pub alerts: Vec<Alert>,
    // Entries inside the folder (children `ContentFolder` and `TorrentContentFile`), or which
    // could be imported inside the folder (`TorrentContent` pending validation).
    pub entries: Vec<Entry>,
}

impl ContentFolderShowTemplate {
    pub fn new(context: AppStateContext, folder: content_folder::FolderView) -> Self {
        let content_folder::FolderView {
            ancestors,
            folder,
            moving_torrent,
            torrents,
            alerts,
            entries,
        } = folder;

        Self {
            flash: None,
            folder,
            ancestors,
            state: context,
            torrents,
            moving_torrent,
            alerts,
            entries,
        }
    }
}

impl FallibleTemplate for ContentFolderShowTemplate {
    fn with_optional_flash(&mut self, flash: Option<OperationStatus>) {
        self.flash = flash;
    }
}

pub async fn show(
    context: AppStateContext,
    Path(id): Path<u64>,
    status: StatusCookie,
    Query(moving): Query<MoveTorrentQuery>,
) -> Result<Response, AppStateError> {
    // 404 if requested ID does not exist
    let view =
        content_folder::FolderView::from_id(&context.db.content_folder(), id, moving.moving_id)
            .await
            .context(ContentFolderViewSnafu)?;

    if view.moving_torrent.is_some() && moving.moving_validate {
        // Request to effectively move the torrent to this folder
        // Once done, redirect to the same page
        if let Err(e) = context
            .db
            .torrent()
            .move_folder(
                view.moving_torrent.clone().unwrap(),
                view.folder.as_ref().unwrap(),
            )
            .await
        {
            return Ok(OperationStatus::error(e)
                .with_template(ContentFolderShowTemplate::new(context, view))
                .into_response());
        }

        // Success! Perform a redirection
        return Ok(status
            .with_success("Torrent successfully moved".to_string())
            .redirect(&format!("/folders/{}", view.folder.as_ref().unwrap().id))
            .into_response());
    }

    Ok(status
        .with_template(ContentFolderShowTemplate::new(context, view))
        .into_response())
}

pub async fn index(
    context: AppStateContext,
    Query(moving): Query<MoveTorrentQuery>,
    status: StatusCookie,
) -> Result<FlashTemplate<ContentFolderShowTemplate>, AppStateError> {
    let view = content_folder::FolderView::index(&context.db.content_folder(), moving.moving_id)
        .await
        .context(ContentFolderViewSnafu)?;
    Ok(status.with_template(ContentFolderShowTemplate::new(context, view)))
}

pub async fn create_folder(
    context: AppStateContext,
    jar: CookieJar,
    Query(moving): Query<MoveTorrentQuery>,
    Form(form): Form<ContentFolderForm>,
) -> Result<Result<FlashRedirect, ContentFolderShowTemplate>, AppStateError> {
    let view = content_folder::FolderView::index(&context.db.content_folder(), moving.moving_id)
        .await
        .context(ContentFolderViewSnafu)?;
    match context
        .db
        .content_folder()
        .create(view.folder.clone(), form.name)
        .await
    {
        Ok(created) => {
            let status = StatusCookie::success(
                jar,
                format!(
                    "The folder {} has been successfully created (ID: {})",
                    created.name, created.id
                ),
            );

            let query = moving
                .moving_id
                .as_ref()
                .map(|t| format!("?moving_id={}", t))
                .unwrap_or_default();

            let uri = format!("/folders/{}{}", created.id, query);
            Ok(Ok(status.redirect(&uri)))
        }
        Err(error) => {
            let status = OperationStatus::error(error);
            Ok(Err(status.with_template(ContentFolderShowTemplate::new(
                context, view,
            ))))
        }
    }
}

pub async fn create_subfolder(
    context: AppStateContext,
    jar: CookieJar,
    Path(id): Path<u64>,
    Query(moving): Query<MoveTorrentQuery>,
    Form(form): Form<ContentFolderForm>,
) -> Result<Result<FlashRedirect, ContentFolderShowTemplate>, AppStateError> {
    let view = content_folder::FolderView::from_id(&context.db.content_folder(), id, None)
        .await
        .context(ContentFolderViewSnafu)?;
    match context
        .db
        .content_folder()
        .create(view.folder.clone(), form.name)
        .await
    {
        Ok(created) => {
            let status = StatusCookie::success(
                jar,
                format!(
                    "The folder {} has been successfully created (ID: {})",
                    created.name, created.id
                ),
            );

            let query = moving
                .moving_id
                .as_ref()
                .map(|t| format!("?moving_id={}", t))
                .unwrap_or_default();

            let uri = format!("/folders/{}{}", created.id, query);
            Ok(Ok(status.redirect(&uri)))
        }
        Err(error) => {
            let status = OperationStatus::error(error);
            Ok(Err(status.with_template(ContentFolderShowTemplate::new(
                context, view,
            ))))
        }
    }
}
