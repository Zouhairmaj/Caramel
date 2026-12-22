//! Subtitles & embedded font routes for the web player:
//! - `GET /api/v1/subtitles/{track_id}` — windowed text subtitles (MP4 `tx3g`/`wvtt`, MKV SRT/ASS/WebVTT, teletext of TS recordings, sidecar `.srt`/`.vtt`/`.ass`/`.ssa` files)
//! - `GET /api/v1/media/{id}/fonts` — list MKV embedded fonts (validated with `ttf-parser`)
//! - `GET /api/v1/media/{id}/fonts/{index}` — serve raw MKV embedded font binary (private, 1 day)
//! - `GET /api/v1/media/{id}/subtitles/{track_id}.ass` — raw ASS/SSA script for `jassub`/`libass` Wasm
//!   (an MKV track, or an `.ass`/`.ssa` file next to the film)
//! - `GET /api/v1/media/{id}/subtitles/{track_id}.sup` — raw Blu-ray PGS `.sup` stream
//! - `GET /api/v1/media/{id}/subtitles/{track_id}/pgs` — decoded timed RGBA PNG cues for `<canvas>`
//!   (Blu-ray PGS, DVD VobSub or DVB subtitles)

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use caramel_core::{CaramelResult, TrackKind};
use caramel_streamer::{
    SubtitleCue, list_embedded_fonts as read_mkv_fonts, read_ass_subtitle_script,
    read_bitmap_subtitle_cues, read_embedded_font, read_external_ass_script,
    read_external_subtitle_cues, read_pgs_sup_stream, read_text_subtitle_cues,
    resolve_safe_media_path,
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
    let mtime = caramel_probe::disc_film::media_stat(path)
        .ok()
        .and_then(|(_, modified)| modified);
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

/// Where a subtitle track of a film is read from.
enum SubtitleSource {
    /// The `ordinal`-th subtitle track inside the film file at this path.
    Embedded(PathBuf, usize),
    /// A subtitle file next to the film (`Movie.fr.ass`).
    External(PathBuf),
}

async fn resolve_media_subtitle_source(
    state: &AppState,
    media_id: Uuid,
    track_id: Uuid,
) -> ApiResult<SubtitleSource> {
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
    if file.id != media_id && file.media_item_id != media_id {
        return Err(ApiError::not_found(
            "subtitle track does not belong to media",
        ));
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
    let root = Path::new(&library.root_path);
    if let Some(external) = track.external_path.as_deref() {
        let path = resolve_safe_media_path(root, Path::new(external))
            .map_err(|_| ApiError::not_found("subtitle file not found"))?;
        return Ok(SubtitleSource::External(path));
    }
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
    Ok(SubtitleSource::Embedded(path, ordinal))
}

/// The film file and track order of an embedded subtitle track (refuses a file next to it).
async fn resolve_media_subtitle_track(
    state: &AppState,
    media_id: Uuid,
    track_id: Uuid,
) -> ApiResult<(PathBuf, usize)> {
    match resolve_media_subtitle_source(state, media_id, track_id).await? {
        SubtitleSource::Embedded(path, ordinal) => Ok((path, ordinal)),
        SubtitleSource::External(_) => Err(ApiError::bad_request(
            "external subtitle tracks are not embedded in the media container",
        )),
    }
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

/// Most disk the whole-track extractions may take under `<data_dir>/cache/subtitles`.
/// A film's `.ass` script weighs tens of kilobytes, a Blu-ray PGS track tens of megabytes.
const SUBTITLE_FILE_CACHE_MAX_BYTES: u64 = 256 * 1024 * 1024;

/// Part of every kept extraction's name. Raise it when the `.ass` or `.sup` output of the
/// streamer changes, so files written by an older build are not served again.
const EXTRACTION_FORMAT: u32 = 1;

/// A whole subtitle track taken out of a film, and the name it is kept under.
struct ExtractedTrack {
    /// Changes whenever the film file or the track does: also the `ETag` of the answer.
    name: String,
    bytes: Vec<u8>,
}

/// Name of the cached extraction of one track: the track, and the size and date of the
/// film file it was read from (a replaced file never matches an old extraction).
async fn extraction_name(source: &Path, track_id: Uuid, ext: &str) -> ApiResult<String> {
    let (size, modified) = caramel_streamer::media_stat(source).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            ApiError::not_found("media file not found on disk")
        } else {
            ApiError::internal(format!("failed to stat media file: {err}"))
        }
    })?;
    // To the nanosecond: a subtitle file can be saved twice in the same second.
    let modified = modified
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Ok(format!(
        "v{EXTRACTION_FORMAT}-{track_id}-{modified}-{size}.{ext}"
    ))
}

/// The whole track `name`, from `<data_dir>/cache/subtitles` when it was extracted before.
///
/// Taking a whole track out of a film means reading through the film (subtitles are
/// spread between the pictures): minutes on a NAS for a Blu-ray remux, and it used to be
/// done again each time the track was picked. It is now done once, one film at a time,
/// and to its end even if the player stops waiting, so the next try finds it ready.
async fn extracted_track(
    state: &AppState,
    name: String,
    extract: impl FnOnce() -> CaramelResult<Option<Vec<u8>>> + Send + 'static,
) -> ApiResult<Option<ExtractedTrack>> {
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    let dir = state.cache_dir().join("subtitles");
    let cached = dir.join(&name);
    if let Some(bytes) = read_kept_extraction(cached.clone()).await {
        return Ok(Some(ExtractedTrack { name, bytes }));
    }

    let bytes = tokio::spawn(async move {
        let _turn = TURN.lock().await;
        // Someone else may have extracted it while this request waited its turn.
        if let Some(bytes) = read_kept_extraction(cached.clone()).await {
            return Ok(Some(bytes));
        }
        tokio::task::spawn_blocking(move || {
            let Some(bytes) = extract()? else {
                return Ok(None);
            };
            keep_extraction(&dir, &cached, &bytes);
            Ok(Some(bytes))
        })
        .await
        .map_err(|err| caramel_core::CaramelError::Internal(format!("task panicked: {err}")))?
    })
    .await
    .map_err(|err| ApiError::internal(format!("subtitle task failed: {err}")))?
    .map_err(|err: caramel_core::CaramelError| {
        ApiError::internal(format!("failed to read subtitle track: {err}"))
    })?;
    Ok(bytes.map(|bytes| ExtractedTrack { name, bytes }))
}

/// Reads a kept extraction and marks it as just used (the oldest ones are dropped first).
async fn read_kept_extraction(path: PathBuf) -> Option<Vec<u8>> {
    tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&path).ok()?;
        // No real track is empty: a power cut can leave such a file behind.
        if bytes.is_empty() {
            return None;
        }
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(bytes)
    })
    .await
    .ok()
    .flatten()
}

/// Best effort: an extraction that cannot be written is simply done again next time.
fn keep_extraction(dir: &Path, path: &Path, bytes: &[u8]) {
    static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    // On disk before it takes its name: a power cut must not leave a cut-off track that
    // would then be served for as long as the film does not change.
    let written = std::fs::File::create(&tmp).and_then(|mut file| {
        std::io::Write::write_all(&mut file, bytes)?;
        file.sync_all()
    });
    if written.is_err() || std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    prune_extractions(dir, SUBTITLE_FILE_CACHE_MAX_BYTES, path);
}

/// Drops the extractions used longest ago until the folder fits in `max_bytes`. Never
/// drops `keep` (the one just written).
fn prune_extractions(dir: &Path, max_bytes: u64, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            meta.is_file().then(|| {
                (
                    entry.path(),
                    meta.len(),
                    meta.modified().unwrap_or(UNIX_EPOCH),
                )
            })
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
    files.sort_by_key(|(_, _, used)| *used);
    for (path, size, _) in files {
        if total <= max_bytes {
            break;
        }
        if path != keep && std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

/// Whether `If-None-Match` names the extraction `name`.
fn names_extraction(headers: &HeaderMap, name: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|tag| tag.trim().trim_start_matches("W/").trim_matches('"') == name)
}

/// A subtitle file answer: privately cached for an hour, tagged with its extraction name.
fn subtitle_file_response(
    status: StatusCode,
    content_type: &'static str,
    name: &str,
    body: Body,
) -> ApiResult<Response> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, HeaderValue::from_static(content_type))
        .header(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=3600"),
        )
        .header(header::ETAG, format!("\"{name}\""))
        .body(body)
        .map_err(|err| ApiError::internal(format!("failed to build subtitle response: {err}")))
}

/// `GET /api/v1/media/{id}/subtitles/{track_id}.sup` and `.ass`
pub async fn media_subtitle_file(
    State(state): State<AppState>,
    AxumPath((media_id, track_spec)): AxumPath<(Uuid, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (id_str, ext, content_type, what) = if let Some(id) = track_spec.strip_suffix(".sup") {
        (id, "sup", "application/octet-stream", "Blu-ray PGS")
    } else if let Some(id) = track_spec.strip_suffix(".ass") {
        (id, "ass", "text/x-ssa; charset=utf-8", "ASS/SSA")
    } else {
        return Err(ApiError::not_found("unsupported subtitle file extension"));
    };
    let track_id =
        Uuid::parse_str(id_str).map_err(|_| ApiError::bad_request("invalid subtitle track id"))?;
    let (path, ordinal) = match resolve_media_subtitle_source(&state, media_id, track_id).await? {
        SubtitleSource::Embedded(path, ordinal) => (path, ordinal),
        // An `.ass`/`.ssa` file next to the film: read as it is, nothing to extract or keep.
        SubtitleSource::External(path) if ext == "ass" => {
            return external_ass_script(path, track_id, &headers).await;
        }
        SubtitleSource::External(_) => {
            return Err(ApiError::bad_request(
                "external subtitle tracks are not embedded in the media container",
            ));
        }
    };
    let name = extraction_name(&path, track_id, ext).await?;

    // The name says which file and which track: a browser that already has it keeps it.
    if names_extraction(&headers, &name) {
        return subtitle_file_response(
            StatusCode::NOT_MODIFIED,
            content_type,
            &name,
            Body::empty(),
        );
    }

    let track = if ext == "sup" {
        extracted_track(&state, name, move || read_pgs_sup_stream(&path, ordinal)).await?
    } else {
        extracted_track(&state, name, move || {
            Ok(read_ass_subtitle_script(&path, ordinal)?.map(String::into_bytes))
        })
        .await?
    };
    let track = track.ok_or_else(|| ApiError {
        status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
        code: "unsupported_subtitle",
        message: format!("subtitle track is not {what}"),
    })?;
    subtitle_file_response(
        StatusCode::OK,
        content_type,
        &track.name,
        Body::from(track.bytes),
    )
}

/// Serves an `.ass`/`.ssa` file stored next to the film, as UTF-8, with the same caching
/// headers as an extracted track (its name changes with the file's size and date).
async fn external_ass_script(
    path: PathBuf,
    track_id: Uuid,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    let name = extraction_name(&path, track_id, "ass").await?;
    const ASS: &str = "text/x-ssa; charset=utf-8";
    if names_extraction(headers, &name) {
        return subtitle_file_response(StatusCode::NOT_MODIFIED, ASS, &name, Body::empty());
    }
    let script = tokio::task::spawn_blocking(move || read_external_ass_script(&path))
        .await
        .map_err(|err| ApiError::internal(format!("subtitle task panicked: {err}")))?
        .map_err(|err| ApiError::internal(format!("failed to read subtitle file: {err}")))?
        .ok_or_else(|| ApiError {
            status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
            code: "unsupported_subtitle",
            message: "subtitle file is not ASS/SSA or is too large".into(),
        })?;
    subtitle_file_response(StatusCode::OK, ASS, &name, Body::from(script))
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
    // Blu-ray PGS, DVD VobSub and DVB tracks all come back as timed bitmaps.
    let (_, cues) = tokio::task::spawn_blocking(move || {
        read_bitmap_subtitle_cues(&path, ordinal, start_ms, end_ms)
    })
    .await
    .map_err(|err| ApiError::internal(format!("bitmap subtitle task panicked: {err}")))?
    .map_err(|err| ApiError::internal(format!("failed to decode bitmap subtitles: {err}")))?
    .ok_or_else(|| ApiError {
        status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
        code: "unsupported_subtitle",
        message: "subtitle track is not Blu-ray PGS, DVD VobSub or DVB subtitles".into(),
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
    fn extractions_used_longest_ago_go_first_and_the_new_one_stays() {
        let dir = tempfile::tempdir().expect("temp dir");
        let write = |name: &str, used_secs: u64| {
            let path = dir.path().join(name);
            std::fs::write(&path, vec![0u8; 1_000]).expect("write");
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .and_then(|f| f.set_modified(UNIX_EPOCH + Duration::from_secs(used_secs)))
                .expect("date");
            path
        };
        let oldest = write("a.ass", 100);
        let middle = write("b.sup", 200);
        let newest = write("c.ass", 300);
        // Just written, although its date says otherwise: never dropped.
        let just_written = write("d.sup", 50);

        prune_extractions(dir.path(), 2_500, &just_written);
        assert!(!oldest.exists());
        assert!(!middle.exists(), "three files do not fit in 2 500 bytes");
        assert!(newest.exists());
        assert!(just_written.exists());

        prune_extractions(dir.path(), 10_000, &just_written);
        assert!(newest.exists(), "nothing goes while everything fits");
    }

    #[tokio::test]
    async fn a_file_saved_twice_in_a_second_changes_name() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("film.fr.ass");
        std::fs::write(&path, b"[Events]").expect("write");
        let mut names = Vec::new();
        for millis in [100, 600] {
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .and_then(|f| f.set_modified(UNIX_EPOCH + Duration::from_millis(5_000 + millis)))
                .expect("date");
            names.push(
                extraction_name(&path, Uuid::nil(), "ass")
                    .await
                    .expect("name"),
            );
        }
        assert_ne!(names[0], names[1]);
    }

    #[test]
    fn a_browser_that_has_the_track_is_recognised_by_its_name() {
        let with = |value: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::IF_NONE_MATCH, HeaderValue::from_static(value));
            headers
        };
        let name = "0b0e-170-42.ass";
        assert!(names_extraction(&with("\"0b0e-170-42.ass\""), name));
        assert!(names_extraction(
            &with("\"other\", W/\"0b0e-170-42.ass\""),
            name
        ));
        assert!(!names_extraction(&with("\"0b0e-171-42.ass\""), name));
        assert!(!names_extraction(&HeaderMap::new(), name));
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
