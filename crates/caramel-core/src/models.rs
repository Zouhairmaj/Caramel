//! Core domain models shared across Caramel crates.

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::CaramelError;

/// Kind of media library configured by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryKind {
    Movies,
    Shows,
}

impl LibraryKind {
    /// Canonical lowercase representation stored in SQLite.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Movies => "movies",
            Self::Shows => "shows",
        }
    }
}

impl fmt::Display for LibraryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LibraryKind {
    type Err = CaramelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "movies" => Ok(Self::Movies),
            "shows" => Ok(Self::Shows),
            other => Err(CaramelError::Validation(format!(
                "unknown library kind: {other}"
            ))),
        }
    }
}

/// A configured media library pointing to a directory on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    pub id: Uuid,
    pub name: String,
    pub kind: LibraryKind,
    pub root_path: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// High-level media item kind recognized by Caramel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Movie,
    Series,
    Season,
    Episode,
}

impl MediaKind {
    /// Canonical lowercase representation stored in SQLite.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "series",
            Self::Season => "season",
            Self::Episode => "episode",
        }
    }
}

impl fmt::Display for MediaKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MediaKind {
    type Err = CaramelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "movie" => Ok(Self::Movie),
            "series" => Ok(Self::Series),
            "season" => Ok(Self::Season),
            "episode" => Ok(Self::Episode),
            other => Err(CaramelError::Validation(format!(
                "unknown media kind: {other}"
            ))),
        }
    }
}

/// Catalog entry representing a movie, series, season, or episode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: Uuid,
    pub library_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub kind: MediaKind,
    pub title: String,
    pub sort_title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub overview: Option<String>,
    pub tagline: Option<String>,
    pub runtime_seconds: Option<i64>,
    pub rating: Option<f64>,
    /// TMDB vote count behind `rating`; `None` when the rating is not TMDB's (local `.nfo`)
    /// or was fetched before votes were stored.
    pub rating_votes: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub logo_path: Option<String>,
    /// Full release date, ISO `YYYY-MM-DD` (movie release / series first air date).
    pub release_date: Option<String>,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Kind of elementary stream inside a media container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

impl TrackKind {
    /// Canonical lowercase representation stored in SQLite.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Subtitle => "subtitle",
        }
    }
}

impl fmt::Display for TrackKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TrackKind {
    type Err = CaramelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "video" => Ok(Self::Video),
            "audio" => Ok(Self::Audio),
            "subtitle" => Ok(Self::Subtitle),
            other => Err(CaramelError::Validation(format!(
                "unknown track kind: {other}"
            ))),
        }
    }
}

/// Video dynamic range / HDR format detected on a video stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HdrFormat {
    Sdr,
    Hdr10,
    Hdr10Plus,
    DolbyVision,
    Hlg,
}

impl HdrFormat {
    /// Canonical lowercase representation stored in SQLite.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sdr => "sdr",
            Self::Hdr10 => "hdr10",
            Self::Hdr10Plus => "hdr10_plus",
            Self::DolbyVision => "dolby_vision",
            Self::Hlg => "hlg",
        }
    }
}

impl fmt::Display for HdrFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for HdrFormat {
    type Err = CaramelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "sdr" => Ok(Self::Sdr),
            "hdr10" => Ok(Self::Hdr10),
            "hdr10_plus" => Ok(Self::Hdr10Plus),
            "dolby_vision" => Ok(Self::DolbyVision),
            "hlg" => Ok(Self::Hlg),
            other => Err(CaramelError::Validation(format!(
                "unknown hdr format: {other}"
            ))),
        }
    }
}

/// Physical media file on disk associated with a [`MediaItem`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaFile {
    pub id: Uuid,
    pub media_item_id: Uuid,
    pub path: String,
    pub size_bytes: i64,
    pub container: String,
    pub duration_seconds: Option<f64>,
    pub bitrate_bps: Option<i64>,
    pub modified_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

/// Elementary video, audio, or subtitle stream inside a [`MediaFile`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaTrack {
    pub id: Uuid,
    pub media_file_id: Uuid,
    pub stream_index: i32,
    pub kind: TrackKind,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub hdr_format: Option<HdrFormat>,
    pub dv_profile: Option<i32>,
    pub channels: Option<i32>,
    pub bitrate_bps: Option<i64>,
    /// Dolby Atmos carried by this audio track (E-AC-3 JOC or TrueHD Atmos).
    #[serde(default)]
    pub atmos: bool,
    /// Path of a subtitle file stored next to the video (`Movie.en.srt`); `None` for a stream
    /// inside the video container.
    #[serde(default)]
    pub external_path: Option<String>,
}

/// User-curated or TMDB-backed collection of media items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub id: Uuid,
    pub name: String,
    pub overview: Option<String>,
    pub poster_path: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Credit role for a person attached to a media item.
///
/// Directors and creators always sort ahead of actors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CreditRole {
    Director,
    Creator,
    Actor,
}

impl CreditRole {
    /// Canonical lowercase representation stored in SQLite.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Director => "director",
            Self::Creator => "creator",
            Self::Actor => "actor",
        }
    }

    /// Priority rank ensuring directors and creators sort before actors.
    #[must_use]
    pub const fn sort_priority(self) -> u8 {
        match self {
            Self::Director => 0,
            Self::Creator => 1,
            Self::Actor => 2,
        }
    }
}

impl PartialOrd for CreditRole {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CreditRole {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.sort_priority().cmp(&other.sort_priority())
    }
}

impl fmt::Display for CreditRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CreditRole {
    type Err = CaramelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "director" => Ok(Self::Director),
            "creator" => Ok(Self::Creator),
            "actor" => Ok(Self::Actor),
            other => Err(CaramelError::Validation(format!(
                "unknown credit role: {other}"
            ))),
        }
    }
}

/// Cast or crew credit attached to a [`MediaItem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonCredit {
    pub id: Uuid,
    pub media_item_id: Uuid,
    pub person_name: String,
    pub role: CreditRole,
    pub character_name: Option<String>,
    pub profile_path: Option<String>,
    pub display_order: i32,
}

/// Authorization role for a Caramel account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    Admin,
    Member,
}

impl UserRole {
    /// Canonical lowercase representation stored in SQLite.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Member => "member",
        }
    }
}

impl fmt::Display for UserRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for UserRole {
    type Err = CaramelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "admin" => Ok(Self::Admin),
            "member" => Ok(Self::Member),
            other => Err(CaramelError::Validation(format!(
                "unknown user role: {other}"
            ))),
        }
    }
}

const fn default_true() -> bool {
    true
}

/// Local Caramel user account (password hashes are never exposed on this model).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role: UserRole,
    /// Whether virtual Night Mode / Clear Dialogue audio tracks are shown to this user.
    #[serde(default = "default_true")]
    pub show_night_mode_tracks: bool,
    /// Settings › Playback: play the file as it is when the player can (`CAR-313`). Off, the
    /// web player asks for the server's H.264 conversion instead.
    #[serde(default = "default_true")]
    pub prefer_direct_play: bool,
    /// Settings › Subtitles & Audio: start in the film's original language when the file has it.
    #[serde(default = "default_true")]
    pub prefer_original_audio: bool,
    /// Settings › Subtitles & Audio: turn subtitles in the viewer's language on when the sound
    /// is in another language.
    #[serde(default = "default_true")]
    pub auto_subtitles: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl User {
    /// The playback preferences this account keeps.
    #[must_use]
    pub const fn preferences(&self) -> UserPreferences {
        UserPreferences {
            show_night_mode_tracks: self.show_night_mode_tracks,
            prefer_direct_play: self.prefer_direct_play,
            prefer_original_audio: self.prefer_original_audio,
            auto_subtitles: self.auto_subtitles,
        }
    }
}

/// The playback preferences of an account (see the [`User`] fields of the same names).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserPreferences {
    pub show_night_mode_tracks: bool,
    pub prefer_direct_play: bool,
    pub prefer_original_audio: bool,
    pub auto_subtitles: bool,
}

impl Default for UserPreferences {
    /// Every preference on, as for a new account.
    fn default() -> Self {
        Self {
            show_night_mode_tracks: true,
            prefer_direct_play: true,
            prefer_original_audio: true,
            auto_subtitles: true,
        }
    }
}

/// A change to some [`UserPreferences`]: `None` leaves that preference as it is stored, so two
/// changes made from the same old copy do not undo each other (`CAR-353`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UserPreferencesPatch {
    pub show_night_mode_tracks: Option<bool>,
    pub prefer_direct_play: Option<bool>,
    pub prefer_original_audio: Option<bool>,
    pub auto_subtitles: Option<bool>,
}

impl From<UserPreferences> for UserPreferencesPatch {
    /// Every preference set.
    fn from(preferences: UserPreferences) -> Self {
        Self {
            show_night_mode_tracks: Some(preferences.show_night_mode_tracks),
            prefer_direct_play: Some(preferences.prefer_direct_play),
            prefer_original_audio: Some(preferences.prefer_original_audio),
            auto_subtitles: Some(preferences.auto_subtitles),
        }
    }
}

/// Per-user playback progress for a [`MediaItem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchProgress {
    pub user_id: Uuid,
    pub media_item_id: Uuid,
    pub position_seconds: i64,
    pub duration_seconds: i64,
    pub completed: bool,
    pub last_watched_at: DateTime<Utc>,
}

/// Hard cap on MKV `Cues` entries persisted per media file in SQLite.
///
/// 10,000 cues × 16 bytes = 160 KiB worst-case (a typical 2-hour movie has ~1,500 cues ≈ 24 KiB).
pub const MAX_CACHED_MKV_CUES: usize = 10_000;

/// Single seekable keyframe cluster entry extracted from an MKV `Cues` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MkvCuePoint {
    /// Presentation timestamp in milliseconds.
    pub timestamp_ms: u64,
    /// Absolute byte offset of the `Cluster` element header in the file.
    pub cluster_offset: u64,
}

/// Encodes cue points into a compact little-endian binary blob (16 bytes per cue, zero JSON).
#[must_use]
pub fn encode_mkv_cues(cues: &[MkvCuePoint]) -> Vec<u8> {
    let count = cues.len().min(MAX_CACHED_MKV_CUES);
    let mut out = Vec::with_capacity(count * 16);
    for cue in &cues[..count] {
        out.extend_from_slice(&cue.timestamp_ms.to_le_bytes());
        out.extend_from_slice(&cue.cluster_offset.to_le_bytes());
    }
    out
}

/// Decodes a compact little-endian binary blob produced by [`encode_mkv_cues`].
///
/// Returns `None` if the blob is empty, misaligned, or exceeds [`MAX_CACHED_MKV_CUES`].
#[must_use]
pub fn decode_mkv_cues(blob: &[u8]) -> Option<Vec<MkvCuePoint>> {
    let (chunks, remainder) = blob.as_chunks::<16>();
    if chunks.is_empty() || !remainder.is_empty() || chunks.len() > MAX_CACHED_MKV_CUES {
        return None;
    }
    let mut cues = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let timestamp_ms = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        let cluster_offset = u64::from_le_bytes([
            chunk[8], chunk[9], chunk[10], chunk[11], chunk[12], chunk[13], chunk[14], chunk[15],
        ]);
        cues.push(MkvCuePoint {
            timestamp_ms,
            cluster_offset,
        });
    }
    Some(cues)
}
