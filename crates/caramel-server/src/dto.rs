//! API response DTOs aligned with both REST v0.1 and the embedded `web/` UI (`web/src/api/types.ts`).

use caramel_core::{
    Collection, CreditRole, HdrFormat, Library, LibraryKind, MediaFile, MediaItem, MediaKind,
    MediaTrack, PersonCredit, TrackKind, User, UserRole, WatchProgress,
};
use caramel_scanner::ScanReport;
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

/// Format uptime in a compact human-readable string (e.g. `"2h 14m"` or `"42s"`).
#[must_use]
pub fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let secs = seconds % 60;

    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m {secs}s")
    } else {
        format!("{secs}s")
    }
}

/// Convert `LibraryKind` to the frontend's `"movie" | "show"` string.
#[must_use]
pub const fn library_kind_to_web_type(kind: LibraryKind) -> &'static str {
    match kind {
        LibraryKind::Movies => "movie",
        LibraryKind::Shows => "show",
    }
}

/// Parse a flexible library kind string (`"movie" | "movies" | "show" | "shows" | "series"`).
pub fn parse_library_kind(raw: &str) -> Option<LibraryKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "movie" | "movies" => Some(LibraryKind::Movies),
        "show" | "shows" | "series" | "tv" => Some(LibraryKind::Shows),
        _ => None,
    }
}

/// Parse a flexible media kind query parameter (`"movie" | "series" | "show" | "season" | "episode"`).
pub fn parse_media_kind(raw: &str) -> Option<MediaKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "movie" | "movies" => Some(MediaKind::Movie),
        "series" | "show" | "shows" => Some(MediaKind::Series),
        "season" => Some(MediaKind::Season),
        "episode" => Some(MediaKind::Episode),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminAccountDto {
    pub username: String,
    pub role: &'static str,
    pub created_at: String,
}

impl AdminAccountDto {
    #[must_use]
    pub fn from_user(user: Option<&User>) -> Self {
        match user {
            Some(u) => Self {
                username: u.username.clone(),
                role: match u.role {
                    UserRole::Admin => "Administrator",
                    UserRole::Member => "Member",
                },
                created_at: u.created_at.format("%Y-%m-%d").to_string(),
            },
            None => Self {
                username: String::new(),
                role: "",
                created_at: String::new(),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
    /// Always `true`: the server sends no telemetry (no crash report, no data about the
    /// user or the library). It is not « no outgoing request »: the server may contact TMDB
    /// (a lookup sends the TMDB ID when it is known, otherwise a search sends the film or
    /// series title, plus its year when known) and TheIntroDB, and the Mac/Windows app asks
    /// caramel.video for new versions, which the site counts anonymously (CAR-282). The name is kept so that scripts and apps
    /// reading it keep working (CAR-288); Settings › About lists what is contacted.
    pub zero_telemetry: bool,
    pub direct_play: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerStatusDto {
    pub version: &'static str,
    pub uptime: String,
    pub uptime_seconds: u64,
    pub direct_play: bool,
    #[serde(rename = "directPlayReady")]
    pub direct_play_ready: bool,
    /// Same meaning as [`HealthResponse::zero_telemetry`].
    pub zero_telemetry: bool,
    #[serde(rename = "telemetryEnabled")]
    pub telemetry_enabled: bool,
    #[serde(rename = "ramUsageMb")]
    pub ram_usage_mb: u64,
    #[serde(rename = "probeEngine")]
    pub probe_engine: &'static str,
    pub onboarding_required: bool,
    #[serde(rename = "onboardingCompleted")]
    pub onboarding_completed: bool,
    #[serde(rename = "apiConnected")]
    pub api_connected: bool,
    pub library_count: i64,
    pub media_count: i64,
    pub account: AdminAccountDto,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryDto {
    pub id: Uuid,
    pub name: String,
    pub kind: LibraryKind,
    #[serde(rename = "type")]
    pub web_type: &'static str,
    pub root_path: String,
    pub path: String,
    pub item_count: i64,
    #[serde(rename = "itemCount")]
    pub item_count_camel: i64,
    #[serde(rename = "lastScannedAt")]
    pub last_scanned_at: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl LibraryDto {
    #[must_use]
    pub fn from_library(lib: &Library, item_count: i64) -> Self {
        Self {
            id: lib.id,
            name: lib.name.clone(),
            kind: lib.kind,
            web_type: library_kind_to_web_type(lib.kind),
            root_path: lib.root_path.clone(),
            path: lib.root_path.clone(),
            item_count,
            item_count_camel: item_count,
            last_scanned_at: lib.updated_at.to_rfc3339(),
            created_at: lib.created_at,
            updated_at: lib.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanLibraryResponse {
    #[serde(flatten)]
    pub library: LibraryDto,
    #[serde(flatten)]
    pub report: ScanReport,
}

#[derive(Debug, Clone, Serialize)]
pub struct ArtPaletteDto {
    pub base: &'static str,
    pub mid: &'static str,
    pub highlight: &'static str,
    pub horizon: &'static str,
    pub motif: &'static str,
}

impl ArtPaletteDto {
    #[must_use]
    pub fn for_uuid(id: Uuid) -> Self {
        const PALETTES: [ArtPaletteDto; 6] = [
            ArtPaletteDto {
                base: "#12100e",
                mid: "#2b2016",
                highlight: "#c98b4b",
                horizon: "#543b24",
                motif: "dune",
            },
            ArtPaletteDto {
                base: "#0e1116",
                mid: "#1b2432",
                highlight: "#7aa2d4",
                horizon: "#2b3b52",
                motif: "noir",
            },
            ArtPaletteDto {
                base: "#111015",
                mid: "#261d30",
                highlight: "#b688d8",
                horizon: "#3e2e4f",
                motif: "cosmos",
            },
            ArtPaletteDto {
                base: "#0f1412",
                mid: "#1d2c25",
                highlight: "#72b095",
                horizon: "#2d453b",
                motif: "horizon",
            },
            ArtPaletteDto {
                base: "#141111",
                mid: "#2d1d1d",
                highlight: "#d47a6a",
                horizon: "#4a2e2e",
                motif: "monolith",
            },
            ArtPaletteDto {
                base: "#101214",
                mid: "#22272c",
                highlight: "#c2a878",
                horizon: "#3a424a",
                motif: "vault",
            },
        ];
        let idx = (id.as_bytes()[0] as usize) % PALETTES.len();
        PALETTES[idx].clone()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TechnicalSpecsDto {
    pub resolution: &'static str,
    pub width: i32,
    pub height: i32,
    pub hdr: &'static str,
    pub video_codec: String,
    pub audio_format: String,
    pub audio_channels: String,
    pub container: String,
    pub bitrate_mbps: f64,
    pub file_size_gb: f64,
    pub direct_play: bool,
    pub file_path: String,
    /// Series only, when episodes differ: the lowest and highest resolution (e.g. `1080p–4K`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution_range: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrackDto {
    pub id: String,
    pub stream_index: i32,
    pub language: String,
    pub language_code: String,
    pub codec: String,
    pub channels: String,
    pub title: String,
    pub is_default: bool,
    pub direct_play: bool,
    pub night_mode: bool,
    /// In an MP4 or QuickTime file: a sound Chrome and Edge play silent from the file, which the
    /// HLS stream converts ([`crate::playback::browsers_need_conversion`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub needs_conversion: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrackDto {
    pub id: Uuid,
    pub language: String,
    pub language_code: String,
    pub format: String,
    pub title: String,
    pub is_forced: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastMemberDto {
    pub id: Uuid,
    pub name: String,
    pub role: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
    pub is_director_or_creator: bool,
    pub initials: String,
    pub tone: &'static str,
    /// Cached photo URL (`/api/v1/artwork/person_….jpg`), fetched from TMDB on first view.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeDto {
    pub id: Uuid,
    pub season_number: i32,
    pub episode_number: i32,
    pub title: String,
    pub synopsis: String,
    pub duration_seconds: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_seconds: Option<i64>,
    /// Whether the user has finished this episode (or marked it as watched).
    pub watched: bool,
    /// The episode's own image; absent when there is none (the UI then shows the series image).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub still_url: Option<String>,
    /// The episode file's resolution badge (`4K`, `1080p`, `720p`); absent without a file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaSummaryDto {
    pub id: Uuid,
    pub library_id: Uuid,
    pub kind: MediaKind,
    #[serde(rename = "type")]
    pub web_type: &'static str,
    pub title: String,
    pub sort_title: String,
    pub tagline: String,
    pub year: i32,
    /// Full release / first-air date (`YYYY-MM-DD`) when known.
    #[serde(rename = "releaseDate", skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(rename = "runtimeMinutes")]
    pub runtime_minutes: i64,
    #[serde(rename = "durationSeconds")]
    pub duration_seconds: i64,
    #[serde(rename = "progressSeconds", skip_serializing_if = "Option::is_none")]
    pub progress_seconds: Option<i64>,
    /// Whether the user has finished this title (or marked it as watched). For a series:
    /// every episode is watched, and there is at least one.
    pub watched: bool,
    pub rating: String,
    pub score: f64,
    /// TMDB vote count behind `score`; absent when `score` is not TMDB's (local `.nfo`)
    /// or was fetched before votes were stored. The UI names TMDB only when it is set.
    #[serde(rename = "scoreVotes", skip_serializing_if = "Option::is_none")]
    pub score_votes: Option<i64>,
    pub genres: Vec<String>,
    pub synopsis: String,
    pub overview: Option<String>,
    #[serde(rename = "addedAt")]
    pub added_at: String,
    #[serde(rename = "collectionIds")]
    pub collection_ids: Vec<Uuid>,
    #[serde(rename = "posterUrl", skip_serializing_if = "Option::is_none")]
    pub poster_url: Option<String>,
    #[serde(rename = "backdropUrl", skip_serializing_if = "Option::is_none")]
    pub backdrop_url: Option<String>,
    #[serde(rename = "logoUrl", skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
    #[serde(rename = "streamUrl")]
    pub stream_url: String,
    #[serde(rename = "hlsUrl", skip_serializing_if = "Option::is_none")]
    pub hls_url: Option<String>,
    /// HLS stream with the video decoded and encoded again as H.264 (`CAR-18`), for a player
    /// that cannot decode the source video (MPEG-2, 10-bit H.264, HEVC in Firefox…).
    #[serde(rename = "transcodeUrl", skip_serializing_if = "Option::is_none")]
    pub transcode_url: Option<String>,
    /// Why this server will not convert the video (`playback::video_transcode_refusal`), so
    /// the player can tell a viewer whose device cannot decode it what blocks.
    #[serde(rename = "transcodeRefusal", skip_serializing_if = "Option::is_none")]
    pub transcode_refusal: Option<&'static str>,
    /// The file holds sound and no video: the player does not take its missing picture for one
    /// the browser cannot decode.
    #[serde(rename = "soundOnly", skip_serializing_if = "std::ops::Not::not")]
    pub sound_only: bool,
    pub art: ArtPaletteDto,
    pub specs: TechnicalSpecsDto,
    #[serde(rename = "audioTracks")]
    pub audio_tracks: Vec<AudioTrackDto>,
    #[serde(rename = "subtitleTracks")]
    pub subtitle_tracks: Vec<SubtitleTrackDto>,
    pub cast: Vec<CastMemberDto>,
    /// Series only: seasons that have at least one episode in the library.
    #[serde(rename = "seasonCount", skip_serializing_if = "Option::is_none")]
    pub season_count: Option<i64>,
    /// Series only: episodes in the library.
    #[serde(rename = "episodeCount", skip_serializing_if = "Option::is_none")]
    pub episode_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaDetailDto {
    #[serde(flatten)]
    pub summary: MediaSummaryDto,
    pub files: Vec<MediaFile>,
    pub tracks: Vec<MediaTrack>,
    pub credits: Vec<PersonCredit>,
    pub watch_progress: Option<WatchProgress>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub episodes: Vec<EpisodeDto>,
    /// Original language (ISO 639-1) of a movie or series, when known (`CAR-313`).
    #[serde(rename = "originalLanguage", skip_serializing_if = "Option::is_none")]
    pub original_language: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContinueWatchingItemDto {
    #[serde(flatten)]
    pub item: MediaSummaryDto,
    pub watch_progress: WatchProgress,
}

/// Where to pick up an in-progress title shown in the home hero carousel.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeroResumeDto {
    /// The episode to resume, when the title is a series.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode_title: Option<String>,
    pub position_seconds: i64,
    pub duration_seconds: i64,
}

/// One slide of the home hero carousel (`GET /api/v1/home/featured`).
#[derive(Debug, Clone, Serialize)]
pub struct HeroItemDto {
    #[serde(flatten)]
    pub item: MediaSummaryDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume: Option<HeroResumeDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CollectionDto {
    pub id: Uuid,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    #[serde(rename = "itemIds")]
    pub item_ids: Vec<Uuid>,
    pub art: ArtPaletteDto,
    /// Last time metadata created or refreshed the collection (drives "Recently Updated").
    #[serde(rename = "updatedAt")]
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HomeResponse {
    pub hero: Option<MediaSummaryDto>,
    pub continue_watching: Vec<ContinueWatchingItemDto>,
    pub recently_added: Vec<MediaSummaryDto>,
    pub collections: Vec<CollectionDto>,
}

impl CollectionDto {
    #[must_use]
    pub fn from_collection(c: &Collection, item_ids: Vec<Uuid>) -> Self {
        let count = item_ids.len();
        Self {
            id: c.id,
            title: c.name.clone(),
            subtitle: format!("{count} {}", if count == 1 { "title" } else { "titles" }),
            description: c.overview.clone().unwrap_or_default(),
            item_ids,
            art: ArtPaletteDto::for_uuid(c.id),
            updated_at: c.updated_at,
        }
    }
}

/// Build a [`MediaSummaryDto`] from a [`MediaItem`], its probed files/tracks, credits, and optional watch progress.
///
/// Includes virtual Night Mode audio tracks by default; use [`build_media_summary_with_options`]
/// when respecting a specific user's `show_night_mode_tracks` preference.
#[must_use]
pub fn build_media_summary(
    item: &MediaItem,
    files: &[MediaFile],
    tracks: &[MediaTrack],
    credits: &[PersonCredit],
    collection_ids: Vec<Uuid>,
    progress: Option<&WatchProgress>,
) -> MediaSummaryDto {
    build_media_summary_with_options(item, files, tracks, credits, collection_ids, progress, true)
}

/// Build a [`MediaSummaryDto`] with explicit control over whether virtual Night Mode / Clear
/// Dialogue audio tracks are appended to `audioTracks`.
#[must_use]
pub fn build_media_summary_with_options(
    item: &MediaItem,
    files: &[MediaFile],
    tracks: &[MediaTrack],
    credits: &[PersonCredit],
    collection_ids: Vec<Uuid>,
    progress: Option<&WatchProgress>,
    show_night_mode_tracks: bool,
) -> MediaSummaryDto {
    // With several versions of a title, describe the one the player will actually get.
    let primary_file = crate::playback::preferred_playback_file(files, tracks);
    let tracks: Vec<&MediaTrack> = match primary_file {
        Some(file) => tracks
            .iter()
            .filter(|t| t.media_file_id == file.id)
            .collect(),
        None => tracks.iter().collect(),
    };
    // The TS reader of the HLS remux plays some sound formats only: the others are not
    // offered, so that picking one never plays another track instead (CAR-104).
    let is_ts = primary_file.is_some_and(crate::playback::is_transport_stream);
    // Nothing of an AVI plays in a browser: no direct play, no Night Mode sound (CAR-105).
    let is_avi = primary_file.is_some_and(crate::playback::is_avi_container);
    let tracks: Vec<&MediaTrack> = if is_ts {
        tracks
            .into_iter()
            .filter(|t| t.kind != TrackKind::Audio || crate::playback::is_ts_remux_audio_track(t))
            .collect()
    } else {
        tracks
    };
    // Describe the video track the player gets (the HLS remuxer's pick for a Matroska file):
    // the default remuxable track, else the first remuxable one, else the first video track.
    let video_tracks_iter = || {
        tracks
            .iter()
            .copied()
            .filter(|t| t.kind == TrackKind::Video)
    };
    let remuxable_video = |t: &&MediaTrack| crate::playback::is_hls_video_codec(&t.codec);
    let video_track = video_tracks_iter()
        .find(|t| t.is_default && remuxable_video(t))
        .or_else(|| video_tracks_iter().find(remuxable_video))
        .or_else(|| video_tracks_iter().next());
    // Describe the audio track the HLS remuxer will play: the default remuxable track,
    // else the first remuxable one, else the default / first track.
    let audio_tracks_iter = || {
        tracks
            .iter()
            .copied()
            .filter(|t| t.kind == TrackKind::Audio)
    };
    // The sounds left of a TS recording are all played.
    let plays = |codec: &str| is_ts || crate::playback::is_hls_audio_codec(codec);
    let converts_or_plays =
        |codec: &str| !is_avi && (plays(codec) || crate::playback::is_converted_audio_codec(codec));
    let remuxable = |t: &&MediaTrack| plays(&t.codec);
    let audio_track = if is_ts {
        crate::playback::ts_default_audio_track(audio_tracks_iter())
    } else {
        audio_tracks_iter()
            .find(|t| t.is_default && remuxable(t))
            .or_else(|| audio_tracks_iter().find(remuxable))
            .or_else(|| audio_tracks_iter().find(|t| t.is_default))
            .or_else(|| audio_tracks_iter().next())
    };
    // Direct play means the HLS remuxer can serve the file without transcoding: playable
    // video plus, when the file has audio, at least one remuxable audio track.
    let has_audio = tracks.iter().any(|t| t.kind == TrackKind::Audio);
    let direct_play = !is_avi
        && video_track.is_some_and(|t| crate::playback::is_hls_video_codec(&t.codec))
        && (!has_audio
            || tracks
                .iter()
                .any(|t| t.kind == TrackKind::Audio && converts_or_plays(&t.codec)));

    let duration_seconds = item
        .runtime_seconds
        .or_else(|| primary_file.and_then(|f| f.duration_seconds.map(|d| d.round() as i64)))
        .unwrap_or(0);
    let runtime_minutes = if duration_seconds > 0 {
        (duration_seconds / 60).max(1)
    } else {
        0
    };

    let width = video_track.and_then(|t| t.width).unwrap_or(1920);
    let height = video_track.and_then(|t| t.height).unwrap_or(1080);
    let resolution = resolution_for(width, height);

    let hdr = match video_track.and_then(|t| t.hdr_format) {
        Some(HdrFormat::DolbyVision) => "Dolby Vision",
        Some(HdrFormat::Hdr10Plus) => "HDR10+",
        Some(HdrFormat::Hdr10) | Some(HdrFormat::Hlg) => "HDR10",
        Some(HdrFormat::Sdr) | None => "SDR",
    };

    let video_codec = video_track
        .map(|t| format_video_codec(&t.codec))
        .unwrap_or_else(|| "HEVC".to_owned());

    // The film page describes the file: one Dolby Atmos track is enough for the Atmos badge,
    // even when the browser itself plays another track.
    let has_atmos = audio_tracks_iter().any(|t| t.atmos);
    let audio_format = if has_atmos {
        "Dolby Atmos".to_owned()
    } else {
        audio_track
            .map(|t| format_audio_codec(&t.codec, t.channels))
            .unwrap_or_else(|| "AAC 2.0".to_owned())
    };
    let audio_channels = audio_track
        .and_then(|t| t.channels)
        .map(format_channels)
        .unwrap_or_else(|| "2.0".to_owned());

    let container = primary_file
        .map(|f| f.container.to_ascii_uppercase())
        .unwrap_or_else(|| "MKV".to_owned());

    let bitrate_mbps = primary_file
        .and_then(|f| f.bitrate_bps)
        .map(|bps| ((bps as f64) / 1_000_000.0 * 10.0).round() / 10.0)
        .unwrap_or(0.0);

    let file_size_gb = primary_file
        .map(|f| ((f.size_bytes as f64) / 1_073_741_824.0 * 100.0).round() / 100.0)
        .unwrap_or(0.0);

    let file_path = primary_file.map(|f| f.path.clone()).unwrap_or_default();

    let is_mp4 = primary_file.is_some_and(crate::playback::is_mp4_container);
    let mut audio_tracks: Vec<AudioTrackDto> = tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .map(|t| {
            let lang_code = t.language.clone().unwrap_or_else(|| "und".to_owned());
            AudioTrackDto {
                id: t.id.to_string(),
                stream_index: t.stream_index,
                language: lang_code.to_ascii_uppercase(),
                language_code: lang_code,
                codec: if t.atmos {
                    format!("{} Atmos", format_audio_codec(&t.codec, t.channels))
                } else {
                    format_audio_codec(&t.codec, t.channels)
                },
                channels: t
                    .channels
                    .map(format_channels)
                    .unwrap_or_else(|| "2.0".to_owned()),
                title: t.title.clone().unwrap_or_else(|| t.codec.clone()),
                is_default: t.is_default,
                direct_play: converts_or_plays(&t.codec),
                night_mode: false,
                needs_conversion: is_mp4 && crate::playback::browsers_need_conversion(&t.codec),
            }
        })
        .collect();

    if show_night_mode_tracks && !is_avi {
        for t in tracks
            .iter()
            .copied()
            .filter(|t| crate::playback::supports_night_mode_track(t))
        {
            let lang_code = t.language.clone().unwrap_or_else(|| "und".to_owned());
            audio_tracks.push(AudioTrackDto {
                id: format!("{}:night", t.id),
                stream_index: crate::playback::NIGHT_MODE_STREAM_INDEX_OFFSET + t.stream_index,
                language: lang_code.to_ascii_uppercase(),
                language_code: lang_code,
                codec: "opus".to_owned(),
                channels: "2.0".to_owned(),
                title: crate::playback::night_mode_display_title(t.language.as_deref()),
                is_default: false,
                direct_play: false,
                night_mode: true,
                needs_conversion: false,
            });
        }
    }

    // The subtitles inside a TS recording that the subtitle routes read (CAR-379); a subtitle
    // file next to it always plays.
    let served = |codec: &str| !is_ts || matches!(codec, "pgs" | "dvb_subtitle" | "dvb_teletext");
    let subtitle_tracks = tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .filter(|t| t.external_path.is_some() || served(&t.codec))
        .map(|t| {
            let lang_code = t.language.clone().unwrap_or_else(|| "und".to_owned());
            SubtitleTrackDto {
                id: t.id,
                language: lang_code.to_ascii_uppercase(),
                language_code: lang_code,
                format: t.codec.to_ascii_uppercase(),
                title: t.title.clone().unwrap_or_else(|| t.codec.clone()),
                is_forced: t.is_forced,
                is_default: t.is_default,
            }
        })
        .collect();

    let mut sorted_credits = credits.to_vec();
    sorted_credits.sort_by(|a, b| {
        a.role
            .cmp(&b.role)
            .then_with(|| a.display_order.cmp(&b.display_order))
            .then_with(|| a.person_name.cmp(&b.person_name))
    });

    let cast = sorted_credits
        .iter()
        .map(|c| CastMemberDto {
            id: c.id,
            name: c.person_name.clone(),
            role: match c.role {
                CreditRole::Director => "Director",
                CreditRole::Creator => "Creator",
                CreditRole::Actor => "Actor",
            },
            character: c.character_name.clone(),
            is_director_or_creator: matches!(c.role, CreditRole::Director | CreditRole::Creator),
            initials: initials_for_name(&c.person_name),
            tone: match c.role {
                CreditRole::Director | CreditRole::Creator => "#c98b4b",
                CreditRole::Actor => "#6b7280",
            },
            photo_url: crate::metadata::person_photo_url(c.profile_path.as_deref()),
        })
        .collect();

    let web_type = match item.kind {
        MediaKind::Movie => "movie",
        MediaKind::Series | MediaKind::Season | MediaKind::Episode => "show",
    };

    // Matroska and MPEG-TS always go through HLS. An MP4 plays directly, except that its AC-3 / E-AC-3 /
    // DTS / TrueHD / ALAC sound (and a few PCM kinds) needs the HLS remux (with Opus conversion)
    // in browsers that can't decode it, and that a browser only plays its first audio track: another track needs the HLS
    // remux, which plays the track the player names. The web player picks HLS for those only.
    // A WebM file also plays directly, but for its other audio tracks.
    let is_mkv = primary_file.is_some_and(|f| {
        crate::playback::is_hls_container(f) || crate::playback::is_transport_stream(f)
    });
    let mp4_needs_hls_audio = is_mp4
        // A file with sound only goes through HLS too.
        && video_track.is_none_or(|t| crate::playback::is_hls_video_codec(&t.codec))
        && (audio_tracks_iter().count() > 1
            || audio_track.is_some_and(|t| {
                crate::playback::is_dolby_audio_codec(&t.codec)
                    || crate::playback::is_dts_audio_codec(&t.codec)
                    || crate::playback::is_truehd_audio_codec(&t.codec)
                    || crate::playback::browsers_need_conversion(&t.codec)
            }));
    let webm_needs_hls_audio = primary_file.is_some_and(crate::playback::is_webm_container)
        && video_track.is_some_and(|t| crate::playback::is_hls_video_codec(&t.codec))
        && audio_tracks_iter().count() > 1;
    let hls_url = (is_mkv || mp4_needs_hls_audio || webm_needs_hls_audio)
        .then(|| format!("/api/v1/hls/{}/master.m3u8", item.id));
    // The streamer transcodes the default decodable video track of a Matroska, WebM or MP4 file
    // (MPEG-2 and VP8 only from Matroska or WebM: the MP4 reader does not know them). Not
    // offered for Dolby Vision Profile 5 (IPT colours, no HDR10 base: the picture would come out wrong), nor above 1080p
    // on ARM boards and NAS, whose RAM cannot hold the decoder's 4K reference pictures.
    // The HLS routes refuse the same cases (`playback::video_transcode_refusal`).
    let transcode_track = crate::playback::transcode_video_track(video_tracks_iter(), is_mp4);
    let transcode_refusal = transcode_track.and_then(|t| {
        crate::playback::video_transcode_refusal(
            t,
            caramel_streamer::remux::video_transcode::max_source_height(),
        )
    });
    let transcode_url = (transcode_refusal.is_none()
        && primary_file
            .zip(transcode_track)
            .is_some_and(|(f, t)| crate::playback::transcode_container_supports(f, t)))
    .then(|| format!("/api/v1/hls/{}/master.m3u8?video=h264", item.id));
    let poster_url = item
        .poster_path
        .as_deref()
        .and_then(crate::metadata::normalize_artwork_url);
    let backdrop_url = item
        .backdrop_path
        .as_deref()
        .and_then(crate::metadata::normalize_artwork_url);
    let logo_url = item
        .logo_path
        .as_deref()
        .and_then(crate::metadata::normalize_artwork_url);

    MediaSummaryDto {
        id: item.id,
        library_id: item.library_id,
        kind: item.kind,
        web_type,
        title: item.title.clone(),
        sort_title: item.sort_title.clone(),
        tagline: item.tagline.clone().unwrap_or_default(),
        year: item.year.unwrap_or(0),
        release_date: item.release_date.clone(),
        runtime_minutes,
        duration_seconds,
        progress_seconds: progress.map(|p| p.position_seconds),
        watched: progress.is_some_and(|p| p.completed),
        rating: "NR".to_owned(),
        score: item.rating.unwrap_or(0.0),
        score_votes: item.rating_votes,
        // Filled by the caller from `media_genres` (one batch query for a whole list).
        genres: Vec::new(),
        synopsis: item.overview.clone().unwrap_or_default(),
        overview: item.overview.clone(),
        added_at: item.added_at.to_rfc3339(),
        collection_ids,
        poster_url,
        backdrop_url,
        logo_url,
        // The version the player gets, by its file id: Direct Play then reads it in one query
        // at the start and at each seek (`CAR-309`). The item id still works (older links).
        stream_url: format!(
            "/api/v1/stream/{}",
            primary_file.map_or(item.id, |file| file.id)
        ),
        hls_url,
        transcode_url,
        transcode_refusal,
        sound_only: has_audio && video_track.is_none(),
        art: ArtPaletteDto::for_uuid(item.id),
        specs: TechnicalSpecsDto {
            resolution,
            width,
            height,
            hdr,
            video_codec,
            audio_format,
            audio_channels,
            container,
            bitrate_mbps,
            file_size_gb,
            direct_play,
            file_path,
            resolution_range: None,
        },
        audio_tracks,
        subtitle_tracks,
        cast,
        season_count: None,
        episode_count: None,
    }
}

/// The resolution badge for a video size: `4K`, `1080p` or `720p`.
#[must_use]
pub fn resolution_for(width: i32, height: i32) -> &'static str {
    if width >= 3800 || height >= 2100 {
        "4K"
    } else if width >= 1900 || height >= 1000 {
        "1080p"
    } else {
        "720p"
    }
}

/// Rank of a resolution badge, higher is better.
#[must_use]
pub fn resolution_rank(resolution: &str) -> u8 {
    match resolution {
        "4K" => 3,
        "1080p" => 2,
        "720p" => 1,
        _ => 0,
    }
}

/// Describe a series by its episodes' files: a series has no file of its own.
///
/// `best` describes the best episode file (its video, sound and subtitles are shown);
/// `lowest` is the lowest episode resolution, shown as a range when it differs. The size is
/// the total of every episode file, and there is no bitrate or path (one figure for many
/// files would mean nothing).
pub fn apply_series_rollup(
    summary: &mut MediaSummaryDto,
    best: Option<&MediaSummaryDto>,
    lowest: Option<&'static str>,
    total_size_bytes: i64,
    season_count: i64,
    episode_count: i64,
) {
    summary.season_count = Some(season_count);
    summary.episode_count = Some(episode_count);
    let Some(best) = best else {
        return;
    };
    summary.specs = best.specs.clone();
    summary.specs.resolution_range = lowest
        .filter(|low| resolution_rank(low) < resolution_rank(best.specs.resolution))
        .map(|low| format!("{low}–{}", best.specs.resolution));
    summary.specs.file_size_gb =
        ((total_size_bytes as f64) / 1_073_741_824.0 * 100.0).round() / 100.0;
    summary.specs.bitrate_mbps = 0.0;
    summary.specs.file_path = String::new();
    summary.audio_tracks = best.audio_tracks.clone();
    summary.subtitle_tracks = best.subtitle_tracks.clone();
}

fn format_video_codec(codec: &str) -> String {
    match codec.to_ascii_lowercase().as_str() {
        "hevc" | "h265" | "h.265" => "HEVC".to_owned(),
        "av1" => "AV1".to_owned(),
        "vp9" => "VP9".to_owned(),
        "mpeg2video" => "MPEG-2".to_owned(),
        // DivX 3 and the Microsoft codec it came from.
        "msmpeg4v1" | "msmpeg4v2" | "msmpeg4v3" => "MS-MPEG-4".to_owned(),
        "h264" | "avc" | "h.264" => "H.264".to_owned(),
        "prores" | "apch" | "apcn" | "apcs" | "apco" | "ap4h" | "ap4x" => "ProRes".to_owned(),
        other => other.to_ascii_uppercase(),
    }
}

fn format_audio_codec(codec: &str, channels: Option<i32>) -> String {
    let ch = channels.map(format_channels).unwrap_or_default();
    let label = match codec.to_ascii_lowercase().as_str() {
        "truehd" => "TrueHD",
        "eac3" | "ec3" => "EAC3",
        "ac3" => "AC3",
        "dts" | "dts-hd" | "dtshd" => "DTS-HD MA",
        "aac" | "aac_latm" => "AAC",
        "mp1" | "mp2" | "mp3" if !ch.is_empty() => {
            return format!("{} {ch}", codec.to_ascii_uppercase());
        }
        "pcm_bluray" => "LPCM",
        "flac" => "FLAC",
        "alac" => "ALAC",
        "opus" => "Opus",
        pcm if is_pcm_name(pcm) => "PCM",
        other => return other.to_ascii_uppercase(),
    };
    if ch.is_empty() {
        label.to_owned()
    } else {
        format!("{label} {ch}")
    }
}

/// Uncompressed sound: the scanner's names (`pcm`, `pcm_s16le`…), or the code of a QuickTime
/// file it could not read more of.
pub(crate) fn is_pcm_name(codec: &str) -> bool {
    crate::playback::is_pcm_audio_codec(codec)
        || matches!(
            codec,
            "sowt"
                | "twos"
                | "raw"
                | "none"
                | "in24"
                | "in32"
                | "fl32"
                | "fl64"
                | "lpcm"
                | "alaw"
                | "ulaw"
                | "ipcm"
                | "fpcm"
        )
}

fn format_channels(channels: i32) -> String {
    match channels {
        8 => "7.1".to_owned(),
        6 => "5.1".to_owned(),
        2 => "2.0".to_owned(),
        1 => "1.0".to_owned(),
        n => format!("{n}.0"),
    }
}

fn initials_for_name(name: &str) -> String {
    let mut out = String::new();
    for part in name.split_whitespace().take(2) {
        if let Some(ch) = part.chars().next() {
            out.push(ch.to_ascii_uppercase());
        }
    }
    if out.is_empty() { "?".to_owned() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item() -> MediaItem {
        MediaItem {
            id: Uuid::new_v4(),
            library_id: Uuid::nil(),
            parent_id: None,
            kind: MediaKind::Movie,
            title: "Film".to_owned(),
            sort_title: "film".to_owned(),
            original_title: None,
            year: None,
            season_number: None,
            episode_number: None,
            overview: None,
            tagline: None,
            runtime_seconds: None,
            rating: None,
            rating_votes: None,
            tmdb_id: None,
            imdb_id: None,
            poster_path: None,
            backdrop_path: None,
            logo_path: None,
            release_date: None,
            added_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn file(item: &MediaItem, path: &str) -> MediaFile {
        MediaFile {
            id: Uuid::new_v4(),
            media_item_id: item.id,
            path: path.to_owned(),
            size_bytes: 1,
            container: path.rsplit('.').next().unwrap_or_default().to_owned(),
            duration_seconds: None,
            bitrate_bps: None,
            modified_at: Utc::now(),
            created_at: Utc::now(),
        }
    }

    fn track(file: &MediaFile, kind: TrackKind, codec: &str, is_default: bool) -> MediaTrack {
        MediaTrack {
            id: Uuid::new_v4(),
            media_file_id: file.id,
            stream_index: 0,
            kind,
            codec: codec.to_owned(),
            language: None,
            title: None,
            is_default,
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

    fn episode_summary(height: i32, audio: &str) -> MediaSummaryDto {
        let ep = item();
        let mut f = file(&ep, "/s/ep.mkv");
        f.size_bytes = 1_073_741_824;
        let mut video = track(&f, TrackKind::Video, "hevc", true);
        video.width = Some(height * 16 / 9);
        video.height = Some(height);
        let tracks = vec![video, track(&f, TrackKind::Audio, audio, true)];
        build_media_summary(&ep, &[f], &tracks, &[], Vec::new(), None)
    }

    #[test]
    fn series_shows_its_best_episode_not_the_defaults() {
        let mut series = build_media_summary(&item(), &[], &[], &[], Vec::new(), None);
        // A series has no file: before the rollup it carries the hard-coded defaults.
        assert_eq!(series.specs.resolution, "1080p");
        assert_eq!(series.specs.file_size_gb, 0.0);

        let best = episode_summary(2160, "eac3");
        apply_series_rollup(
            &mut series,
            Some(&best),
            Some("4K"),
            2 * 1_073_741_824,
            1,
            8,
        );

        assert_eq!(series.specs.resolution, "4K");
        assert_eq!(series.specs.resolution_range, None);
        assert_eq!(series.specs.file_size_gb, 2.0);
        assert_eq!(series.specs.bitrate_mbps, 0.0);
        assert_eq!(series.season_count, Some(1));
        assert_eq!(series.episode_count, Some(8));
        assert_eq!(series.specs.file_path, "");
        assert_eq!(series.audio_tracks[0].codec, best.audio_tracks[0].codec);
    }

    #[test]
    fn scope_wide_4k_counts_as_4k() {
        // A 2.39:1 UHD film is 3840×1606: the width decides.
        assert_eq!(resolution_for(3840, 1606), "4K");
        assert_eq!(resolution_for(1920, 800), "1080p");
    }

    #[test]
    fn series_with_mixed_episodes_shows_a_range() {
        let mut series = build_media_summary(&item(), &[], &[], &[], Vec::new(), None);
        let best = episode_summary(2160, "aac");
        apply_series_rollup(&mut series, Some(&best), Some("1080p"), 0, 2, 2);
        assert_eq!(series.specs.resolution, "4K");
        assert_eq!(series.specs.resolution_range.as_deref(), Some("1080p–4K"));
    }

    #[test]
    fn series_without_files_keeps_counts_only() {
        let mut series = build_media_summary(&item(), &[], &[], &[], Vec::new(), None);
        apply_series_rollup(&mut series, None, None, 0, 3, 24);
        assert_eq!(series.season_count, Some(3));
        assert_eq!(series.episode_count, Some(24));
        assert_eq!(series.specs.resolution_range, None);
    }

    #[test]
    fn describes_the_mp4_chosen_over_a_silent_mkv() {
        let item = item();
        let mkv = file(&item, "/m/film.mkv");
        let mp4 = file(&item, "/m/film.mp4");
        let tracks = vec![
            track(&mkv, TrackKind::Video, "hevc", true),
            track(&mkv, TrackKind::Audio, "wma", true),
            track(&mp4, TrackKind::Video, "h264", true),
            track(&mp4, TrackKind::Audio, "aac", true),
        ];
        let summary = build_media_summary(&item, &[mkv, mp4], &tracks, &[], Vec::new(), None);
        assert!(summary.hls_url.is_none());
        assert_eq!(summary.specs.video_codec, "H.264");
    }

    #[test]
    fn atmos_badge_shows_when_any_audio_track_carries_atmos() {
        let item = item();
        let mkv = file(&item, "/m/film.mkv");
        let mut truehd = track(&mkv, TrackKind::Audio, "truehd", true);
        truehd.atmos = true;
        truehd.channels = Some(8);
        let mut ac3 = track(&mkv, TrackKind::Audio, "ac3", false);
        ac3.channels = Some(6);
        let video = track(&mkv, TrackKind::Video, "hevc", true);

        let with_atmos = vec![video.clone(), truehd.clone(), ac3.clone()];
        let summary = build_media_summary(
            &item,
            std::slice::from_ref(&mkv),
            &with_atmos,
            &[],
            Vec::new(),
            None,
        );
        // The browser plays the AC-3 track, the file still has Dolby Atmos.
        assert_eq!(summary.specs.audio_format, "Dolby Atmos");
        assert_eq!(summary.audio_tracks[0].codec, "TrueHD 7.1 Atmos");
        assert_eq!(summary.audio_tracks[1].codec, "AC3 5.1");

        truehd.atmos = false;
        let without = vec![video, truehd, ac3];
        let summary = build_media_summary(&item, &[mkv], &without, &[], Vec::new(), None);
        assert_eq!(summary.specs.audio_format, "TrueHD 7.1");
    }

    #[test]
    fn a_file_without_video_says_so() {
        let item = item();
        let mp4 = file(&item, "/m/concert.mp4");
        let sound = track(&mp4, TrackKind::Audio, "aac", true);
        let video = track(&mp4, TrackKind::Video, "hevc", true);
        let summary = |tracks: &[MediaTrack]| {
            let files = std::slice::from_ref(&mp4);
            serde_json::to_value(build_media_summary(
                &item,
                files,
                tracks,
                &[],
                Vec::new(),
                None,
            ))
            .unwrap()
        };
        assert_eq!(summary(std::slice::from_ref(&sound))["soundOnly"], true);
        assert!(summary(&[video, sound]).get("soundOnly").is_none());
        assert!(summary(&[]).get("soundOnly").is_none(), "nothing known");
    }

    #[test]
    fn offers_hls_for_an_mp4_with_dolby_dts_or_truehd_audio() {
        let item = item();
        for codec in ["eac3", "dts", "truehd"] {
            let mp4 = file(&item, "/m/film.mp4");
            let tracks = vec![
                track(&mp4, TrackKind::Video, "hevc", true),
                track(&mp4, TrackKind::Audio, codec, true),
            ];
            let summary = build_media_summary(&item, &[mp4], &tracks, &[], Vec::new(), None);
            assert!(
                summary.hls_url.is_some(),
                "expected HLS URL for MP4 with {codec} audio"
            );
        }

        let aac = file(&item, "/m/other.mp4");
        let tracks = vec![
            track(&aac, TrackKind::Video, "hevc", true),
            track(&aac, TrackKind::Audio, "aac", true),
        ];
        let summary = build_media_summary(&item, &[aac], &tracks, &[], Vec::new(), None);
        assert!(summary.hls_url.is_none());

        // Two AAC tracks: the browser plays only the first one, HLS plays the other.
        let two = file(&item, "/m/two.mp4");
        let tracks = vec![
            track(&two, TrackKind::Video, "h264", true),
            track(&two, TrackKind::Audio, "aac", true),
            track(&two, TrackKind::Audio, "aac", false),
        ];
        let summary = build_media_summary(&item, &[two], &tracks, &[], Vec::new(), None);
        assert!(summary.hls_url.is_some(), "a second audio track needs HLS");
    }

    #[test]
    fn a_webm_offers_hls_for_its_other_audio_tracks_only() {
        let item = item();
        let webm = file(&item, "/m/film.webm");
        let video = track(&webm, TrackKind::Video, "vp9", true);
        let one = track(&webm, TrackKind::Audio, "opus", true);
        let two = track(&webm, TrackKind::Audio, "opus", false);
        let hls = |tracks: &[MediaTrack]| {
            build_media_summary(
                &item,
                std::slice::from_ref(&webm),
                tracks,
                &[],
                Vec::new(),
                None,
            )
            .hls_url
        };
        assert!(hls(&[video.clone(), one.clone()]).is_none());
        assert!(hls(&[video, one.clone(), two.clone()]).is_some());
        // VP8 cannot go through HLS.
        let vp8 = track(&webm, TrackKind::Video, "vp8", true);
        assert!(hls(&[vp8, one, two]).is_none());
    }

    #[test]
    fn a_matroska_with_flac_sound_only_is_playable() {
        let item = item();
        let mkv = file(&item, "/m/film.mkv");
        let flac = track(&mkv, TrackKind::Audio, "flac", true);
        let aac = track(&mkv, TrackKind::Audio, "aac", false);
        let video = track(&mkv, TrackKind::Video, "h264", true);
        let files = [mkv];
        let summary = |tracks: &[MediaTrack]| {
            build_media_summary(&item, &files, tracks, &[], Vec::new(), None)
        };
        let alone = summary(&[video.clone(), flac.clone()]);
        assert!(alone.specs.direct_play);
        assert!(alone.audio_tracks[0].direct_play);
        // The remux copies the AAC track rather than converting the FLAC one.
        let both = summary(&[video, flac, aac]);
        assert!(both.specs.audio_format.starts_with("AAC"));
    }

    #[test]
    fn a_ts_recording_plays_through_hls_and_its_mpeg2_video_can_be_converted() {
        let item = item();
        let ts = file(&item, "/m/recording.ts");
        let tracks = vec![
            track(&ts, TrackKind::Video, "h264", true),
            track(&ts, TrackKind::Audio, "aac", true),
        ];
        let summary = build_media_summary(&item, &[ts], &tracks, &[], Vec::new(), None);
        assert!(summary.hls_url.is_some(), "browsers do not read TS");

        let dvb = file(&item, "/m/00001.m2ts");
        let tracks = vec![
            track(&dvb, TrackKind::Video, "mpeg2video", true),
            track(&dvb, TrackKind::Audio, "ac3", true),
        ];
        let summary = build_media_summary(&item, &[dvb], &tracks, &[], Vec::new(), None);
        assert!(summary.hls_url.is_some());
        assert!(
            summary.transcode_url.is_some(),
            "MPEG-2 is converted to H.264"
        );
    }

    #[test]
    fn a_ts_recording_offers_the_subtitles_that_can_be_read_and_the_file_next_to_it() {
        let item = item();
        let ts = file(&item, "/m/recording.ts");
        let mut next_to_it = track(&ts, TrackKind::Subtitle, "subrip", false);
        next_to_it.external_path = Some("/m/recording.en.srt".to_owned());
        let tracks = vec![
            track(&ts, TrackKind::Video, "h264", true),
            track(&ts, TrackKind::Audio, "aac", true),
            track(&ts, TrackKind::Subtitle, "dvb_subtitle", true),
            track(&ts, TrackKind::Subtitle, "dvb_teletext", false),
            track(&ts, TrackKind::Subtitle, "pgs", false),
            track(&ts, TrackKind::Subtitle, "hdmv_text_subtitle", false),
            next_to_it,
        ];
        let summary = build_media_summary(&item, &[ts], &tracks, &[], Vec::new(), None);
        let formats: Vec<&str> = summary
            .subtitle_tracks
            .iter()
            .map(|t| t.format.as_str())
            .collect();
        assert_eq!(formats, ["DVB_SUBTITLE", "DVB_TELETEXT", "PGS", "SUBRIP"]);
    }

    #[test]
    fn a_ts_recording_offers_only_the_sound_the_remux_plays() {
        let item = item();
        let ts = file(&item, "/m/news.ts");
        let tracks = vec![
            track(&ts, TrackKind::Video, "mpeg2video", true),
            track(&ts, TrackKind::Audio, "mp2", true),
            track(&ts, TrackKind::Audio, "pcm_bluray", false),
            track(&ts, TrackKind::Audio, "mp3", false),
            // Without channels: LATM settings that neither the probe nor the reader knows.
            MediaTrack {
                title: Some("unreadable".into()),
                ..track(&ts, TrackKind::Audio, "aac_latm", false)
            },
            MediaTrack {
                channels: Some(2),
                ..track(&ts, TrackKind::Audio, "aac_latm", false)
            },
            track(&ts, TrackKind::Audio, "ac3", false),
            track(&ts, TrackKind::Audio, "wmav2", false),
        ];
        let summary = build_media_summary(&item, &[ts], &tracks, &[], Vec::new(), None);
        let offered: Vec<&str> = summary
            .audio_tracks
            .iter()
            .filter(|t| !t.night_mode)
            .map(|t| t.title.as_str())
            .collect();
        assert_eq!(offered, ["mp2", "pcm_bluray", "mp3", "aac_latm", "ac3"]);
        // Described by the sound that plays: the first one copied, not the default MP2.
        assert!(summary.specs.audio_format.starts_with("AAC"));

        // One of the converted sounds alone still plays.
        let film = file(&item, "/m/00001.m2ts");
        let tracks = vec![
            track(&film, TrackKind::Video, "h264", true),
            track(&film, TrackKind::Audio, "pcm_bluray", true),
        ];
        let summary = build_media_summary(&item, &[film], &tracks, &[], Vec::new(), None);
        assert!(summary.specs.audio_format.starts_with("LPCM"));
        assert!(summary.specs.direct_play);
    }

    #[test]
    fn describes_the_video_track_the_remuxer_picks() {
        let item = item();
        let mkv = file(&item, "/m/film.mkv");
        let tracks = vec![
            track(&mkv, TrackKind::Video, "mpeg2video", true),
            track(&mkv, TrackKind::Video, "hevc", false),
            track(&mkv, TrackKind::Audio, "aac", true),
        ];
        let summary = build_media_summary(&item, &[mkv], &tracks, &[], Vec::new(), None);
        assert!(summary.hls_url.is_some());
        assert_eq!(summary.specs.video_codec, "HEVC");
    }

    #[test]
    fn an_avi_is_described_but_not_offered_to_the_browser() {
        let item = item();
        for codec in ["mpeg4", "msmpeg4v3", "h264"] {
            let avi = file(&item, "/m/film.avi");
            let tracks = vec![
                track(&avi, TrackKind::Video, codec, true),
                track(&avi, TrackKind::Audio, "mp3", true),
            ];
            let summary = build_media_summary(&item, &[avi], &tracks, &[], Vec::new(), None);
            assert_eq!(summary.specs.container, "AVI");
            assert!(!summary.specs.direct_play, "{codec}");
            assert!(summary.hls_url.is_none() && summary.transcode_url.is_none());
            assert_eq!(summary.audio_tracks.len(), 1, "no Night Mode sound");
            assert!(!summary.audio_tracks[0].direct_play);
        }
        assert_eq!(format_video_codec("msmpeg4v3"), "MS-MPEG-4");
    }

    #[test]
    fn offers_a_transcode_for_decodable_video_only() {
        let item = item();
        for (path, codec, offered) in [
            ("/m/dvd.mkv", "mpeg2video", true),
            ("/m/film.mp4", "hevc", true),
            ("/m/anime.mkv", "h264", true),
            ("/m/old.mkv", "mpeg4", false),
            ("/m/clip.webm", "vp9", true),
            ("/m/clip.webm", "vp8", true),
            ("/m/camera.mov", "prores", true),
            ("/m/camera.mkv", "prores", true),
            ("/m/clip.mp4", "vp8", false),
            ("/m/clip.avi", "mpeg2video", false),
            ("/m/dvd.mp4", "mpeg2video", false),
        ] {
            let f = file(&item, path);
            let tracks = vec![
                track(&f, TrackKind::Video, codec, true),
                track(&f, TrackKind::Audio, "aac", true),
            ];
            let summary = build_media_summary(&item, &[f], &tracks, &[], Vec::new(), None);
            assert_eq!(
                summary.transcode_url.as_deref(),
                offered
                    .then(|| format!("/api/v1/hls/{}/master.m3u8?video=h264", item.id))
                    .as_deref(),
                "{path} ({codec})"
            );
        }
    }

    #[test]
    fn a_sound_chrome_plays_silent_from_an_mp4_offers_the_converted_stream() {
        let item = item();
        for (path, codec, converted, shown) in [
            ("/m/a.m4v", "alac", true, "ALAC 5.1"),
            ("/m/a.mov", "pcm_f64le", true, "PCM 5.1"),
            ("/m/a.mov", "pcm_s16le", false, "PCM 5.1"),
            ("/m/a.mov", "pcm_s24be", false, "PCM 5.1"),
            ("/m/a.mov", "sowt", false, "PCM 5.1"),
            ("/m/a.mp4", "aac", false, "AAC 5.1"),
        ] {
            let f = file(&item, path);
            let mut sound = track(&f, TrackKind::Audio, codec, true);
            sound.channels = Some(6);
            let tracks = vec![track(&f, TrackKind::Video, "h264", true), sound];
            let summary = build_media_summary(&item, &[f], &tracks, &[], Vec::new(), None);
            assert_eq!(summary.hls_url.is_some(), converted, "{path} ({codec})");
            assert_eq!(summary.audio_tracks[0].needs_conversion, converted);
            assert_eq!(summary.audio_tracks[0].codec, shown);
            assert_eq!(summary.specs.audio_format, shown);
        }
        // The same without a picture: an album in a single file.
        let f = file(&item, "/m/a.m4v");
        for (codec, converted) in [("alac", true), ("aac", false)] {
            let tracks = [track(&f, TrackKind::Audio, codec, true)];
            let files = std::slice::from_ref(&f);
            let summary = build_media_summary(&item, files, &tracks, &[], Vec::new(), None);
            assert_eq!(summary.hls_url.is_some(), converted, "sound only ({codec})");
        }
        // A Matroska file goes through HLS anyway: nothing to tell the player.
        let f = file(&item, "/m/a.mkv");
        let tracks = vec![
            track(&f, TrackKind::Video, "h264", true),
            track(&f, TrackKind::Audio, "alac", true),
        ];
        let summary = build_media_summary(&item, &[f], &tracks, &[], Vec::new(), None);
        assert!(!summary.audio_tracks[0].needs_conversion);
    }

    #[test]
    fn says_why_a_dolby_vision_profile_5_video_is_not_converted() {
        let item = item();
        let f = file(&item, "/m/film.mkv");
        let mut video = track(&f, TrackKind::Video, "hevc", true);
        video.dv_profile = Some(5);
        let tracks = vec![video, track(&f, TrackKind::Audio, "aac", true)];
        let summary = build_media_summary(&item, &[f], &tracks, &[], Vec::new(), None);
        assert!(summary.transcode_url.is_none());
        assert_eq!(
            summary.transcode_refusal,
            Some("Dolby Vision Profile 5 video cannot be converted")
        );
    }

    #[test]
    fn gives_no_refusal_when_the_video_can_be_converted() {
        let item = item();
        let f = file(&item, "/m/film.mkv");
        let tracks = vec![
            track(&f, TrackKind::Video, "hevc", true),
            track(&f, TrackKind::Audio, "aac", true),
        ];
        let summary = build_media_summary(&item, &[f], &tracks, &[], Vec::new(), None);
        assert!(summary.transcode_url.is_some());
        assert!(summary.transcode_refusal.is_none());
    }
}
