//! Text subtitles for the web player (`/api/v1/subtitles/{track_id}`).
//!
//! Cues are read straight from the container (MP4 `tx3g`/`wvtt`, Matroska SRT/ASS/WebVTT)
//! for a time window, so the player can load them as playback advances without reading the
//! whole file. Image subtitles (PGS, VobSub) answer `415`.

use std::path::Path;

use axum::Json;
use axum::extract::{Path as AxumPath, Query, State};
use caramel_core::TrackKind;
use caramel_streamer::{read_text_subtitle_cues, resolve_safe_media_path};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// Longest window one request may ask for (10 minutes).
const MAX_WINDOW_MS: u64 = 10 * 60 * 1000;

#[derive(Debug, Deserialize)]
pub struct SubtitleQuery {
    /// Window start in milliseconds (cues starting at or after it).
    #[serde(default)]
    start_ms: u64,
    /// Window end in milliseconds (cues starting before it).
    end_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleCueDto {
    start_ms: u64,
    end_ms: u64,
    text: String,
}

#[derive(Debug, Serialize)]
pub struct SubtitleCuesResponse {
    cues: Vec<SubtitleCueDto>,
}

/// `GET /api/v1/subtitles/{track_id}?start_ms=&end_ms=`
pub async fn subtitle_cues(
    State(state): State<AppState>,
    AxumPath(track_id): AxumPath<Uuid>,
    Query(query): Query<SubtitleQuery>,
) -> ApiResult<Json<SubtitleCuesResponse>> {
    let start_ms = query.start_ms;
    let end_ms = query
        .end_ms
        .unwrap_or(start_ms.saturating_add(MAX_WINDOW_MS))
        .min(start_ms.saturating_add(MAX_WINDOW_MS));
    if end_ms <= start_ms {
        return Err(ApiError::bad_request("end_ms must be after start_ms"));
    }

    let track = state
        .db
        .get_media_track(track_id)
        .await?
        .filter(|t| t.kind == TrackKind::Subtitle)
        .ok_or_else(|| ApiError::not_found("subtitle track not found"))?;
    let file = state
        .db
        .get_media_file(track.media_file_id)
        .await?
        .ok_or_else(|| ApiError::not_found("media file not found"))?;
    // The container's own subtitle order matches the scanner's (`stream_index` order).
    let ordinal = state
        .db
        .list_media_tracks(file.id)
        .await?
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .position(|t| t.id == track.id)
        .ok_or_else(|| ApiError::not_found("subtitle track not found"))?;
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
    let path = resolve_safe_media_path(Path::new(&library.root_path), Path::new(&file.path))
        .map_err(|_| ApiError::not_found("media file not found"))?;

    let cues = tokio::task::spawn_blocking(move || {
        read_text_subtitle_cues(&path, ordinal, start_ms, end_ms)
    })
    .await
    .map_err(|err| ApiError::internal(format!("subtitle task panicked: {err}")))?
    .map_err(|err| ApiError::internal(format!("failed to read subtitles: {err}")))?
    .ok_or_else(|| ApiError {
        status: axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE,
        code: "unsupported_subtitle",
        message: "only text subtitles can be shown in the web player".into(),
    })?;

    Ok(Json(SubtitleCuesResponse {
        cues: cues
            .into_iter()
            .map(|c| SubtitleCueDto {
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                text: c.text,
            })
            .collect(),
    }))
}
