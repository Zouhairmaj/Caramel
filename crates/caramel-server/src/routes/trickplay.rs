//! On-demand, zero-FFmpeg scrubbing / trickplay thumbnail endpoint (`CAR-71`).
//!
//! `GET /api/v1/media/{id}/thumbnail?t={seconds}&w={width}` seeks straight to the
//! nearest video keyframe using cached SQLite MKV `Cues` (when available) or MP4
//! sample tables, decodes that single I-frame in pure Rust with HDR10 → SDR
//! tone mapping, caches the compact JPEG in a bounded 128-entry LRU in RAM, and
//! caps concurrent decodes so scrubbing never starves active playback.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::{CaramelError, HdrFormat, MediaFile, MediaTrack, MkvCuePoint, TrackKind};
use caramel_streamer::{
    DEFAULT_THUMBNAIL_WIDTH, ExtractedThumbnail, KeyframeReader, MAX_THUMBNAIL_WIDTH,
    MIN_THUMBNAIL_WIDTH, TRICKPLAY_INTERVAL_SECS, ThumbnailFormat, ThumbnailOptions,
    TrickplayCacheKey, extract_keyframe_thumbnail, resolve_safe_media_path,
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

    let (file, tracks) = file_and_tracks(&state, id).await?;
    let source = resolve_source(&state, &file, &tracks).await?;

    // Thumbnails live on a fixed 10 s grid: every `t` inside one slot shares one image, so
    // scrubbing back and forth never decodes the same keyframe twice.
    // Never past the end of the film (or a sane cap when duration is unknown): otherwise
    // arbitrary `?t=999999999` could create unbounded files on disk.
    let slot = clamp_slot(ts_ms, file.duration_seconds);
    let cache_key = TrickplayCacheKey {
        media_id: file.id,
        modified_secs: source.modified_secs,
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

    // Second path: thumbnails already written to `<data_dir>/cache/trickplay/`.
    let disk_path = slot_path(&state.data_dir, &source, width, slot);
    let use_disk = format == ThumbnailFormat::Jpeg && width == DEFAULT_THUMBNAIL_WIDTH;
    if use_disk && let Ok(bytes) = tokio::fs::read(&disk_path).await {
        remember(&state, cache_key, bytes.clone(), width).await;
        start_warmer(&state, &source, file.duration_seconds);
        return Ok(thumbnail_response(format.content_type(), bytes));
    }

    let options = ThumbnailOptions {
        width,
        format,
        hdr_hint: source.hdr_hint,
    };

    // Single shared semaphore (1 permit) across on-demand and background decodes so Caramel
    // never runs two concurrent 4K 10-bit HEVC decodes on a 1 GB RAM NAS.
    // The permit is owned and travels into the blocking decode: a request cancelled midway
    // (seek bar dragged on) must keep the slot taken until its decoder really stops.
    let permit = Arc::clone(&state.trickplay_permits)
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal("trickplay decode semaphore closed"))?;

    // Re-check cache after acquiring permit in case an identical concurrent request filled it.
    if format == ThumbnailFormat::Jpeg {
        let mut cache = state.trickplay_cache.lock().await;
        if let Some(hit) = cache.get(&cache_key) {
            return Ok(thumbnail_response(hit.content_type, hit.bytes.clone()));
        }
    }

    let bytes = decode_slot(&source, slot, options, permit)
        .await
        .map_err(map_trickplay_error)?;

    if format == ThumbnailFormat::Jpeg {
        remember(&state, cache_key, bytes.clone(), width).await;
    }
    if use_disk {
        let dir_existed = disk_path.parent().is_some_and(|dir| dir.exists());
        write_slot(&disk_path, &bytes).await;
        if !dir_existed {
            let data_dir = state.data_dir.clone();
            let keep_id = source.file_id;
            tokio::task::spawn_blocking(move || {
                prune_trickplay_disk_cache(
                    &data_dir,
                    MAX_TRICKPLAY_DISK_CACHE_BYTES,
                    Some(keep_id),
                );
            });
        }
        start_warmer(&state, &source, file.duration_seconds);
    }

    Ok(thumbnail_response(format.content_type(), bytes))
}

/// The file `id` names, with its tracks: `id` is either a `media_files.id` or a
/// `media_items.id` (then the version Caramel would play).
pub(crate) async fn file_and_tracks(
    state: &AppState,
    id: Uuid,
) -> ApiResult<(MediaFile, Vec<MediaTrack>)> {
    if let Some(f) = state.db.get_media_file(id).await? {
        let tracks = state.db.list_media_tracks(f.id).await?;
        return Ok((f, tracks));
    }
    let files = state.db.list_media_files_for_item(id).await?;
    let mut all_tracks = Vec::new();
    for f in &files {
        all_tracks.extend(state.db.list_media_tracks(f.id).await?);
    }
    let file = preferred_playback_file(&files, &all_tracks)
        .cloned()
        .ok_or_else(|| ApiError::not_found("media file not found"))?;
    all_tracks.retain(|t| t.media_file_id == file.id);
    Ok((file, all_tracks))
}

/// Everything needed to decode thumbnails of one media file, resolved once per request.
#[derive(Clone)]
pub(crate) struct ThumbnailSource {
    pub(crate) file_id: Uuid,
    path: PathBuf,
    modified_secs: i64,
    cached_cues: Option<Arc<[MkvCuePoint]>>,
    hdr_hint: Option<bool>,
}

pub(crate) async fn resolve_source(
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
        .map(Arc::from);

    let hdr_hint = tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video)
        .and_then(|t| match t.hdr_format {
            Some(HdrFormat::Hdr10 | HdrFormat::Hdr10Plus | HdrFormat::DolbyVision) => Some(true),
            // HLG is close enough to BT.2020 SDR for a small preview; PQ maths would be wrong.
            Some(HdrFormat::Sdr | HdrFormat::Hlg) => Some(false),
            None => None,
        });
    // Dolby Vision profile 5 has no HDR10 base layer (IPTPQc2 colours): a thumbnail would
    // come out green and purple, so none is offered.
    if tracks
        .iter()
        .any(|t| t.kind == TrackKind::Video && t.dv_profile == Some(5))
    {
        return Err(ApiError::not_found(
            "no thumbnails for Dolby Vision profile 5 video",
        ));
    }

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
    set_dir(data_dir, source, width).join(format!("{slot}.jpg"))
}

/// Folder of one set of thumbnails (one file version, one width).
pub(crate) fn set_dir(data_dir: &Path, source: &ThumbnailSource, width: u32) -> PathBuf {
    data_dir
        .join("cache")
        .join("trickplay")
        .join(source.file_id.to_string())
        .join(format!("{}_w{width}", source.modified_secs))
}

/// Written in a set's folder once the warm-up has gone through every slot of the film.
/// Apps that use tile sheets (the Jellyfin API) are only offered a finished set.
pub(crate) const SET_COMPLETE_MARKER: &str = "complete";

async fn decode_slot(
    source: &ThumbnailSource,
    slot: u64,
    options: ThumbnailOptions,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> Result<Vec<u8>, CaramelError> {
    let path = source.path.clone();
    let cues = source.cached_cues.clone();
    let ts_ms = slot * TRICKPLAY_INTERVAL_SECS * 1000;
    tokio::task::spawn_blocking(move || {
        // Released when the decode returns, not when the request that asked for it goes away.
        let _permit = permit;
        extract_keyframe_thumbnail(&path, cues.as_deref(), ts_ms, options).map(|thumb| thumb.bytes)
    })
    .await
    .map_err(|err| CaramelError::Internal(format!("trickplay decode task panicked: {err}")))?
}

/// Hard upper bound on slot index when `duration_seconds` is unknown (5 hours at 10 s intervals).
const MAX_UNKNOWN_DURATION_SLOT: u64 = 1800;
/// Last slot of a film whose duration is known (12 hours at 10 s intervals).
const MAX_KNOWN_DURATION_SLOT: u64 = 4320;
/// Most bytes the background warm-up writes for one film in one run. Pruning spares the film
/// being watched, so this is what keeps that film inside the cache budget.
const MAX_WARM_BYTES_PER_FILM: u64 = MAX_TRICKPLAY_DISK_CACHE_BYTES / 2;
/// Maximum total size of `<data_dir>/cache/trickplay/` on disk (256 MiB).
const MAX_TRICKPLAY_DISK_CACHE_BYTES: u64 = 256 * 1024 * 1024;
/// Gentle pause between background warm-up slots (and when yielding to on-demand decodes).
const WARM_SLOT_DELAY: Duration = Duration::from_millis(150);

/// Monotonic counter ensuring concurrent writers never collide on the same `.jpg.tmp` path.
static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_tmp_path(path: &Path) -> PathBuf {
    let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("slot");
    path.with_file_name(format!("{stem}.{seq}.jpg.tmp"))
}

fn clamp_slot(ts_ms: u64, duration_seconds: Option<f64>) -> u64 {
    let slot = ts_ms / (TRICKPLAY_INTERVAL_SECS * 1000);
    let max_slot = last_slot(duration_seconds).unwrap_or(MAX_UNKNOWN_DURATION_SLOT);
    slot.min(max_slot)
}

/// Best effort: a thumbnail that cannot be written is simply decoded again next time.
async fn write_slot(path: &Path, bytes: &[u8]) {
    let Some(dir) = path.parent() else {
        return;
    };
    if tokio::fs::create_dir_all(dir).await.is_err() {
        return;
    }
    let tmp = unique_tmp_path(path);
    if tokio::fs::write(&tmp, bytes).await.is_ok() {
        if tokio::fs::rename(&tmp, path).await.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
    } else {
        let _ = tokio::fs::remove_file(&tmp).await;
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

/// Index of the last 10 s slot of a film, when its duration is known.
fn last_slot(duration_seconds: Option<f64>) -> Option<u64> {
    let duration = duration_seconds.filter(|d| d.is_finite() && *d > 0.0)?;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "duration is finite and positive; whole seconds of a film fit in u64"
    )]
    let secs = duration as u64;
    // The duration is what the file's header claims, which can be years.
    Some((secs / TRICKPLAY_INTERVAL_SECS).min(MAX_KNOWN_DURATION_SLOT))
}

/// Background warm-up stops when nobody has asked for a thumbnail of the film for this long
/// (the player was closed, or the viewer is just watching).
const WARM_IDLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Warm-up asked by an app of the Jellyfin API (item details): those apps only use a
/// finished set, so the whole film is prepared even while nobody scrubs.
pub(crate) const APP_WARM_IDLE_TIMEOUT: Duration = Duration::from_secs(4 * 60 * 60);

/// The film whose thumbnails are being prepared in the background.
#[derive(Debug, Clone, Copy)]
pub struct WarmTarget {
    file_id: Uuid,
    modified_secs: i64,
    last_request: Instant,
    /// How long without requests before the warm-up gives up.
    idle_timeout: Duration,
    running: bool,
}

/// Prepares every 10 s thumbnail of the film being scrubbed, one at a time, in the
/// background, from a single parse of the file's index. Only the most recently scrubbed
/// film is warmed, and the warm-up stops after [`WARM_IDLE_TIMEOUT`] without requests.
fn start_warmer(state: &AppState, source: &ThumbnailSource, duration_seconds: Option<f64>) {
    start_warmer_for(state, source, duration_seconds, WARM_IDLE_TIMEOUT);
}

/// [`start_warmer`] with the idle timeout chosen by the caller (the longest asked wins
/// while the same film is warming).
pub(crate) fn start_warmer_for(
    state: &AppState,
    source: &ThumbnailSource,
    duration_seconds: Option<f64>,
    idle_timeout: Duration,
) {
    let Some(last) = last_slot(duration_seconds) else {
        return;
    };
    // Another film than the last one scrubbed: the moment the disk cache grows.
    let new_film;
    {
        let mut target = state
            .trickplay_warm_target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(t) = target.as_mut()
            && t.file_id == source.file_id
            && t.modified_secs == source.modified_secs
        {
            t.last_request = Instant::now();
            t.idle_timeout = t.idle_timeout.max(idle_timeout);
            if t.running {
                return;
            }
            t.running = true;
            new_film = false;
        } else {
            new_film = true;
            *target = Some(WarmTarget {
                file_id: source.file_id,
                modified_secs: source.modified_secs,
                last_request: Instant::now(),
                idle_timeout,
                running: true,
            });
        }
    }

    let state = state.clone();
    let source = source.clone();
    tokio::spawn(async move {
        remove_stale_sets(&state.data_dir, &source).await;
        if new_film {
            forget_removed_files(&state.db, &state.data_dir).await;
        }
        let prune_dir = state.data_dir.clone();
        let keep_id = source.file_id;
        let _ = tokio::task::spawn_blocking(move || {
            prune_trickplay_disk_cache(&prune_dir, MAX_TRICKPLAY_DISK_CACHE_BYTES, Some(keep_id));
        })
        .await;

        warm_film(&state, &source, last).await;

        let mut target = state
            .trickplay_warm_target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(t) = target.as_mut()
            && t.file_id == source.file_id
        {
            t.running = false;
        }
    });
}

enum WarmSlotOutcome {
    /// A thumbnail of that many bytes was written.
    Decoded(u64),
    Failed,
    CannotOpen,
}

/// `true` once a warm-up run has written its share of the disk cache for one film.
fn warm_budget_spent(written_bytes: u64) -> bool {
    written_bytes >= MAX_WARM_BYTES_PER_FILM
}

async fn warm_film(state: &AppState, source: &ThumbnailSource, last: u64) {
    let still_wanted = || {
        state
            .trickplay_warm_target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some_and(|t| {
                t.file_id == source.file_id
                    && t.modified_secs == source.modified_secs
                    && t.last_request.elapsed() < t.idle_timeout
            })
    };
    let options = ThumbnailOptions {
        width: DEFAULT_THUMBNAIL_WIDTH,
        format: ThumbnailFormat::Jpeg,
        hdr_hint: source.hdr_hint,
    };
    let mut reader: Option<KeyframeReader> = None;
    let mut failures_in_a_row = 0u32;
    let mut written_bytes = 0u64;
    let mut slot = 0u64;
    let mut guard_passed = false;

    while slot <= last {
        if !still_wanted() {
            return;
        }
        let path = slot_path(&state.data_dir, source, DEFAULT_THUMBNAIL_WIDTH, slot);
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            slot += 1;
            continue;
        }

        // Memory guard (CAR-224): no 4K keyframe decode ahead of time while memory is short
        // or the system swaps, and a pause between two thumbnails while a film plays.
        // Once per thumbnail: a busy permit below loops back here without a second wait.
        if !guard_passed {
            caramel_core::load_guard::wait_turn(caramel_core::load_guard::TRICKPLAY).await;
            guard_passed = true;
            if !still_wanted() {
                return;
            }
        }

        // Yield to any active on-demand thumbnail decode: both paths share the single
        // `trickplay_permits` semaphore (1 permit), so Caramel never runs 2 concurrent
        // 4K 10-bit HEVC decodes on a 1 GB RAM NAS.
        let Ok(permit) = Arc::clone(&state.trickplay_permits).try_acquire_owned() else {
            tokio::time::sleep(WARM_SLOT_DELAY).await;
            continue;
        };

        let blocking_source = source.clone();
        let blocking_path = path;
        let current_reader = reader.take();
        guard_passed = false;
        let step = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let mut r = match current_reader {
                Some(existing) => existing,
                None => match KeyframeReader::open(
                    &blocking_source.path,
                    blocking_source.cached_cues.as_deref(),
                ) {
                    Ok(opened) => opened,
                    Err(err) => {
                        tracing::debug!(
                            file_id = %blocking_source.file_id,
                            error = %err,
                            "trickplay warm-up cannot open file"
                        );
                        return (None, WarmSlotOutcome::CannotOpen);
                    }
                },
            };
            match r.thumbnail_at(slot * TRICKPLAY_INTERVAL_SECS * 1000, options) {
                Ok(thumb) => {
                    write_slot_blocking(&blocking_path, &thumb.bytes);
                    (Some(r), WarmSlotOutcome::Decoded(thumb.bytes.len() as u64))
                }
                Err(err) => {
                    tracing::debug!(
                        file_id = %blocking_source.file_id,
                        slot,
                        error = %err,
                        "trickplay warm-up failed"
                    );
                    (Some(r), WarmSlotOutcome::Failed)
                }
            }
        })
        .await;

        match step {
            Ok((returned_reader, WarmSlotOutcome::Decoded(bytes))) => {
                reader = returned_reader;
                failures_in_a_row = 0;
                written_bytes += bytes;
                if warm_budget_spent(written_bytes) {
                    tracing::debug!(file_id = %source.file_id, slot, "trickplay warm-up stopped at its disk budget");
                    return;
                }
                slot += 1;
                tokio::time::sleep(WARM_SLOT_DELAY).await;
            }
            Ok((returned_reader, WarmSlotOutcome::Failed)) => {
                reader = returned_reader;
                failures_in_a_row += 1;
                if failures_in_a_row >= 5 {
                    return;
                }
                slot += 1;
                tokio::time::sleep(WARM_SLOT_DELAY).await;
            }
            Ok((_, WarmSlotOutcome::CannotOpen)) => return,
            Err(err) => {
                tracing::debug!(file_id = %source.file_id, error = %err, "trickplay warm-up task failed");
                return;
            }
        }
    }
    let marker =
        set_dir(&state.data_dir, source, DEFAULT_THUMBNAIL_WIDTH).join(SET_COMPLETE_MARKER);
    if let Some(dir) = marker.parent() {
        let _ = tokio::fs::create_dir_all(dir).await;
    }
    let _ = tokio::fs::write(&marker, b"").await;
    tracing::debug!(file_id = %source.file_id, "trickplay warm-up finished");
}

fn write_slot_blocking(path: &Path, bytes: &[u8]) {
    let Some(dir) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = unique_tmp_path(path);
    if std::fs::write(&tmp, bytes).is_ok() {
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Deletes the thumbnails of files no longer in any library (CAR-97): the size cap alone
/// would keep them until newer films push them out. Called when another film than the last
/// one starts warming (the moment the cache grows) and once at startup. Directories whose
/// name is not a file id are left alone. A directory created for a file indexed during the
/// call may go too: it is written again on the next request.
pub async fn forget_removed_files(db: &caramel_db::Database, data_dir: &Path) {
    let root = data_dir.join("cache").join("trickplay");
    if !root.is_dir() {
        return;
    }
    let known = match db.list_media_file_ids().await {
        Ok(ids) => ids,
        Err(err) => {
            tracing::debug!(error = %err, "trickplay cleanup: cannot list media files");
            return;
        }
    };
    if let Ok(removed @ 1..) =
        tokio::task::spawn_blocking(move || remove_unknown_file_dirs(&root, &known)).await
    {
        tracing::debug!(
            removed,
            "trickplay cleanup: thumbnails of removed files deleted"
        );
    }
}

/// Removes the directories of `root` named after a file id that is not in `known`.
/// Returns how many were removed.
fn remove_unknown_file_dirs(root: &Path, known: &std::collections::HashSet<Uuid>) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Some(id) = entry
            .file_name()
            .to_str()
            .and_then(|name| Uuid::parse_str(name).ok())
        else {
            continue;
        };
        if known.contains(&id) || !entry.path().is_dir() {
            continue;
        }
        if std::fs::remove_dir_all(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Evicts oldest film directories under `<data_dir>/cache/trickplay/` until total disk usage
/// is at or below `max_bytes`. Never evicts `keep_file_id` (the currently active film).
fn prune_trickplay_disk_cache(data_dir: &Path, max_bytes: u64, keep_file_id: Option<Uuid>) {
    let root = data_dir.join("cache").join("trickplay");
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };

    let keep_name = keep_file_id.map(|id| id.to_string());
    let mut dirs: Vec<(PathBuf, u64, SystemTime, bool)> = Vec::new();
    let mut total_bytes: u64 = 0;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let is_kept = keep_name
            .as_deref()
            .is_some_and(|k| entry.file_name().to_string_lossy() == k);
        let (size, latest_mtime) = dir_size_and_mtime(&path);
        total_bytes = total_bytes.saturating_add(size);
        dirs.push((path, size, latest_mtime, is_kept));
    }

    if total_bytes <= max_bytes {
        return;
    }

    // Oldest film directories first.
    dirs.sort_by_key(|(_, _, mtime, _)| *mtime);
    for (path, size, _, is_kept) in dirs {
        if total_bytes <= max_bytes {
            break;
        }
        if is_kept {
            continue;
        }
        if std::fs::remove_dir_all(&path).is_ok() {
            total_bytes = total_bytes.saturating_sub(size);
        }
    }
}

fn dir_size_and_mtime(dir: &Path) -> (u64, SystemTime) {
    let mut total = 0u64;
    let mut latest = std::fs::metadata(dir)
        .and_then(|m| m.modified())
        .unwrap_or(UNIX_EPOCH);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if let Ok(mtime) = meta.modified()
                && mtime > latest
            {
                latest = mtime;
            }
            if meta.is_dir() {
                stack.push(path);
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    (total, latest)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_tmp_paths_never_collide() {
        let target = Path::new("/tmp/trickplay/0.jpg");
        let a = unique_tmp_path(target);
        let b = unique_tmp_path(target);
        assert_ne!(a, b);
        assert!(a.to_string_lossy().ends_with(".jpg.tmp"));
        assert!(b.to_string_lossy().ends_with(".jpg.tmp"));
    }

    #[test]
    fn clamp_slot_bounds_unknown_duration() {
        assert_eq!(clamp_slot(999_999_999_000, None), MAX_UNKNOWN_DURATION_SLOT);
        assert_eq!(clamp_slot(25_000, None), 2);
        assert_eq!(clamp_slot(999_999_999_000, Some(120.0)), 12);
    }

    #[test]
    fn a_claimed_duration_of_years_does_not_set_the_number_of_thumbnails() {
        assert_eq!(last_slot(Some(7200.0)), Some(720));
        assert_eq!(last_slot(Some(1e12)), Some(MAX_KNOWN_DURATION_SLOT));
        assert_eq!(
            clamp_slot(u64::MAX, Some(f64::MAX)),
            MAX_KNOWN_DURATION_SLOT
        );
    }

    #[test]
    fn a_warm_up_run_stops_at_half_the_cache_budget_for_one_film() {
        assert!(!warm_budget_spent(MAX_WARM_BYTES_PER_FILM - 1));
        assert!(warm_budget_spent(MAX_WARM_BYTES_PER_FILM));
    }

    #[test]
    fn thumbnails_of_removed_files_are_deleted_and_others_kept() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let kept = Uuid::new_v4();
        let removed = Uuid::new_v4();
        for id in [kept, removed] {
            let set = root.join(id.to_string()).join("1700000000_w320");
            std::fs::create_dir_all(&set).unwrap();
            std::fs::write(set.join("0.jpg"), b"jpg").unwrap();
        }
        std::fs::create_dir_all(root.join("not-a-file-id")).unwrap();
        let known: std::collections::HashSet<Uuid> = [kept].into_iter().collect();

        assert_eq!(remove_unknown_file_dirs(root, &known), 1);
        assert!(root.join(kept.to_string()).is_dir());
        assert!(!root.join(removed.to_string()).exists());
        assert!(root.join("not-a-file-id").is_dir());
        assert_eq!(remove_unknown_file_dirs(root, &known), 0);
    }

    #[test]
    fn prune_trickplay_disk_cache_evicts_oldest_first_and_keeps_active() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cache").join("trickplay");
        let old_id = Uuid::new_v4();
        let mid_id = Uuid::new_v4();
        let active_id = Uuid::new_v4();

        let old_dir = root.join(old_id.to_string()).join("100_w320");
        let mid_dir = root.join(mid_id.to_string()).join("200_w320");
        let active_dir = root.join(active_id.to_string()).join("300_w320");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::write(old_dir.join("0.jpg"), vec![0u8; 400]).unwrap();
        // Sleep briefly so filesystem mtimes are strictly ordered.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::create_dir_all(&mid_dir).unwrap();
        std::fs::write(mid_dir.join("0.jpg"), vec![0u8; 400]).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::create_dir_all(&active_dir).unwrap();
        std::fs::write(active_dir.join("0.jpg"), vec![0u8; 400]).unwrap();

        // Cap at 850 bytes: total is 1200, so only the oldest film directory should be evicted.
        prune_trickplay_disk_cache(dir.path(), 850, Some(active_id));
        assert!(!root.join(old_id.to_string()).exists());
        assert!(root.join(mid_id.to_string()).exists());
        assert!(root.join(active_id.to_string()).exists());

        // Cap at 100 bytes: mid_id is evicted, active_id is preserved because it is kept.
        prune_trickplay_disk_cache(dir.path(), 100, Some(active_id));
        assert!(!root.join(mid_id.to_string()).exists());
        assert!(root.join(active_id.to_string()).exists());
    }
}
