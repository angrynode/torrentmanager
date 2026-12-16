use askama::Template;
use askama_web::WebTemplate;
use std::convert::Infallible;
use std::time::Duration;

use async_stream::try_stream;
use axum::extract::{Form, Path};
use axum::response::sse::Event;
use axum::response::{IntoResponse, Response, Sse};
use axum_extra::extract::CookieJar;
use axum_typed_multipart::{TryFromMultipart, TypedMultipart};
use futures_util::stream::Stream;
use hightorrent_api::Api;
use hightorrent_api::hightorrent::TorrentContent;
use serde::Deserialize;
use snafu::ErrorCompat;
use snafu::prelude::*;

use std::collections::HashMap;
use std::str::FromStr;

use crate::database::content_folder::FolderView;
use crate::helpers::normalized_path::NormalizedPathRelative;
use crate::helpers::torrent_list::{TorrentListFilter, TorrentListView};
use crate::routes::content_folder::ContentFolderShowTemplate;
use crate::state::flash_message::{FallibleTemplate, FlashRedirect, OperationStatus, StatusCookie};
use crate::state::{AppStateContext, error::*};

/// POST multipart form submitted to /folders/ID/upload_torrent.
///
/// At this point, we don't want to do all the sanity checks,
/// simply ensure the data is well-formed to further process
/// the request.
#[derive(Clone, Debug, TryFromMultipart)]
pub struct TorrentForm {
    // axum_typed_multipart doesn't work with Vec<u8> with non-UTF8
    // content, see https://github.com/murar8/axum_typed_multipart/issues/88
    pub file: axum::body::Bytes,
}

/// POST form submitted to /folders/ID/upload_magnet
#[derive(Clone, Debug, Deserialize)]
pub struct MagnetForm {
    pub magnet: String,
}

pub async fn upload_torrent(
    context: AppStateContext,
    Path(id): Path<u64>,
    jar: CookieJar,
    TypedMultipart(form): TypedMultipart<TorrentForm>,
) -> Result<Response, AppStateError> {
    let view = FolderView::from_id(&context.db.content_folder(), id, None)
        .await
        .context(ContentFolderViewSnafu)?;

    if let Err(e) = context
        .db
        .torrent()
        .import_torrent(view.folder.clone().unwrap(), form.file)
        .await
        .context(TorrentSnafu)
    {
        let mut template = ContentFolderShowTemplate::new(context, view);
        template.with_optional_flash(Some(OperationStatus::error(e)));
        return Ok(template.into_response());
    }

    let status = StatusCookie::success(
        jar,
        "The torrent has been uploaded and is now awaiting confirmation".to_string(),
    );

    // Should not fail
    let redirection_path = format!("/folders/{}", view.folder.unwrap().id);

    Ok(status.redirect(&redirection_path).into_response())
}

pub async fn upload_magnet(
    context: AppStateContext,
    Path(id): Path<u64>,
    jar: CookieJar,
    Form(form): Form<MagnetForm>,
) -> Result<Response, AppStateError> {
    let view = FolderView::from_id(&context.db.content_folder(), id, None)
        .await
        .context(ContentFolderViewSnafu)?;

    if let Err(e) = context
        .db
        .torrent()
        .import_magnet(view.folder.clone().unwrap(), form.magnet)
        .await
        .context(TorrentSnafu)
    {
        let mut template = ContentFolderShowTemplate::new(context, view);
        template.with_optional_flash(Some(OperationStatus::error(e)));
        return Ok(template.into_response());
    }

    let status = StatusCookie::success(
        jar,
        "The magnet has been uploaded and is now resolving".to_string(),
    );
    Ok(status.redirect("/torrent").into_response())
}

#[derive(Debug, Deserialize)]
pub struct DownloadValidationForm {
    #[serde(flatten)]
    values: HashMap<String, String>,
}

impl DownloadValidationForm {
    fn validate_from_torrent_content(
        &self,
        torrent_content: &[TorrentContent],
    ) -> Result<Vec<DownloadValidationValue>, DownloadValidationError> {
        let mut res = vec![];

        for (counter, file) in torrent_content.iter().enumerate() {
            let file_path = file.path.display().to_string();

            let form_source =
                self.values
                    .get(&format!("file-{counter}-source"))
                    .context(MissingFileSnafu {
                        expected: file_path.clone(),
                    })?;

            if *form_source != file_path {
                return Err(DownloadValidationError::MissingFile {
                    expected: file_path,
                });
            }

            res.push(DownloadValidationValue {
                selected: self
                    .values
                    .contains_key(&format!("file-{counter}-selected")),
                source: NormalizedPathRelative::from_str(&file_path).unwrap(),
                dest: None,
            });
        }

        Ok(res)
    }
}

pub struct DownloadValidationValue {
    pub selected: bool,
    pub source: NormalizedPathRelative,
    pub dest: Option<NormalizedPathRelative>,
}

#[derive(Debug, Snafu)]
pub enum DownloadValidationError {
    #[snafu(display("Wrong number of torrent content files: {found} (expected {expected})"))]
    WrongNumber { expected: u64, found: u64 },
    #[snafu(display("Missing file in torrent: {expected}"))]
    MissingFile { expected: String },
}

pub async fn download(
    context: AppStateContext,
    Path(id): Path<u64>,
    jar: CookieJar,
    Form(form): Form<DownloadValidationForm>,
) -> Result<FlashRedirect, AppStateError> {
    let mut torrent = context.db.torrent().get(id).await.context(TorrentSnafu)?;
    let uri = format!("/folders/{}", torrent.content_folder_id);

    let Some(torrent_file) = torrent.parsed_torrent_file() else {
        let status = StatusCookie::error(
            jar,
            format!("The torrent `{}` has not been resolved yet", torrent.name,),
        );
        return Ok(status.redirect(&uri));
    };

    let Ok(torrent_content) = torrent_file.files() else {
        let status = StatusCookie::error(
            jar,
            format!(
                "Could not read content files from torrent `{}`",
                torrent.name,
            ),
        );
        return Ok(status.redirect(&uri));
    };

    let validation_values = match form.validate_from_torrent_content(&torrent_content) {
        Ok(v) => v,
        Err(e) => {
            let mut msg = e.to_string();
            for e in ErrorCompat::iter_chain(&e) {
                msg.push_str(" → ");
                msg.push_str(&e.to_string());
            }

            let status = StatusCookie::error(jar, msg);
            return Ok(status.redirect(&uri));
        }
    };

    context
        .db
        .torrent()
        .start_download(&mut torrent, validation_values)
        .await
        .context(TorrentDownloadSnafu)?;

    let status = StatusCookie::success(
        jar,
        format!(
            "The torrent {} has begin to download (ID: {})",
            torrent.name.clone(),
            torrent.torrent_id.clone()
        ),
    );

    Ok(status.redirect(&uri))
}

pub async fn progress_tracker_sse(
    context: AppStateContext,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut rx = context.state.progress_tracker_tx.subscribe();

    Sse::new(try_stream! {
        // When the client connects, we send the progress of all torrents.
        // However, if the backend is unavailable, we keep trying instead of
        // returning the error to the client, otherwise HTMX will keep trying.
        loop {
            if let Ok(torrent_list) = context.state.torrent_client.list().await {
                for torrent in torrent_list.to_vec() {
                    let event = Event::default()
                        .data(torrent.progress.to_string())
                        .event(&torrent.id);
                    yield event;
                };
                break
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }

        loop {
            if let Ok(map) = rx.recv().await {
                for (torrent_id, progress) in map {
                    let event = Event::default()
                        .data(progress.to_string())
                        .event(&torrent_id);
                    yield event;
                }
            }
        }
    })
    .keep_alive(
        axum::response::sse::KeepAlive::new()
            // No need to keepalive every second, but let's assume a timeout
            // is common for reverse proxies.
            .interval(Duration::from_secs(25))
            .text("keep-alive-text"),
    )
}

#[derive(Template, WebTemplate)]
#[template(path = "torrent/list.html")]
pub struct TorrentListTemplate {
    /// Global application state (errors/warnings)
    state: AppStateContext,
    /// Specific context for torrent lists.
    torrent_list: TorrentListView,
    // Filter object
    filter: TorrentListFilter,
}

pub async fn list(
    context: AppStateContext,
    Path(view_request): Path<TorrentListFilter>,
) -> Result<TorrentListTemplate, AppStateError> {
    // Failing to load the TorrentListView is a fatal error
    let view = TorrentListView::load(view_request.clone(), &context).await?;

    Ok(TorrentListTemplate {
        state: context,
        filter: view_request,
        torrent_list: view,
    })
}
