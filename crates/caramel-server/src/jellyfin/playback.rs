//! Jellyfin playback: `PlaybackInfo`, Direct Play streams and progress reporting.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use caramel_core::{HdrFormat, MediaItem, MediaKind, MediaTrack, TrackKind, User, WatchProgress};
use caramel_db::MediaPlaybackTarget;
use caramel_streamer::remux::audio_transcode::AudioOutputCodec;
use caramel_streamer::remux::hls::{
    MIME_HLS_PLAYLIST, serve_hls_init_session, serve_hls_segment_session,
};
use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::auth::{JellyfinSession, JellyfinUser, extract_jellyfin_token, percent_decode};
use super::dto::{
    MediaSourceDto, TICKS_PER_SECOND, UserItemDataDto, has_own_stream, jf_id, order_files,
};
use super::items::load_media;
use super::parse_id;
use super::video_profile::field as body_field;
use crate::auth::{issue_stream_ticket, resolve_session_user, verify_stream_ticket};
use crate::error::{ApiError, ApiResult};
use crate::playback::{
    NIGHT_MODE_STREAM_INDEX_OFFSET, default_audio_track, hls_audio_track, is_converted_audio_codec,
    is_dts_audio_codec, is_hls_audio_codec, is_hls_container, is_mp4_container,
    is_transport_stream, is_truehd_audio_codec, is_ts_copied_audio_track, is_ts_remux_audio_track,
    supports_night_mode_track, transcode_container_supports, transcode_video_track,
    ts_default_audio_track, video_transcode_refusal,
};
use crate::routes::hls::is_truthy_query;
use crate::routes::stream::{resolve_playback_target, serve_playback_target};
use crate::state::{AppState, DvHlsMode};
use caramel_streamer::remux::video_transcode::max_source_height;

/// Like Jellyfin, an item is marked played once a report is past 90 % of its duration.
const PLAYED_PERCENT: i64 = 90;

/// Like Jellyfin's default (`MinResumePct`), a position under 5 % of the duration is
/// not worth resuming: it is stored as 0 and the title stays out of "Continue watching".
const MIN_RESUME_PERCENT: i64 = 5;

/// Value of a query parameter, matched case-insensitively.
fn query_value(uri: &Uri, name: &str) -> Option<String> {
    uri.query()?.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k.eq_ignore_ascii_case(name) && !v.is_empty()).then(|| percent_decode(v))
    })
}

/// Formats (lowercase) the `DeviceProfile.SubtitleProfiles` of a `PlaybackInfo` body take
/// with `Method: External` (CAR-210).
fn device_profile_external_subtitle_formats(body: &Value) -> Vec<String> {
    body_field(body, "DeviceProfile")
        .and_then(|p| body_field(p, "SubtitleProfiles"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|sp| {
            body_field(sp, "Method")
                .and_then(Value::as_str)
                .is_some_and(|m| m.eq_ignore_ascii_case("external"))
        })
        .filter_map(|sp| body_field(sp, "Format").and_then(Value::as_str))
        .flat_map(|f| f.split(','))
        .map(|f| f.trim().to_ascii_lowercase())
        .filter(|f| !f.is_empty())
        .collect()
}

/// Inspect `DeviceProfile.CodecProfiles` in a Jellyfin `PlaybackInfo` body to determine
/// whether the client explicitly rejects Dolby Vision Profile 7 (`DOVIWithEL`).
///
/// Android TV (`deviceProfile.kt`) and Wholphin (`WholphinVideoRangeType.kt`) populate HEVC
/// `VideoRangeType` conditions from Android's `MediaCodecList`:
/// - `Condition: "NotEquals"` with `DOVIWithEL` / `DOVIWithELHDR10Plus` / `DOVI` in `Value`
/// - or `Condition: "EqualsAny"` / `"Equals"` omitting `DOVIWithEL`
///
/// Clients that send no `DeviceProfile` or no HEVC `VideoRangeType` restriction (e.g. Infuse,
/// Nvidia Shield Pro with EL support) return `false` and keep Direct Play.
pub(crate) fn device_profile_rejects_dv_p7(body: &Value) -> bool {
    let Some(profile) = body_field(body, "DeviceProfile") else {
        return false;
    };
    let Some(codec_profiles) = body_field(profile, "CodecProfiles").and_then(Value::as_array)
    else {
        return false;
    };

    for cp in codec_profiles {
        let is_video = body_field(cp, "Type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("video"));
        if !is_video {
            continue;
        }

        let matches_hevc = match body_field(cp, "Codec").and_then(Value::as_str) {
            None | Some("") => true,
            Some(codecs) => codecs.split(',').any(|c| {
                let c = c.trim();
                c.eq_ignore_ascii_case("hevc") || c.eq_ignore_ascii_case("h265")
            }),
        };
        if !matches_hevc {
            continue;
        }

        let Some(conditions) = body_field(cp, "Conditions").and_then(Value::as_array) else {
            continue;
        };

        for cond in conditions {
            let is_range_type = body_field(cond, "Property")
                .and_then(Value::as_str)
                .is_some_and(|p| p.eq_ignore_ascii_case("VideoRangeType"));
            if !is_range_type {
                continue;
            }
            let Some(op) = body_field(cond, "Condition").and_then(Value::as_str) else {
                continue;
            };
            let Some(raw_val) = body_field(cond, "Value").and_then(Value::as_str) else {
                continue;
            };
            let tokens: Vec<&str> = raw_val
                .split('|')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            let has_el = tokens.iter().any(|t| {
                t.eq_ignore_ascii_case("DOVIWithEL")
                    || t.eq_ignore_ascii_case("DOVIWithELHDR10Plus")
            });
            let has_generic_dovi = tokens.iter().any(|t| t.eq_ignore_ascii_case("DOVI"));

            if op.eq_ignore_ascii_case("NotEquals") && (has_el || has_generic_dovi) {
                return true;
            }
            if (op.eq_ignore_ascii_case("EqualsAny") || op.eq_ignore_ascii_case("Equals"))
                && !tokens.is_empty()
                && !has_el
            {
                return true;
            }
        }
    }

    false
}

/// Query added to the HLS `TranscodingUrl` of a film whose video the app cannot decode: the
/// fallback H.264 conversion (`CAR-173`, see `video_profile`).
const VIDEO_H264_QUERY: &str = "&video=h264";

/// Query added to the HLS `TranscodingUrl` of an HDR10+ film served as Dolby Vision 8.1.
const HDR10PLUS_TO_DV_QUERY: &str = "&dv=hdr10plus";

/// Query added to the HLS `TranscodingUrl` of a Dolby Vision film (P7 or P8.1) served as
/// HDR10+ to a screen that reads HDR10+ but not Dolby Vision (`CAR-91`, Samsung TVs).
const DV_TO_HDR10PLUS_QUERY: &str = "&dv=dv2hdr10plus";

/// Query added to the HLS `TranscodingUrl` of a Dolby Vision film (P7 or P8.1) stripped to
/// clean HDR10 for clients that support HDR10 but not Dolby Vision (`CAR-87`).
const HDR10_FALLBACK_QUERY: &str = "&dv=hdr10";

/// Query added to the HLS `TranscodingUrl` of a DTS-HD MA / DTS:X film stripped on the fly to
/// pure DTS 5.1 Core (`dtsc`) for TVs / soundbars that support `dts` without `dtshd` (`CAR-88`).
const DTS_CORE_QUERY: &str = "&dts_core=1";

/// Query added to the HLS `TranscodingUrl` when Caramel transcodes audio on the fly for a TV or
/// browser (Apple TV, Safari, Samsung Tizen, LG webOS, Roku) whose `DeviceProfile` supports `aac`
/// without `opus`.
const AAC_AUDIO_CODEC_QUERY: &str = "&audio_codec=aac";

/// Whether a Jellyfin `DeviceProfile` lists `aac` in its HLS / video `TranscodingProfiles` or
/// `DirectPlayProfiles` WITHOUT `opus` — typical of Apple TV, Safari, Samsung Tizen, LG webOS,
/// and Roku clients that cannot play Opus-in-HLS.
///
/// Clients that send no `DeviceProfile`, list `opus`, or leave `AudioCodec` unrestricted return
/// `false` and keep the default Opus output.
pub(crate) fn device_profile_prefers_aac_over_opus(body: &Value) -> bool {
    let Some(profile) = body_field(body, "DeviceProfile") else {
        return false;
    };

    // Inspect a profile array (`TranscodingProfiles` or `DirectPlayProfiles`) for video entries.
    // Returns `Some(true)` if `aac` is declared without `opus`, `Some(false)` if `opus` is
    // declared or `AudioCodec` is unrestricted, or `None` if no video entries with codecs existed.
    let inspect = |array_key: &str| -> Option<bool> {
        let entries = body_field(profile, array_key).and_then(Value::as_array)?;
        let mut saw_video = false;
        let mut supports_aac = false;
        let mut supports_opus = false;
        for entry in entries {
            let is_video = match body_field(entry, "Type").and_then(Value::as_str) {
                None => true,
                Some(t) => t.eq_ignore_ascii_case("video"),
            };
            if !is_video {
                continue;
            }
            saw_video = true;
            let Some(raw_codecs) = body_field(entry, "AudioCodec")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                // Empty/omitted AudioCodec means unrestricted.
                return Some(false);
            };
            for token in raw_codecs
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let c = token.to_ascii_lowercase();
                match c.as_str() {
                    "aac" | "mp4a" | "aac-lc" => supports_aac = true,
                    "opus" => supports_opus = true,
                    _ => {}
                }
            }
        }
        saw_video.then_some(supports_aac && !supports_opus)
    };

    if let Some(res) = inspect("TranscodingProfiles") {
        return res;
    }
    inspect("DirectPlayProfiles").unwrap_or(false)
}

/// Whether a Jellyfin `DeviceProfile` declares support for standard `dts` in its
/// `DirectPlayProfiles` WITHOUT `dtshd` / `dts-hd` / `dca-hd` / `dtsx` (`CAR-88`).
///
/// Clients that send no `DeviceProfile`, no `DirectPlayProfiles`, an unrestricted (empty/omitted)
/// `AudioCodec`, or explicitly list `dtshd`/`dts-hd`/`dca-hd`/`dtsx` return `false` and keep
/// Direct Play intact. Clients that do not list `dts` at all also return `false`.
pub(crate) fn device_profile_wants_dts_core(body: &Value) -> bool {
    let Some(profile) = body_field(body, "DeviceProfile") else {
        return false;
    };
    let Some(direct_play_profiles) =
        body_field(profile, "DirectPlayProfiles").and_then(Value::as_array)
    else {
        return false;
    };

    let mut saw_video_profile = false;
    let mut supports_dts = false;
    let mut supports_dts_hd = false;

    for dp in direct_play_profiles {
        let is_video = match body_field(dp, "Type").and_then(Value::as_str) {
            None => true,
            Some(t) => t.eq_ignore_ascii_case("video"),
        };
        if !is_video {
            continue;
        }
        saw_video_profile = true;

        let Some(raw_codecs) = body_field(dp, "AudioCodec")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            // An empty/omitted AudioCodec allows all audio codecs (including DTS-HD MA).
            return false;
        };

        for token in raw_codecs
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let c = token.to_ascii_lowercase();
            match c.as_str() {
                "dts" | "dca" | "dtsc" => supports_dts = true,
                "dtshd" | "dts-hd" | "dts_hd" | "dca-hd" | "dtshdma" | "dts-hd ma"
                | "dts-hd hra" | "dtsx" | "dts:x" | "dts-x" => supports_dts_hd = true,
                _ => {}
            }
        }
    }

    saw_video_profile && supports_dts && !supports_dts_hd
}

/// The HEVC `VideoRangeType` conditions of a `DeviceProfile`: `(operator, values)` pairs.
fn hevc_video_range_conditions(body: &Value) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    let Some(codec_profiles) = body_field(body, "DeviceProfile")
        .and_then(|profile| body_field(profile, "CodecProfiles"))
        .and_then(Value::as_array)
    else {
        return out;
    };
    for cp in codec_profiles {
        let is_video = body_field(cp, "Type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("video"));
        let matches_hevc = match body_field(cp, "Codec").and_then(Value::as_str) {
            None | Some("") => true,
            Some(codecs) => codecs.split(',').any(|c| {
                let c = c.trim();
                c.eq_ignore_ascii_case("hevc") || c.eq_ignore_ascii_case("h265")
            }),
        };
        if !is_video || !matches_hevc {
            continue;
        }
        let Some(conditions) = body_field(cp, "Conditions").and_then(Value::as_array) else {
            continue;
        };
        for cond in conditions {
            let is_range_type = body_field(cond, "Property")
                .and_then(Value::as_str)
                .is_some_and(|p| p.eq_ignore_ascii_case("VideoRangeType"));
            let op = body_field(cond, "Condition").and_then(Value::as_str);
            let value = body_field(cond, "Value").and_then(Value::as_str);
            if let (true, Some(op), Some(value)) = (is_range_type, op, value) {
                let tokens = value
                    .split('|')
                    .map(|t| t.trim().to_ascii_lowercase())
                    .filter(|t| !t.is_empty())
                    .collect();
                out.push((op.to_ascii_lowercase(), tokens));
            }
        }
    }
    out
}

/// Whether the client's `DeviceProfile` says its screen decodes Dolby Vision (HDR10-compatible,
/// profile 8) but not HDR10+ — the case of Sony and other Dolby Vision-only televisions. Such
/// a client gets an HDR10+ film as Dolby Vision 8.1 generated on the fly, instead of plain
/// HDR10 without the dynamic metadata.
///
/// Jellyfin for Android TV and Wholphin list what the device cannot play (`NotEquals`): the
/// answer is yes when `HDR10Plus` is in that list and `DOVI` / `DOVIWithHDR10` are not.
/// Clients that list what they can play (`EqualsAny`) must name `DOVIWithHDR10` and leave
/// `HDR10Plus` out. The Jellyfin web client (LG webOS included) always names `HDR10Plus`
/// when it plays HDR10, so it never matches. No `DeviceProfile` or no condition: `false`.
pub(crate) fn device_profile_wants_hdr10plus_as_dv(body: &Value) -> bool {
    let conditions = hevc_video_range_conditions(body);
    let has = |tokens: &[String], name: &str| tokens.iter().any(|t| t == name);
    let mut wanted = false;
    for (op, tokens) in &conditions {
        let hdr10_plus = has(tokens, "hdr10plus");
        let dolby_vision = has(tokens, "dovi") || has(tokens, "doviwithhdr10");
        match op.as_str() {
            "notequals" => {
                if dolby_vision {
                    return false;
                }
                wanted |= hdr10_plus;
            }
            "equalsany" | "equals" => {
                if hdr10_plus || !has(tokens, "doviwithhdr10") {
                    return false;
                }
                wanted = true;
            }
            _ => {}
        }
    }
    wanted
}

/// Whether every HEVC `VideoRangeType` condition of the client's `DeviceProfile` lets `range`
/// through (listed by `EqualsAny` / `Equals`, absent from `NotEquals`). `false` without any
/// such condition: a client that says nothing is not assumed to read HDR10+.
fn device_profile_accepts_range(conditions: &[(String, Vec<String>)], range: &str) -> bool {
    !conditions.is_empty()
        && conditions.iter().all(|(op, tokens)| {
            let listed = tokens.iter().any(|t| t == range);
            match op.as_str() {
                "notequals" => !listed,
                "equalsany" | "equals" => listed,
                _ => true,
            }
        })
}

/// Whether the request comes from a Samsung TV (Tizen): its Jellyfin client (jellyfin-web)
/// lists `DOVIWithHDR10` and the other Dolby Vision ranges although Tizen has no Dolby Vision,
/// because the TV shows their HDR10 base layer (`browserDeviceProfile.js`, "Tizen TV does not
/// support Dolby Vision at all"). Only the `User-Agent` tells it from an LG TV, which sends the
/// same list.
fn is_tizen_user_agent(user_agent: Option<&str>) -> bool {
    user_agent.is_some_and(|ua| ua.to_ascii_lowercase().contains("tizen"))
}

/// Whether a Dolby Vision film with an HDR10 base layer should reach this client as HDR10+
/// (`CAR-91`): its screen reads HDR10 and HDR10+ but not Dolby Vision. That is a Samsung TV
/// (Tizen), or any client whose `DeviceProfile` accepts `HDR10Plus` and would otherwise get
/// the plain HDR10 fallback ([`device_profile_wants_hdr10_fallback`]).
pub(crate) fn device_profile_wants_dv_as_hdr10plus(body: &Value, user_agent: Option<&str>) -> bool {
    let conditions = hevc_video_range_conditions(body);
    if !device_profile_accepts_range(&conditions, "hdr10plus")
        || !device_profile_accepts_range(&conditions, "hdr10")
    {
        return false;
    }
    is_tizen_user_agent(user_agent) || device_profile_wants_hdr10_fallback(body)
}

/// Whether the client's `DeviceProfile` explicitly declares HEVC `VideoRangeType` support for
/// `HDR10` while rejecting/omitting all `DOVI*` ranges (`CAR-87`).
///
/// - Allow-list (`EqualsAny` / `Equals`, e.g. `"SDR|HDR10|HLG"`): `true` when `HDR10` is listed
///   and no `DOVI*` range is listed.
/// - Deny-list (`NotEquals`, e.g. Android TV without Dolby Vision): `true` when `DOVI` or
///   `DOVIWithHDR10` is rejected and `HDR10` is not rejected.
/// - Clients that send no `DeviceProfile` or no HEVC `VideoRangeType` condition (e.g. Infuse)
///   return `false` and keep Direct Play.
pub(crate) fn device_profile_wants_hdr10_fallback(body: &Value) -> bool {
    let conditions = hevc_video_range_conditions(body);
    let has = |tokens: &[String], name: &str| tokens.iter().any(|t| t == name);
    let mut wanted = false;
    for (op, tokens) in &conditions {
        match op.as_str() {
            "notequals" => {
                if has(tokens, "hdr10") {
                    return false;
                }
                if has(tokens, "dovi") || has(tokens, "doviwithhdr10") {
                    wanted = true;
                }
            }
            "equalsany" | "equals" => {
                let supports_hdr10 = has(tokens, "hdr10");
                let supports_any_dovi = tokens.iter().any(|t| t.starts_with("dovi"));
                if !supports_hdr10 || supports_any_dovi {
                    return false;
                }
                wanted = true;
            }
            _ => {}
        }
    }
    wanted
}

/// `GET|POST /Items/{id}/PlaybackInfo` — every version of the item: Direct Play, the HLS remux
/// (Dolby Vision, DTS core, Night Mode…), or the H.264 conversion of a video the app cannot
/// decode (`CAR-173`).
pub async fn playback_info(
    State(state): State<AppState>,
    JellyfinSession {
        user,
        epoch: session_epoch,
    }: JellyfinSession,
    AxumPath(id): AxumPath<String>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let item_id = parse_id(&id)?;
    let Some(item) = state.db.get_media_item(item_id).await? else {
        // A library has nothing to play: Jellyfin 12.4 answers 400 (checked).
        if state.db.get_library(item_id).await?.is_some() {
            return Err(ApiError::bad_request("item has no media sources"));
        }
        return Err(ApiError::not_found("item not found"));
    };
    // Nor has a series or a season: 400 too in Jellyfin 12.4 (checked).
    if matches!(item.kind, MediaKind::Series | MediaKind::Season) {
        return Err(ApiError::bad_request("item has no media sources"));
    }
    let (files, tracks) = load_media(&state, item.id).await?;

    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let wanted = query_value(&uri, "MediaSourceId")
        .or_else(|| {
            body_field(&body, "MediaSourceId")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .and_then(|raw| Uuid::parse_str(&raw).ok());

    let stream_ticket = issue_stream_ticket(&state, item.id, &user, session_epoch)?;
    let external_subtitle_formats = device_profile_external_subtitle_formats(&body);
    let rejects_dv_p7 = device_profile_rejects_dv_p7(&body);
    let wants_hdr10_fallback = device_profile_wants_hdr10_fallback(&body);
    let wants_hdr10plus_as_dv = device_profile_wants_hdr10plus_as_dv(&body);
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok());
    let wants_dv_as_hdr10plus = device_profile_wants_dv_as_hdr10plus(&body, user_agent);
    let wants_dts_core = device_profile_wants_dts_core(&body);
    let prefers_aac_audio = device_profile_prefers_aac_over_opus(&body);
    let requested_audio_index: Option<i32> = query_value(&uri, "AudioStreamIndex")
        .and_then(|s| s.parse::<i32>().ok())
        .or_else(|| {
            body_field(&body, "AudioStreamIndex")
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok())
        });

    // Languages chosen last in this series (CAR-111), unless the client asks for a track.
    let series_prefs = crate::track_prefs::prefs_for(&state, user.id, &item).await?;
    // Only the subtitles an app is told about can be picked for it.
    let listed_tracks: Vec<MediaTrack> = if series_prefs.is_some() {
        tracks
            .iter()
            .filter(|t| has_own_stream(t))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    let requested_subtitle = query_value(&uri, "SubtitleStreamIndex").is_some()
        || body_field(&body, "SubtitleStreamIndex").is_some_and(|v| !v.is_null());

    let sources: Vec<MediaSourceDto> = order_files(&files, &tracks)
        .into_iter()
        .filter(|f| wanted.is_none_or(|w| w == f.id))
        .map(|f| {
            let mut dto = MediaSourceDto::from_file_with_night_mode(
                &item,
                f,
                &tracks,
                user.show_night_mode_tracks,
            );
            if let Some(prefs) = &series_prefs {
                if requested_audio_index.is_none()
                    && let Some(audio) = crate::track_prefs::audio_track(f.id, &tracks, prefs)
                {
                    dto.default_audio_stream_index = Some(audio.stream_index);
                }
                if !requested_subtitle {
                    match crate::track_prefs::subtitle_choice(f.id, &listed_tracks, prefs) {
                        crate::track_prefs::SubtitleChoice::Keep => {}
                        crate::track_prefs::SubtitleChoice::Off(forced) => {
                            dto.default_subtitle_stream_index =
                                forced.map_or(-1, |t| t.stream_index);
                        }
                        crate::track_prefs::SubtitleChoice::Track(t) => {
                            dto.default_subtitle_stream_index = t.stream_index;
                        }
                    }
                }
            }
            // Jellyfin Android TV and Wholphin hand `getVideoStreamUrl(tag = source.eTag)` to
            // ExoPlayer without auth headers; signing `ETag` authorizes that item stream safely.
            dto.e_tag.clone_from(&stream_ticket);
            dto.set_subtitle_delivery_urls(
                item.id,
                &format!("tag={stream_ticket}"),
                &external_subtitle_formats,
            );

            let is_mkv = is_hls_container(f);
            let is_ts = is_transport_stream(f);
            let is_remux_container = is_mkv || is_mp4_container(f);
            let is_dv_p7 = tracks.iter().any(|t| {
                t.media_file_id == f.id && t.kind == TrackKind::Video && t.dv_profile == Some(7)
            });
            // Dolby Vision profiles with an HDR10 base layer (Profile 7 `DOVIWithEL` and
            // Profile 8.1 `DOVIWithHDR10`) can be cleanly stripped to pure HDR10 without
            // re-encoding. Profile 5 uses IPTPQc2 and has no HDR10 base layer.
            let has_dv_hdr10_base = tracks.iter().any(|t| {
                t.media_file_id == f.id
                    && t.kind == TrackKind::Video
                    && matches!(t.dv_profile, Some(7 | 8))
            });
            // The remux copies one audio track; a file whose only audio it cannot copy
            // (TrueHD, DTS without dts_core) would play silent, so that one stays on Direct Play.
            let primary_audio = default_audio_track(f.id, &tracks);
            // The audio the person wants, when a remux has to pick one: the track the app
            // asked for, else the language last chosen in this series (CAR-111). Only a track
            // the remux can carry (copied, or converted to Opus/AAC); otherwise the remux
            // keeps its own choice, as before.
            let wanted_audio = match requested_audio_index {
                Some(idx) if idx < NIGHT_MODE_STREAM_INDEX_OFFSET => tracks.iter().find(|t| {
                    t.media_file_id == f.id
                        && t.kind == TrackKind::Audio
                        && t.stream_index == idx
                }),
                Some(_) => None,
                None => series_prefs
                    .as_ref()
                    .and_then(|prefs| crate::track_prefs::audio_track(f.id, &tracks, prefs)),
            }
            .filter(|t| {
                if is_ts {
                    is_ts_remux_audio_track(t)
                } else {
                    is_hls_audio_codec(&t.codec)
                }
            });
            // A TS recording only goes through HLS to have its video converted, and its DTS
            // sound is converted with it.
            let extract_dts_core = wants_dts_core
                && !is_ts
                && wanted_audio
                    .or(primary_audio)
                    .is_some_and(|t| is_dts_audio_codec(&t.codec));
            let remux_audio = if wanted_audio.is_some() {
                wanted_audio
            } else if extract_dts_core {
                primary_audio
            } else if is_ts {
                ts_default_audio_track(tracks.iter().filter(|t| t.media_file_id == f.id))
            } else {
                hls_audio_track(f.id, &tracks)
            };
            let has_audio = tracks
                .iter()
                .any(|t| t.media_file_id == f.id && t.kind == TrackKind::Audio);
            // Virtual Night Mode track (`CAR-89`): if the client selected `AudioStreamIndex >= 1000`
            // matching an eligible AC-3 / E-AC-3 track, map back to the real track and route to
            // pure-Rust HLS with `&audio_track={real}&night=1` (zero video transcode).
            let night_mode_real_track = requested_audio_index
                .filter(|&idx| idx >= NIGHT_MODE_STREAM_INDEX_OFFSET)
                .and_then(|idx| {
                    let real_idx = idx - NIGHT_MODE_STREAM_INDEX_OFFSET;
                    tracks.iter().find(|t| {
                        t.media_file_id == f.id
                            && t.stream_index == real_idx
                            && supports_night_mode_track(t)
                    })
                });
            // An HDR10+ film (HEVC, no Dolby Vision of its own) for a Dolby Vision screen that
            // cannot read HDR10+: the remux adds a Dolby Vision 8.1 RPU to every frame.
            let is_hdr10plus = tracks.iter().any(|t| {
                t.media_file_id == f.id
                    && t.kind == TrackKind::Video
                    && t.hdr_format == Some(HdrFormat::Hdr10Plus)
                    && t.dv_profile.is_none()
                    && matches!(t.codec.to_ascii_lowercase().as_str(), "hevc" | "h265")
            });
            // A video the app cannot decode, by its `DeviceProfile`, is converted to H.264
            // (`CAR-173`), when this server can convert it; otherwise the file is sent as
            // before. The conversion replaces the Dolby Vision handling below: its picture is
            // SDR H.264.
            let file_tracks = || tracks.iter().filter(|t| t.media_file_id == f.id);
            let played_video = file_tracks()
                .find(|t| t.kind == TrackKind::Video && t.is_default)
                .or_else(|| file_tracks().find(|t| t.kind == TrackKind::Video));
            let video_refusal = played_video
                .and_then(|t| super::video_profile::video_refusal(&body, t, &f.container));
            // The sound of the converted stream: the track the remux copies, else the track (DTS,
            // TrueHD, FLAC…) the streamer converts when the film has nothing else
            // (`opus_conversion_fallback_track`).
            let converted_audio = remux_audio.or_else(|| {
                let convertible = |t: &&caramel_core::MediaTrack| {
                    t.kind == TrackKind::Audio
                        && (is_dts_audio_codec(&t.codec)
                            || is_truehd_audio_codec(&t.codec)
                            || is_converted_audio_codec(&t.codec))
                };
                file_tracks()
                    .find(|t| convertible(t) && t.is_default)
                    .or_else(|| file_tracks().find(convertible))
            });
            // Only when the streamer converts the very track the app was refused (a file with
            // several video tracks may make it pick another one), and when the stream can
            // carry the sound: a converted film without sound is no better than a failure.
            let kept_because = if converted_audio.is_none() && has_audio {
                Some("no audio track can go through HLS")
            } else {
                match transcode_video_track(file_tracks(), is_mp4_container(f)) {
                    None => Some("this video cannot be decoded by the server"),
                    Some(t) if played_video.is_none_or(|p| p.id != t.id) => {
                        Some("the conversion would use another video track")
                    }
                    Some(t) if !transcode_container_supports(f, t) => {
                        Some("this video cannot be read from its container for conversion")
                    }
                    Some(t) => video_transcode_refusal(t, max_source_height()).or_else(|| {
                        // The conversion only helps if the app decodes what comes out of it.
                        let (width, height) = h264_output_size(t);
                        super::video_profile::h264_output_refusal(&body, width, height)
                            .map(|_| "the app cannot decode the H.264 conversion either")
                    }),
                }
            };
            let transcode_video = video_refusal.is_some() && kept_because.is_none();
            if let Some(reason) = video_refusal {
                tracing::info!(
                    item = %jf_id(item.id),
                    file = %jf_id(f.id),
                    reason,
                    converted = transcode_video,
                    kept_because = kept_because.unwrap_or("-"),
                    "jellyfin playback: the app cannot decode this video"
                );
            }
            // A screen that reads HDR10+ gets the Dolby Vision brightness as HDR10+ (`CAR-91`)
            // rather than the plain HDR10 base layer.
            let dv_to_hdr10plus = wants_dv_as_hdr10plus && has_dv_hdr10_base;
            let strip_to_hdr10 = !dv_to_hdr10plus && wants_hdr10_fallback && has_dv_hdr10_base;
            let convert_p7 = !strip_to_hdr10 && !dv_to_hdr10plus && rejects_dv_p7 && is_dv_p7;
            // Direct Play already rewrites a Profile 7 MKV to Profile 8.1 on the fly, at the
            // same size (`CAR-36`, `routes::stream`). An app that takes that file plays it
            // straight from the disk: no segments for the server to prepare, and the player
            // keeps its own buffer ahead (`CAR-298`). Only when nothing else needs the remux.
            let played_audio = requested_audio_index
                .filter(|&idx| idx < NIGHT_MODE_STREAM_INDEX_OFFSET)
                .or(dto.default_audio_stream_index)
                .and_then(|idx| {
                    file_tracks().find(|t| t.kind == TrackKind::Audio && t.stream_index == idx)
                })
                .or(primary_audio);
            let p7_direct_play = convert_p7
                && is_mkv
                && video_refusal.is_none()
                && night_mode_real_track.is_none()
                && !extract_dts_core
                && played_video.is_some_and(|v| {
                    super::video_profile::dv81_direct_play_refusal(
                        &body,
                        v,
                        &f.container,
                        played_audio.map(|t| t.codec.as_str()),
                    )
                    .is_none()
                });
            let convert_p7 = convert_p7 && !p7_direct_play;
            if p7_direct_play {
                // What the app receives: Profile 8.1 on an HDR10 base layer.
                for stream in &mut dto.media_streams {
                    if stream.kind == "Video" && stream.dv_profile == Some(7) {
                        stream.video_range_type = "DOVIWithHDR10";
                        stream.dv_profile = Some(8);
                    }
                }
            }
            let convert_hdr10plus = wants_hdr10plus_as_dv && is_hdr10plus;
            let needs_dv_remux = !transcode_video
                && (dv_to_hdr10plus || strip_to_hdr10 || convert_p7 || convert_hdr10plus)
                && is_mkv
                && (remux_audio.is_some() || !has_audio);
            let needs_dts_remux =
                extract_dts_core && is_mkv && (remux_audio.is_some() || !has_audio);
            let needs_night_remux = night_mode_real_track.is_some() && is_remux_container;
            let remux_audio = if transcode_video {
                converted_audio
            } else {
                remux_audio
            };
            if transcode_video || needs_dv_remux || needs_dts_remux || needs_night_remux {
                // Serve our zero-video-transcode pure-Rust CMAF/HLS remux (clean HDR10 RPU strip,
                // DV P7 -> 8.1 + L5 sanitize, HDR10+ -> DV 8.1, DV -> HDR10+, DTS Core EXSS strip, and/or Night
                // Mode Opus 2.0 DSP) instead of raw Direct Play.
                //
                // Announced exactly as Jellyfin 10.11 announces an HLS stream
                // (`MediaInfoHelper.SetDeviceSpecificData`): no Direct Play, no Direct Stream,
                // transcoding with a `TranscodingUrl`. Jellyfin never pairs
                // `SupportsDirectStream` with an HLS URL, and Jellyfin for Android TV cannot
                // play that pair: it treats the stream as a file, fails to find the audio
                // track it wants among the HLS tracks and restarts playback, forever.
                let dv_query = if needs_dv_remux {
                    if dv_to_hdr10plus {
                        DV_TO_HDR10PLUS_QUERY
                    } else if strip_to_hdr10 {
                        HDR10_FALLBACK_QUERY
                    } else if convert_hdr10plus {
                        HDR10PLUS_TO_DV_QUERY
                    } else {
                        ""
                    }
                } else {
                    ""
                };
                let dts_query = if needs_dts_remux && night_mode_real_track.is_none() {
                    DTS_CORE_QUERY
                } else {
                    ""
                };
                let night_query = night_mode_real_track
                    .map(|t| format!("&audio_track={}&night=1", t.stream_index))
                    // A TS recording names its track even when nobody chose it, so that what is
                    // announced below is always what plays.
                    .or_else(|| {
                        wanted_audio
                            .or(remux_audio.filter(|_| is_ts))
                            .map(|t| format!("&audio_track={}", t.stream_index))
                    })
                    .unwrap_or_default();
                let transcodes_audio = night_mode_real_track.is_some()
                    || (!extract_dts_core
                        && remux_audio.is_some_and(|t| {
                            if is_ts {
                                !is_ts_copied_audio_track(t)
                            } else {
                                is_dts_audio_codec(&t.codec) || is_truehd_audio_codec(&t.codec)
                            }
                        }));
                let audio_codec_query = if prefers_aac_audio && transcodes_audio {
                    AAC_AUDIO_CODEC_QUERY
                } else {
                    ""
                };
                let video_query = if transcode_video {
                    VIDEO_H264_QUERY
                } else {
                    ""
                };
                dto.supports_direct_play = false;
                dto.supports_direct_stream = false;
                dto.supports_transcoding = true;
                dto.transcoding_url = Some(format!(
                    "/Videos/{}/hls/master.m3u8?tag={stream_ticket}&MediaSourceId={}{video_query}{dv_query}{dts_query}{night_query}{audio_codec_query}",
                    jf_id(item.id),
                    jf_id(f.id),
                ));
                dto.transcoding_sub_protocol = "hls";
                dto.transcoding_container = Some("mp4");
                // The stream holds a single audio track: name it, as Jellyfin does, so the
                // player shows the right one and does not try to switch to another.
                if let Some(real_track) = night_mode_real_track {
                    dto.default_audio_stream_index =
                        Some(NIGHT_MODE_STREAM_INDEX_OFFSET + real_track.stream_index);
                } else if let Some(audio) = remux_audio {
                    dto.default_audio_stream_index = Some(audio.stream_index);
                }
            }
            dto
        })
        .collect();
    if sources.is_empty() {
        return Err(ApiError::not_found("no playable file for this item"));
    }
    // JellyCon (Kodi) streams with only this id in the URL: tie it to the signed ticket.
    let file_ids: Vec<Uuid> = files.iter().map(|f| f.id).collect();
    let play_session_id = state
        .play_sessions
        .open(user.id, item.id, &file_ids, stream_ticket);

    Ok(Json(json!({
        "MediaSources": sources,
        "PlaySessionId": jf_id(play_session_id),
    })))
}

/// The largest picture the fallback conversion can make of `track` (`?video=h264`), with the
/// server's size budget (`routes::hls::video_transcode_target`): as tall as the source, at most
/// the budget, and as wide as the budget's 16:9 box. The budget is the video chip's taller box
/// (`CAR-171`) when the chip encodes and the source is 1080p or less. Caramel does not store the
/// sample aspect ratio the encoder uses (a DVD's 720 pixels come out 1024 wide), so the width is
/// the bound, not a guess: an app limited below it keeps the original file.
fn h264_output_size(track: &caramel_core::MediaTrack) -> (u32, u32) {
    let source_height = track.height.and_then(|h| u32::try_from(h).ok());
    let target = crate::routes::hls::video_transcode_target();
    // Only asked when the chip box applies: the first call opens a test session on the chip.
    let hardware_box = target
        .hardware_max_height
        .filter(|_| {
            source_height.is_none_or(|h| {
                h <= caramel_streamer::remux::video_transcode::HARDWARE_FULL_SIZE_SOURCE
            })
        })
        .filter(|_| caramel_streamer::remux::video_transcode::hardware_encoder_available());
    output_bound(source_height, target.max_height, hardware_box)
}

/// [`h264_output_size`] once the encoder is known: `hardware_box` is the chip's box height when
/// it encodes this source. An unknown source height takes the whole box.
fn output_bound(
    source_height: Option<u32>,
    max_height: u32,
    hardware_box: Option<u32>,
) -> (u32, u32) {
    let box_height = hardware_box.map_or(max_height, |h| h.max(max_height));
    // Rounded up to even sizes, so the bound is never below what the encoder makes.
    let even_up = |v: u32| v.div_ceil(2).max(1) * 2;
    let height = even_up(source_height.unwrap_or(box_height).min(box_height));
    let width = even_up(box_height.saturating_mul(16).div_ceil(9));
    (width, height)
}

/// The version `MediaSourceId` names when it belongs to the item `item_id` (or is that id),
/// read in one query with what Direct Play needs (`CAR-309`). `None` otherwise: Caramel then
/// picks its preferred file for the item.
async fn requested_version(
    state: &AppState,
    item_id: Uuid,
    uri: &Uri,
) -> ApiResult<Option<MediaPlaybackTarget>> {
    if let Some(source) = query_value(uri, "MediaSourceId").and_then(|r| Uuid::parse_str(&r).ok())
        && let Some(target) = state.db.get_playback_target(source).await?
        && (target.file.media_item_id == item_id || target.file.id == item_id)
    {
        return Ok(Some(target));
    }
    Ok(None)
}

/// Resolve the id handed to the HLS remuxer: the requested version when it belongs to the
/// item, otherwise the item itself (Caramel then picks its preferred file).
async fn stream_target(state: &AppState, id: &str, uri: &Uri) -> ApiResult<Uuid> {
    let item_id = parse_id(id)?;
    Ok(requested_version(state, item_id, uri)
        .await?
        .map_or(item_id, |target| target.file.id))
}

/// [`stream_target`] for Direct Play, with what serving the file needs: the requested version
/// costs one query, which every range request (start, seek) pays.
async fn direct_play_target(
    state: &AppState,
    id: &str,
    uri: &Uri,
) -> ApiResult<MediaPlaybackTarget> {
    let item_id = parse_id(id)?;
    match requested_version(state, item_id, uri).await? {
        Some(target) => Ok(target),
        None => resolve_playback_target(state, item_id).await,
    }
}

async fn video_impl(
    state: &AppState,
    id: &str,
    file: &str,
    uri: &Uri,
    headers: &HeaderMap,
    is_head: bool,
    viewer: &User,
) -> ApiResult<Response> {
    // `stream`, `stream.mkv`, `stream.mp4`… are all the same static file.
    if !file.starts_with("stream") {
        return Err(ApiError::not_found(
            "only static Direct Play streams are available",
        ));
    }
    let target = direct_play_target(state, id, uri).await?;
    serve_playback_target(target, headers, is_head, false, Some(viewer)).await
}

/// Authorize a `/Videos/{id}/stream` request (also its subtitles and HLS files) via a
/// regular Jellyfin session token (headers or `api_key` query param), a per-item signed stream
/// ticket passed in `?tag=…` (issued in `PlaybackInfo` as `MediaSource.ETag` for Android TV /
/// Wholphin ExoPlayer), or a `PlaySessionId` from `PlaybackInfo` that names this item or one of
/// its files (JellyCon in Kodi, `CAR-216`).
async fn authorize_video_stream(
    state: &AppState,
    id: &str,
    uri: &Uri,
    headers: &HeaderMap,
) -> ApiResult<User> {
    if let Some(token) = extract_jellyfin_token(headers, uri.query()) {
        return resolve_session_user(state, &token).await;
    }

    if let Some(tag) = query_value(uri, "tag") {
        let item_id = parse_id(id)?;
        return verify_stream_ticket(state, &tag, item_id).await;
    }

    // JellyCon (Kodi) sends only the `PlaySessionId` from `PlaybackInfo` (Jellyfin serves
    // video streams without sign-in). It must name this item or one of its files, and the
    // ticket behind it is checked like `tag` (expiry, sign-out everywhere).
    if let Some(session) =
        query_value(uri, "PlaySessionId").and_then(|raw| Uuid::parse_str(&raw).ok())
        && let Ok(requested) = parse_id(id)
        && let Some((item_id, ticket)) = state.play_sessions.ticket_for(session, requested)
    {
        return verify_stream_ticket(state, &ticket, item_id).await;
    }

    Err(ApiError::unauthorized("authentication required"))
}

/// `GET /Videos/{id}/stream[.{container}]?Static=true&MediaSourceId=…`
pub async fn video_stream(
    State(state): State<AppState>,
    AxumPath((id, file)): AxumPath<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let viewer = authorize_video_stream(&state, &id, &uri, &headers).await?;
    video_impl(&state, &id, &file, &uri, &headers, false, &viewer).await
}

/// `HEAD /Videos/{id}/stream[.{container}]`
pub async fn video_stream_head(
    State(state): State<AppState>,
    AxumPath((id, file)): AxumPath<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let viewer = authorize_video_stream(&state, &id, &uri, &headers).await?;
    video_impl(&state, &id, &file, &uri, &headers, true, &viewer).await
}

/// `GET|HEAD /Videos/{id}/hls/{file}` — pure-Rust CMAF/HLS remux (used for DV Profile 7 → 8.1
/// conversion on clients whose `DeviceProfile` excludes `DOVIWithEL`), authorized via either
/// Jellyfin session token or signed `?tag=…` stream ticket propagated through the playlists.
pub async fn video_hls(
    State(state): State<AppState>,
    AxumPath((id, file)): AxumPath<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let raw_query = carried_hls_query(&uri)?;
    let viewer = authorize_video_stream(&state, &id, &uri, &headers).await?;
    let target = stream_target(&state, &id, &uri).await?;
    // `dv=p81|cm29|hdr10|hdr10plus|dv2hdr10plus`, `dv_fix_l5=1`, `dv_cm29=1`, `night=1`, and `audio_track=N`
    // come from the `TranscodingUrl` of `PlaybackInfo` or an explicit request and are carried by
    // every playlist line below, so the whole playback stays in the same mode.
    let dv_param = query_value(&uri, "dv");
    let fix_l5 = is_truthy_query(query_value(&uri, "dv_fix_l5").as_deref());
    let cm29 = is_truthy_query(query_value(&uri, "dv_cm29").as_deref());
    let dts_core = is_truthy_query(query_value(&uri, "dts_core").as_deref());
    let dv_mode = DvHlsMode::from_query(dv_param.as_deref(), fix_l5, cm29);
    let night_mode = is_truthy_query(query_value(&uri, "night").as_deref());
    let audio_to_opus = night_mode || query_value(&uri, "audio").as_deref() == Some("opus");
    let audio_output_codec =
        AudioOutputCodec::from_query(query_value(&uri, "audio_codec").as_deref())
            .unwrap_or_default();
    let audio_track = query_value(&uri, "audio_track").and_then(|s| s.parse::<u32>().ok());
    let video_transcode =
        query_value(&uri, "video").is_some_and(|v| v.eq_ignore_ascii_case("h264"));
    let (session, file_id) = crate::routes::hls::resolve_or_open_session_with_file(
        &state,
        target,
        audio_to_opus,
        audio_output_codec,
        night_mode,
        audio_track,
        dv_mode,
        dts_core,
        video_transcode,
    )
    .await?;
    let suffix = raw_query.map(|q| format!("?{q}")).unwrap_or_default();
    let note = crate::streams::StreamNote::Media {
        user_id: viewer.id,
        user_name: viewer.username.clone(),
        item_id: None,
        file_id,
        kind: crate::streams::hls_request(
            &session,
            crate::streams::HlsOptionsNote {
                dv: crate::streams::dv_label(dv_mode),
                audio_track,
            },
            crate::routes::hls::parse_segment_index(&file).ok(),
        ),
    };

    let mut response = match file.as_str() {
        "master.m3u8" => {
            let playlist = session.build_master_playlist(&format!("media.m3u8{suffix}"));
            Ok(hls_playlist_response(playlist))
        }
        "media.m3u8" => {
            let raw = session.build_media_playlist(&format!("init.mp4{suffix}"), "");
            let playlist = if let Some(q) = raw_query {
                raw.lines()
                    .map(|line| {
                        let base = line.split_once('?').map_or(line, |(b, _)| b);
                        if !line.starts_with('#') && base.ends_with(".m4s") {
                            format!("{base}?{q}")
                        } else {
                            line.to_owned()
                        }
                    })
                    .fold(String::with_capacity(raw.len()), |mut out, line| {
                        out.push_str(&line);
                        out.push('\n');
                        out
                    })
            } else {
                raw
            };
            Ok(hls_playlist_response(playlist))
        }
        "init.mp4" => serve_hls_init_session(session)
            .await
            .map_err(crate::routes::hls::map_hls_error),
        segment => {
            let idx = crate::routes::hls::parse_segment_index(segment)?;
            serve_hls_segment_session(session, idx)
                .await
                .map_err(crate::routes::hls::map_hls_error)
        }
    }?;
    response.extensions_mut().insert(note);
    Ok(response)
}

/// Longest query string an HLS request may carry. The media playlist repeats the query on
/// every segment line (a long film has thousands), so an unbounded one would be multiplied
/// by the segment count in memory. Real queries (ticket, session, mode switches) stay far
/// below this.
const MAX_HLS_QUERY_BYTES: usize = 4 * 1024;

/// The query string the playlists repeat on each of their lines, refused when it is too long
/// to be repeated safely.
fn carried_hls_query(uri: &Uri) -> ApiResult<Option<&str>> {
    let query = uri.query().filter(|q| !q.is_empty());
    if query.is_some_and(|q| q.len() > MAX_HLS_QUERY_BYTES) {
        return Err(ApiError::bad_request("query string too long"));
    }
    Ok(query)
}

#[cfg(test)]
mod hls_query_tests {
    use super::*;

    #[test]
    fn the_h264_output_size_bounds_an_anamorphic_dvd() {
        // A PAL DVD (720x576, SAR 64:45) comes out 1024x576 on a 720p budget and 854x480 on
        // 480p (`video_transcode_e2e.rs`): the bound must never be smaller.
        let dvd = caramel_core::MediaTrack {
            id: Uuid::nil(),
            media_file_id: Uuid::nil(),
            stream_index: 0,
            kind: TrackKind::Video,
            codec: "mpeg2video".to_owned(),
            language: None,
            title: None,
            is_default: true,
            is_forced: false,
            width: Some(720),
            height: Some(576),
            hdr_format: None,
            dv_profile: None,
            channels: None,
            bitrate_bps: None,
            atmos: false,
            external_path: None,
        };
        let (width, height) = h264_output_size(&dvd);
        let (real_width, real_height) = caramel_streamer::remux::video_transcode::output_size(
            &caramel_streamer::remux::video_transcode::SourcePicture {
                width: 720,
                height: 576,
                bit_depth: 8,
                sar: (64, 45),
                interlaced: true,
            },
            crate::routes::hls::video_transcode_target().max_height,
        );
        assert!(width >= real_width, "{width} < {real_width}");
        assert_eq!(height, real_height);
    }

    #[test]
    fn the_h264_output_bound_follows_the_video_chip_box() {
        use caramel_streamer::remux::video_transcode::{SourcePicture, output_size};
        let hevc_1080 = SourcePicture {
            width: 1920,
            height: 1080,
            bit_depth: 10,
            sar: (1, 1),
            interlaced: false,
        };
        // The chip encodes a 1080p source in its 1080 box: the bound must cover it.
        assert_eq!(output_bound(Some(1080), 720, Some(1080)), (1920, 1080));
        assert_eq!(output_size(&hevc_1080, 1080), (1920, 1080));
        // Software encoding keeps the 720p budget.
        assert_eq!(output_bound(Some(1080), 720, None), (1280, 720));
        assert_eq!(output_size(&hevc_1080, 720), (1280, 720));
        // A box set below the budget never shrinks it, and an unknown height takes the box.
        assert_eq!(output_bound(Some(1080), 720, Some(480)), (1280, 720));
        assert_eq!(output_bound(None, 480, None), (854, 480));
    }

    #[test]
    fn a_normal_query_is_carried_and_a_padded_one_is_refused() {
        let normal: Uri = "/Videos/1/hls/media.m3u8?tag=abc&dv=p81".parse().unwrap();
        assert_eq!(carried_hls_query(&normal).unwrap(), Some("tag=abc&dv=p81"));

        let bare: Uri = "/Videos/1/hls/media.m3u8".parse().unwrap();
        assert_eq!(carried_hls_query(&bare).unwrap(), None);

        let padding = "x".repeat(MAX_HLS_QUERY_BYTES);
        let padded: Uri = format!("/Videos/1/hls/media.m3u8?tag=abc&pad={padding}")
            .parse()
            .unwrap();
        assert!(carried_hls_query(&padded).is_err());
    }
}

fn hls_playlist_response(playlist: String) -> Response {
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

/// `GET /Videos/{id}/{source}/Subtitles/{index}/Stream.{format}` — a subtitle file next to the
/// video (CAR-210), as `srt`/`subrip` or `vtt`/`webvtt`, re-encoded in UTF-8.
pub async fn subtitle_stream(
    State(state): State<AppState>,
    AxumPath((id, source, index, file)): AxumPath<(String, String, String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    subtitle_impl(&state, &id, &source, &index, &file, &uri, &headers).await
}

/// `GET /Videos/{id}/{source}/Subtitles/{index}/{startPositionTicks}/Stream.{format}`: the
/// same file. Jellyfin 12.4 serves an external file whole whatever the start (checked).
pub async fn subtitle_stream_at(
    State(state): State<AppState>,
    AxumPath((id, source, index, _ticks, file)): AxumPath<(String, String, String, String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    subtitle_impl(&state, &id, &source, &index, &file, &uri, &headers).await
}

/// Subtitle formats an external file is served in (the path is already lowercased).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubtitleFormat {
    Srt,
    Vtt,
}

impl SubtitleFormat {
    fn from_file_name(file: &str) -> Option<Self> {
        match file.strip_prefix("stream.")? {
            "srt" | "subrip" => Some(Self::Srt),
            "vtt" | "webvtt" => Some(Self::Vtt),
            _ => None,
        }
    }

    fn content_type(self) -> &'static str {
        match self {
            Self::Srt => "application/x-subrip",
            Self::Vtt => "text/vtt",
        }
    }
}

fn subtitle_timestamp(ms: u64, separator: char) -> String {
    format!(
        "{:02}:{:02}:{:02}{separator}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// Writes `cues` as an SRT or WebVTT file. A blank line inside a cue would end it early in
/// both formats, so blank lines are dropped.
fn write_subtitle_file(cues: &[caramel_streamer::SubtitleCue], format: SubtitleFormat) -> String {
    let mut out = String::new();
    if format == SubtitleFormat::Vtt {
        out.push_str("WEBVTT\n\n");
    }
    let separator = if format == SubtitleFormat::Srt {
        ','
    } else {
        '.'
    };
    for (n, cue) in cues.iter().enumerate() {
        if format == SubtitleFormat::Srt {
            out.push_str(&format!("{}\n", n + 1));
        }
        out.push_str(&format!(
            "{} --> {}\n",
            subtitle_timestamp(cue.start_ms, separator),
            subtitle_timestamp(cue.end_ms, separator)
        ));
        for line in cue.text.lines().filter(|l| !l.trim().is_empty()) {
            let line = line.trim_end_matches('\r');
            if format == SubtitleFormat::Srt {
                // Cue text is stored escaped for HTML and WebVTT (`&amp;`, `&lt;`, `&gt;`);
                // SRT has no character references, so players would show them as written.
                out.push_str(&caramel_streamer::cue_text_without_references(line));
            } else {
                out.push_str(line);
            }
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

async fn subtitle_impl(
    state: &AppState,
    id: &str,
    source: &str,
    index: &str,
    file: &str,
    uri: &Uri,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    authorize_video_stream(state, id, uri, headers).await?;
    let not_found = || ApiError::not_found("subtitle not found");
    let format = SubtitleFormat::from_file_name(file).ok_or_else(not_found)?;
    let item_id = parse_id(id)?;
    let source_id = parse_id(source)?;
    let index: i32 = index.parse().map_err(|_| not_found())?;
    let (files, tracks) = load_media(state, item_id).await?;
    // Apps may build the link with the item id as `mediaSourceId`, like Jellyfin's single
    // version items: that is the version `PlaybackInfo` lists first.
    let media_file = files
        .iter()
        .find(|f| f.id == source_id)
        .or_else(|| {
            (source_id == item_id)
                .then(|| order_files(&files, &tracks).into_iter().next())
                .flatten()
        })
        .ok_or_else(not_found)?;
    let external = tracks
        .iter()
        .find(|t| {
            t.media_file_id == media_file.id
                && t.kind == TrackKind::Subtitle
                && t.stream_index == index
        })
        .and_then(|t| t.external_path.clone())
        .ok_or_else(not_found)?;
    let item = state
        .db
        .get_media_item(item_id)
        .await?
        .ok_or_else(not_found)?;
    let library = state
        .db
        .get_library(item.library_id)
        .await?
        .ok_or_else(not_found)?;
    // Path checks (canonicalize, metadata) and the read both touch the disk: a sleeping NAS
    // must block a blocking-pool thread, never a Tokio worker.
    let root = library.root_path;
    let cues = tokio::task::spawn_blocking(move || {
        let path = caramel_streamer::resolve_safe_media_path(
            std::path::Path::new(&root),
            std::path::Path::new(&external),
        )?;
        caramel_streamer::read_external_subtitle_cues(&path, 0, u64::MAX)
    })
    .await
    .map_err(|err| ApiError::internal(format!("subtitle task failed: {err}")))?
    .map_err(|_| not_found())?
    .ok_or_else(not_found)?;
    Ok((
        [(header::CONTENT_TYPE, format.content_type())],
        write_subtitle_file(&cues, format),
    )
        .into_response())
}

/// `GET /Items/{id}/Download` — the original file.
pub async fn download(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let target = direct_play_target(&state, &id, &uri).await?;
    serve_playback_target(target, &headers, false, true, None).await
}

/// `HEAD /Items/{id}/Download`
pub async fn download_head(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let target = direct_play_target(&state, &id, &uri).await?;
    serve_playback_target(target, &headers, true, true, None).await
}

/// Duration of a playable item in seconds (catalog runtime, else file duration).
async fn item_duration(state: &AppState, item: &MediaItem) -> ApiResult<i64> {
    if let Some(runtime) = item.runtime_seconds.filter(|r| *r > 0) {
        return Ok(runtime);
    }
    let files = state.db.list_media_files_for_item(item.id).await?;
    Ok(files
        .iter()
        .find_map(|f| f.duration_seconds)
        .map_or(0, |d| d.round() as i64))
}

/// What a progress report did, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Saved {
    /// Stored: position in seconds (0 once played) and whether the item is now played.
    Position { seconds: i64, played: bool },
    /// The item was already played and the report was near its start: left as is.
    KeptPlayed,
    /// A playback start at 0 did not erase the position stored for the item.
    KeptPosition,
    /// Nothing usable in the report (no item, no position, unknown or unplayable item).
    Ignored,
}

/// Which report a position comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Report {
    Start,
    Progress,
}

async fn save_position(
    state: &AppState,
    user_id: Uuid,
    body: &Value,
    report: Report,
) -> ApiResult<Saved> {
    let Some(item_id) = body_field(body, "ItemId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok())
    else {
        return Ok(Saved::Ignored);
    };
    let Some(ticks) = body_field(body, "PositionTicks").and_then(Value::as_i64) else {
        return Ok(Saved::Ignored);
    };
    let Some(item) = state.db.get_media_item(item_id).await? else {
        return Ok(Saved::Ignored);
    };
    if !matches!(item.kind, MediaKind::Movie | MediaKind::Episode) {
        return Ok(Saved::Ignored);
    }

    // Judge completion against the version being played: versions of one title can
    // have different lengths (theatrical vs extended cut).
    let source = body_field(body, "MediaSourceId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let source_duration = match source {
        Some(id) => state
            .db
            .get_media_file(id)
            .await?
            .filter(|f| f.media_item_id == item.id)
            .and_then(|f| f.duration_seconds)
            .map(|d| d.round() as i64)
            .filter(|d| *d > 0),
        None => None,
    };
    let duration = match source_duration {
        Some(d) => d,
        None => item_duration(state, &item).await?,
    };
    let mut position = (ticks / TICKS_PER_SECOND).max(0);
    let mut completed = false;
    let reported_zero = position == 0;
    if duration > 0 {
        let pct = position.saturating_mul(100) / duration;
        if pct >= PLAYED_PERCENT {
            completed = true;
            position = 0;
        } else if pct < MIN_RESUME_PERCENT {
            position = 0;
        }
    }
    // Keep an item marked played when a short re-watch is stopped near the start.
    if !completed
        && position == 0
        && state
            .db
            .get_watch_progress(user_id, item.id)
            .await?
            .is_some_and(|p| p.completed)
    {
        return Ok(Saved::KeptPlayed);
    }
    // Clients announce a playback at position 0 and only then seek to the resume
    // point: that announcement must not erase where the user was.
    if report == Report::Start && reported_zero && !completed {
        return Ok(Saved::KeptPosition);
    }

    state
        .db
        .upsert_watch_progress(&WatchProgress {
            user_id,
            media_item_id: item.id,
            position_seconds: position,
            duration_seconds: duration,
            completed,
            last_watched_at: Utc::now(),
        })
        .await?;
    Ok(Saved::Position {
        seconds: position,
        played: completed,
    })
}

/// Remember the audio and subtitle tracks a playback report names, for the next episodes
/// of the series (CAR-111). Only the start and the end of a playback are used: progress
/// reports come every few seconds and would write each time.
async fn remember_tracks(state: &AppState, user_id: Uuid, body: &Value) -> ApiResult<()> {
    let int = |name: &str| {
        body_field(body, name)
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
    };
    let audio_index = int("AudioStreamIndex");
    let subtitle_index = int("SubtitleStreamIndex");
    if audio_index.is_none() && subtitle_index.is_none() {
        return Ok(());
    }
    let Some(item_id) = body_field(body, "ItemId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok())
    else {
        return Ok(());
    };
    let Some(item) = state.db.get_media_item(item_id).await? else {
        return Ok(());
    };
    if item.kind != MediaKind::Episode {
        return Ok(());
    }
    let (files, tracks) = load_media(state, item.id).await?;
    let source = body_field(body, "MediaSourceId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let Some(file) = source
        .and_then(|id| files.iter().find(|f| f.id == id))
        .or_else(|| crate::playback::preferred_playback_file(&files, &tracks))
    else {
        return Ok(());
    };
    let find = |kind: TrackKind, index: i32| {
        tracks
            .iter()
            .find(|t| t.media_file_id == file.id && t.kind == kind && t.stream_index == index)
    };
    // A Night Mode track (index + 1000) stands for its real track.
    let audio = audio_index
        .map(|i| {
            if i >= NIGHT_MODE_STREAM_INDEX_OFFSET {
                i - NIGHT_MODE_STREAM_INDEX_OFFSET
            } else {
                i
            }
        })
        .and_then(|i| find(TrackKind::Audio, i));
    let subtitle = match subtitle_index {
        None => None,
        // Apps send -1 whenever nothing shows, also when there was nothing to pick: only
        // count it as "subtitles off" when the episode offered a full subtitle track in the
        // remembered language (or any, when none is remembered), and told the app about it.
        Some(i) if i < 0 => {
            let remembered = crate::track_prefs::prefs_for(state, user_id, &item)
                .await?
                .and_then(|p| p.subtitle_language);
            let offered = tracks.iter().any(|t| {
                t.media_file_id == file.id
                    && t.kind == TrackKind::Subtitle
                    && !t.is_forced
                    && has_own_stream(t)
                    && remembered.as_deref().is_none_or(|lang| {
                        t.language
                            .as_deref()
                            .is_some_and(|l| crate::track_prefs::same_language(l, lang))
                    })
            });
            offered.then_some(None)
        }
        Some(i) => find(TrackKind::Subtitle, i).map(Some),
    };
    crate::track_prefs::remember(state, user_id, &item, audio, subtitle).await
}

/// A `204 No Content` answer to a playback report, telling Settings › Active Streams where
/// the player is (`CAR-114`).
fn reported(user: &User, body: &Value, ended: bool) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    let item_id = body_field(body, "ItemId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok());
    if let Some(item_id) = item_id {
        let ticks = body_field(body, "PositionTicks")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a film position in ticks fits an f64"
        )]
        let position_secs = ticks.max(0) as f64 / 10_000_000.0;
        response
            .extensions_mut()
            .insert(crate::streams::StreamNote::Position {
                user_id: user.id,
                user_name: user.username.clone(),
                item_id,
                position_secs,
                paused: body_field(body, "IsPaused")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                buffered_ahead_secs: None,
                subtitle: body_field(body, "SubtitleStreamIndex")
                    .and_then(Value::as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                    .map(crate::streams::SubtitleShown::from_jellyfin_index),
                ended,
            });
    }
    response
}

/// `POST /Sessions/Playing` — a playback starts.
pub async fn playing_started(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    body: Bytes,
) -> ApiResult<Response> {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    save_position(&state, user.id, &body, Report::Start).await?;
    if let Err(err) = remember_tracks(&state, user.id, &body).await {
        tracing::debug!(error = ?err, "could not remember the tracks of a playback");
    }
    Ok(reported(&user, &body, false))
}

/// Shortest time between two saved progress reports of one person for one title.
///
/// Jellyfin apps report every 10 s or so, but Wholphin was seen sending up to 16 reports a
/// second while buffering: each one was a database write, which on a small NAS slowed the
/// film down and ended in "database is locked". Start and stop are always saved.
const PROGRESS_SAVE_INTERVAL: Duration = Duration::from_secs(5);

/// Last saved progress report per (person, title), to apply [`PROGRESS_SAVE_INTERVAL`].
fn progress_save_due(user_id: Uuid, item_id: Uuid, now: Instant) -> bool {
    static LAST: OnceLock<Mutex<HashMap<(Uuid, Uuid), Instant>>> = OnceLock::new();
    let mut last = LAST
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let due = last.get(&(user_id, item_id)).is_none_or(|at| {
        now.checked_duration_since(*at).unwrap_or_default() >= PROGRESS_SAVE_INTERVAL
    });
    if due {
        // Forget titles nobody reported on for a while, so the map stays small.
        last.retain(|_, at| {
            now.checked_duration_since(*at).unwrap_or_default() < PROGRESS_SAVE_INTERVAL * 12
        });
        last.insert((user_id, item_id), now);
    }
    due
}

/// `POST /Sessions/Playing/Progress`
pub async fn playing(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    body: Bytes,
) -> ApiResult<Response> {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let item_id = body_field(&body, "ItemId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok());
    if item_id.is_none_or(|item| progress_save_due(user.id, item, Instant::now())) {
        save_position(&state, user.id, &body, Report::Progress).await?;
    }
    Ok(reported(&user, &body, false))
}

/// `POST /Sessions/Playing/Stopped` — saves the position and writes what was done with
/// it to the log, so "why is it not in Continue watching" can be answered from the log.
pub async fn playing_stopped(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    body: Bytes,
) -> ApiResult<Response> {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let saved = save_position(&state, user.id, &body, Report::Progress).await?;
    if let Err(err) = remember_tracks(&state, user.id, &body).await {
        tracing::debug!(error = ?err, "could not remember the tracks of a playback");
    }
    // Only a parsed id reaches the log, never the raw string of the request.
    let item = body_field(&body, "ItemId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok())
        .map_or_else(|| "invalid".to_owned(), jf_id);
    tracing::info!(%item, user = %jf_id(user.id), result = ?saved, "playback stopped");
    Ok(reported(&user, &body, true))
}

/// Mark an item (or every episode of a series / season) played or unplayed.
async fn set_played(
    state: &AppState,
    user_id: Uuid,
    raw_id: &str,
    played: bool,
) -> ApiResult<Json<UserItemDataDto>> {
    let id = parse_id(raw_id)?;
    let item = state
        .db
        .get_media_item(id)
        .await?
        .ok_or_else(|| ApiError::not_found("item not found"))?;

    let mut targets = Vec::new();
    match item.kind {
        MediaKind::Movie | MediaKind::Episode => targets.push(item.clone()),
        MediaKind::Season => targets.extend(state.db.list_child_media_items(item.id).await?),
        MediaKind::Series => {
            for season in state.db.list_child_media_items(item.id).await? {
                if season.kind == MediaKind::Episode {
                    targets.push(season);
                } else {
                    targets.extend(state.db.list_child_media_items(season.id).await?);
                }
            }
        }
    }

    let now = Utc::now();
    for target in targets.iter().filter(|t| t.kind != MediaKind::Season) {
        let duration = item_duration(state, target).await?;
        state
            .db
            .upsert_watch_progress(&WatchProgress {
                user_id,
                media_item_id: target.id,
                position_seconds: 0,
                duration_seconds: duration,
                completed: played,
                last_watched_at: now,
            })
            .await?;
    }

    let progress = state.db.get_watch_progress(user_id, item.id).await?;
    let mut data = UserItemDataDto::from_progress(item.id, progress.as_ref());
    data.played = played;
    data.play_count = i32::from(played);
    if matches!(item.kind, MediaKind::Series | MediaKind::Season) {
        let episodes = targets
            .iter()
            .filter(|t| t.kind == MediaKind::Episode)
            .count();
        data.unplayed_item_count = Some(if played {
            0
        } else {
            i32::try_from(episodes).unwrap_or(i32::MAX)
        });
        // Jellyfin 12 also sends the share of episodes watched (checked on 12.4).
        data.played_percentage = Some(if played && episodes > 0 { 100.0 } else { 0.0 });
    }
    Ok(Json(data))
}

/// `POST /UserPlayedItems/{id}`
pub async fn mark_played(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<UserItemDataDto>> {
    set_played(&state, user.id, &id, true).await
}

/// `DELETE /UserPlayedItems/{id}`
pub async fn mark_unplayed(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<UserItemDataDto>> {
    set_played(&state, user.id, &id, false).await
}

/// `POST /Users/{userId}/PlayedItems/{id}`
pub async fn user_mark_played(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath((_user_id, id)): AxumPath<(String, String)>,
) -> ApiResult<Json<UserItemDataDto>> {
    set_played(&state, user.id, &id, true).await
}

/// `DELETE /Users/{userId}/PlayedItems/{id}`
pub async fn user_mark_unplayed(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath((_user_id, id)): AxumPath<(String, String)>,
) -> ApiResult<Json<UserItemDataDto>> {
    set_played(&state, user.id, &id, false).await
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn progress_is_saved_at_most_every_interval_per_title() {
        let (user, film, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let t0 = Instant::now();
        assert!(progress_save_due(user, film, t0));
        // A burst of reports while buffering: only the first is written.
        for ms in [50, 250, 1_000, 4_900] {
            assert!(!progress_save_due(
                user,
                film,
                t0 + Duration::from_millis(ms)
            ));
        }
        // Another title, or another person, is not held back.
        assert!(progress_save_due(
            user,
            other,
            t0 + Duration::from_millis(60)
        ));
        assert!(progress_save_due(
            Uuid::new_v4(),
            film,
            t0 + Duration::from_millis(70)
        ));
        assert!(progress_save_due(user, film, t0 + PROGRESS_SAVE_INTERVAL));
    }
}
