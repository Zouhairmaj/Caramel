//! Shared application state passed into all Axum route handlers.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use caramel_db::Database;
use caramel_scanner::LibraryWatcher;
use caramel_streamer::{AudioOutputCodec, HlsSession, TrickplayCache};
use tokio::sync::{Mutex, Semaphore};
use uuid::Uuid;

use crate::auth::{MAX_CONCURRENT_PASSWORD_CHECKS, generate_secret};
use crate::login_limit::LoginLimiter;
use crate::prewake::HddPreWaker;
use crate::skip_segments::SkipSegmentsCoordinator;

/// Parsed MKV [`HlsSession`] instances kept warm in memory once nobody uses them.
const HLS_SESSION_CACHE_CAPACITY: usize = 4;
/// A session asked for in this window is in use (a player between two segments, or paused
/// for a moment): it is never dropped for a newer one (`CAR-341`).
pub const HLS_SESSION_ACTIVE_WINDOW: Duration = Duration::from_secs(60);
/// Sessions kept at most, in use or not: a bound for a crowd of players.
const HLS_SESSION_CACHE_MAX: usize = 32;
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
pub type HlsSessionCache = SessionCache<HlsSession>;

/// The LRU cache behind [`HlsSessionCache`], generic so its rules can be tested without
/// opening a film.
///
/// Beyond 4 sessions it drops only sessions idle for 60 s, at each insertion and at each
/// [`SessionCache::sweep`], which the HLS route runs while more than 4 are kept. Before `CAR-341` it dropped the oldest one whatever its
/// use: with a fifth player, every segment request opened its session again, prepared two
/// segments ahead for nothing, and the memory climbed by gigabytes.
pub struct SessionCache<T> {
    /// Least recently used first, with the time each one was last asked for.
    entries: VecDeque<(HlsSessionKey, Arc<T>, Instant)>,
    /// A sweep loop is running (see [`SessionCache::claim_sweep`]).
    sweeping: bool,
}

impl<T> Default for SessionCache<T> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            sweeping: false,
        }
    }
}

impl<T> SessionCache<T> {
    /// Look up a cached session and promote it to most-recently-used.
    pub fn get(&mut self, key: &HlsSessionKey) -> Option<Arc<T>> {
        self.get_at(key, Instant::now())
    }

    /// Insert or refresh a session, then drop idle sessions beyond the capacity.
    pub fn insert(&mut self, key: HlsSessionKey, session: Arc<T>) {
        self.insert_at(key, session, Instant::now());
    }

    fn get_at(&mut self, key: &HlsSessionKey, now: Instant) -> Option<Arc<T>> {
        let pos = self.entries.iter().position(|(k, _, _)| k == key)?;
        let (key, session, _) = self.entries.remove(pos)?;
        self.entries.push_back((key, Arc::clone(&session), now));
        Some(session)
    }

    fn insert_at(&mut self, key: HlsSessionKey, session: Arc<T>, now: Instant) {
        if let Some(pos) = self.entries.iter().position(|(k, _, _)| k == &key) {
            self.entries.remove(pos);
        }
        self.entries.push_back((key, session, now));
        self.sweep_at(now);
    }

    /// Drops the sessions idle for [`HLS_SESSION_ACTIVE_WINDOW`] beyond the 4 kept idle, so
    /// players that all stopped do not leave their sessions behind until the next one.
    pub fn sweep(&mut self) {
        self.sweep_at(Instant::now());
    }

    /// More sessions than the idle ones kept: a later [`SessionCache::sweep`] may drop some.
    #[must_use]
    pub fn needs_sweep(&self) -> bool {
        self.entries.len() > HLS_SESSION_CACHE_CAPACITY
    }

    /// True when the caller should start the sweep loop: more sessions than the idle ones
    /// kept, and no loop running yet. The loop calls [`SessionCache::end_sweep`] when done.
    pub fn claim_sweep(&mut self) -> bool {
        if self.sweeping || !self.needs_sweep() {
            return false;
        }
        self.sweeping = true;
        true
    }

    /// The sweep loop stopped: the next insertion beyond the capacity may start one.
    pub fn end_sweep(&mut self) {
        self.sweeping = false;
    }

    fn sweep_at(&mut self, now: Instant) {
        while self.needs_sweep() {
            let idle = self.entries.iter().position(|(_, _, used)| {
                now.checked_duration_since(*used).unwrap_or_default() >= HLS_SESSION_ACTIVE_WINDOW
            });
            match idle {
                Some(pos) => {
                    self.entries.remove(pos);
                }
                None if self.entries.len() > HLS_SESSION_CACHE_MAX => {
                    self.entries.pop_front();
                }
                None => break,
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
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
    /// BlurHash of each cached poster, backdrop and episode image (`CAR-343`).
    pub blur_hashes: Arc<crate::blurhash::BlurHashes>,
    /// OpenSubtitles.com and SubDL endpoints and keys (`CAR-169`).
    pub online_subtitles: Arc<crate::routes::online_subtitles::OnlineSubtitleServices>,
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
        let catalog_cache = Arc::new(crate::catalog_cache::CatalogCache::for_server(&data_dir));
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
            catalog_cache,
            play_sessions: Arc::default(),
            jellyfin_chapters: Arc::default(),
            quick_connect: Arc::default(),
            streams,
            blur_hashes: Arc::default(),
            online_subtitles: Arc::new(
                crate::routes::online_subtitles::OnlineSubtitleServices::from_environment(),
            ),
        }
    }

    /// Use another TheIntroDB API base URL (tests).
    #[must_use]
    pub fn with_introdb_url(mut self, url: &str) -> Self {
        self.skip_segments = Arc::new(SkipSegmentsCoordinator::new(url));
        self
    }

    /// Use other subtitle services (tests).
    #[must_use]
    pub fn with_online_subtitles(
        mut self,
        services: crate::routes::online_subtitles::OnlineSubtitleServices,
    ) -> Self {
        self.online_subtitles = Arc::new(services);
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
        Self::new(db, secret, data_dir, None)
            .with_introdb_url("http://127.0.0.1:9/v4")
            .with_online_subtitles(
                crate::routes::online_subtitles::OnlineSubtitleServices::offline(),
            )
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

#[cfg(test)]
mod session_cache_tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use uuid::Uuid;

    use super::{
        DvHlsMode, HLS_SESSION_ACTIVE_WINDOW, HLS_SESSION_CACHE_CAPACITY, HLS_SESSION_CACHE_MAX,
        HlsSessionKey, SessionCache,
    };

    fn key(n: u128) -> HlsSessionKey {
        HlsSessionKey {
            file_id: Uuid::from_u128(n),
            size_bytes: 1,
            modified_nanos: 0,
            audio_to_opus: false,
            audio_output_codec: caramel_streamer::AudioOutputCodec::default(),
            night_mode: false,
            audio_track: None,
            dv_mode: DvHlsMode::Auto,
            dts_core: false,
            video_transcode: false,
        }
    }

    /// CAR-341: with more players than the cache held, every segment request opened a new
    /// session (and prepared two segments ahead for it). Sessions in use stay.
    #[test]
    fn sessions_in_use_are_never_dropped() {
        let mut cache = SessionCache::<u32>::default();
        let players = 8_u32;
        for n in 0..players {
            cache.insert(key(n.into()), Arc::new(n));
        }
        // Each player asks for its next segment.
        for n in 0..players {
            assert_eq!(
                cache.get(&key(n.into())).as_deref(),
                Some(&n),
                "player {n} found its session"
            );
        }
    }

    /// Sessions nobody used for a while make room, down to the usual few.
    #[test]
    fn idle_sessions_are_dropped_beyond_the_capacity() {
        let mut cache = SessionCache::<u32>::default();
        let start = Instant::now();
        for n in 0..8_u32 {
            cache.insert_at(key(n.into()), Arc::new(n), start);
        }
        let later = start + HLS_SESSION_ACTIVE_WINDOW + Duration::from_secs(1);
        // Only player 7 is still watching.
        assert!(cache.get_at(&key(7), later).is_some());
        cache.insert_at(key(100), Arc::new(100), later);
        assert_eq!(cache.len(), HLS_SESSION_CACHE_CAPACITY);
        assert!(
            cache.get_at(&key(7), later).is_some(),
            "the player in use stays"
        );
        assert!(
            cache.get_at(&key(100), later).is_some(),
            "the new session stays"
        );
        assert!(
            cache.get_at(&key(0), later).is_none(),
            "the oldest idle one left"
        );
    }

    /// A crowd of players still has a ceiling.
    #[test]
    fn sessions_in_use_stop_at_the_ceiling() {
        let mut cache = SessionCache::<u32>::default();
        let now = Instant::now();
        for n in 0..40_u32 {
            cache.insert_at(key(n.into()), Arc::new(n), now);
        }
        assert_eq!(cache.len(), HLS_SESSION_CACHE_MAX);
        assert!(cache.get_at(&key(39), now).is_some());
        assert!(cache.get_at(&key(0), now).is_none());
    }

    /// Players that all stopped: the idle sessions go without waiting for a new one.
    #[test]
    fn a_sweep_drops_idle_sessions_without_a_new_insertion() {
        let mut cache = SessionCache::<u32>::default();
        let start = Instant::now();
        for n in 0..8_u32 {
            cache.insert_at(key(n.into()), Arc::new(n), start);
        }
        assert!(cache.needs_sweep(), "8 sessions, 4 idle ones allowed");
        cache.sweep_at(start + Duration::from_secs(1));
        assert_eq!(cache.len(), 8, "all still in use");
        cache.sweep_at(start + HLS_SESSION_ACTIVE_WINDOW);
        assert_eq!(cache.len(), HLS_SESSION_CACHE_CAPACITY);
        assert!(!cache.needs_sweep());
    }

    #[test]
    fn one_sweep_loop_at_a_time() {
        let mut cache = SessionCache::<u32>::default();
        let now = Instant::now();
        for n in 0..4_u32 {
            cache.insert_at(key(n.into()), Arc::new(n), now);
        }
        assert!(!cache.claim_sweep(), "4 sessions need no sweep");
        cache.insert_at(key(4), Arc::new(4), now);
        assert!(cache.claim_sweep());
        assert!(!cache.claim_sweep(), "already running");
        cache.end_sweep();
        assert!(cache.claim_sweep());
    }
}
