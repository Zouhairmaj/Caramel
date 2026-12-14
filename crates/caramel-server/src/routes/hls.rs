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
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::{CaramelError, HdrFormat, TrackKind};
use caramel_streamer::remux::audio_transcode::AudioOutputCodec;
use caramel_streamer::remux::dolby_vision::DvSanitizeConfig;
use caramel_streamer::remux::hls::{
    HlsOptions, HlsSession, MIME_HLS_PLAYLIST, serve_hls_init_session, serve_hls_media_session,
    serve_hls_segment_session,
};
use caramel_streamer::remux::video_transcode::{
    VideoTranscodeTarget, max_source_height, transcode_turn,
};
use caramel_streamer::resolve_safe_media_path;
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::{AuthUser, OptionalAuthUser};
use crate::error::{ApiError, ApiResult};
use crate::playback::{
    is_mp4_container, night_mode_display_title, preferred_playback_file, transcode_video_track,
    video_transcode_refusal,
};
use crate::state::{AppState, DvHlsMode, HlsSessionKey};
use crate::streams::{HlsOptionsNote, StreamNote, dv_label, hls_request};

/// Tags an HLS answer (or its error) for Settings › Active Streams.
fn noted(
    result: ApiResult<Response>,
    viewer: &caramel_core::User,
    file_id: Uuid,
    session: &Arc<HlsSession>,
    query: &HlsQuery,
    segment: Option<u32>,
) -> ApiResult<Response> {
    let mut response = result.unwrap_or_else(IntoResponse::into_response);
    response.extensions_mut().insert(StreamNote::Media {
        user_id: viewer.id,
        user_name: viewer.username.clone(),
        item_id: None,
        file_id,
        kind: hls_request(
            session,
            HlsOptionsNote {
                dv: dv_label(query.dv_mode()),
                audio_track: query.audio_track,
            },
            segment,
        ),
    });
    Ok(response)
}

/// Query parameters shared by every HLS endpoint.
#[derive(Debug, Default, Deserialize)]
pub struct HlsQuery {
    /// `opus`: convert AC-3 / E-AC-3 audio to Opus for clients that cannot decode Dolby audio
    /// (Chrome, Firefox). The video is never re-encoded.
    #[serde(default)]
    audio: Option<String>,
    /// Target audio output codec for pure-Rust HLS transcoding: `opus` (default), `aac`
    /// (universal AAC-LC `mp4a.40.2` for Apple TV / Safari / Tizen / webOS), `flac`
    /// (lossless `fLaC` + `dfLa` bridge for Hi-Fi / AVR clients), or `lpcm` (uncompressed
    /// `ipcm` + `pcmC` bridge for clients that play PCM but not FLAC).
    #[serde(default)]
    audio_codec: Option<String>,
    /// `1` / `true`: enable Night Mode / Clear Dialogue DSP (`CAR-89`) — center-boosted 2.0
    /// stereo downmix + soft-knee DRC + limiter in pure-Rust Opus. Video is never re-encoded.
    #[serde(default)]
    night: Option<String>,
    /// Optional 0-based container stream index of the audio track to remux/transcode.
    #[serde(default)]
    audio_track: Option<u32>,
    /// Dolby Vision transform mode: `p81`, `cm29`, `hdr10`, `hdr10plus`, or `dv2hdr10plus`.
    #[serde(default)]
    dv: Option<String>,
    /// `1` / `true`: zero out L5 active area crop offsets to prevent grey/tinted letterbox bars.
    #[serde(default)]
    dv_fix_l5: Option<String>,
    /// `1` / `true`: downgrade CMv4.0 extension metadata to CMv2.9 for older Dolby Vision TVs.
    #[serde(default)]
    dv_cm29: Option<String>,
    /// `1` / `true`: extract pure DTS 5.1 Core (`dtsc`) from DTS-HD MA / DTS:X tracks at 0 % CPU
    /// for TVs / soundbars that support `dts` without `dtshd` (`CAR-88`).
    #[serde(default)]
    dts_core: Option<String>,
    /// `h264`: decode the video and encode it again as 8-bit H.264 (`CAR-18`) for players that
    /// cannot decode the source codec (MPEG-2, 10-bit H.264, HEVC, AV1, VP9).
    #[serde(default)]
    video: Option<String>,
}

/// Query parameter that turns fallback video transcoding on.
pub(crate) const VIDEO_TRANSCODE_QUERY: &str = "video=h264";

/// Size budget of fallback video transcoding: `CARAMEL_TRANSCODE_MAX_HEIGHT` (240 to 2160),
/// else 720p on a desktop-class CPU and 480p on ARM boards and NAS, raised to 1080p when the
/// video chip encodes a source of 1080p or less (`CAR-171`).
pub(crate) fn video_transcode_target() -> VideoTranscodeTarget {
    static TARGET: std::sync::OnceLock<VideoTranscodeTarget> = std::sync::OnceLock::new();
    *TARGET.get_or_init(|| {
        std::env::var("CARAMEL_TRANSCODE_MAX_HEIGHT")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|h| (240..=2160).contains(h))
            .map_or_else(VideoTranscodeTarget::default, |max_height| {
                // Set by hand: the same size whichever encoder runs.
                VideoTranscodeTarget {
                    max_height,
                    hardware_max_height: None,
                }
            })
    })
}

pub(crate) fn is_truthy_query(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        let v = v.trim();
        v == "1" || v.eq_ignore_ascii_case("true")
    })
}

impl HlsQuery {
    fn night_mode(&self) -> bool {
        is_truthy_query(self.night.as_deref())
    }

    fn audio_to_opus(&self) -> bool {
        self.audio.as_deref() == Some("opus") || self.night_mode()
    }

    fn audio_output_codec(&self) -> AudioOutputCodec {
        AudioOutputCodec::from_query(self.audio_codec.as_deref()).unwrap_or_default()
    }

    fn dv_mode(&self) -> DvHlsMode {
        DvHlsMode::from_query(
            self.dv.as_deref(),
            is_truthy_query(self.dv_fix_l5.as_deref()),
            is_truthy_query(self.dv_cm29.as_deref()),
        )
    }

    fn dts_core_passthrough(&self) -> bool {
        is_truthy_query(self.dts_core.as_deref())
    }

    fn video_transcode(&self) -> bool {
        self.video
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("h264"))
    }
}

fn playlist_response(playlist: String) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, MIME_HLS_PLAYLIST),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        playlist,
    )
        .into_response()
}

/// Appends an extra `key=value` query parameter to every playlist URI line (`media.m3u8`,
/// `#EXT-X-MAP:URI="..."`, `#EXT-X-MEDIA:...,URI="..."`, `seg_N.m4s`), respecting any existing
/// query string and skipping URIs that already carry `key=`.
fn append_playlist_query_param(playlist: String, param: &str) -> String {
    let key_prefix = param
        .split_once('=')
        .map(|(k, _)| format!("{k}="))
        .unwrap_or_default();
    let uri_has_key = |uri: &str| -> bool {
        if key_prefix.is_empty() {
            return false;
        }
        uri.split_once('?').is_some_and(|(_, q)| {
            q.split('&').any(|pair| {
                pair.to_ascii_lowercase()
                    .starts_with(&key_prefix.to_ascii_lowercase())
            })
        })
    };
    let mut out = String::with_capacity(playlist.len() + 64);
    for line in playlist.lines() {
        if let Some(rest) = line.strip_prefix("#EXT-X-MAP:URI=\"")
            && let Some(uri) = rest.strip_suffix('"')
        {
            if uri_has_key(uri) {
                out.push_str(line);
            } else {
                let sep = if uri.contains('?') { '&' } else { '?' };
                out.push_str("#EXT-X-MAP:URI=\"");
                out.push_str(uri);
                out.push(sep);
                out.push_str(param);
                out.push('"');
            }
        } else if line.starts_with("#EXT-X-MEDIA:")
            && let Some((before, after)) = line.split_once(",URI=\"")
            && let Some(uri) = after.strip_suffix('"')
        {
            if uri_has_key(uri) {
                out.push_str(line);
            } else {
                let sep = if uri.contains('?') { '&' } else { '?' };
                out.push_str(before);
                out.push_str(",URI=\"");
                out.push_str(uri);
                out.push(sep);
                out.push_str(param);
                out.push('"');
            }
        } else if !line.starts_with('#') && !line.is_empty() {
            if uri_has_key(line) {
                out.push_str(line);
            } else {
                let sep = if line.contains('?') { '&' } else { '?' };
                out.push_str(line);
                out.push(sep);
                out.push_str(param);
            }
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// `GET /api/v1/hls/{id}/master.m3u8`
pub async fn hls_master(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    AxumPath(id): AxumPath<Uuid>,
    Query(query): Query<HlsQuery>,
    method: axum::http::Method,
) -> ApiResult<Response> {
    let dv_mode = query.dv_mode();
    let dts_core = query.dts_core_passthrough();
    let night_mode = query.night_mode();
    let audio_output_codec = query.audio_output_codec();
    let (session, file_id) = resolve_or_open_session_with_file(
        &state,
        id,
        query.audio_to_opus(),
        audio_output_codec,
        night_mode,
        query.audio_track,
        dv_mode,
        dts_core,
        query.video_transcode(),
    )
    .await?;
    // The master playlist is fetched once per playback (a HEAD probe is not one).
    if method != axum::http::Method::HEAD {
        tracing::info!(
            media_id = %id,
            mode = "hls",
            audio_opus = query.audio_to_opus(),
            audio_output_codec = ?audio_output_codec,
            night_mode,
            audio_track = ?query.audio_track,
            dv_mode = ?dv_mode,
            dts_core,
            video_h264 = query.video_transcode(),
            video_encoder = session.video_encoder().unwrap_or("none"),
            "playback start"
        );
        if session.transcodes_video() {
            // Once, the first time the video chip is on by hand (CARAMEL_TRANSCODE_HW=1 or
            // the Settings switch): what it gave.
            static CHIP_NOTICE_LOGGED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !CHIP_NOTICE_LOGGED.load(std::sync::atomic::Ordering::Relaxed)
                && let Some(notice) = caramel_streamer::remux::video_transcode::hardware_notice()
                && !CHIP_NOTICE_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed)
            {
                tracing::info!("{notice}");
            }
        }
    }
    let show_night_mode = user.as_ref().is_none_or(|u| u.show_night_mode_tracks);
    let night_lang = session
        .tracks()
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .and_then(|t| t.language.as_deref());
    let night_label = night_mode_display_title(night_lang);
    // Opened with the item id, the rest of the playback names the exact file chosen now
    // (CAR-31): if a rescan changes the preferred version mid-film, the media playlist,
    // init segment and segments keep coming from the same file instead of mixing two.
    let media_uri = if file_id == id {
        "media.m3u8".to_owned()
    } else {
        format!("../{file_id}/media.m3u8")
    };
    let mut playlist = session.build_master_playlist_with_night_mode(
        &media_uri,
        show_night_mode,
        Some(&night_label),
        night_lang,
    );
    if let Some(track_idx) = query.audio_track {
        playlist = append_playlist_query_param(playlist, &format!("audio_track={track_idx}"));
    }
    if let Some(param) = dv_mode.query_param() {
        playlist = append_playlist_query_param(playlist, param);
    }
    if let Some(param) = audio_output_codec.query_param() {
        playlist = append_playlist_query_param(playlist, param);
    }
    if query.video_transcode() {
        playlist = append_playlist_query_param(playlist, VIDEO_TRANSCODE_QUERY);
    }
    match user.as_ref() {
        Some(viewer) => noted(
            Ok(playlist_response(playlist)),
            viewer,
            file_id,
            &session,
            &query,
            None,
        ),
        None => Ok(playlist_response(playlist)),
    }
}

/// `GET /api/v1/hls/{id}/media.m3u8`
pub async fn hls_media(
    State(state): State<AppState>,
    AuthUser(viewer): AuthUser,
    AxumPath(id): AxumPath<Uuid>,
    Query(query): Query<HlsQuery>,
) -> ApiResult<Response> {
    let dv_mode = query.dv_mode();
    let audio_output_codec = query.audio_output_codec();
    let (session, file_id) = resolve_or_open_session_with_file(
        &state,
        id,
        query.audio_to_opus(),
        audio_output_codec,
        query.night_mode(),
        query.audio_track,
        dv_mode,
        query.dts_core_passthrough(),
        query.video_transcode(),
    )
    .await?;
    let extra_track = query.audio_track.map(|idx| format!("audio_track={idx}"));
    let extra_dv = dv_mode.query_param();
    let extra_audio_codec = audio_output_codec.query_param();
    let extra_video = query.video_transcode().then_some(VIDEO_TRANSCODE_QUERY);
    let response = if extra_track.is_some()
        || extra_dv.is_some()
        || extra_audio_codec.is_some()
        || extra_video.is_some()
    {
        let mut playlist = session.build_media_playlist("init.mp4", "");
        if let Some(param) = extra_track.as_deref() {
            playlist = append_playlist_query_param(playlist, param);
        }
        if let Some(param) = extra_dv {
            playlist = append_playlist_query_param(playlist, param);
        }
        if let Some(param) = extra_audio_codec {
            playlist = append_playlist_query_param(playlist, param);
        }
        if let Some(param) = extra_video {
            playlist = append_playlist_query_param(playlist, param);
        }
        playlist_response(playlist)
    } else {
        serve_hls_media_session(&session)
    };
    noted(Ok(response), &viewer, file_id, &session, &query, None)
}

/// `GET /api/v1/hls/{id}/init.mp4`
pub async fn hls_init(
    State(state): State<AppState>,
    AuthUser(viewer): AuthUser,
    AxumPath(id): AxumPath<Uuid>,
    Query(query): Query<HlsQuery>,
) -> ApiResult<Response> {
    let (session, file_id) = resolve_or_open_session_with_file(
        &state,
        id,
        query.audio_to_opus(),
        query.audio_output_codec(),
        query.night_mode(),
        query.audio_track,
        query.dv_mode(),
        query.dts_core_passthrough(),
        query.video_transcode(),
    )
    .await?;
    let result = serve_hls_init_session(Arc::clone(&session))
        .await
        .map_err(map_hls_error);
    noted(result, &viewer, file_id, &session, &query, None)
}

/// `GET /api/v1/hls/{id}/{segment}` — Serves `seg_0.m4s`, `seg_1.m4s`, etc.
pub async fn hls_segment(
    State(state): State<AppState>,
    AuthUser(viewer): AuthUser,
    AxumPath((id, segment)): AxumPath<(Uuid, String)>,
    Query(query): Query<HlsQuery>,
) -> ApiResult<Response> {
    let segment_index = parse_segment_index(&segment)?;
    let (session, file_id) = resolve_or_open_session_with_file(
        &state,
        id,
        query.audio_to_opus(),
        query.audio_output_codec(),
        query.night_mode(),
        query.audio_track,
        query.dv_mode(),
        query.dts_core_passthrough(),
        query.video_transcode(),
    )
    .await?;
    let result = serve_hls_segment_session(Arc::clone(&session), segment_index)
        .await
        .map_err(map_hls_error);
    noted(
        result,
        &viewer,
        file_id,
        &session,
        &query,
        Some(segment_index),
    )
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

/// Finds or opens the HLS session of a request, with the id of the media file it plays
/// (`id` itself when it already names a file).
#[expect(
    clippy::too_many_arguments,
    reason = "shared by the HLS and Jellyfin routes, each passing its own request options"
)]
pub(crate) async fn resolve_or_open_session_with_file(
    state: &AppState,
    id: Uuid,
    audio_to_opus: bool,
    audio_output_codec: AudioOutputCodec,
    night_mode: bool,
    audio_track: Option<u32>,
    dv_mode: DvHlsMode,
    dts_core: bool,
    video_transcode: bool,
) -> ApiResult<(Arc<HlsSession>, Uuid)> {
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

    // Refused here too, not only hidden from the media DTO: a 4K transcode on a 1 GB NAS
    // would exhaust its memory, whoever asks for it (old client, hand-typed URL).
    if video_transcode
        && let Some(reason) = transcode_video_track(&tracks, is_mp4_container(&file))
            .and_then(|t| video_transcode_refusal(t, max_source_height()))
    {
        return Err(ApiError::bad_request(reason));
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

    let is_dv_p7 = tracks
        .iter()
        .any(|t| t.kind == TrackKind::Video && t.dv_profile == Some(7));

    let is_hdr10plus = tracks.iter().any(|t| {
        t.kind == TrackKind::Video
            && t.hdr_format == Some(HdrFormat::Hdr10Plus)
            && t.dv_profile.is_none()
    });

    // Dolby Vision with an HDR10 base layer (profile 7 or 8): the only kind that can become
    // HDR10+ (the session checks the configuration record again).
    let has_dv_hdr10_base = tracks
        .iter()
        .any(|t| t.kind == TrackKind::Video && matches!(t.dv_profile, Some(7 | 8)));
    let dv_to_hdr10plus = dv_mode == DvHlsMode::DvToHdr10Plus && has_dv_hdr10_base;

    let (effective_dv_mode, dv_sanitize, hdr10plus_to_dv81) = match dv_mode {
        DvHlsMode::Auto => {
            if is_dv_p7 {
                (
                    DvHlsMode::Profile81,
                    Some(DvSanitizeConfig::p7_to_81()),
                    false,
                )
            } else {
                (DvHlsMode::Auto, None, false)
            }
        }
        DvHlsMode::Profile81 => (
            DvHlsMode::Profile81,
            Some(DvSanitizeConfig::p7_to_81()),
            false,
        ),
        DvHlsMode::Cm29 => (DvHlsMode::Cm29, Some(DvSanitizeConfig::cmv29()), false),
        DvHlsMode::StripToHdr10 => (
            DvHlsMode::StripToHdr10,
            Some(DvSanitizeConfig::strip_to_hdr10()),
            false,
        ),
        DvHlsMode::Hdr10PlusToDv => {
            // Only for a track the scan saw as HDR10+ without Dolby Vision; the session checks the
            // frames again and stays a plain remux if they carry no HDR10+ statistics.
            if is_hdr10plus {
                (DvHlsMode::Hdr10PlusToDv, None, true)
            } else {
                (DvHlsMode::Auto, None, false)
            }
        }
        DvHlsMode::DvToHdr10Plus => {
            if dv_to_hdr10plus {
                (DvHlsMode::DvToHdr10Plus, None, false)
            } else {
                (DvHlsMode::Auto, None, false)
            }
        }
    };

    let file_id = file.id;
    let cache_key = HlsSessionKey {
        file_id,
        size_bytes: metadata.len(),
        modified_nanos,
        audio_to_opus: audio_to_opus || night_mode,
        audio_output_codec,
        night_mode,
        audio_track,
        dv_mode: effective_dv_mode,
        dts_core,
        video_transcode,
    };

    {
        let mut cache = state.hls_sessions.lock().await;
        if let Some(session) = cache.get(&cache_key) {
            return Ok((session, file_id));
        }
    }

    let options = HlsOptions {
        convert_dv_p7_to_81: false,
        dv_sanitize,
        audio_to_opus: audio_to_opus || night_mode,
        audio_output_codec,
        night_mode,
        audio_track,
        hdr10plus_to_dv81,
        dv_to_hdr10plus,
        dts_core_passthrough: dts_core,
        video_transcode: video_transcode.then(video_transcode_target),
        ..HlsOptions::default()
    };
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

    // Open in a task of its own: when a player gives up and closes the connection while a
    // big file is being indexed, the work still ends in the cache for its next try instead
    // of being thrown away and started again from zero.
    let sessions = Arc::clone(&state.hls_sessions);
    // Opening a transcoding session decodes the first picture and sets an encoder up: it
    // waits for the transcode turn like a segment does (one conversion at a time, the RAM
    // of a NAS holds no more). The wait stays in the request: a player that gives up leaves
    // the queue instead of opening a session nobody reads. Another request may have opened
    // it meanwhile.
    let turn = if video_transcode {
        let turn = transcode_turn().await;
        if let Some(session) = sessions.lock().await.get(&cache_key) {
            return Ok((session, file_id));
        }
        Some(turn)
    } else {
        None
    };
    tokio::spawn(async move {
        let opened = tokio::task::spawn_blocking(move || {
            let _turn = turn;
            HlsSession::open_with_options_and_cues(&safe_path, options, cached_cues.as_deref())
        })
        .await
        .map_err(|err| ApiError::internal(format!("HLS open task panicked: {err}")))?
        .map_err(map_hls_error)?;
        let session = Arc::new(opened);
        let sweep = {
            let mut cache = sessions.lock().await;
            cache.insert(cache_key, Arc::clone(&session));
            cache.claim_sweep()
        };
        if sweep {
            spawn_session_sweep(sessions);
        }
        Ok(session)
    })
    .await
    .map_err(|err| ApiError::internal(format!("HLS open task failed: {err}")))?
    .map(|session| (session, file_id))
}

pub(crate) fn map_hls_error(err: CaramelError) -> ApiError {
    match err {
        CaramelError::Validation(msg) if msg.contains("escapes library root") => {
            ApiError::forbidden(msg)
        }
        other => ApiError::from(other),
    }
}

/// Drops idle sessions every minute while more than the usual few are kept, so players
/// that all stopped do not leave theirs in memory (`CAR-341`).
fn spawn_session_sweep(sessions: Arc<tokio::sync::Mutex<crate::state::HlsSessionCache>>) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(crate::state::HLS_SESSION_ACTIVE_WINDOW).await;
            let mut cache = sessions.lock().await;
            cache.sweep();
            if !cache.needs_sweep() {
                cache.end_sweep();
                break;
            }
        }
    });
}
