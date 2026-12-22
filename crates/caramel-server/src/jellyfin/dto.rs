//! Jellyfin-shaped JSON DTOs (PascalCase, ticks) built from Caramel's catalog models.
//!
//! Only the fields Jellyfin clients (Infuse, Swiftfin, Findroid…) need to browse and
//! play are filled; every optional field is omitted when unknown.

use std::collections::{BTreeMap, HashMap};

use caramel_core::{
    CreditRole, HdrFormat, Library, LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack,
    PersonCredit, TrackKind, User, UserRole, WatchProgress,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::metadata::normalize_artwork_url;
use crate::playback::{
    NIGHT_MODE_STREAM_INDEX_OFFSET, is_hls_container, is_mp4_container, night_mode_display_title,
    supports_night_mode_track,
};

/// Jellyfin durations are expressed in 100-nanosecond ticks.
pub const TICKS_PER_SECOND: i64 = 10_000_000;

/// Format an id the way Jellyfin does (32 lowercase hex digits, no dashes).
#[must_use]
pub fn jf_id(id: Uuid) -> String {
    id.simple().to_string()
}

#[must_use]
pub fn jf_date(date: DateTime<Utc>) -> String {
    date.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Artwork cache filename (`<id>_poster.jpg`, `<id>_logo_v2.webp`…) behind a persisted poster/backdrop/logo path.
#[must_use]
pub fn artwork_filename(raw: Option<&str>) -> Option<String> {
    let url = normalize_artwork_url(raw?)?;
    url.strip_prefix("/api/v1/artwork/").map(str::to_owned)
}

/// Image tag sent to clients: the artwork filename stem plus the item's last update
/// time. The cache file keeps its name when the art is refreshed, but the item's
/// `updated_at` moves, so the tag (and the URLs built from it) changes with the image.
#[must_use]
pub fn image_tag(raw: Option<&str>, updated_at: DateTime<Utc>) -> Option<String> {
    artwork_filename(raw).map(|f| {
        format!(
            "{}-{}",
            crate::metadata::artwork_stem(&f),
            updated_at.timestamp_micros()
        )
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct UserItemDataDto {
    pub playback_position_ticks: i64,
    pub play_count: i32,
    pub is_favorite: bool,
    pub played: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_percentage: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_played_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unplayed_item_count: Option<i32>,
    pub key: String,
    pub item_id: String,
}

impl UserItemDataDto {
    #[must_use]
    pub fn from_progress(item_id: Uuid, progress: Option<&WatchProgress>) -> Self {
        let (position, played, percentage, last) = match progress {
            Some(p) => {
                let pct =
                    (p.duration_seconds > 0 && !p.completed && p.position_seconds > 0).then(|| {
                        (p.position_seconds as f64 / p.duration_seconds as f64 * 100.0).min(100.0)
                    });
                let position = if p.completed { 0 } else { p.position_seconds };
                (
                    position * TICKS_PER_SECOND,
                    p.completed,
                    pct,
                    Some(jf_date(p.last_watched_at)),
                )
            }
            None => (0, false, None, None),
        };
        Self {
            playback_position_ticks: position,
            play_count: i32::from(played),
            is_favorite: false,
            played,
            played_percentage: percentage,
            last_played_date: last,
            unplayed_item_count: None,
            key: jf_id(item_id),
            item_id: jf_id(item_id),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct MediaStreamDto {
    pub index: i32,
    #[serde(rename = "Type")]
    pub kind: &'static str,
    pub codec: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub display_title: String,
    /// Codec profile, as ffmpeg names it. Only set for Dolby Atmos audio tracks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<&'static str>,
    pub is_default: bool,
    pub is_forced: bool,
    pub is_external: bool,
    pub is_interlaced: bool,
    #[serde(rename = "IsAVC")]
    pub is_avc: bool,
    pub is_hearing_impaired: bool,
    /// Jellyfin 12: whether the track is in the title's original language. Caramel does
    /// not know the original language, so `false`, like Jellyfin without metadata.
    pub is_original: bool,
    pub audio_spatial_format: &'static str,
    /// Jellyfin 12: the language's English name (`English`), when the code is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub localized_language: Option<&'static str>,
    /// Jellyfin 12: the word "Original", sent on audio tracks only (checked on 12.4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub localized_original: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub localized_default: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub localized_external: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub localized_forced: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub localized_undefined: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub localized_hearing_impaired: Option<&'static str>,
    /// `Embed` for a subtitle inside the file (Caramel only offers Direct Play), `External`
    /// for a subtitle file next to the video (CAR-210).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_method: Option<&'static str>,
    /// Where an app downloads an external subtitle (set by `PlaybackInfo` only, like Jellyfin).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_external_url: Option<bool>,
    /// Path of an external subtitle file, as Jellyfin sends it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub is_text_subtitle_stream: bool,
    pub supports_external_stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_layout: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bit_rate: Option<i64>,
    pub video_range: &'static str,
    pub video_range_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dv_profile: Option<i32>,
}

/// ffmpeg's profile name of a Dolby Atmos audio track (what Jellyfin reports as `Profile`).
fn atmos_profile(track: &MediaTrack) -> Option<&'static str> {
    if track.kind != TrackKind::Audio || !track.atmos {
        return None;
    }
    match track.codec.as_str() {
        "truehd" => Some("Dolby TrueHD + Dolby Atmos"),
        "eac3" | "ec3" => Some("Dolby Digital Plus + Dolby Atmos"),
        _ => None,
    }
}

/// Map Caramel's canonical codec names to the ffmpeg names Jellyfin clients expect.
fn jf_codec(codec: &str) -> String {
    match codec {
        "srt" => "subrip".to_owned(),
        "pgs" => "PGSSUB".to_owned(),
        "vobsub" => "dvdsub".to_owned(),
        "pcm" => "pcm_s16le".to_owned(),
        other => other.to_owned(),
    }
}

fn channel_layout(channels: i32) -> Option<String> {
    match channels {
        1 => Some("mono".to_owned()),
        2 => Some("stereo".to_owned()),
        6 => Some("5.1".to_owned()),
        8 => Some("7.1".to_owned()),
        _ => None,
    }
}

fn language_label(language: Option<&str>) -> Option<String> {
    let lang = language?.trim();
    if lang.is_empty() || lang.eq_ignore_ascii_case("und") {
        return None;
    }
    Some(lang.to_owned())
}

impl MediaStreamDto {
    #[must_use]
    pub fn from_track(track: &MediaTrack) -> Self {
        let codec = jf_codec(&track.codec);
        let language = language_label(track.language.as_deref());
        let (kind, display_title, is_text) = match track.kind {
            TrackKind::Video => {
                let res = match track.height {
                    Some(h) if h >= 2000 => "4K".to_owned(),
                    Some(h) => format!("{h}p"),
                    None => String::new(),
                };
                let range = match track.hdr_format {
                    Some(HdrFormat::DolbyVision) => " Dolby Vision",
                    Some(HdrFormat::Hdr10Plus) => " HDR10+",
                    Some(HdrFormat::Hdr10) => " HDR10",
                    Some(HdrFormat::Hlg) => " HLG",
                    _ => "",
                };
                let title = format!("{res} {}{range}", codec.to_ascii_uppercase());
                ("Video", title.trim().to_owned(), false)
            }
            TrackKind::Audio => {
                let layout = track.channels.and_then(channel_layout).unwrap_or_default();
                let lang = language.clone().unwrap_or_else(|| "Unknown".to_owned());
                // Like Jellyfin, an Atmos track is named by its profile instead of its codec.
                let name =
                    atmos_profile(track).map_or_else(|| codec.to_ascii_uppercase(), str::to_owned);
                let title = format!("{lang} - {name} {layout}");
                ("Audio", title.trim().to_owned(), false)
            }
            TrackKind::Subtitle => {
                let lang = language.clone().unwrap_or_else(|| "Unknown".to_owned());
                let forced = if track.is_forced { " (Forced)" } else { "" };
                // Jellyfin 12.4 names a subtitle file next to the video
                // `English - SUBRIP - External` (checked).
                let external = if track.external_path.is_some() {
                    " - External"
                } else {
                    ""
                };
                let title = format!("{lang} - {}{forced}{external}", codec.to_ascii_uppercase());
                let text = matches!(track.codec.as_str(), "srt" | "ass" | "ssa" | "webvtt");
                ("Subtitle", title, text)
            }
        };
        let (video_range, video_range_type) = match (track.kind, track.hdr_format) {
            (TrackKind::Video, Some(HdrFormat::DolbyVision)) => match track.dv_profile {
                Some(7) => ("HDR", "DOVIWithEL"),
                Some(8) => ("HDR", "DOVIWithHDR10"),
                _ => ("HDR", "DOVI"),
            },
            (TrackKind::Video, Some(HdrFormat::Hdr10Plus)) => ("HDR", "HDR10Plus"),
            (TrackKind::Video, Some(HdrFormat::Hdr10)) => ("HDR", "HDR10"),
            (TrackKind::Video, Some(HdrFormat::Hlg)) => ("HDR", "HLG"),
            (TrackKind::Video, _) => ("SDR", "SDR"),
            _ => ("Unknown", "Unknown"),
        };
        let is_subtitle = track.kind == TrackKind::Subtitle;
        let is_video = track.kind == TrackKind::Video;
        let is_external = is_subtitle && track.external_path.is_some();
        Self {
            index: track.stream_index,
            kind,
            codec,
            language,
            title: track.title.clone(),
            display_title,
            profile: atmos_profile(track),
            is_default: track.is_default,
            is_forced: track.is_forced,
            is_external,
            is_interlaced: false,
            is_avc: is_video && track.codec == "h264",
            is_hearing_impaired: false,
            is_original: false,
            audio_spatial_format: if atmos_profile(track).is_some() {
                "DolbyAtmos"
            } else {
                "None"
            },
            localized_language: if is_video {
                None
            } else {
                track
                    .language
                    .as_deref()
                    .and_then(super::extras::language_name)
            },
            localized_original: (track.kind == TrackKind::Audio).then_some("Original"),
            localized_default: (!is_video).then_some("Default"),
            localized_external: (!is_video).then_some("External"),
            localized_forced: is_subtitle.then_some("Forced"),
            localized_undefined: is_subtitle.then_some("Undefined"),
            localized_hearing_impaired: is_subtitle.then_some("Hearing Impaired"),
            delivery_method: if is_external {
                Some("External")
            } else {
                is_subtitle.then_some("Embed")
            },
            delivery_url: None,
            is_external_url: None,
            path: if is_external {
                track.external_path.clone()
            } else {
                None
            },
            is_text_subtitle_stream: is_text,
            supports_external_stream: is_external,
            width: track.width,
            height: track.height,
            channels: track.channels,
            channel_layout: track.channels.and_then(channel_layout),
            bit_rate: track.bitrate_bps,
            video_range,
            video_range_type,
            dv_profile: track.dv_profile,
        }
    }

    /// Builds a virtual Night Mode / Clear Dialogue `MediaStreamDto` sibling for an eligible
    /// AC-3 / E-AC-3 track (`CAR-89`). Its deterministic `Index` is
    /// `NIGHT_MODE_STREAM_INDEX_OFFSET + track.stream_index`.
    #[must_use]
    pub fn night_mode_from_track(track: &MediaTrack) -> Self {
        let language = language_label(track.language.as_deref());
        let display_title = night_mode_display_title(track.language.as_deref());
        Self {
            index: NIGHT_MODE_STREAM_INDEX_OFFSET + track.stream_index,
            kind: "Audio",
            codec: "opus".to_owned(),
            language,
            title: Some(display_title.clone()),
            display_title,
            profile: None,
            is_default: false,
            is_forced: false,
            is_external: false,
            is_interlaced: false,
            is_avc: false,
            is_hearing_impaired: false,
            is_original: false,
            audio_spatial_format: "None",
            localized_language: track
                .language
                .as_deref()
                .and_then(super::extras::language_name),
            localized_original: Some("Original"),
            localized_default: Some("Default"),
            localized_external: Some("External"),
            localized_forced: None,
            localized_undefined: None,
            localized_hearing_impaired: None,
            delivery_method: None,
            delivery_url: None,
            is_external_url: None,
            path: None,
            is_text_subtitle_stream: false,
            supports_external_stream: false,
            width: None,
            height: None,
            channels: Some(2),
            channel_layout: Some("stereo".to_owned()),
            bit_rate: Some(160_000),
            video_range: "Unknown",
            video_range_type: "Unknown",
            dv_profile: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct MediaSourceDto {
    pub id: String,
    pub protocol: &'static str,
    #[serde(rename = "Type")]
    pub kind: &'static str,
    pub name: String,
    pub container: String,
    pub size: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_time_ticks: Option<i64>,
    pub is_remote: bool,
    pub e_tag: String,
    pub read_at_native_framerate: bool,
    pub ignore_dts: bool,
    pub ignore_index: bool,
    pub gen_pts_input: bool,
    pub supports_direct_play: bool,
    pub supports_direct_stream: bool,
    pub supports_transcoding: bool,
    pub requires_opening: bool,
    pub requires_closing: bool,
    pub requires_looping: bool,
    pub supports_probing: bool,
    pub is_infinite_stream: bool,
    pub use_most_compatible_transcoding_profile: bool,
    pub has_segments: bool,
    pub video_type: &'static str,
    pub path: String,
    pub formats: Vec<String>,
    pub media_attachments: Vec<String>,
    pub required_http_headers: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcoding_url: Option<String>,
    pub transcoding_sub_protocol: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcoding_container: Option<&'static str>,
    pub media_streams: Vec<MediaStreamDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_audio_stream_index: Option<i32>,
    pub default_subtitle_stream_index: i32,
}

/// Container name as Jellyfin reports it (`mkv`, `mp4`, …).
fn jf_container(container: &str) -> String {
    match container.trim().to_ascii_lowercase().as_str() {
        "matroska" => "mkv".to_owned(),
        "mp4" | "m4v" | "mov" => "mp4".to_owned(),
        // Jellyfin names both MPEG-TS and Blu-ray M2TS `ts` (FFmpeg's `mpegts`).
        "ts" | "m2ts" => "ts".to_owned(),
        other => other.to_owned(),
    }
}

impl MediaSourceDto {
    /// Points every subtitle file next to the video at
    /// `/Videos/{item}/{source}/Subtitles/{index}/0/Stream.{srt|vtt}`, as Jellyfin's
    /// `PlaybackInfo` does (CAR-210). `query` signs the link (`tag=…`): Jellyfin puts the
    /// session token there; a stream ticket for this item only is enough.
    ///
    /// `external_formats` are the formats the app's `DeviceProfile` takes as `External`
    /// subtitles (lowercase): an app that takes only `vtt` gets an `.srt` file as `vtt`, and
    /// the other way round; the route converts.
    pub fn set_subtitle_delivery_urls(
        &mut self,
        item_id: Uuid,
        query: &str,
        external_formats: &[String],
    ) {
        let takes = |names: [&str; 2]| external_formats.iter().any(|f| names.contains(&f.as_str()));
        let (takes_srt, takes_vtt) = (takes(["srt", "subrip"]), takes(["vtt", "webvtt"]));
        let source = self.id.clone();
        for stream in &mut self.media_streams {
            if !stream.is_external {
                continue;
            }
            let is_vtt = stream.codec == "webvtt";
            let as_vtt = if is_vtt {
                takes_vtt || !takes_srt
            } else {
                takes_vtt && !takes_srt
            };
            let ext = if as_vtt { "vtt" } else { "srt" };
            stream.delivery_url = Some(format!(
                "/Videos/{}/{source}/Subtitles/{}/0/Stream.{ext}?{query}",
                jf_id(item_id),
                stream.index
            ));
            stream.is_external_url = Some(false);
        }
    }

    #[must_use]
    pub fn from_file(item: &MediaItem, file: &MediaFile, tracks: &[MediaTrack]) -> Self {
        Self::from_file_with_night_mode(item, file, tracks, true)
    }

    #[must_use]
    pub fn from_file_with_night_mode(
        item: &MediaItem,
        file: &MediaFile,
        tracks: &[MediaTrack],
        show_night_mode_tracks: bool,
    ) -> Self {
        // Subtitle files next to the video (`stream_index` from 10 000) come after the
        // container's own streams. Jellyfin lists them first and renumbers the others; Caramel
        // keeps the container's numbers, which apps send back as `AudioStreamIndex` (CAR-210).
        let mut file_tracks: Vec<&MediaTrack> = tracks
            .iter()
            .filter(|t| t.media_file_id == file.id && has_own_stream(t))
            .collect();
        file_tracks.sort_by_key(|t| t.stream_index);
        let audio: Vec<&&MediaTrack> = file_tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .collect();
        let default_audio = audio
            .iter()
            .find(|t| t.is_default)
            .or_else(|| audio.first())
            .map(|t| t.stream_index);
        // Jellyfin's "Default" subtitle mode (`MediaStreamSelector`, 12.4): the first file next
        // to the video, else the default track, else a forced one (CAR-210).
        let default_subtitle = file_tracks
            .iter()
            .filter(|t| {
                t.kind == TrackKind::Subtitle
                    && (t.external_path.is_some() || t.is_default || t.is_forced)
            })
            .min_by_key(|t| {
                (
                    t.external_path.is_none(),
                    !t.is_default,
                    !t.is_forced,
                    t.stream_index,
                )
            })
            .map_or(-1, |t| t.stream_index);
        let name = std::path::Path::new(&file.path)
            .file_stem()
            .map_or_else(|| item.title.clone(), |s| s.to_string_lossy().into_owned());
        let container = jf_container(&file.container);
        let mut media_streams: Vec<MediaStreamDto> = file_tracks
            .iter()
            .copied()
            .map(MediaStreamDto::from_track)
            .collect();
        // The virtual Night Mode track needs the server's remux, which reads MKV and MP4 only.
        if show_night_mode_tracks && (is_hls_container(file) || is_mp4_container(file)) {
            media_streams.extend(
                file_tracks
                    .iter()
                    .copied()
                    .filter(|t| supports_night_mode_track(t))
                    .map(MediaStreamDto::night_mode_from_track),
            );
        }
        Self {
            id: jf_id(file.id),
            protocol: "File",
            kind: "Default",
            name,
            container,
            size: file.size_bytes,
            bitrate: file.bitrate_bps,
            run_time_ticks: file
                .duration_seconds
                .map(|d| (d * TICKS_PER_SECOND as f64) as i64),
            is_remote: false,
            e_tag: format!("{:x}", file.modified_at.timestamp()),
            read_at_native_framerate: false,
            ignore_dts: false,
            ignore_index: false,
            gen_pts_input: false,
            supports_direct_play: true,
            // DirectStream in Jellyfin requires a TranscodingUrl; Caramel serves static Direct Play only.
            supports_direct_stream: false,
            supports_transcoding: false,
            requires_opening: false,
            requires_closing: false,
            requires_looping: false,
            supports_probing: true,
            is_infinite_stream: false,
            use_most_compatible_transcoding_profile: false,
            has_segments: false,
            video_type: "VideoFile",
            path: file.path.clone(),
            formats: Vec::new(),
            media_attachments: Vec::new(),
            required_http_headers: BTreeMap::new(),
            transcoding_url: None,
            transcoding_sub_protocol: "http",
            transcoding_container: None,
            media_streams,
            default_audio_stream_index: default_audio,
            default_subtitle_stream_index: default_subtitle,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PersonDto {
    pub name: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(rename = "Type")]
    pub kind: &'static str,
}

impl PersonDto {
    #[must_use]
    pub fn from_credit(credit: &PersonCredit) -> Self {
        Self {
            name: credit.person_name.clone(),
            id: jf_id(credit.id),
            role: credit.character_name.clone(),
            kind: match credit.role {
                CreditRole::Director => "Director",
                CreditRole::Creator => "Writer",
                CreditRole::Actor => "Actor",
            },
        }
    }
}

/// Jellyfin `NameGuidPair`: a genre (or studio) of an item, with the id of its by-name item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct NameIdPair {
    pub name: String,
    pub id: String,
}

impl NameIdPair {
    #[must_use]
    pub fn genre(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            id: super::extras::genre_id(name),
        }
    }
}

/// Jellyfin `ChapterInfo`: a chapter mark of the file. Caramel makes no chapter images, so
/// `ImagePath` and `ImageTag` are left out and the image date is .NET's `DateTime.MinValue`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct ChapterDto {
    pub start_position_ticks: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub image_date_modified: &'static str,
}

impl ChapterDto {
    /// Chapter starting `start_ms` milliseconds into the file.
    #[must_use]
    pub fn new(start_ms: u64, name: Option<String>) -> Self {
        Self {
            start_position_ticks: i64::try_from(start_ms)
                .unwrap_or(i64::MAX / 10_000)
                .saturating_mul(10_000),
            name,
            image_date_modified: "0001-01-01T00:00:00.0000000Z",
        }
    }
}

/// Jellyfin `TrickplayInfoDto`: one set of preview thumbnails laid out in tile sheets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct TrickplayInfoDto {
    /// Width of one thumbnail, in pixels.
    pub width: i32,
    /// Height of one thumbnail, in pixels.
    pub height: i32,
    /// Thumbnails per row of a tile sheet.
    pub tile_width: i32,
    /// Rows of a tile sheet.
    pub tile_height: i32,
    /// Thumbnails in the whole set.
    pub thumbnail_count: i32,
    /// Milliseconds between two thumbnails.
    pub interval: i32,
    /// Peak bits per second of the tile sheets, as an HLS `BANDWIDTH`.
    pub bandwidth: i32,
}

/// Jellyfin `BaseItemDto`, restricted to the fields Caramel can fill.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct BaseItemDto {
    pub name: String,
    pub server_id: String,
    pub id: String,
    #[serde(rename = "Type")]
    pub kind: &'static str,
    pub is_folder: bool,
    /// `Video` for movies and episodes, `Unknown` for folders, like Jellyfin.
    pub media_type: &'static str,
    pub etag: String,
    pub can_delete: bool,
    pub can_download: bool,
    /// Always `null`: Caramel has no channels. Jellyfin sends the field anyway.
    pub channel_id: Option<String>,
    pub play_access: &'static str,
    pub display_preferences_id: String,
    pub enable_media_source_display: bool,
    pub external_urls: Vec<String>,
    pub genres: Vec<String>,
    pub genre_items: Vec<NameIdPair>,
    pub studios: Vec<String>,
    pub tags: Vec<String>,
    pub remote_trailers: Vec<String>,
    pub locked_fields: Vec<String>,
    pub lock_data: bool,
    pub local_trailer_count: i32,
    pub special_feature_count: i32,
    /// BlurHash of each picture, by image type then image tag, as Jellyfin sends it:
    /// `{"Primary": {"<tag>": "<hash>"}}` (`CAR-343`).
    pub image_blur_hashes: BTreeMap<&'static str, BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub production_locations: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub air_days: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recursive_item_count: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_type: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_subtitles: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
    /// Always sent: Jellyfin 12 sends it on every item, folders included. Filled with the
    /// file's chapters on the details of a movie or an episode only (`GET /Items/{id}`).
    pub chapters: Vec<ChapterDto>,
    /// Preview thumbnails per media source id, then per thumbnail width. Empty until every
    /// thumbnail of the default version has been prepared (see `jellyfin::trickplay`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trickplay: Option<BTreeMap<String, BTreeMap<String, TrickplayInfoDto>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection_type: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    pub taglines: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub production_year: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub premiere_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_created: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub community_rating: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_time_ticks: Option<i64>,
    pub provider_ids: BTreeMap<&'static str, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_index_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child_count: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location_type: Option<&'static str>,
    pub image_tags: BTreeMap<&'static str, String>,
    pub backdrop_image_tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_primary_image_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_backdrop_item_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parent_backdrop_image_tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_logo_item_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_logo_image_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_data: Option<UserItemDataDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_sources: Option<Vec<MediaSourceDto>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_streams: Option<Vec<MediaStreamDto>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub people: Option<Vec<PersonDto>>,
}

/// Everything needed to describe one catalog item to a Jellyfin client.
pub struct ItemContext<'a> {
    pub server_id: &'a str,
    pub item: &'a MediaItem,
    /// Season (for an episode) — used for `SeasonId`/`SeasonName`.
    pub season: Option<&'a MediaItem>,
    /// Series (for a season or an episode) — used for series-level fields and art fallback.
    pub series: Option<&'a MediaItem>,
    pub progress: Option<&'a WatchProgress>,
    pub child_count: Option<i32>,
    pub unplayed_count: Option<i32>,
    /// Episodes below a series or season; a folder is played once all are.
    pub episode_count: Option<i32>,
    /// Files and tracks, only when `MediaSources` should be included.
    pub media: Option<(&'a [MediaFile], &'a [MediaTrack])>,
    pub credits: Option<&'a [PersonCredit]>,
    /// Genres of the item itself (movies and series have some).
    pub genres: &'a [String],
    /// Whether virtual Night Mode audio tracks should be appended to `MediaStreams`.
    pub show_night_mode_tracks: bool,
    /// BlurHashes of the cached pictures, for `ImageBlurHashes` (`None`: none sent).
    pub blur_hashes: Option<&'a crate::blurhash::BlurHashes>,
}

#[must_use]
pub fn jf_kind(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Movie => "Movie",
        MediaKind::Series => "Series",
        MediaKind::Season => "Season",
        MediaKind::Episode => "Episode",
    }
}

/// Jellyfin `PremiereDate`: the full release date when known, else January 1st of the year.
/// `SortBy=PremiereDate` sorts on this same value so the order matches what clients see.
#[must_use]
pub fn premiere_date(item: &MediaItem) -> Option<String> {
    item.release_date
        .as_deref()
        .filter(|d| !d.is_empty())
        .map(|d| format!("{d}T00:00:00.000Z"))
        .or_else(|| item.year.map(|y| format!("{y:04}-01-01T00:00:00.000Z")))
}

/// Fill `ImageBlurHashes` for every picture whose tag the item carries: its poster, its
/// backdrop (an episode's own image, sent as its Primary and Thumb) and its series' poster
/// and backdrop. Logos get none. A picture not hashed yet is left out: the apps then show
/// their usual placeholder.
fn add_blur_hashes(
    dto: &mut BaseItemDto,
    hashes: &crate::blurhash::BlurHashes,
    item: &MediaItem,
    series: Option<&MediaItem>,
) {
    let backdrop_types: &[&'static str] = if item.kind == MediaKind::Episode {
        &["Primary", "Thumb"]
    } else {
        &["Backdrop"]
    };
    let mut pictures: Vec<(&[&'static str], Option<&str>, DateTime<Utc>)> = vec![
        (&["Primary"], item.poster_path.as_deref(), item.updated_at),
        (
            backdrop_types,
            item.backdrop_path.as_deref(),
            item.updated_at,
        ),
    ];
    if let Some(series) = series {
        pictures.push((
            &["Primary"],
            series.poster_path.as_deref(),
            series.updated_at,
        ));
        pictures.push((
            &["Backdrop"],
            series.backdrop_path.as_deref(),
            series.updated_at,
        ));
    }
    for (types, raw, updated_at) in pictures {
        let Some(hash) = artwork_filename(raw).and_then(|file| hashes.get(&file)) else {
            continue;
        };
        let Some(tag) = image_tag(raw, updated_at) else {
            continue;
        };
        for kind in types {
            dto.image_blur_hashes
                .entry(kind)
                .or_default()
                .insert(tag.clone(), hash.clone());
        }
    }
}

#[must_use]
pub fn build_item(ctx: &ItemContext<'_>) -> BaseItemDto {
    let item = ctx.item;
    let is_folder = matches!(item.kind, MediaKind::Series | MediaKind::Season);
    let mut dto = BaseItemDto {
        name: item.title.clone(),
        server_id: ctx.server_id.to_owned(),
        id: jf_id(item.id),
        kind: jf_kind(item.kind),
        is_folder,
        media_type: if is_folder { "Unknown" } else { "Video" },
        etag: format!("{:x}", item.updated_at.timestamp_micros()),
        can_download: !is_folder,
        play_access: "Full",
        display_preferences_id: jf_id(item.id),
        enable_media_source_display: true,
        genres: ctx.genres.to_vec(),
        genre_items: ctx.genres.iter().map(|g| NameIdPair::genre(g)).collect(),
        production_locations: (item.kind == MediaKind::Movie).then(Vec::new),
        air_days: (item.kind == MediaKind::Series).then(Vec::new),
        recursive_item_count: ctx.episode_count,
        video_type: (!is_folder).then_some("VideoFile"),
        sort_name: Some(item.sort_title.clone()),
        original_title: item.original_title.clone(),
        overview: item.overview.clone(),
        taglines: item.tagline.iter().cloned().collect(),
        production_year: item.year,
        premiere_date: premiere_date(item),
        date_created: Some(jf_date(item.added_at)),
        community_rating: item.rating,
        run_time_ticks: item.runtime_seconds.map(|s| s * TICKS_PER_SECOND),
        // Top-level items hang off their library, as in Jellyfin.
        parent_id: Some(jf_id(item.parent_id.unwrap_or(item.library_id))),
        index_number: match item.kind {
            MediaKind::Season => item.season_number,
            MediaKind::Episode => item.episode_number,
            _ => None,
        },
        parent_index_number: (item.kind == MediaKind::Episode)
            .then_some(item.season_number)
            .flatten(),
        child_count: ctx.child_count.or((!is_folder).then_some(0)),
        location_type: Some("FileSystem"),
        ..BaseItemDto::default()
    };

    if let Some(tmdb) = item.tmdb_id {
        dto.provider_ids.insert("Tmdb", tmdb.to_string());
    }
    if let Some(imdb) = item.imdb_id.as_deref().filter(|s| !s.is_empty()) {
        dto.provider_ids.insert("Imdb", imdb.to_owned());
    }

    if let Some(tag) = image_tag(item.poster_path.as_deref(), item.updated_at) {
        dto.image_tags.insert("Primary", tag);
    }
    if let Some(tag) = image_tag(item.logo_path.as_deref(), item.updated_at) {
        dto.image_tags.insert("Logo", tag);
    }
    if let Some(tag) = image_tag(item.backdrop_path.as_deref(), item.updated_at) {
        if item.kind == MediaKind::Episode {
            // An episode's own image (its still) is its Primary and Thumb image, as in
            // Jellyfin; its backdrop stays the full-size series one (ParentBackdrop).
            if !dto.image_tags.contains_key("Primary") {
                dto.image_tags.insert("Primary", tag.clone());
            }
            dto.image_tags.insert("Thumb", tag);
        } else {
            dto.backdrop_image_tags.push(tag);
        }
    }

    if let Some(series) = ctx.series {
        dto.series_id = Some(jf_id(series.id));
        dto.series_name = Some(series.title.clone());
        dto.series_primary_image_tag = image_tag(series.poster_path.as_deref(), series.updated_at);
        if let Some(tag) = image_tag(series.backdrop_path.as_deref(), series.updated_at) {
            dto.parent_backdrop_item_id = Some(jf_id(series.id));
            dto.parent_backdrop_image_tags.push(tag);
        }
        if let Some(tag) = image_tag(series.logo_path.as_deref(), series.updated_at) {
            dto.parent_logo_item_id = Some(jf_id(series.id));
            dto.parent_logo_image_tag = Some(tag);
        }
        // Seasons rarely carry their own poster: show the series one instead.
        if item.kind == MediaKind::Season
            && !dto.image_tags.contains_key("Primary")
            && let Some(tag) = dto.series_primary_image_tag.clone()
        {
            dto.image_tags.insert("Primary", tag);
        }
    }
    if let Some(hashes) = ctx.blur_hashes {
        add_blur_hashes(&mut dto, hashes, item, ctx.series);
    }
    if let Some(season) = ctx.season {
        dto.season_id = Some(jf_id(season.id));
        dto.season_name = Some(season.title.clone());
    }

    let mut user_data = UserItemDataDto::from_progress(item.id, ctx.progress);
    user_data.unplayed_item_count = ctx.unplayed_count;
    if is_folder && let Some(unplayed) = ctx.unplayed_count {
        let total = ctx.episode_count.unwrap_or(0);
        user_data.played = unplayed == 0 && total > 0;
        user_data.played_percentage = Some(if total > 0 {
            f64::from(total - unplayed) / f64::from(total) * 100.0
        } else {
            0.0
        });
    }
    dto.user_data = Some(user_data);

    if let Some((files, tracks)) = ctx.media {
        let sources: Vec<MediaSourceDto> = order_files(files, tracks)
            .into_iter()
            .map(|f| {
                MediaSourceDto::from_file_with_night_mode(
                    item,
                    f,
                    tracks,
                    ctx.show_night_mode_tracks,
                )
            })
            .collect();
        if let Some(first) = sources.first() {
            dto.path = Some(first.path.clone());
            dto.trickplay = Some(BTreeMap::new());
            let has_subtitles = first.media_streams.iter().any(|s| s.kind == "Subtitle");
            dto.has_subtitles = has_subtitles.then_some(true);
            if let Some(video) = first.media_streams.iter().find(|s| s.kind == "Video") {
                dto.width = video.width;
                dto.height = video.height;
            }
            dto.container = Some(first.container.clone());
            dto.media_streams = Some(first.media_streams.clone());
            if dto.run_time_ticks.is_none() {
                dto.run_time_ticks = first.run_time_ticks;
            }
        }
        dto.media_sources = Some(sources);
    }

    if let Some(credits) = ctx.credits {
        let mut sorted: Vec<&PersonCredit> = credits.iter().collect();
        sorted.sort_by_key(|c| (c.role, c.display_order));
        dto.people = Some(sorted.into_iter().map(PersonDto::from_credit).collect());
    }

    dto
}

/// Media files in the order clients should see them: Caramel's preferred version first.
#[must_use]
pub fn order_files<'a>(files: &'a [MediaFile], tracks: &[MediaTrack]) -> Vec<&'a MediaFile> {
    let preferred = crate::playback::preferred_playback_file(files, tracks).map(|f| f.id);
    let mut ordered: Vec<&MediaFile> = files.iter().collect();
    ordered.sort_by_key(|f| Some(f.id) != preferred);
    ordered
}

/// A library exposed as a Jellyfin "view" (`CollectionFolder`).
#[must_use]
pub fn build_view(server_id: &str, library: &Library, child_count: i32) -> BaseItemDto {
    BaseItemDto {
        name: library.name.clone(),
        server_id: server_id.to_owned(),
        id: jf_id(library.id),
        kind: "CollectionFolder",
        is_folder: true,
        media_type: "Unknown",
        etag: format!("{:x}", library.updated_at.timestamp_micros()),
        play_access: "Full",
        display_preferences_id: jf_id(library.id),
        enable_media_source_display: true,
        people: Some(Vec::new()),
        user_data: Some(UserItemDataDto::from_progress(library.id, None)),
        collection_type: Some(match library.kind {
            LibraryKind::Movies => "movies",
            LibraryKind::Shows => "tvshows",
        }),
        sort_name: Some(library.name.to_lowercase()),
        date_created: Some(jf_date(library.created_at)),
        child_count: Some(child_count),
        location_type: Some("FileSystem"),
        ..BaseItemDto::default()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct QueryResult<T> {
    pub items: Vec<T>,
    pub total_record_count: usize,
    pub start_index: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct UserDto {
    pub name: String,
    pub server_id: String,
    pub id: String,
    pub has_password: bool,
    pub has_configured_password: bool,
    pub has_configured_easy_password: bool,
    pub enable_auto_login: bool,
    pub last_login_date: String,
    pub last_activity_date: String,
    pub configuration: Value,
    pub policy: Value,
}

impl UserDto {
    /// Same fields as a Jellyfin 10.11 user. The values describe what Caramel really
    /// allows: playback and downloads, no transcoding, Live TV, SyncPlay or deletion.
    #[must_use]
    pub fn from_user(server_id: &str, user: &User) -> Self {
        let now = jf_date(Utc::now());
        Self {
            name: user.display_name.clone(),
            server_id: server_id.to_owned(),
            id: jf_id(user.id),
            has_password: true,
            has_configured_password: true,
            has_configured_easy_password: false,
            enable_auto_login: false,
            last_login_date: now.clone(),
            last_activity_date: now,
            configuration: json!({
                "PlayDefaultAudioTrack": true,
                "SubtitleLanguagePreference": "",
                "DisplayMissingEpisodes": false,
                "GroupedFolders": [],
                "SubtitleMode": "Default",
                "DisplayCollectionsView": false,
                "EnableLocalPassword": false,
                "OrderedViews": [],
                "LatestItemsExcludes": [],
                "MyMediaExcludes": [],
                "HidePlayedInLatest": true,
                "RememberAudioSelections": true,
                "RememberSubtitleSelections": true,
                "EnableNextEpisodeAutoPlay": true,
                "CastReceiverId": "F007D354",
            }),
            policy: user_policy(user.role == UserRole::Admin),
        }
    }
}

/// What a Caramel user may do, in Jellyfin's terms. Built in two halves: one `json!`
/// call with this many keys exceeds the macro recursion limit.
fn user_policy(is_admin: bool) -> Value {
    let mut policy = json!({
        "IsAdministrator": is_admin,
        "IsHidden": false,
        "EnableCollectionManagement": false,
        "EnableSubtitleManagement": false,
        "EnableLyricManagement": false,
        "IsDisabled": false,
        "BlockedTags": [],
        "AllowedTags": [],
        "EnableUserPreferenceAccess": true,
        "AccessSchedules": [],
        "BlockUnratedItems": [],
        "EnableRemoteControlOfOtherUsers": false,
        "EnableSharedDeviceControl": false,
        "EnableRemoteAccess": true,
        "EnableLiveTvManagement": false,
        "EnableLiveTvAccess": false,
        "EnableMediaPlayback": true,
        "EnableAudioPlaybackTranscoding": false,
        "EnableVideoPlaybackTranscoding": false,
        "EnablePlaybackRemuxing": false,
        "ForceRemoteSourceTranscoding": false,
    });
    let more = json!({
        "EnableContentDeletion": false,
        "EnableContentDeletionFromFolders": [],
        "EnableContentDownloading": true,
        "EnableSyncTranscoding": false,
        "EnableMediaConversion": false,
        "EnabledDevices": [],
        "EnableAllDevices": true,
        "EnabledChannels": [],
        "EnableAllChannels": false,
        "EnabledFolders": [],
        "EnableAllFolders": true,
        "InvalidLoginAttemptCount": 0,
        "LoginAttemptsBeforeLockout": -1,
        "MaxActiveSessions": 0,
        "EnablePublicSharing": false,
        "BlockedMediaFolders": [],
        "BlockedChannels": [],
        "RemoteClientBitrateLimit": 0,
        "AuthenticationProviderId":
            "Jellyfin.Server.Implementations.Users.DefaultAuthenticationProvider",
        "PasswordResetProviderId":
            "Jellyfin.Server.Implementations.Users.DefaultPasswordResetProvider",
        "SyncPlayAccess": "None",
    });
    if let (Some(policy), Value::Object(more)) = (policy.as_object_mut(), more) {
        policy.extend(more);
    }
    policy
}

/// Whether an app that opens the file finds this track under its number. The other languages of
/// a TV recording's subtitle stream share the stream of the first one: apps read them from the
/// file themselves, so only the first one is listed.
pub(super) fn has_own_stream(track: &MediaTrack) -> bool {
    track.external_path.is_some()
        || track.stream_index < caramel_probe::ts::MORE_SUBTITLES_STREAM_INDEX
}

/// Index of a user's watch progress rows by media item id.
pub type ProgressMap = HashMap<Uuid, WatchProgress>;

#[cfg(test)]
mod atmos_tests {
    use super::*;

    fn audio(codec: &str, channels: i32, atmos: bool) -> MediaTrack {
        MediaTrack {
            id: Uuid::new_v4(),
            media_file_id: Uuid::new_v4(),
            stream_index: 1,
            kind: TrackKind::Audio,
            codec: codec.to_owned(),
            language: Some("eng".to_owned()),
            title: None,
            is_default: true,
            is_forced: false,
            width: None,
            height: None,
            hdr_format: None,
            dv_profile: None,
            channels: Some(channels),
            bitrate_bps: None,
            atmos,
            external_path: None,
        }
    }

    #[test]
    fn atmos_tracks_report_profile_spatial_format_and_title() {
        let eac3 = MediaStreamDto::from_track(&audio("eac3", 6, true));
        assert_eq!(eac3.profile, Some("Dolby Digital Plus + Dolby Atmos"));
        assert_eq!(eac3.audio_spatial_format, "DolbyAtmos");
        assert!(
            eac3.display_title
                .contains("Dolby Digital Plus + Dolby Atmos"),
            "{}",
            eac3.display_title
        );

        let truehd = MediaStreamDto::from_track(&audio("truehd", 8, true));
        assert_eq!(truehd.profile, Some("Dolby TrueHD + Dolby Atmos"));
        assert_eq!(truehd.audio_spatial_format, "DolbyAtmos");
    }

    #[test]
    fn plain_tracks_keep_their_codec_title() {
        let eac3 = MediaStreamDto::from_track(&audio("eac3", 6, false));
        assert_eq!(eac3.profile, None);
        assert_eq!(eac3.audio_spatial_format, "None");
        assert!(
            eac3.display_title.contains("EAC3"),
            "{}",
            eac3.display_title
        );
        let json = serde_json::to_value(&eac3).unwrap();
        assert!(json.get("Profile").is_none());
    }

    #[test]
    fn a_language_without_a_stream_of_its_own_is_not_listed() {
        let at = |stream_index, external: Option<&str>| MediaTrack {
            stream_index,
            kind: TrackKind::Subtitle,
            external_path: external.map(str::to_owned),
            ..audio("dvb_teletext", 0, false)
        };
        assert!(has_own_stream(&at(3, None)));
        assert!(!has_own_stream(&at(5_000, None)));
        assert!(has_own_stream(&at(10_000, Some("/film.en.srt"))));
    }

    #[test]
    fn night_mode_is_offered_only_where_the_server_can_remux() {
        let item = MediaItem {
            id: Uuid::new_v4(),
            library_id: Uuid::nil(),
            parent_id: None,
            kind: caramel_core::MediaKind::Movie,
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
            added_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };
        let streams = |container: &str| {
            let file = MediaFile {
                id: Uuid::new_v4(),
                media_item_id: item.id,
                path: format!("/films/Film.{container}"),
                size_bytes: 1,
                container: container.to_owned(),
                duration_seconds: None,
                bitrate_bps: None,
                modified_at: chrono::Utc::now(),
                created_at: chrono::Utc::now(),
            };
            let mut aac = audio("aac", 6, false);
            aac.media_file_id = file.id;
            MediaSourceDto::from_file_with_night_mode(&item, &file, &[aac], true)
                .media_streams
                .len()
        };
        assert_eq!(streams("mkv"), 2, "the real track and the Night Mode one");
        assert_eq!(streams("ts"), 1, "no remux for TS yet: the real track only");
    }
}
