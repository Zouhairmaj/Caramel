//! On-demand, zero-FFmpeg scrubbing / trickplay thumbnail endpoint (`CAR-71`).
//!
//! `GET /api/v1/media/{id}/thumbnail?t={seconds}&w={width}` seeks straight to the
//! nearest video keyframe using cached SQLite MKV `Cues` (when available) or MP4
//! sample tables, decodes that single I-frame in pure Rust with HDR10 → SDR
//! tone mapping, caches the compact JPEG in a bounded 128-entry LRU in RAM, and
//! caps concurrent decodes to 2 so scrubbing never starves active playback.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::{CaramelError, HdrFormat, MediaFile, MediaTrack, MkvCuePoint, TrackKind};
use caramel_streamer::{
    DEFAULT_THUMBNAIL_WIDTH, ExtractedThumbnail, MAX_THUMBNAIL_WIDTH, MIN_THUMBNAIL_WIDTH,
    TRICKPLAY_INTERVAL_SECS, ThumbnailFormat, ThumbnailOptions, TrickplayCacheKey,
    extract_keyframe_thumbnail, resolve_safe_media_path,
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

    // Thumbnails live on a fixed 10 s grid: every `t` inside one slot shares one image, so
    // scrubbing back and forth never decodes the same keyframe twice.
    let slot = ts_ms / (TRICKPLAY_INTERVAL_SECS * 1000);
    let cache_key = TrickplayCacheKey {
        media_id: file.id,
        bucket_ts_sec: slot * TRICKPLAY_INTERVAL_SECS,
        width,
    };

    // Fast path: serve from bounded in-memory LRU cache (< 1 ms, zero disk I/O).
    if format == ThumbnailFormat::Jpeg {
        let mut cache = state.trickplay_cache.lock().await;
        if let Some(hit) = cache.get(&cache_key) {
            return Ok(thumbnail_response(hit.content_type, hit.bytes.clone()));
        }
    }

    let source = resolve_source(&state, &file, &tracks).await?;

    // Second path: thumbnails already written to `<data_dir>/cache/trickplay/`.
    let disk_path = slot_path(&state.data_dir, &source, width, slot);
    if format == ThumbnailFormat::Jpeg
        && let Ok(bytes) = tokio::fs::read(&disk_path).await
    {
        remember(&state, cache_key, bytes.clone(), width).await;
        if width == DEFAULT_THUMBNAIL_WIDTH {
            start_warmer(&state, &source, file.duration_seconds);
        }
        return Ok(thumbnail_response(format.content_type(), bytes));
    }

    let options = ThumbnailOptions {
        width,
        format,
        hdr_hint: source.hdr_hint,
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

    let bytes = decode_slot(&source, slot, options)
        .await
        .map_err(map_trickplay_error)?;

    if format == ThumbnailFormat::Jpeg {
        write_slot(&disk_path, &bytes).await;
        remember(&state, cache_key, bytes.clone(), width).await;
        if width == DEFAULT_THUMBNAIL_WIDTH {
            start_warmer(&state, &source, file.duration_seconds);
        }
    }

    Ok(thumbnail_response(format.content_type(), bytes))
}

/// Everything needed to decode thumbnails of one media file, resolved once per request.
#[derive(Clone)]
struct ThumbnailSource {
    file_id: Uuid,
    path: PathBuf,
    modified_secs: i64,
    cached_cues: Option<Arc<Vec<MkvCuePoint>>>,
    hdr_hint: Option<bool>,
}

async fn resolve_source(
    state: &AppState,
    file: &MediaFile,
    tracks: &[MediaTrack],
) -> ApiResult<ThumbnailSource> {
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
        .flatten()
        .map(Arc::new);

    let hdr_hint = tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video)
        .and_then(|t| match t.hdr_format {
            Some(HdrFormat::Hdr10 | HdrFormat::Hdr10Plus | HdrFormat::DolbyVision) => Some(true),
            Some(HdrFormat::Sdr) => Some(false),
            _ => None,
        });

    Ok(ThumbnailSource {
        file_id: file.id,
        path: safe_path,
        modified_secs,
        cached_cues,
        hdr_hint,
    })
}

/// `<data_dir>/cache/trickplay/<file id>/<mtime>_w<width>/<slot>.jpg`. The mtime in the
/// folder name makes a replaced file start from a clean set of thumbnails.
fn slot_path(data_dir: &Path, source: &ThumbnailSource, width: u32, slot: u64) -> PathBuf {
    data_dir
        .join("cache")
        .join("trickplay")
        .join(source.file_id.to_string())
        .join(format!("{}_w{width}", source.modified_secs))
        .join(format!("{slot}.jpg"))
}

async fn decode_slot(
    source: &ThumbnailSource,
    slot: u64,
    options: ThumbnailOptions,
) -> Result<Vec<u8>, CaramelError> {
    let path = source.path.clone();
    let cues = source.cached_cues.clone();
    let ts_ms = slot * TRICKPLAY_INTERVAL_SECS * 1000;
    tokio::task::spawn_blocking(move || {
        extract_keyframe_thumbnail(&path, cues.as_deref().map(Vec::as_slice), ts_ms, options)
            .map(|thumb| thumb.bytes)
    })
    .await
    .map_err(|err| CaramelError::Internal(format!("trickplay decode task panicked: {err}")))?
}

/// Best effort: a thumbnail that cannot be written is simply decoded again next time.
async fn write_slot(path: &Path, bytes: &[u8]) {
    let Some(dir) = path.parent() else {
        return;
    };
    if tokio::fs::create_dir_all(dir).await.is_err() {
        return;
    }
    let tmp = path.with_extension("jpg.tmp");
    if tokio::fs::write(&tmp, bytes).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, path).await;
    }
}

async fn remember(state: &AppState, key: TrickplayCacheKey, bytes: Vec<u8>, width: u32) {
    let thumb = ExtractedThumbnail {
        bytes,
        content_type: ThumbnailFormat::Jpeg.content_type(),
        width,
        height: 0,
        keyframe_ts_ms: key.bucket_ts_sec * 1000,
    };
    state
        .trickplay_cache
        .lock()
        .await
        .insert(key, Arc::new(thumb));
}

/// Deletes thumbnails made from an older version of the file (different mtime).
async fn remove_stale_sets(data_dir: &Path, source: &ThumbnailSource) {
    let file_dir = data_dir
        .join("cache")
        .join("trickplay")
        .join(source.file_id.to_string());
    let Ok(mut entries) = tokio::fs::read_dir(&file_dir).await else {
        return;
    };
    let current = format!("{}_w", source.modified_secs);
    while let Ok(Some(entry)) = entries.next_entry().await {
        if !entry.file_name().to_string_lossy().starts_with(&current) {
            let _ = tokio::fs::remove_dir_all(entry.path()).await;
        }
    }
}

/// Prepares every 10 s thumbnail of the file being scrubbed, one at a time, in the
/// background. Only the most recently scrubbed file is warmed: starting another file
/// stops the previous warmer at its next thumbnail.
fn start_warmer(state: &AppState, source: &ThumbnailSource, duration_seconds: Option<f64>) {
    let Some(duration) = duration_seconds.filter(|d| d.is_finite() && *d > 0.0) else {
        return;
    };
    {
        let mut target = state
            .trickplay_warm_target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let wanted = (source.file_id, source.modified_secs);
        if *target == Some(wanted) {
            return;
        }
        *target = Some(wanted);
    }

    let state = state.clone();
    let source = source.clone();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let last_slot = (duration as u64) / TRICKPLAY_INTERVAL_SECS;
    tokio::spawn(async move {
        let still_current = |state: &AppState| {
            *state
                .trickplay_warm_target
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                == Some((source.file_id, source.modified_secs))
        };
        remove_stale_sets(&state.data_dir, &source).await;
        let options = ThumbnailOptions {
            width: DEFAULT_THUMBNAIL_WIDTH,
            format: ThumbnailFormat::Jpeg,
            hdr_hint: source.hdr_hint,
        };
        let mut failures_in_a_row = 0u32;
        for slot in 0..=last_slot {
            if !still_current(&state) {
                return;
            }
            let path = slot_path(&state.data_dir, &source, DEFAULT_THUMBNAIL_WIDTH, slot);
            if tokio::fs::try_exists(&path).await.unwrap_or(false) {
                continue;
            }
            let Ok(_permit) = state.trickplay_warm_permit.acquire().await else {
                return;
            };
            match decode_slot(&source, slot, options).await {
                Ok(bytes) => {
                    failures_in_a_row = 0;
                    write_slot(&path, &bytes).await;
                }
                Err(err) => {
                    failures_in_a_row += 1;
                    tracing::debug!(file_id = %source.file_id, slot, error = %err, "trickplay warm-up failed");
                    if failures_in_a_row >= 5 {
                        break;
                    }
                }
            }
        }
        tracing::debug!(file_id = %source.file_id, "trickplay warm-up finished");
        // Leave the target set when finished so later requests for this file skip the scan.
    });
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
