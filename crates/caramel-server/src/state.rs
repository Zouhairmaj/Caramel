//! Shared application state passed into all Axum route handlers.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use caramel_db::Database;
use caramel_scanner::LibraryWatcher;
use caramel_streamer::{AudioOutputCodec, HlsSession, TrickplayCache};
use tokio::sync::{Mutex, Semaphore};
use uuid::Uuid;

use crate::auth::{MAX_CONCURRENT_PASSWORD_CHECKS, generate_secret};
use crate::login_limit::LoginLimiter;
use crate::prewake::HddPreWaker;
use crate::skip_segments::SkipSegmentsCoordinator;

/// Maximum number of parsed MKV [`HlsSession`] instances kept warm in memory.
const HLS_SESSION_CACHE_CAPACITY: usize = 4;
/// Maximum number of concurrent pure-Rust keyframe decodes for scrubbing thumbnails (`CAR-71`),
/// keeping NAS CPU free for active streaming sessions.
pub const MAX_CONCURRENT_TRICKPLAY_DECODES: usize = 1;

/// Dolby Vision processing mode for a cached [`HlsSession`] (`CAR-12`, `CAR-86`, `CAR-87`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DvHlsMode {
    /// Default automatic mode: convert Profile 7 → 8.1 (+ L5 crop fix) when the track is P7,
    /// otherwise pass through untouched.
    #[default]
    Auto,
    /// Profile 7 → 8.1 conversion (when P7) + L5 active area crop fix (`?dv=p81` / `?dv_fix_l5=1`).
    Profile81,
    /// Profile 7 → 8.1 (when P7) + L5 crop fix + CMv4.0 → CMv2.9 downgrade (`?dv=cm29` / `?dv_cm29=1`).
    Cm29,
    /// Strip Dolby Vision RPU/EL NALUs and `dvcC`/`dvvC` for clean HDR10 fallback (`?dv=hdr10`).
    StripToHdr10,
    /// Synthesize Dolby Vision 8.1 RPU from HDR10+ ST 2094-40 metadata (`?dv=hdr10plus`).
    Hdr10PlusToDv,
    /// Replace Dolby Vision (HDR10 base layer) with HDR10+ ST 2094-40 metadata generated
    /// from its Level 1 statistics, for Samsung TVs (`?dv=dv2hdr10plus`, `CAR-91`).
    DvToHdr10Plus,
}

impl DvHlsMode {
    /// Parses a [`DvHlsMode`] from HLS query parameters (`dv`, `dv_fix_l5`, `dv_cm29`).
    #[must_use]
    pub fn from_query(dv: Option<&str>, fix_l5: bool, cm29: bool) -> Self {
        if let Some(raw) = dv {
            match raw.trim().to_ascii_lowercase().as_str() {
                "hdr10" => return Self::StripToHdr10,
                "cm29" => return Self::Cm29,
                "p81" => return Self::Profile81,
                "hdr10plus" => return Self::Hdr10PlusToDv,
                "dv2hdr10plus" => return Self::DvToHdr10Plus,
                _ => {}
            }
        }
        if cm29 {
            Self::Cm29
        } else if fix_l5 {
            Self::Profile81
        } else {
            Self::Auto
        }
    }

    /// Canonical `dv=...` query fragment to propagate into HLS playlists, if non-default.
    #[must_use]
    pub const fn query_param(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Profile81 => Some("dv=p81"),
            Self::Cm29 => Some("dv=cm29"),
            Self::StripToHdr10 => Some("dv=hdr10"),
            Self::Hdr10PlusToDv => Some("dv=hdr10plus"),
            Self::DvToHdr10Plus => Some("dv=dv2hdr10plus"),
        }
    }
}

/// Cache key identifying an opened [`HlsSession`] for a specific media file and remux mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlsSessionKey {
    pub file_id: Uuid,
    pub size_bytes: u64,
    pub modified_nanos: u128,
    pub audio_to_opus: bool,
    pub audio_output_codec: AudioOutputCodec,
    pub night_mode: bool,
    pub audio_track: Option<u32>,
    pub dv_mode: DvHlsMode,
    pub dts_core: bool,
    /// Video decoded and encoded again as H.264 (`CAR-18`).
    pub video_transcode: bool,
}

/// Small bounded LRU cache of opened [`HlsSession`] instances so consecutive segment
/// requests do not re-parse the MKV container.
#[derive(Default)]
pub struct HlsSessionCache {
    entries: VecDeque<(HlsSessionKey, Arc<HlsSession>)>,
}

impl HlsSessionCache {
    /// Look up a cached session and promote it to most-recently-used.
    pub fn get(&mut self, key: &HlsSessionKey) -> Option<Arc<HlsSession>> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(pos)?;
        let session = Arc::clone(&entry.1);
        self.entries.push_back(entry);
        Some(session)
    }

    /// Insert or refresh a session, evicting the least-recently-used entry when full.
    pub fn insert(&mut self, key: HlsSessionKey, session: Arc<HlsSession>) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        } else if self.entries.len() >= HLS_SESSION_CACHE_CAPACITY {
            self.entries.pop_front();
        }
        self.entries.push_back((key, session));
    }
}

/// Shared state for Caramel's HTTP server.
#[derive(Clone)]
pub struct AppState {
    pub db: Database,
    pub secret: Arc<[u8; 32]>,
    pub data_dir: PathBuf,
    pub started_at: Instant,
    pub watcher: Option<Arc<Mutex<LibraryWatcher>>>,
    pub hls_sessions: Arc<Mutex<HlsSessionCache>>,
    /// Path of the rotating log file, when the server writes one (`CARAMEL_LOG_FILE`).
    pub log_file: Option<PathBuf>,
    /// Failed sign-in counter (web and Jellyfin logins share it).
    pub login_limiter: Arc<LoginLimiter>,
    /// Slots for concurrent sign-in password checks (see `auth::password_sign_in`).
    pub password_checks: Arc<Semaphore>,
    /// Predictive NAS HDD pre-wake coordinator triggered on single-item detail pages.
    pub prewake: Arc<HddPreWaker>,
    /// Bounded in-memory LRU cache of decoded scrubbing thumbnails (`CAR-71`, ~2–3 MiB max RAM).
    pub trickplay_cache: Arc<Mutex<TrickplayCache>>,
    /// Concurrency cap (1) shared by on-demand and background trickplay keyframe decodes so
    /// Caramel never runs two concurrent 4K 10-bit HEVC decodes on a 1 GB RAM NAS.
    pub trickplay_permits: Arc<Semaphore>,
    /// File whose thumbnails are being prepared in the background (only one at a time).
    pub trickplay_warm_target: Arc<std::sync::Mutex<Option<crate::routes::trickplay::WarmTarget>>>,
    /// Shared TheIntroDB HTTP client, server-wide backoff, and in-flight deduplication (CAR-26).
    pub skip_segments: Arc<SkipSegmentsCoordinator>,
    /// Running (or last) background scan of every library (`CAR-150`).
    pub scan_job: Arc<std::sync::Mutex<Option<Arc<crate::scan_job::ScanJob>>>>,
    /// Poster wall of the first-run welcome screen (`CAR-150`).
    pub showcase: Arc<crate::showcase::Showcase>,
    /// Catalog-wide answers reused while the database has not changed.
    pub catalog_cache: Arc<crate::catalog_cache::CatalogCache>,
    /// `PlaySessionId`s handed out by Jellyfin `PlaybackInfo` (JellyCon streams with no token, `CAR-216`).
    pub play_sessions: Arc<crate::jellyfin::play_sessions::PlaySessions>,
    /// Chapters handed to the apps of the Jellyfin API, per file version.
    pub jellyfin_chapters: Arc<crate::jellyfin::trickplay::ChapterCache>,
    /// Pending Quick Connect codes of the Jellyfin API.
    pub quick_connect: Arc<crate::jellyfin::quick_connect::QuickConnect>,
    /// Films being watched right now, for Settings › Active Streams (`CAR-114`).
    pub streams: Arc<crate::streams::ActiveStreams>,
}

impl AppState {
    /// Construct a new [`AppState`] with an explicit HMAC signing secret, data directory, and optional watcher.
    #[must_use]
    pub fn new(
        db: Database,
        secret: [u8; 32],
        data_dir: PathBuf,
        watcher: Option<Arc<Mutex<LibraryWatcher>>>,
    ) -> Self {
        let streams = Arc::new(crate::streams::ActiveStreams::load(&data_dir));
        Self {
            db,
            secret: Arc::new(secret),
            data_dir,
            started_at: Instant::now(),
            watcher,
            hls_sessions: Arc::new(Mutex::new(HlsSessionCache::default())),
            log_file: None,
            login_limiter: Arc::new(LoginLimiter::default()),
            password_checks: Arc::new(Semaphore::new(MAX_CONCURRENT_PASSWORD_CHECKS)),
            prewake: Arc::new(HddPreWaker::default()),
            trickplay_cache: Arc::new(Mutex::new(TrickplayCache::default())),
            trickplay_permits: Arc::new(Semaphore::new(MAX_CONCURRENT_TRICKPLAY_DECODES)),
            trickplay_warm_target: Arc::new(std::sync::Mutex::new(None)),
            skip_segments: Arc::new(SkipSegmentsCoordinator::new(
                caramel_metadata::DEFAULT_INTRODB_BASE_URL,
            )),
            scan_job: Arc::new(std::sync::Mutex::new(None)),
            showcase: Arc::new(crate::showcase::Showcase::default()),
            catalog_cache: Arc::default(),
            play_sessions: Arc::default(),
            jellyfin_chapters: Arc::default(),
            quick_connect: Arc::default(),
            streams,
        }
    }

    /// Use another TheIntroDB API base URL (tests).
    #[must_use]
    pub fn with_introdb_url(mut self, url: &str) -> Self {
        self.skip_segments = Arc::new(SkipSegmentsCoordinator::new(url));
        self
    }

    /// Use other TMDB endpoints for the welcome poster wall (tests).
    #[must_use]
    pub fn with_showcase_tmdb_urls(mut self, base_url: &str, image_base_url: &str) -> Self {
        self.showcase = Arc::new(crate::showcase::Showcase::new(base_url, image_base_url));
        self
    }

    /// Tell the state where the log file lives, so admins can read it over HTTP.
    #[must_use]
    pub fn with_log_file(mut self, log_file: Option<PathBuf>) -> Self {
        self.log_file = log_file;
        self
    }

    /// Construct a lightweight [`AppState`] with an ephemeral random secret and temporary data dir (ideal for tests).
    #[must_use]
    pub fn for_tests(db: Database) -> Self {
        let data_dir = std::env::temp_dir().join(format!("caramel-test-{}", Uuid::new_v4()));
        Self::for_tests_with_data_dir(db, data_dir)
    }

    /// Construct a lightweight [`AppState`] for tests with a caller-managed data directory.
    #[must_use]
    pub fn for_tests_with_data_dir(db: Database, data_dir: PathBuf) -> Self {
        let secret = generate_secret().expect("system CSPRNG must be available");
        // Port 9 (discard) is closed on test machines: lookups fail at once, offline.
        Self::new(db, secret, data_dir, None).with_introdb_url("http://127.0.0.1:9/v4")
    }

    /// Server uptime in whole seconds.
    #[must_use]
    pub fn uptime_seconds(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    /// Directory used for metadata and WebP artwork caches (`<data_dir>/cache`).
    #[must_use]
    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir.join("cache")
    }

    /// Directory containing cached WebP artwork files (`<data_dir>/cache/artwork`).
    #[must_use]
    pub fn artwork_dir(&self) -> PathBuf {
        self.cache_dir().join("artwork")
    }
}

#[cfg(test)]
mod dv_mode_tests {
    use super::DvHlsMode;

    #[test]
    fn dv_to_hdr10plus_mode_round_trips_through_the_query() {
        let mode = DvHlsMode::from_query(Some("dv2hdr10plus"), false, false);
        assert_eq!(mode, DvHlsMode::DvToHdr10Plus);
        assert_eq!(mode.query_param(), Some("dv=dv2hdr10plus"));
        // The reverse conversion keeps its own name.
        assert_eq!(
            DvHlsMode::from_query(Some("HDR10PLUS"), false, false),
            DvHlsMode::Hdr10PlusToDv
        );
    }
}
