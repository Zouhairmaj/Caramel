//! Text subtitles for the web player (`/api/v1/subtitles/{track_id}`).
//!
//! Cues are read straight from the container (MP4 `tx3g`/`wvtt`, Matroska SRT/ASS/WebVTT)
//! for a time window, so the player can load them as playback advances without reading the
//! whole file. Image subtitles (PGS, VobSub) answer `415`. Subtitle files next to the video
//! (`.srt`, `.vtt`) are read from disk.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use axum::Json;
use axum::extract::{Path as AxumPath, Query, State};
use caramel_core::TrackKind;
use caramel_streamer::{
    SubtitleCue, read_external_subtitle_cues, read_text_subtitle_cues, resolve_safe_media_path,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// Longest window one request may ask for (10 minutes).
const MAX_WINDOW_MS: u64 = 10 * 60 * 1000;

/// Maximum number of extracted subtitle windows kept in memory.
const SUBTITLE_CACHE_CAPACITY: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
struct SubtitleCacheKey {
    path: PathBuf,
    mtime: Option<SystemTime>,
    ordinal: usize,
    start_ms: u64,
    end_ms: u64,
}

#[derive(Debug)]
struct SubtitleWindowCache {
    capacity: usize,
    entries: VecDeque<(SubtitleCacheKey, Option<Vec<SubtitleCue>>)>,
}

impl SubtitleWindowCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: VecDeque::with_capacity(capacity),
        }
    }

    fn get(&mut self, key: &SubtitleCacheKey) -> Option<Option<Vec<SubtitleCue>>> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(pos)?;
        let value = entry.1.clone();
        self.entries.push_back(entry);
        Some(value)
    }

    fn insert(&mut self, key: SubtitleCacheKey, value: Option<Vec<SubtitleCue>>) {
        if self.capacity == 0 {
            return;
        }
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        } else if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((key, value));
    }
}

fn subtitle_cache() -> &'static Mutex<SubtitleWindowCache> {
    static CACHE: OnceLock<Mutex<SubtitleWindowCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(SubtitleWindowCache::new(SUBTITLE_CACHE_CAPACITY)))
}

fn read_text_subtitle_cues_cached(
    path: &Path,
    ordinal: usize,
    start_ms: u64,
    end_ms: u64,
) -> caramel_core::CaramelResult<Option<Vec<SubtitleCue>>> {
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let key = SubtitleCacheKey {
        path: path.to_path_buf(),
        mtime,
        ordinal,
        start_ms,
        end_ms,
    };

    if let Some(hit) = subtitle_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return Ok(hit);
    }

    let cues = read_text_subtitle_cues(path, ordinal, start_ms, end_ms)?;
    subtitle_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, cues.clone());
    Ok(cues)
}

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
    let root = Path::new(&library.root_path);

    let cues = if let Some(external) = track.external_path.as_deref() {
        // A subtitle file next to the video (`Movie.en.srt`).
        let path = resolve_safe_media_path(root, Path::new(external))
            .map_err(|_| ApiError::not_found("subtitle file not found"))?;
        tokio::task::spawn_blocking(move || read_external_subtitle_cues(&path, start_ms, end_ms))
            .await
    } else {
        // The container's own subtitle order matches the scanner's (`stream_index` order).
        let ordinal = state
            .db
            .list_media_tracks(file.id)
            .await?
            .iter()
            .filter(|t| t.kind == TrackKind::Subtitle && t.external_path.is_none())
            .position(|t| t.id == track.id)
            .ok_or_else(|| ApiError::not_found("subtitle track not found"))?;
        let path = resolve_safe_media_path(root, Path::new(&file.path))
            .map_err(|_| ApiError::not_found("media file not found"))?;
        tokio::task::spawn_blocking(move || {
            read_text_subtitle_cues_cached(&path, ordinal, start_ms, end_ms)
        })
        .await
    };
    let cues = cues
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn key(name: &str, mtime_secs: u64, start_ms: u64) -> SubtitleCacheKey {
        SubtitleCacheKey {
            path: PathBuf::from(name),
            mtime: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(mtime_secs)),
            ordinal: 0,
            start_ms,
            end_ms: start_ms + 120_000,
        }
    }

    fn cue(text: &str) -> Vec<SubtitleCue> {
        vec![SubtitleCue {
            start_ms: 1_000,
            end_ms: 2_500,
            text: text.to_owned(),
        }]
    }

    #[test]
    fn subtitle_cache_evicts_least_recently_used_entry() {
        let mut cache = SubtitleWindowCache::new(2);
        let k1 = key("/movies/a.mkv", 100, 0);
        let k2 = key("/movies/b.mkv", 100, 0);
        let k3 = key("/movies/c.mkv", 100, 0);

        cache.insert(k1.clone(), Some(cue("one")));
        cache.insert(k2.clone(), Some(cue("two")));

        // Touch k1 so k2 becomes the least recently used entry.
        assert_eq!(cache.get(&k1), Some(Some(cue("one"))));

        // Inserting k3 should evict k2 while retaining k1.
        cache.insert(k3.clone(), Some(cue("three")));
        assert_eq!(cache.get(&k2), None);
        assert_eq!(cache.get(&k1), Some(Some(cue("one"))));
        assert_eq!(cache.get(&k3), Some(Some(cue("three"))));
    }

    #[test]
    fn subtitle_cache_distinguishes_mtime_and_unsupported_tracks() {
        let mut cache = SubtitleWindowCache::new(4);
        let old_key = key("/movies/a.mkv", 100, 0);
        let new_key = key("/movies/a.mkv", 200, 0);
        let pgs_key = key("/movies/pgs.mkv", 100, 0);

        cache.insert(old_key.clone(), Some(cue("v1")));
        cache.insert(pgs_key.clone(), None);

        assert_eq!(cache.get(&new_key), None);
        assert_eq!(cache.get(&old_key), Some(Some(cue("v1"))));
        assert_eq!(cache.get(&pgs_key), Some(None));
    }
}
