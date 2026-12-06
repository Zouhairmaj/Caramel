//! Bit-perfect HTTP Range Direct Play streaming endpoints (`/api/v1/stream/{id}`, `/api/stream/{id}`).

use std::path::Path;

use axum::extract::{Path as AxumPath, State};
use axum::http::header::CONTENT_RANGE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use caramel_core::CaramelError;
use caramel_streamer::stream_media_file_in_library;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::playback::preferred_playback_file;
use crate::state::AppState;

/// `GET /api/v1/stream/{id}` and `GET /api/stream/{id}`
pub async fn stream_get(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<Uuid>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_impl(&state, id, &headers, false).await
}

/// `HEAD /api/v1/stream/{id}` and `HEAD /api/stream/{id}`
pub async fn stream_head(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<Uuid>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_impl(&state, id, &headers, true).await
}

/// A Direct Play response starts a playback when it sends the file from its first byte:
/// a full `200` response, or a `206` whose `Content-Range` begins at byte 0. Later range
/// requests (seeking, buffering) and errors are not counted.
fn is_playback_start(response: &Response) -> bool {
    match response.status() {
        StatusCode::OK => true,
        StatusCode::PARTIAL_CONTENT => response
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|range| range.trim().starts_with("bytes 0-")),
        _ => false,
    }
}

pub(crate) async fn stream_impl(
    state: &AppState,
    id: Uuid,
    headers: &HeaderMap,
    is_head: bool,
) -> ApiResult<Response> {
    // Allow `{id}` to refer either to a specific `media_files.id` or to a `media_items.id`.
    let file = match state.db.get_media_file(id).await? {
        Some(f) => f,
        None => {
            // Serve the same version the HLS endpoint and the media DTO pick.
            let files = state.db.list_media_files_for_item(id).await?;
            let mut tracks = Vec::new();
            for f in &files {
                tracks.extend(state.db.list_media_tracks(f.id).await?);
            }
            preferred_playback_file(&files, &tracks)
                .cloned()
                .ok_or_else(|| ApiError::not_found("media file not found"))?
        }
    };

    let item = state
        .db
        .get_media_item(file.media_item_id)
        .await?
        .ok_or_else(|| ApiError::not_found("media item not found"))?;

    let library = state
        .db
        .get_library(item.library_id)
        .await?
        .ok_or_else(|| ApiError::not_found("library not found"))?;

    let response = stream_media_file_in_library(
        Path::new(&library.root_path),
        Path::new(&file.path),
        headers,
        is_head,
    )
    .await
    .map_err(|err| match err {
        CaramelError::Validation(msg) => ApiError::forbidden(msg),
        other => ApiError::from(other),
    })?;

    if !is_head && is_playback_start(&response) {
        tracing::info!(
            media_id = %item.id,
            title = %item.title,
            file = %file.path,
            mode = "direct",
            "playback start"
        );
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    fn response(status: StatusCode, range: Option<&'static str>) -> Response {
        let mut builder = Response::builder().status(status);
        if let Some(range) = range {
            builder = builder.header(CONTENT_RANGE, range);
        }
        builder.body(Body::empty()).expect("response")
    }

    #[test]
    fn playback_start_only_from_first_byte() {
        assert!(is_playback_start(&response(StatusCode::OK, None)));
        assert!(is_playback_start(&response(
            StatusCode::PARTIAL_CONTENT,
            Some("bytes 0-1023/4096")
        )));
        assert!(!is_playback_start(&response(
            StatusCode::PARTIAL_CONTENT,
            Some("bytes 1024-4095/4096")
        )));
        assert!(!is_playback_start(&response(
            StatusCode::RANGE_NOT_SATISFIABLE,
            Some("bytes */0")
        )));
        assert!(!is_playback_start(&response(StatusCode::NOT_FOUND, None)));
    }
}
