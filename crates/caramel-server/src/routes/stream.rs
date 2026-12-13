//! Bit-perfect HTTP Range Direct Play streaming endpoints (`/api/v1/stream/{id}`, `/api/stream/{id}`).

use std::path::Path;

use axum::extract::{Path as AxumPath, State};
use axum::http::header::CONTENT_RANGE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use caramel_core::CaramelError;
use caramel_streamer::{DirectPlayBytes, stream_media_file_in_library_as};
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::playback::{is_hls_container, preferred_playback_file};
use crate::state::AppState;

/// `GET /api/v1/stream/{id}` and `GET /api/stream/{id}`
pub async fn stream_get(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<Uuid>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_impl(&state, id, &headers, false, false).await
}

/// `HEAD /api/v1/stream/{id}` and `HEAD /api/stream/{id}`
pub async fn stream_head(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<Uuid>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_impl(&state, id, &headers, true, false).await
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

/// Serves a file for Direct Play. A Dolby Vision Profile 7 Matroska file is sent as
/// Profile 8.1 at the same size (`CAR-36`), as the HLS remux does: few players decode the
/// enhancement layer, and a TV or Apple TV given one can show a purple or green picture.
/// `original` sends the file exactly as it is on disk (downloads).
pub(crate) async fn stream_impl(
    state: &AppState,
    id: Uuid,
    headers: &HeaderMap,
    is_head: bool,
    original: bool,
) -> ApiResult<Response> {
    // New web URLs carry the selected file id, so a playback request needs one joined query.
    // Keep accepting media item ids for older clients and callers; that compatibility path uses
    // the same version-selection rules as before.
    let (file, item_id, item_title, library_root, converts_dv_p7) = if let Some(target) =
        state.db.get_playback_target(id).await?
    {
        let converts_dv_p7 = !original && is_hls_container(&target.file) && target.has_dv_profile_7;
        let item_id = target.file.media_item_id;
        (
            target.file,
            item_id,
            target.item_title,
            target.library_root_path,
            converts_dv_p7,
        )
    } else {
        let file = match state.db.get_media_file(id).await? {
            Some(file) => file,
            None => {
                // Serve the same version the HLS endpoint and the media DTO pick.
                let files = state.db.list_media_files_for_item(id).await?;
                let mut tracks = Vec::new();
                for file in &files {
                    tracks.extend(state.db.list_media_tracks(file.id).await?);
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
        let converts_dv_p7 = !original
            && is_hls_container(&file)
            && state
                .db
                .list_media_tracks(file.id)
                .await?
                .iter()
                .any(|track| {
                    track.kind == caramel_core::TrackKind::Video && track.dv_profile == Some(7)
                });
        (file, item.id, item.title, library.root_path, converts_dv_p7)
    };
    let bytes = if converts_dv_p7 {
        DirectPlayBytes::DolbyVisionP7To81
    } else {
        DirectPlayBytes::AsOnDisk
    };

    let response = stream_media_file_in_library_as(
        Path::new(&library_root),
        Path::new(&file.path),
        headers,
        is_head,
        bytes,
    )
    .await
    .map_err(|err| match err {
        CaramelError::Validation(msg) => ApiError::forbidden(msg),
        other => ApiError::from(other),
    })?;

    if !is_head && is_playback_start(&response) {
        tracing::info!(
            media_id = %item_id,
            title = %item_title,
            file = %file.path,
            mode = "direct",
            dolby_vision = if converts_dv_p7 { "p7-to-8.1" } else { "as-is" },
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
