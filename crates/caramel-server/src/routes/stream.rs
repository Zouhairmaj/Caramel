//! Bit-perfect HTTP Range Direct Play streaming endpoints (`/api/v1/stream/{id}`, `/api/stream/{id}`).

use std::path::Path;

use axum::extract::{Path as AxumPath, State};
use axum::http::header::CONTENT_RANGE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use caramel_core::CaramelError;
use caramel_core::User;
use caramel_db::MediaPlaybackTarget;
use caramel_streamer::{DirectPlayBytes, stream_media_file_in_library_as};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::playback::{is_hls_container, preferred_playback_file};
use crate::state::AppState;
use crate::streams::{MediaRequest, StreamNote};

/// `GET /api/v1/stream/{id}` and `GET /api/stream/{id}`
pub async fn stream_get(
    State(state): State<AppState>,
    AuthUser(viewer): AuthUser,
    AxumPath(id): AxumPath<Uuid>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_impl(&state, id, &headers, false, false, Some(&viewer)).await
}

/// `HEAD /api/v1/stream/{id}` and `HEAD /api/stream/{id}`
pub async fn stream_head(
    State(state): State<AppState>,
    AuthUser(viewer): AuthUser,
    AxumPath(id): AxumPath<Uuid>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    stream_impl(&state, id, &headers, true, false, Some(&viewer)).await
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

/// The file `id` names, with what Direct Play needs to serve it (`CAR-309`). `id` is a
/// `media_files.id` (the web `streamUrl`, a Jellyfin `MediaSourceId`): one query. Or a
/// `media_items.id` (older links, Jellyfin apps that send no `MediaSourceId`): Caramel then
/// picks the same version as the HLS endpoint and the media DTO, in 3 queries, 4 when the
/// title has several versions.
pub(crate) async fn resolve_playback_target(
    state: &AppState,
    id: Uuid,
) -> ApiResult<MediaPlaybackTarget> {
    if let Some(target) = state.db.get_playback_target(id).await? {
        return Ok(target);
    }
    let files = state.db.list_media_files_for_item(id).await?;
    let file_id = match files.as_slice() {
        [] => return Err(ApiError::not_found("media file not found")),
        // One version: no ranking to do, so no tracks to read.
        [only] => only.id,
        _ => {
            let ids: Vec<Uuid> = files.iter().map(|f| f.id).collect();
            let tracks: Vec<_> = state
                .db
                .list_media_tracks_for_files(&ids)
                .await?
                .into_values()
                .flatten()
                .collect();
            preferred_playback_file(&files, &tracks)
                .map(|f| f.id)
                .ok_or_else(|| ApiError::not_found("media file not found"))?
        }
    };
    state
        .db
        .get_playback_target(file_id)
        .await?
        .ok_or_else(|| ApiError::not_found("media file not found"))
}

/// Serves a file for Direct Play. A Dolby Vision Profile 7 Matroska file is sent as
/// Profile 8.1 at the same size (`CAR-36`), as the HLS remux does: few players decode the
/// enhancement layer, and a TV or Apple TV given one can show a purple or green picture.
/// `original` sends the file exactly as it is on disk (downloads). A `viewer` makes the
/// response count as a stream in Settings › Active Streams.
async fn stream_impl(
    state: &AppState,
    id: Uuid,
    headers: &HeaderMap,
    is_head: bool,
    original: bool,
    viewer: Option<&User>,
) -> ApiResult<Response> {
    let target = resolve_playback_target(state, id).await?;
    serve_playback_target(target, headers, is_head, original, viewer).await
}

/// [`stream_impl`] once the file is known.
pub(crate) async fn serve_playback_target(
    target: MediaPlaybackTarget,
    headers: &HeaderMap,
    is_head: bool,
    original: bool,
    viewer: Option<&User>,
) -> ApiResult<Response> {
    let MediaPlaybackTarget {
        file,
        item_title,
        library_root_path,
        has_dv_profile_7,
        ..
    } = target;
    let converts_dv_p7 = !original && is_hls_container(&file) && has_dv_profile_7;
    let bytes = if converts_dv_p7 {
        DirectPlayBytes::DolbyVisionP7To81
    } else {
        DirectPlayBytes::AsOnDisk
    };

    let mut response = stream_media_file_in_library_as(
        Path::new(&library_root_path),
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
            media_id = %file.media_item_id,
            title = %item_title,
            file = %file.path,
            mode = "direct",
            dolby_vision = if converts_dv_p7 { "p7-to-8.1" } else { "as-is" },
            "playback start"
        );
    }
    if let Some(viewer) = viewer.filter(|_| !original) {
        response.extensions_mut().insert(StreamNote::Media {
            user_id: viewer.id,
            user_name: viewer.username.clone(),
            item_id: Some(file.media_item_id),
            file_id: file.id,
            kind: MediaRequest::Direct {
                dv_p7_to_81: converts_dv_p7,
            },
        });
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
