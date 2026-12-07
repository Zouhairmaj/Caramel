//! Pure-Rust MKV → CMAF fMP4/HLS v7 remuxing endpoints (`/api/v1/hls/{id}/...`).
//!
//! Automatically enables on-the-fly Dolby Vision Profile 7 → 8.1 RPU conversion when
//! the media file's primary video track reports `dv_profile == Some(7)`, and caches
//! opened [`HlsSession`] instances in a small LRU so consecutive segment requests do
//! not re-parse the MKV container.

use std::path::Path;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::extract::{Path as AxumPath, Query, State};
use axum::response::Response;
use caramel_core::{CaramelError, HdrFormat, TrackKind};
use caramel_streamer::remux::hls::{
    HlsOptions, HlsSession, serve_hls_init_session, serve_hls_master_session,
    serve_hls_media_session, serve_hls_segment_session,
};
use caramel_streamer::resolve_safe_media_path;
use serde::Deserialize;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::playback::preferred_playback_file;
use crate::state::{AppState, HlsSessionKey};

/// Query parameters shared by every HLS endpoint.
#[derive(Debug, Default, Deserialize)]
pub struct HlsQuery {
    /// `opus`: convert AC-3 / E-AC-3 audio to Opus for clients that cannot decode Dolby audio
    /// (Chrome, Firefox). The video is never re-encoded.
    #[serde(default)]
    audio: Option<String>,
}

impl HlsQuery {
    fn audio_to_opus(&self) -> bool {
        self.audio.as_deref() == Some("opus")
    }
}

/// `GET /api/v1/hls/{id}/master.m3u8`
pub async fn hls_master(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<Uuid>,
    Query(query): Query<HlsQuery>,
    method: axum::http::Method,
) -> ApiResult<Response> {
    let session = resolve_or_open_session(&state, id, query.audio_to_opus(), false).await?;
    // The master playlist is fetched once per playback (a HEAD probe is not one).
    if method != axum::http::Method::HEAD {
        tracing::info!(
            media_id = %id,
            mode = "hls",
            audio_opus = query.audio_to_opus(),
            "playback start"
        );
    }
    Ok(serve_hls_master_session(&session))
}

/// `GET /api/v1/hls/{id}/media.m3u8`
pub async fn hls_media(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<Uuid>,
    Query(query): Query<HlsQuery>,
) -> ApiResult<Response> {
    let session = resolve_or_open_session(&state, id, query.audio_to_opus(), false).await?;
    Ok(serve_hls_media_session(&session))
}

/// `GET /api/v1/hls/{id}/init.mp4`
pub async fn hls_init(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<Uuid>,
    Query(query): Query<HlsQuery>,
) -> ApiResult<Response> {
    let session = resolve_or_open_session(&state, id, query.audio_to_opus(), false).await?;
    serve_hls_init_session(session).await.map_err(map_hls_error)
}

/// `GET /api/v1/hls/{id}/{segment}` — Serves `seg_0.m4s`, `seg_1.m4s`, etc.
pub async fn hls_segment(
    State(state): State<AppState>,
    AxumPath((id, segment)): AxumPath<(Uuid, String)>,
    Query(query): Query<HlsQuery>,
) -> ApiResult<Response> {
    let segment_index = parse_segment_index(&segment)?;
    let session = resolve_or_open_session(&state, id, query.audio_to_opus(), false).await?;
    serve_hls_segment_session(session, segment_index)
        .await
        .map_err(map_hls_error)
}

pub(crate) fn parse_segment_index(segment: &str) -> ApiResult<u32> {
    let Some(rest) = segment.strip_prefix("seg_") else {
        return Err(ApiError::not_found("unknown HLS segment path"));
    };
    let Some(index_str) = rest.strip_suffix(".m4s") else {
        return Err(ApiError::not_found("unknown HLS segment path"));
    };
    index_str
        .parse::<u32>()
        .map_err(|_| ApiError::bad_request(format!("invalid HLS segment index '{segment}'")))
}

pub(crate) async fn resolve_or_open_session(
    state: &AppState,
    id: Uuid,
    audio_to_opus: bool,
    hdr10plus_to_dv: bool,
) -> ApiResult<Arc<HlsSession>> {
    // Allow `{id}` to refer either to a specific `media_files.id` or to a `media_items.id`.
    // For an item with several versions, play the one whose audio HLS can carry.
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
        .map_err(map_hls_error)?;

    let metadata = tokio::fs::metadata(&safe_path).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            ApiError::not_found("media file not found on disk")
        } else {
            ApiError::internal(format!("failed to stat media file: {err}"))
        }
    })?;
    let modified_nanos = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());

    let convert_dv_p7_to_81 = tracks
        .iter()
        .any(|t| t.kind == TrackKind::Video && t.dv_profile == Some(7));

    // Only for a track the scan saw as HDR10+ without Dolby Vision; the session checks the
    // frames again and stays a plain remux if they carry no HDR10+ statistics.
    let hdr10plus_to_dv = hdr10plus_to_dv
        && tracks.iter().any(|t| {
            t.kind == TrackKind::Video
                && t.hdr_format == Some(HdrFormat::Hdr10Plus)
                && t.dv_profile.is_none()
        });

    let cache_key = HlsSessionKey {
        file_id: file.id,
        size_bytes: metadata.len(),
        modified_nanos,
        convert_dv_p7_to_81,
        audio_to_opus,
        hdr10plus_to_dv,
    };

    {
        let mut cache = state.hls_sessions.lock().await;
        if let Some(session) = cache.get(&cache_key) {
            return Ok(session);
        }
    }

    let options = HlsOptions {
        convert_dv_p7_to_81,
        audio_to_opus,
        hdr10plus_to_dv81: hdr10plus_to_dv,
        ..HlsOptions::default()
    };
    // Open in a task of its own: when a player gives up and closes the connection while a
    // big file is being indexed, the work still ends in the cache for its next try instead
    // of being thrown away and started again from zero.
    let sessions = Arc::clone(&state.hls_sessions);
    tokio::spawn(async move {
        let opened =
            tokio::task::spawn_blocking(move || HlsSession::open_with_options(&safe_path, options))
                .await
                .map_err(|err| ApiError::internal(format!("HLS open task panicked: {err}")))?
                .map_err(map_hls_error)?;
        let session = Arc::new(opened);
        sessions
            .lock()
            .await
            .insert(cache_key, Arc::clone(&session));
        Ok(session)
    })
    .await
    .map_err(|err| ApiError::internal(format!("HLS open task failed: {err}")))?
}

pub(crate) fn map_hls_error(err: CaramelError) -> ApiError {
    match err {
        CaramelError::Validation(msg) if msg.contains("escapes library root") => {
            ApiError::forbidden(msg)
        }
        other => ApiError::from(other),
    }
}
