//! Settings › Active Streams (`CAR-114`): who is watching what right now, how it is sent,
//! whether the server keeps up, the log and the measures of one stream, and Stop.
//!
//! Everything here lives in memory ([`crate::streams::ActiveStreams`]) and never leaves the
//! server: the page only shows it to the server's admins.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use caramel_core::{HdrFormat, MediaFile, MediaItem, MediaKind, MediaTrack, TrackKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::{AdminUser, AuthUser};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::streams::{StreamEvent, StreamNote, StreamSample, StreamSnapshot, SubtitleShown};

/// A stream with what the page shows about its film.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamDto {
    #[serde(flatten)]
    pub stream: StreamSnapshot,
    pub title: String,
    /// `S1 · E3 · Episode title` for an episode.
    pub subtitle: Option<String>,
    pub poster_url: Option<String>,
    pub duration_secs: Option<f64>,
    pub avatar_color: &'static str,
    pub source: SourceDto,
}

/// The film's own tracks, as stored by the scan.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceDto {
    /// `HEVC · 4K · Dolby Vision 7`.
    pub video: Option<String>,
    /// `TrueHD 7.1 · Atmos · English`.
    pub audio: Option<String>,
    /// Number of subtitle tracks in the file (which one shows is up to the player).
    pub subtitle_tracks: usize,
    /// The subtitle track the player says it shows (`Off` for none), `None` when it
    /// never said.
    pub subtitle: Option<String>,
    /// Average bitrate of the file, in megabits per second.
    pub file_bitrate_mbps: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamsDto {
    pub streams: Vec<StreamDto>,
    pub streams_per_account: u32,
}

/// `GET /api/v1/streams` (admin).
pub async fn list(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> ApiResult<Json<StreamsDto>> {
    let snapshots = state.streams.snapshot();
    let mut streams = Vec::with_capacity(snapshots.len());
    for snapshot in snapshots {
        streams.push(describe(&state, snapshot).await?);
    }
    Ok(Json(StreamsDto {
        streams,
        streams_per_account: state.streams.limit_per_account(),
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogsDto {
    pub stream: StreamDto,
    pub events: Vec<StreamEvent>,
}

/// `GET /api/v1/streams/{id}/logs` (admin): the log of this stream only.
pub async fn logs(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<LogsDto>> {
    let (snapshot, _) = state.streams.samples(id).ok_or_else(gone)?;
    let events = state.streams.events(id).ok_or_else(gone)?;
    Ok(Json(LogsDto {
        stream: describe(&state, snapshot).await?,
        events,
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphDto {
    pub stream: StreamDto,
    /// One point every 5 s at most, from the start of the stream.
    pub samples: Vec<StreamSample>,
    /// Events, so a copied table can say what happened at each point.
    pub events: Vec<StreamEvent>,
    pub server: ServerDto,
}

/// The server line of the copied report.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerDto {
    pub version: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
    /// Other films playing now.
    pub other_streams: usize,
}

/// `GET /api/v1/streams/{id}/graph` (admin): the measures of the whole session.
pub async fn graph(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<GraphDto>> {
    let (snapshot, samples) = state.streams.samples(id).ok_or_else(gone)?;
    let events = state.streams.events(id).unwrap_or_default();
    let server = ServerDto {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        other_streams: state.streams.snapshot().len().saturating_sub(1),
    };
    Ok(Json(GraphDto {
        stream: describe(&state, snapshot).await?,
        samples,
        events,
        server,
    }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopRequest {
    #[serde(default)]
    pub message: Option<String>,
}

/// `POST /api/v1/streams/{id}/stop` (admin): stops the stream for 10 minutes, with an
/// optional message shown by the Caramel web player.
pub async fn stop(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Path(id): Path<Uuid>,
    body: Option<Json<StopRequest>>,
) -> ApiResult<StatusCode> {
    // Trimmed and cut to `MAX_STOP_MESSAGE_CHARS` by `ActiveStreams::stop`.
    let message = body.and_then(|Json(b)| b.message);
    if !state.streams.stop(id, message) {
        return Err(gone());
    }
    tracing::info!(stream = %id, by = %admin.username, "stream stopped by an admin");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartbeatRequest {
    pub media_id: Uuid,
    pub position_seconds: f64,
    #[serde(default)]
    pub buffered_ahead_seconds: Option<f64>,
    #[serde(default)]
    pub paused: bool,
    /// Subtitle track shown: its id, or an empty string for none. Absent: not said.
    #[serde(default)]
    pub subtitle_track_id: Option<String>,
    #[serde(default)]
    pub ended: bool,
}

/// `POST /api/v1/streams/heartbeat` (any signed-in user): the web player says where it is
/// every few seconds. A stopped stream answers `403` with code `stream_stopped` and the
/// admin's message (set by [`crate::streams::observe`]).
pub async fn heartbeat(AuthUser(user): AuthUser, Json(body): Json<HeartbeatRequest>) -> Response {
    let finite = |v: f64| v.is_finite().then_some(v.max(0.0));
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.extensions_mut().insert(StreamNote::Position {
        user_id: user.id,
        user_name: user.username,
        item_id: body.media_id,
        position_secs: finite(body.position_seconds).unwrap_or(0.0),
        paused: body.paused,
        buffered_ahead_secs: body.buffered_ahead_seconds.and_then(finite),
        subtitle: body
            .subtitle_track_id
            .as_deref()
            .and_then(|id| match id.trim() {
                "" => Some(SubtitleShown::Off),
                id => Uuid::parse_str(id).ok().map(SubtitleShown::Track),
            }),
        ended: body.ended,
    });
    response
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamSettingsDto {
    /// Streams one account may watch at once (0 = no limit).
    pub streams_per_account: u32,
}

/// Highest « streams at once, per account » the page offers.
const MAX_STREAMS_PER_ACCOUNT: u32 = 20;

/// `GET /api/v1/settings/streams` (admin).
pub async fn get_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> Json<StreamSettingsDto> {
    Json(StreamSettingsDto {
        streams_per_account: state.streams.limit_per_account(),
    })
}

/// `PUT /api/v1/settings/streams` (admin).
pub async fn put_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Json(body): Json<StreamSettingsDto>,
) -> ApiResult<Json<StreamSettingsDto>> {
    if body.streams_per_account > MAX_STREAMS_PER_ACCOUNT {
        return Err(ApiError::bad_request(format!(
            "streams per account must be between 0 (no limit) and {MAX_STREAMS_PER_ACCOUNT}"
        )));
    }
    state
        .streams
        .set_limit_per_account(&state.data_dir, body.streams_per_account)
        .map_err(|err| ApiError::internal(format!("could not save the stream limit: {err}")))?;
    Ok(Json(body))
}

fn gone() -> ApiError {
    ApiError::not_found("this stream has ended")
}

/// Adds the film's title, poster and tracks to a stream.
async fn describe(state: &AppState, stream: StreamSnapshot) -> ApiResult<StreamDto> {
    let item = state.db.get_media_item(stream.item_id).await?;
    let (title, subtitle, poster_path, runtime) = match &item {
        Some(item) => titles(state, item).await?,
        None => ("Unknown title".to_owned(), None, None, None),
    };
    let file_id = match stream.file_id {
        Some(id) => Some(id),
        None => match &item {
            Some(item) => {
                let files = state.db.list_media_files_for_item(item.id).await?;
                files.first().map(|f| f.id)
            }
            None => None,
        },
    };
    let (source, file_duration) = match file_id {
        Some(id) => {
            let tracks = state.db.list_media_tracks(id).await?;
            let file = state.db.get_media_file(id).await?;
            let mut source = source_of(&tracks, stream.delivery.audio_track, stream.subtitle);
            source.file_bitrate_mbps = file.as_ref().and_then(file_bitrate_mbps);
            (source, file.and_then(|f| f.duration_seconds))
        }
        None => (SourceDto::default(), None),
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "a runtime in seconds fits an f64"
    )]
    let duration_secs = file_duration.or_else(|| runtime.map(|r| r as f64));
    Ok(StreamDto {
        avatar_color: crate::avatar::avatar_color(&stream.user_name),
        title,
        subtitle,
        poster_url: poster_path
            .as_deref()
            .and_then(crate::metadata::normalize_artwork_url),
        duration_secs,
        source,
        stream,
    })
}

/// Title, subtitle, poster and runtime; an episode borrows its series' name and poster.
async fn titles(
    state: &AppState,
    item: &MediaItem,
) -> ApiResult<(String, Option<String>, Option<String>, Option<i64>)> {
    if item.kind != MediaKind::Episode {
        return Ok((
            item.title.clone(),
            None,
            item.poster_path.clone(),
            item.runtime_seconds,
        ));
    }
    // Episode → season → series.
    let mut series: Option<MediaItem> = None;
    let mut parent = item.parent_id;
    for _ in 0..2 {
        let Some(id) = parent else { break };
        let Some(found) = state.db.get_media_item(id).await? else {
            break;
        };
        parent = found.parent_id;
        let is_series = found.kind == MediaKind::Series;
        series = Some(found);
        if is_series {
            break;
        }
    }
    let numbers = match (item.season_number, item.episode_number) {
        (Some(s), Some(e)) => Some(format!("S{s} · E{e}")),
        (None, Some(e)) => Some(format!("E{e}")),
        _ => None,
    };
    let subtitle = match numbers {
        Some(n) => Some(format!("{n} · {}", item.title)),
        None => Some(item.title.clone()),
    };
    let poster = series
        .as_ref()
        .and_then(|s| s.poster_path.clone())
        .or_else(|| item.poster_path.clone());
    let title = series.map_or_else(|| item.title.clone(), |s| s.title);
    Ok((title, subtitle, poster, item.runtime_seconds))
}

/// `HEVC · 4K · Dolby Vision 7` and `TrueHD 7.1 · Atmos · English`.
/// Average bitrate of a file: the one the scan read, else its size over its length.
fn file_bitrate_mbps(file: &MediaFile) -> Option<f64> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a file size or bitrate fits an f64 well enough for a rate shown to one decimal"
    )]
    let bits_per_sec = file
        .bitrate_bps
        .filter(|b| *b > 0)
        .map(|b| b as f64)
        .or_else(|| {
            let secs = file.duration_seconds.filter(|d| *d > 0.0)?;
            (file.size_bytes > 0).then_some(file.size_bytes as f64 * 8.0 / secs)
        })?;
    Some(bits_per_sec / 1_000_000.0)
}

/// `English · SRT · forced · Director's commentary`, or `Off`.
fn subtitle_label(tracks: &[MediaTrack], shown: SubtitleShown) -> Option<String> {
    let mut subtitles = tracks.iter().filter(|t| t.kind == TrackKind::Subtitle);
    let track = match shown {
        SubtitleShown::Off => return Some("Off".to_owned()),
        SubtitleShown::Index(index) => subtitles.find(|t| t.stream_index == index),
        SubtitleShown::Track(id) => subtitles.find(|t| t.id == id),
    }?;
    let mut parts = Vec::new();
    if let Some(lang) = track.language.as_deref().filter(|l| !l.is_empty()) {
        parts.push(lang.to_owned());
    }
    parts.push(subtitle_codec_name(&track.codec));
    if track.is_forced {
        parts.push("forced".to_owned());
    }
    if let Some(title) = track
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        parts.push(title.to_owned());
    }
    Some(parts.join(" · "))
}

fn subtitle_codec_name(codec: &str) -> String {
    match codec.to_ascii_lowercase().as_str() {
        "subrip" | "srt" => "SRT".to_owned(),
        "ass" | "ssa" => "ASS".to_owned(),
        "hdmv_pgs_subtitle" | "pgs" | "pgssub" => "PGS".to_owned(),
        "dvd_subtitle" | "vobsub" => "VobSub".to_owned(),
        "dvb_subtitle" => "DVB".to_owned(),
        "dvb_teletext" => "Teletext".to_owned(),
        "webvtt" | "vtt" => "WebVTT".to_owned(),
        "mov_text" | "tx3g" => "Timed text".to_owned(),
        other => other.to_ascii_uppercase(),
    }
}

fn source_of(
    tracks: &[MediaTrack],
    audio_track: Option<u32>,
    subtitle: Option<SubtitleShown>,
) -> SourceDto {
    let video = tracks.iter().find(|t| t.kind == TrackKind::Video).map(|t| {
        let mut parts = vec![codec_name(&t.codec)];
        if let Some(height) = t.height {
            parts.push(resolution(height).to_owned());
        }
        match (t.dv_profile, t.hdr_format) {
            (Some(p), _) => parts.push(format!("Dolby Vision {p}")),
            (None, Some(HdrFormat::Hdr10Plus)) => parts.push("HDR10+".to_owned()),
            (None, Some(HdrFormat::Hdr10)) => parts.push("HDR10".to_owned()),
            (None, Some(HdrFormat::Hlg)) => parts.push("HLG".to_owned()),
            _ => {}
        }
        parts.join(" · ")
    });
    let audios: Vec<&MediaTrack> = tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .collect();
    let audio = audio_track
        .and_then(|index| {
            audios
                .iter()
                .find(|t| u32::try_from(t.stream_index).ok() == Some(index))
        })
        .or_else(|| audios.iter().find(|t| t.is_default))
        .or_else(|| audios.first())
        .map(|t| {
            let mut parts = vec![codec_name(&t.codec)];
            if let Some(ch) = t.channels {
                parts.push(channels(ch));
            }
            if t.atmos {
                parts.push("Atmos".to_owned());
            }
            if let Some(lang) = t.language.as_deref().filter(|l| !l.is_empty()) {
                parts.push(lang.to_owned());
            }
            parts.join(" · ")
        });
    SourceDto {
        video,
        audio,
        subtitle_tracks: tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .count(),
        subtitle: subtitle.and_then(|shown| subtitle_label(tracks, shown)),
        file_bitrate_mbps: None,
    }
}

fn codec_name(codec: &str) -> String {
    match codec.to_ascii_lowercase().as_str() {
        "hevc" | "h265" => "HEVC".to_owned(),
        "h264" | "avc" => "H.264".to_owned(),
        "av1" => "AV1".to_owned(),
        "vp9" => "VP9".to_owned(),
        "truehd" => "TrueHD".to_owned(),
        "eac3" | "e-ac-3" => "E-AC-3".to_owned(),
        "ac3" | "ac-3" => "AC-3".to_owned(),
        "dts" => "DTS".to_owned(),
        "aac" | "aac_latm" => "AAC".to_owned(),
        "pcm_bluray" => "LPCM".to_owned(),
        "flac" => "FLAC".to_owned(),
        "opus" => "Opus".to_owned(),
        "prores" => "ProRes".to_owned(),
        pcm if crate::dto::is_pcm_name(pcm) => "PCM".to_owned(),
        other => other.to_ascii_uppercase(),
    }
}

fn resolution(height: i32) -> &'static str {
    match height {
        h if h >= 1600 => "4K",
        h if h >= 1000 => "1080p",
        h if h >= 700 => "720p",
        _ => "SD",
    }
}

fn channels(count: i32) -> String {
    match count {
        1 => "Mono".to_owned(),
        2 => "Stereo".to_owned(),
        6 => "5.1".to_owned(),
        8 => "7.1".to_owned(),
        n => format!("{n} ch"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(kind: TrackKind, codec: &str, index: i32) -> MediaTrack {
        MediaTrack {
            id: Uuid::new_v4(),
            media_file_id: Uuid::nil(),
            stream_index: index,
            kind,
            codec: codec.to_owned(),
            language: None,
            title: None,
            is_default: false,
            is_forced: false,
            width: None,
            height: None,
            hdr_format: None,
            dv_profile: None,
            channels: None,
            bitrate_bps: None,
            atmos: false,
            external_path: None,
        }
    }

    #[test]
    fn source_names_the_tracks_the_viewer_gets() {
        let mut video = track(TrackKind::Video, "hevc", 0);
        video.height = Some(2160);
        video.dv_profile = Some(7);
        let mut truehd = track(TrackKind::Audio, "truehd", 1);
        truehd.channels = Some(8);
        truehd.atmos = true;
        truehd.language = Some("eng".to_owned());
        truehd.is_default = true;
        let mut ac3 = track(TrackKind::Audio, "ac3", 2);
        ac3.channels = Some(6);
        let sub = track(TrackKind::Subtitle, "subrip", 3);
        let tracks = vec![video, truehd, ac3, sub];

        let source = source_of(&tracks, None, None);
        assert_eq!(source.video.as_deref(), Some("HEVC · 4K · Dolby Vision 7"));
        assert_eq!(source.audio.as_deref(), Some("TrueHD · 7.1 · Atmos · eng"));
        assert_eq!(source.subtitle_tracks, 1);

        let chosen = source_of(&tracks, Some(2), None);
        assert_eq!(chosen.audio.as_deref(), Some("AC-3 · 5.1"));
        assert_eq!(chosen.subtitle, None);
    }

    #[test]
    fn names_the_subtitle_track_the_player_shows() {
        let mut french = track(TrackKind::Subtitle, "hdmv_pgs_subtitle", 4);
        french.language = Some("fre".to_owned());
        french.is_forced = true;
        french.title = Some(" Forced ".to_owned());
        let french_id = french.id;
        let tracks = vec![track(TrackKind::Subtitle, "subrip", 3), french];
        let shown = |s| source_of(&tracks, None, Some(s)).subtitle;
        assert_eq!(shown(SubtitleShown::Index(3)).as_deref(), Some("SRT"));
        assert_eq!(
            shown(SubtitleShown::Index(4)).as_deref(),
            Some("fre · PGS · forced · Forced")
        );
        assert_eq!(
            shown(SubtitleShown::Track(french_id)).as_deref(),
            Some("fre · PGS · forced · Forced")
        );
        assert_eq!(shown(SubtitleShown::Off).as_deref(), Some("Off"));
        // An index the file does not have (an app counting its own way): say nothing.
        assert_eq!(shown(SubtitleShown::Index(9)), None);
    }

    #[test]
    fn file_bitrate_comes_from_the_scan_or_the_size() {
        let mut file = MediaFile {
            id: Uuid::nil(),
            media_item_id: Uuid::nil(),
            path: "/films/hail-mary.mkv".to_owned(),
            size_bytes: 75_000_000_000,
            container: "matroska".to_owned(),
            duration_seconds: Some(10_000.0),
            bitrate_bps: Some(62_400_000),
            modified_at: chrono::Utc::now(),
            created_at: chrono::Utc::now(),
        };
        assert_eq!(file_bitrate_mbps(&file), Some(62.4));
        file.bitrate_bps = None;
        assert_eq!(file_bitrate_mbps(&file), Some(60.0));
        file.duration_seconds = None;
        assert_eq!(file_bitrate_mbps(&file), None);
    }
}
