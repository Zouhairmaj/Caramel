//! On-demand, zero-FFmpeg scrubbing / trickplay thumbnail endpoint (`CAR-71`).
//!
//! `GET /api/v1/media/{id}/thumbnail?t={seconds}&w={width}` seeks straight to the
//! nearest video keyframe using cached SQLite MKV `Cues` (when available) or MP4
//! sample tables, decodes that single I-frame in pure Rust with HDR10 → SDR
//! tone mapping, caches the compact JPEG in a bounded 128-entry LRU in RAM, and
//! caps concurrent decodes to 2 so scrubbing never starves active playback.

use std::path::Path;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::{CaramelError, HdrFormat, TrackKind};
use caramel_streamer::{
    DEFAULT_THUMBNAIL_WIDTH, MAX_THUMBNAIL_WIDTH, MIN_THUMBNAIL_WIDTH, ThumbnailFormat,
    ThumbnailOptions, TrickplayCacheKey, extract_keyframe_thumbnail, resolve_safe_media_path,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::playback::preferred_playback_file;
use crate::state::AppState;

/// Query parameters for `GET /api/v1/media/{id}/thumbnail`.
#[derive(Debug, Default, Deserialize)]
pub struct ThumbnailQuery {
    /// Target timestamp in seconds (defaults to `0.0`).
    #[serde(default)]
    pub t: Option<f64>,
    /// Target thumbnail width in pixels (defaults to `320`, clamped to `80..=640`).
    #[serde(default)]
    pub w: Option<u32>,
    /// Optional image format (`jpeg` default, or `webp`).
    #[serde(default)]
    pub format: Option<String>,
}

/// `GET /api/v1/media/{id}/thumbnail?t={seconds}&w={width}`
pub async fn media_thumbnail(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<Uuid>,
    Query(query): Query<ThumbnailQuery>,
) -> ApiResult<Response> {
    let ts_secs = query.t.unwrap_or(0.0);
    if !ts_secs.is_finite() || ts_secs < 0.0 {
        return Err(ApiError::bad_request(
            "thumbnail timestamp 't' must be a non-negative finite number",
        ));
    }
    let ts_ms = (ts_secs * 1000.0).round() as u64;
    let bucket_ts_sec = ts_ms / 1000;
    let width = query
        .w
        .unwrap_or(DEFAULT_THUMBNAIL_WIDTH)
        .clamp(MIN_THUMBNAIL_WIDTH, MAX_THUMBNAIL_WIDTH);
    let format = match query.format.as_deref().map(str::trim) {
        Some(f) if f.eq_ignore_ascii_case("webp") => ThumbnailFormat::Webp,
        _ => ThumbnailFormat::Jpeg,
    };

    // Allow `{id}` to refer either to a specific `media_files.id` or to a `media_items.id`.
    let (file, tracks) = match state.db.get_media_file(id).await? {
        Some(f) => {
            let tracks = state.db.list_media_tracks(f.id).await?;
            (f, tracks)
        }
        None => {
            let files = state.db.list_media_files_for_item(id).await?;
            let mut all_tracks = Vec::new();
            for f in &files {
                all_tracks.extend(state.db.list_media_tracks(f.id).await?);
            }
            let file = preferred_playback_file(&files, &all_tracks)
                .cloned()
                .ok_or_else(|| ApiError::not_found("media file not found"))?;
            all_tracks.retain(|t| t.media_file_id == file.id);
            (file, all_tracks)
        }
    };

    let cache_key = TrickplayCacheKey {
        media_id: file.id,
        bucket_ts_sec,
        width,
    };

    // Fast path: serve from bounded in-memory LRU cache (< 1 ms, zero disk I/O).
    if format == ThumbnailFormat::Jpeg {
        let mut cache = state.trickplay_cache.lock().await;
        if let Some(hit) = cache.get(&cache_key) {
            return Ok(thumbnail_response(hit.content_type, hit.bytes.clone()));
        }
    }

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

    let safe_path = resolve_safe_media_path(Path::new(&library.root_path), Path::new(&file.path))
        .map_err(map_trickplay_error)?;

    let metadata = tokio::fs::metadata(&safe_path).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            ApiError::not_found("media file not found on disk")
        } else {
            ApiError::internal(format!("failed to stat media file: {err}"))
        }
    })?;
    let modified_secs = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));

    let cached_cues = state
        .db
        .get_media_seek_index(
            file.id,
            modified_secs,
            i64::try_from(metadata.len()).unwrap_or(i64::MAX),
        )
        .await
        .ok()
        .flatten();

    let hdr_hint = tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video)
        .and_then(|t| match t.hdr_format {
            Some(HdrFormat::Hdr10 | HdrFormat::Hdr10Plus | HdrFormat::DolbyVision) => Some(true),
            Some(HdrFormat::Sdr) => Some(false),
            _ => None,
        });

    let options = ThumbnailOptions {
        width,
        format,
        hdr_hint,
    };

    // Cap concurrent keyframe decodes to 2 so scrubbing never starves active streaming.
    let _permit = state
        .trickplay_permits
        .acquire()
        .await
        .map_err(|_| ApiError::internal("trickplay decode semaphore closed"))?;

    // Re-check cache after acquiring permit in case an identical concurrent request filled it.
    if format == ThumbnailFormat::Jpeg {
        let mut cache = state.trickplay_cache.lock().await;
        if let Some(hit) = cache.get(&cache_key) {
            return Ok(thumbnail_response(hit.content_type, hit.bytes.clone()));
        }
    }

    let extracted = tokio::task::spawn_blocking(move || {
        extract_keyframe_thumbnail(&safe_path, cached_cues.as_deref(), ts_ms, options)
    })
    .await
    .map_err(|err| ApiError::internal(format!("trickplay decode task panicked: {err}")))?
    .map_err(map_trickplay_error)?;

    let content_type = extracted.content_type;
    let bytes = extracted.bytes.clone();

    if format == ThumbnailFormat::Jpeg {
        let mut cache = state.trickplay_cache.lock().await;
        cache.insert(cache_key, Arc::new(extracted));
    }

    Ok(thumbnail_response(content_type, bytes))
}

fn thumbnail_response(content_type: &'static str, bytes: Vec<u8>) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response()
}

fn map_trickplay_error(err: CaramelError) -> ApiError {
    match err {
        CaramelError::Validation(msg) if msg.contains("escapes library root") => {
            ApiError::forbidden(msg)
        }
        other => ApiError::from(other),
    }
}
