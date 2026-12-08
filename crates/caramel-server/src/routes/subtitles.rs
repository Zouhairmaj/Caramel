//! Subtitles & embedded font routes for the web player:
//! - `GET /api/v1/subtitles/{track_id}` — windowed text subtitles (MP4 `tx3g`/`wvtt`, MKV SRT/ASS/WebVTT, sidecar `.srt`/`.vtt` files)
//! - `GET /api/v1/media/{id}/fonts` — list MKV embedded fonts (validated with `ttf-parser`)
//! - `GET /api/v1/media/{id}/fonts/{index}` — serve raw MKV embedded font binary (private, 1 day)
//! - `GET /api/v1/media/{id}/subtitles/{track_id}.ass` — raw ASS/SSA script for `jassub`/`libass` Wasm
//! - `GET /api/v1/media/{id}/subtitles/{track_id}.sup` — raw Blu-ray PGS `.sup` stream
//! - `GET /api/v1/media/{id}/subtitles/{track_id}/pgs` — decoded timed PGS RGBA PNG cues for `<canvas>`

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use caramel_core::TrackKind;
use caramel_streamer::{
    SubtitleCue, list_embedded_fonts as read_mkv_fonts, read_ass_subtitle_script,
    read_embedded_font, read_external_subtitle_cues, read_pgs_subtitle_cues, read_pgs_sup_stream,
    read_text_subtitle_cues, resolve_safe_media_path,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::playback::preferred_playback_file;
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedFontDto {
    index: usize,
    filename: String,
    mime_type: String,
    family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subfamily: Option<String>,
    url: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PgsCueDto {
    start_ms: u64,
    end_ms: u64,
    canvas_width: u16,
    canvas_height: u16,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    png_base64: String,
}

#[derive(Debug, Deserialize)]
pub struct PgsQuery {
    #[serde(default)]
    start_ms: u64,
    end_ms: Option<u64>,
}

async fn resolve_media_path(state: &AppState, id: Uuid) -> ApiResult<PathBuf> {
    let file = match state.db.get_media_file(id).await? {
        Some(f) => f,
        None => {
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
    resolve_safe_media_path(Path::new(&library.root_path), Path::new(&file.path))
        .map_err(|_| ApiError::not_found("media file not found"))
}

async fn resolve_media_subtitle_track(
    state: &AppState,
    media_id: Uuid,
    track_id: Uuid,
) -> ApiResult<(PathBuf, usize)> {
    let track = state
        .db
        .get_media_track(track_id)
        .await?
        .filter(|t| t.kind == TrackKind::Subtitle)
        .ok_or_else(|| ApiError::not_found("subtitle track not found"))?;
    if track.external_path.is_some() {
        return Err(ApiError::bad_request(
            "external subtitle tracks are not embedded in the media container",
        ));
    }
    let file = state
        .db
        .get_media_file(track.media_file_id)
        .await?
        .ok_or_else(|| ApiError::not_found("media file not found"))?;
    if file.id != media_id && file.media_item_id != media_id {
        return Err(ApiError::not_found(
            "subtitle track does not belong to media",
        ));
    }
    let ordinal = state
        .db
        .list_media_tracks(file.id)
        .await?
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle && t.external_path.is_none())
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
    Ok((path, ordinal))
}

/// `GET /api/v1/media/{id}/fonts`
pub async fn list_embedded_fonts(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<Uuid>,
) -> ApiResult<Json<Vec<EmbeddedFontDto>>> {
    let path = resolve_media_path(&state, id).await?;
    let fonts = tokio::task::spawn_blocking(move || read_mkv_fonts(&path))
        .await
        .map_err(|err| ApiError::internal(format!("font extraction task panicked: {err}")))?
        .map_err(|err| ApiError::internal(format!("failed to read embedded fonts: {err}")))?;

    let out = fonts
        .into_iter()
        .map(|f| EmbeddedFontDto {
            url: format!("/api/v1/media/{id}/fonts/{}", f.index),
            index: f.index,
            filename: f.filename,
            mime_type: f.mime_type,
            family: f.family,
            subfamily: f.subfamily,
        })
        .collect();
    Ok(Json(out))
}

/// `GET /api/v1/media/{id}/fonts/{index}`
pub async fn serve_embedded_font(
    State(state): State<AppState>,
    AxumPath((id, index)): AxumPath<(Uuid, usize)>,
) -> ApiResult<Response> {
    let path = resolve_media_path(&state, id).await?;
    let font = tokio::task::spawn_blocking(move || read_embedded_font(&path, index))
        .await
        .map_err(|err| ApiError::internal(format!("font extraction task panicked: {err}")))?
        .map_err(|err| ApiError::internal(format!("failed to read embedded font: {err}")))?
        .ok_or_else(|| ApiError::not_found("embedded font not found"))?;

    let content_type = HeaderValue::from_str(&font.meta.mime_type)
        .unwrap_or_else(|_| HeaderValue::from_static("font/ttf"));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(
            header::CACHE_CONTROL,
            // `private`: the route needs a session, so shared caches must not keep it. One day
            // rather than `immutable`: a re-encoded MKV keeps the same file id and font URL.
            HeaderValue::from_static("private, max-age=86400"),
        )
        .body(Body::from(font.bytes))
        .map_err(|err| ApiError::internal(format!("failed to build font response: {err}")))
}

/// `GET /api/v1/media/{id}/subtitles/{track_id}.sup` and `.ass`
pub async fn media_subtitle_file(
    State(state): State<AppState>,
    AxumPath((media_id, track_spec)): AxumPath<(Uuid, String)>,
) -> ApiResult<Response> {
    if let Some(id_str) = track_spec.strip_suffix(".sup") {
        let track_id = Uuid::parse_str(id_str)
            .map_err(|_| ApiError::bad_request("invalid subtitle track id"))?;
        let (path, ordinal) = resolve_media_subtitle_track(&state, media_id, track_id).await?;
        let sup = tokio::task::spawn_blocking(move || read_pgs_sup_stream(&path, ordinal))
            .await
            .map_err(|err| ApiError::internal(format!("pgs task panicked: {err}")))?
            .map_err(|err| ApiError::internal(format!("failed to read PGS stream: {err}")))?
            .ok_or_else(|| ApiError {
                status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
                code: "unsupported_subtitle",
                message: "subtitle track is not Blu-ray PGS".into(),
            })?;

        return Response::builder()
            .status(StatusCode::OK)
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            )
            .header(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=3600"),
            )
            .body(Body::from(sup))
            .map_err(|err| ApiError::internal(format!("failed to build PGS response: {err}")));
    }

    if let Some(id_str) = track_spec.strip_suffix(".ass") {
        let track_id = Uuid::parse_str(id_str)
            .map_err(|_| ApiError::bad_request("invalid subtitle track id"))?;
        let (path, ordinal) = resolve_media_subtitle_track(&state, media_id, track_id).await?;
        let script = tokio::task::spawn_blocking(move || read_ass_subtitle_script(&path, ordinal))
            .await
            .map_err(|err| ApiError::internal(format!("ass task panicked: {err}")))?
            .map_err(|err| ApiError::internal(format!("failed to read ASS script: {err}")))?
            .ok_or_else(|| ApiError {
                status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
                code: "unsupported_subtitle",
                message: "subtitle track is not ASS/SSA".into(),
            })?;

        return Response::builder()
            .status(StatusCode::OK)
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/x-ssa; charset=utf-8"),
            )
            .header(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=3600"),
            )
            .body(Body::from(script))
            .map_err(|err| ApiError::internal(format!("failed to build ASS response: {err}")));
    }

    Err(ApiError::not_found("unsupported subtitle file extension"))
}

/// `GET /api/v1/media/{id}/subtitles/{track_id}/pgs`
pub async fn pgs_cues(
    State(state): State<AppState>,
    AxumPath((media_id, track_id)): AxumPath<(Uuid, Uuid)>,
    Query(query): Query<PgsQuery>,
) -> ApiResult<Json<Vec<PgsCueDto>>> {
    let start_ms = query.start_ms;
    // Same 10-minute cap as text cues: each window costs one PNG per bitmap on the NAS.
    let end_ms = query
        .end_ms
        .unwrap_or(start_ms.saturating_add(MAX_WINDOW_MS))
        .min(start_ms.saturating_add(MAX_WINDOW_MS));
    if end_ms <= start_ms {
        return Err(ApiError::bad_request("end_ms must be after start_ms"));
    }

    let (path, ordinal) = resolve_media_subtitle_track(&state, media_id, track_id).await?;
    let cues = tokio::task::spawn_blocking(move || {
        read_pgs_subtitle_cues(&path, ordinal, start_ms, end_ms)
    })
    .await
    .map_err(|err| ApiError::internal(format!("pgs decode task panicked: {err}")))?
    .map_err(|err| ApiError::internal(format!("failed to decode PGS subtitles: {err}")))?
    .ok_or_else(|| ApiError {
        status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
        code: "unsupported_subtitle",
        message: "subtitle track is not Blu-ray PGS".into(),
    })?;

    Ok(Json(
        cues.into_iter()
            .map(|c| PgsCueDto {
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                canvas_width: c.canvas_width,
                canvas_height: c.canvas_height,
                x: c.x,
                y: c.y,
                width: c.width,
                height: c.height,
                png_base64: c.png_base64,
            })
            .collect(),
    ))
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
