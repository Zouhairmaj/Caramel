//! Memory guard for background work (`CAR-224`).
//!
//! On a 1 GB NAS (Synology DS223j) a library scan, trickplay thumbnails or TMDB enrichment
//! started while memory is short pushes the machine into swap, and whoever is watching a
//! film sees it stutter. Before each piece of background work, [`wait_turn`] checks:
//!
//! - the memory the system can still give without swapping (`MemAvailable` in
//!   `/proc/meminfo`, capped by the container limit when Caramel runs in Docker);
//! - whether the machine is swapping right now (pages swapped in and out per second, read
//!   from `/proc/vmstat`).
//!
//! When either says no, the task waits and checks again, for at most [`MAX_HOLD`]: a machine
//! that never has room must still finish its scan one day, only slowly.
//!
//! While someone is watching a film (a direct-play chunk or an HLS segment was served in the
//! last [`PLAYBACK_WINDOW`]), background tasks also pause between two pieces of work, so the
//! disk and the cores go to playback first.
//!
//! Memory and swap are read on Linux only (the NAS, Docker, Linux installs). On macOS and
//! Windows the memory check always says yes, and only the slowdown during playback applies.
//! `CARAMEL_LOAD_GUARD=off` turns the whole guard off.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tracing::{info, warn};

/// Memory always kept free for playback and the system, on top of what a task needs.
/// Overridden by `CARAMEL_LOAD_GUARD_RESERVE_MB`.
const DEFAULT_RESERVE_MB: u64 = 64;
/// More pages swapped in or out per second than this means the machine is swapping
/// (256 pages of 4 KiB = 1 MiB/s).
const SWAP_PAGES_PER_SEC_LIMIT: u64 = 256;
/// Longest a task waits for room before it runs anyway.
pub const MAX_HOLD: Duration = Duration::from_secs(60);
/// After a task gave up waiting, every task waits at most [`RECHECK_EVERY`] for this long: a
/// machine that is always short (a NAS where `MemAvailable` stays low) must not cost 60 s
/// per thumbnail or per title, only one full wait every few minutes.
const RELAXED_AFTER_GIVE_UP: Duration = Duration::from_secs(5 * 60);
/// How often a held task checks again.
const RECHECK_EVERY: Duration = Duration::from_secs(3);
/// A film counts as being watched for this long after its last chunk or segment was served.
pub const PLAYBACK_WINDOW: Duration = Duration::from_secs(30);
/// A swap rate measured over a longer span than this is too diluted to trust: measure again.
const SWAP_SAMPLE_MAX_AGE: Duration = Duration::from_secs(5);
/// Shortest span between two swap readings.
const SWAP_SAMPLE_MIN_SPAN: Duration = Duration::from_millis(500);
/// How often swap is read while a film is being watched (well within [`SWAP_SAMPLE_MAX_AGE`]).
const SWAP_SAMPLE_EVERY: Duration = Duration::from_secs(2);

const MIB: u64 = 1024 * 1024;

/// One kind of background work, with what it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackgroundTask {
    /// Name written in the log when the task waits.
    pub name: &'static str,
    /// Memory one piece of this work may take at its peak.
    pub need_bytes: u64,
    /// Pause before each piece of work while a film is being watched.
    pub pause_while_playing: Duration,
}

/// A batch of files read by the library scan (headers only, a few threads).
pub const SCAN: BackgroundTask = BackgroundTask {
    name: "library scan",
    need_bytes: 32 * MIB,
    pause_while_playing: Duration::from_millis(500),
};

/// One trickplay thumbnail made ahead of time: one keyframe of a film decoded, up to a 4K
/// 10-bit HEVC picture.
pub const TRICKPLAY: BackgroundTask = BackgroundTask {
    name: "trickplay thumbnails",
    need_bytes: 96 * MIB,
    pause_while_playing: Duration::from_secs(2),
};

/// One title enriched from TMDB (JSON, poster, backdrop and logo decoded).
pub const METADATA: BackgroundTask = BackgroundTask {
    name: "metadata enrichment",
    need_bytes: 32 * MIB,
    pause_while_playing: Duration::from_millis(500),
};

/// One HLS segment prepared ahead of the player (CAR-362), when its size is unknown: a 4K
/// remux segment is about 40 MB. The streamer asks with the size of the actual segment.
/// Not a background task: it is skipped, not delayed, when memory is short (the player then
/// asks for the segment and it is prepared at that moment).
pub const HLS_PREFETCH: BackgroundTask = BackgroundTask {
    name: "HLS segment prepared ahead",
    need_bytes: 48 * MIB,
    pause_while_playing: Duration::ZERO,
};

/// Why a task is held back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// Less memory available than the task needs plus the reserve.
    LowMemory { available_mb: u64, wanted_mb: u64 },
    /// The machine is moving pages to and from swap right now.
    Swapping { pages_per_sec: u64 },
}

impl std::fmt::Display for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LowMemory {
                available_mb,
                wanted_mb,
            } => write!(f, "{available_mb} MB of memory free, {wanted_mb} MB wanted"),
            Self::Swapping { pages_per_sec } => {
                write!(f, "the system is swapping ({pages_per_sec} pages/s)")
            }
        }
    }
}

/// What the system says about its memory right now. `None` where it could not be read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemorySnapshot {
    pub available_bytes: Option<u64>,
    pub swap_pages_per_sec: Option<u64>,
}

/// Whether a task needing `need_bytes` may start with `snapshot`, keeping `reserve_bytes`
/// free. Nothing known means yes: the guard never blocks a machine it cannot read.
#[must_use]
pub fn judge(snapshot: MemorySnapshot, need_bytes: u64, reserve_bytes: u64) -> Option<Hold> {
    if let Some(rate) = snapshot.swap_pages_per_sec
        && rate > SWAP_PAGES_PER_SEC_LIMIT
    {
        return Some(Hold::Swapping {
            pages_per_sec: rate,
        });
    }
    let wanted = need_bytes.saturating_add(reserve_bytes);
    match snapshot.available_bytes {
        Some(available) if available < wanted => Some(Hold::LowMemory {
            available_mb: available / MIB,
            wanted_mb: wanted.div_ceil(MIB),
        }),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------
// Playback signal
// ---------------------------------------------------------------------------------------

/// Milliseconds since [`epoch`] at the last served chunk, plus one (0 = never).
static LAST_PLAYBACK_MS: AtomicU64 = AtomicU64::new(0);

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

fn now_ms() -> u64 {
    u64::try_from(epoch().elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Until when (milliseconds since [`epoch`]) holds are cut short, see [`RELAXED_AFTER_GIVE_UP`].
static RELAXED_UNTIL_MS: AtomicU64 = AtomicU64::new(0);

/// Called by the streamer for each direct-play chunk and HLS segment it serves.
/// One relaxed atomic store: cheap enough for the hot path.
pub fn note_playback() {
    LAST_PLAYBACK_MS.store(now_ms().saturating_add(1), Ordering::Relaxed);
}

/// Whether a film was being served during the last [`PLAYBACK_WINDOW`].
#[must_use]
pub fn playback_active() -> bool {
    let last = LAST_PLAYBACK_MS.load(Ordering::Relaxed);
    last != 0 && now_ms().saturating_add(1).saturating_sub(last) < window_ms()
}

fn window_ms() -> u64 {
    u64::try_from(PLAYBACK_WINDOW.as_millis()).unwrap_or(u64::MAX)
}

// ---------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------

/// `false` when `CARAMEL_LOAD_GUARD=0` turned the guard off: background work then starts
/// whatever the memory.
#[must_use]
pub fn guard_enabled() -> bool {
    enabled()
}

fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        !std::env::var("CARAMEL_LOAD_GUARD").is_ok_and(|raw| {
            matches!(
                raw.trim().to_ascii_lowercase().as_str(),
                "0" | "off" | "false" | "no"
            )
        })
    })
}

fn reserve_bytes() -> u64 {
    static RESERVE: OnceLock<u64> = OnceLock::new();
    *RESERVE.get_or_init(|| {
        std::env::var("CARAMEL_LOAD_GUARD_RESERVE_MB")
            .ok()
            .and_then(|raw| raw.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_RESERVE_MB)
            .saturating_mul(MIB)
    })
}

// ---------------------------------------------------------------------------------------
// Reading the system (Linux)
// ---------------------------------------------------------------------------------------

/// `MemAvailable` of a `/proc/meminfo` text, in bytes.
#[must_use]
pub fn parse_meminfo_available(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let rest = line.strip_prefix("MemAvailable:")?;
        let kib = rest.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()?;
        Some(kib.saturating_mul(1024))
    })
}

/// `pswpin + pswpout` of a `/proc/vmstat` text: pages swapped in and out since boot.
#[must_use]
pub fn parse_vmstat_swap_pages(vmstat: &str) -> Option<u64> {
    let mut found = false;
    let mut total = 0u64;
    for line in vmstat.lines() {
        let mut parts = line.split_whitespace();
        if let (Some("pswpin" | "pswpout"), Some(value)) = (parts.next(), parts.next()) {
            total = total.saturating_add(value.parse::<u64>().ok()?);
            found = true;
        }
    }
    found.then_some(total)
}

/// Room left under a cgroup v2 limit: `memory.max` minus what the group uses, page cache it
/// can drop (`inactive_file` of `memory.stat`) not counted. `None` without a limit.
#[must_use]
pub fn cgroup_v2_room(max: &str, current: &str, stat: &str) -> Option<u64> {
    let limit = max.trim().parse::<u64>().ok()?;
    let used = current.trim().parse::<u64>().ok()?;
    let inactive_file = stat
        .lines()
        .find_map(|line| line.strip_prefix("inactive_file "))
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0);
    Some(limit.saturating_sub(used.saturating_sub(inactive_file)))
}

#[cfg(target_os = "linux")]
fn read_available_bytes() -> Option<u64> {
    let host = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .as_deref()
        .and_then(parse_meminfo_available);
    // Docker and other containers: the limit of the group, when it is lower than the host's.
    let group = (|| {
        let max = std::fs::read_to_string("/sys/fs/cgroup/memory.max").ok()?;
        let current = std::fs::read_to_string("/sys/fs/cgroup/memory.current").ok()?;
        let stat = std::fs::read_to_string("/sys/fs/cgroup/memory.stat").unwrap_or_default();
        cgroup_v2_room(&max, &current, &stat)
    })();
    match (host, group) {
        (Some(h), Some(g)) => Some(h.min(g)),
        (h, g) => h.or(g),
    }
}

#[cfg(not(target_os = "linux"))]
fn read_available_bytes() -> Option<u64> {
    None
}

#[cfg(target_os = "linux")]
fn read_swap_pages() -> Option<u64> {
    std::fs::read_to_string("/proc/vmstat")
        .ok()
        .as_deref()
        .and_then(parse_vmstat_swap_pages)
}

#[cfg(not(target_os = "linux"))]
fn read_swap_pages() -> Option<u64> {
    None
}

/// Last swap reading, and the rate measured with the one before it.
#[derive(Debug, Clone, Copy)]
struct SwapSample {
    at: Instant,
    pages: u64,
    rate: Option<u64>,
}

static SWAP_SAMPLE: Mutex<Option<SwapSample>> = Mutex::new(None);

/// Records a swap reading taken at `at` and returns the rate in pages per second, measured
/// against the previous reading when it is recent enough.
fn record_swap(at: Instant, pages: u64) -> Option<u64> {
    let mut slot = SWAP_SAMPLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let rate = match *slot {
        Some(prev) => {
            let span = at.saturating_duration_since(prev.at);
            if span < SWAP_SAMPLE_MIN_SPAN {
                // Too close to the last reading: keep it and its rate.
                return prev.rate;
            }
            (span <= SWAP_SAMPLE_MAX_AGE).then(|| {
                let millis = u64::try_from(span.as_millis()).unwrap_or(u64::MAX).max(1);
                pages.saturating_sub(prev.pages).saturating_mul(1000) / millis
            })
        }
        None => None,
    };
    *slot = Some(SwapSample { at, pages, rate });
    rate
}

fn swap_sample_is_fresh() -> bool {
    SWAP_SAMPLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_some_and(|s| s.at.elapsed() <= SWAP_SAMPLE_MAX_AGE)
}

/// Reads the system now. The swap rate needs two readings: `None` on the first one.
#[must_use]
pub fn snapshot() -> MemorySnapshot {
    MemorySnapshot {
        available_bytes: read_available_bytes(),
        swap_pages_per_sec: read_swap_pages().and_then(|pages| record_swap(Instant::now(), pages)),
    }
}

/// Why `task` should not start right now, if anything.
#[must_use]
pub fn hold_reason(task: BackgroundTask) -> Option<Hold> {
    if !enabled() {
        return None;
    }
    judge(snapshot(), task.need_bytes, reserve_bytes())
}

/// Whether the next HLS segment, of about `segment_bytes` (unknown: [`HLS_PREFETCH`]'s
/// size), may be prepared ahead of the player (CAR-362): room for it plus the reserve, and no
/// swapping. Logs once when preparing ahead stops and once when it starts again, so the log
/// of a small NAS shows how often it happens.
#[must_use]
pub fn room_to_prefetch(segment_bytes: Option<u64>) -> bool {
    static HELD: AtomicBool = AtomicBool::new(false);
    let task = BackgroundTask {
        need_bytes: segment_bytes.unwrap_or(HLS_PREFETCH.need_bytes),
        ..HLS_PREFETCH
    };
    keep_swap_sampled();
    let hold = hold_reason(task);
    let was_held = HELD.swap(hold.is_some(), Ordering::Relaxed);
    match (&hold, was_held) {
        (Some(reason), false) => info!(
            %reason,
            segment_mb = task.need_bytes / MIB,
            "HLS: next segments no longer prepared ahead, memory is short"
        ),
        (None, true) => info!("HLS: next segments prepared ahead again"),
        _ => {}
    }
    hold.is_none()
}

/// Keeps swap read every [`SWAP_SAMPLE_EVERY`] while a film is being watched, on the tokio
/// runtime and off the playback path. HLS segments are asked for every 6 s or so: readings
/// taken only on that path are more than [`SWAP_SAMPLE_MAX_AGE`] apart, so the rate stays
/// unknown and a machine that swaps all along never stops preparing ahead (CAR-373).
fn keep_swap_sampled() {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if !cfg!(target_os = "linux") {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    if RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    runtime.spawn(async {
        sample_swap_while(
            || {
                if let Some(pages) = read_swap_pages() {
                    let _ = record_swap(Instant::now(), pages);
                }
            },
            playback_active,
            SWAP_SAMPLE_EVERY,
        )
        .await;
        RUNNING.store(false, Ordering::Release);
    });
}

/// Calls `sample` now and every `every` after that, as long as `keep_going` says so.
async fn sample_swap_while(sample: impl Fn(), keep_going: impl Fn() -> bool, every: Duration) {
    loop {
        sample();
        tokio::time::sleep(every).await;
        if !keep_going() {
            break;
        }
    }
}

/// Whether background work should go one piece at a time: a film is being watched, or
/// memory is short.
#[must_use]
pub fn go_slow() -> bool {
    enabled() && (playback_active() || hold_reason(SCAN).is_some())
}

/// Waits until `task` may run its next piece of work: room in memory and no swapping
/// (at most [`MAX_HOLD`]), then a short pause if a film is being watched.
pub async fn wait_turn(task: BackgroundTask) {
    if !enabled() {
        return;
    }
    // A swap rate needs two readings close together: take the first one now if the last
    // is stale, so the check below sees the machine as it is, not an average over minutes.
    if read_swap_pages().is_some() && !swap_sample_is_fresh() {
        let _ = snapshot();
        tokio::time::sleep(SWAP_SAMPLE_MIN_SPAN).await;
    }

    let started = Instant::now();
    let relaxed = now_ms() < RELAXED_UNTIL_MS.load(Ordering::Relaxed);
    let max_hold = if relaxed { RECHECK_EVERY } else { MAX_HOLD };
    let mut held: Option<Hold> = None;
    loop {
        let Some(hold) = hold_reason(task) else {
            if let Some(hold) = held
                && !relaxed
            {
                info!(
                    task = task.name,
                    waited_s = started.elapsed().as_secs(),
                    reason = %hold,
                    "background task resumes"
                );
            }
            break;
        };
        if started.elapsed() >= max_hold {
            if !relaxed {
                warn!(
                    task = task.name,
                    reason = %hold,
                    "background task runs anyway after waiting {} s for memory; shorter waits for {} min",
                    MAX_HOLD.as_secs(),
                    RELAXED_AFTER_GIVE_UP.as_secs() / 60
                );
                let until = now_ms().saturating_add(
                    u64::try_from(RELAXED_AFTER_GIVE_UP.as_millis()).unwrap_or(u64::MAX),
                );
                RELAXED_UNTIL_MS.store(until, Ordering::Relaxed);
            }
            break;
        }
        if held.is_none() && !relaxed {
            info!(task = task.name, reason = %hold, "background task paused");
        }
        held = Some(hold);
        tokio::time::sleep(RECHECK_EVERY).await;
    }

    if playback_active() {
        tokio::time::sleep(task.pause_while_playing).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "MemTotal:        1003520 kB\nMemFree:           41232 kB\nMemAvailable:     187400 kB\nBuffers:            1024 kB\n";

    #[test]
    fn reads_mem_available() {
        assert_eq!(parse_meminfo_available(MEMINFO), Some(187_400 * 1024));
        assert_eq!(parse_meminfo_available("MemTotal: 10 kB\n"), None);
    }

    #[test]
    fn reads_swap_pages() {
        let vmstat = "nr_free_pages 1000\npswpin 120\npswpout 30\npgfault 9\n";
        assert_eq!(parse_vmstat_swap_pages(vmstat), Some(150));
        assert_eq!(parse_vmstat_swap_pages("nr_free_pages 1\n"), None);
    }

    #[test]
    fn cgroup_room_ignores_droppable_cache() {
        let stat = "anon 100\ninactive_file 200000000\nactive_file 5\n";
        // 512 MB limit, 450 MB used of which 200 MB is page cache: 262 MB left.
        assert_eq!(
            cgroup_v2_room("536870912\n", "471859200\n", stat),
            Some(536_870_912 - (471_859_200 - 200_000_000))
        );
        assert_eq!(cgroup_v2_room("max\n", "1\n", ""), None);
    }

    /// CAR-362: on a 1 GB NAS with 100 MB left, no segment is prepared ahead.
    #[test]
    fn hls_prefetch_waits_for_room() {
        let short = MemorySnapshot {
            available_bytes: Some(100 * MIB),
            swap_pages_per_sec: Some(0),
        };
        assert!(judge(short, HLS_PREFETCH.need_bytes, DEFAULT_RESERVE_MB * MIB).is_some());
        let roomy = MemorySnapshot {
            available_bytes: Some(300 * MIB),
            swap_pages_per_sec: Some(0),
        };
        assert_eq!(
            judge(roomy, HLS_PREFETCH.need_bytes, DEFAULT_RESERVE_MB * MIB),
            None
        );
    }

    #[test]
    fn judges_memory_and_swap() {
        let roomy = MemorySnapshot {
            available_bytes: Some(400 * MIB),
            swap_pages_per_sec: Some(0),
        };
        assert_eq!(judge(roomy, 96 * MIB, 64 * MIB), None);

        let tight = MemorySnapshot {
            available_bytes: Some(120 * MIB),
            swap_pages_per_sec: Some(10),
        };
        assert_eq!(
            judge(tight, 96 * MIB, 64 * MIB),
            Some(Hold::LowMemory {
                available_mb: 120,
                wanted_mb: 160
            })
        );

        let swapping = MemorySnapshot {
            available_bytes: Some(900 * MIB),
            swap_pages_per_sec: Some(4000),
        };
        assert_eq!(
            judge(swapping, 0, 0),
            Some(Hold::Swapping {
                pages_per_sec: 4000
            })
        );
    }

    #[test]
    fn unknown_system_never_blocks() {
        assert_eq!(judge(MemorySnapshot::default(), u64::MAX, u64::MAX), None);
    }

    #[test]
    fn swap_rate_needs_two_close_readings() {
        let t0 = Instant::now();
        assert_eq!(record_swap(t0, 1_000), None);
        // 2 s later, 1 000 more pages: 500 pages/s.
        assert_eq!(record_swap(t0 + Duration::from_secs(2), 2_000), Some(500));
        // Too close: the last rate is kept.
        assert_eq!(
            record_swap(t0 + Duration::from_millis(2_100), 9_000),
            Some(500)
        );
        // A minute later: too diluted to trust.
        assert_eq!(record_swap(t0 + Duration::from_secs(62), 3_000), None);
    }

    #[tokio::test(start_paused = true)]
    async fn swap_is_sampled_every_two_seconds_while_a_film_plays() {
        let samples = std::sync::atomic::AtomicU32::new(0);
        let playing_for = Duration::from_secs(9);
        let started = tokio::time::Instant::now();
        sample_swap_while(
            || {
                samples.fetch_add(1, Ordering::Relaxed);
            },
            || started.elapsed() < playing_for,
            SWAP_SAMPLE_EVERY,
        )
        .await;
        // At 0, 2, 4, 6 and 8 s; the check at 10 s stops it.
        assert_eq!(samples.load(Ordering::Relaxed), 5);
        assert_eq!(started.elapsed(), Duration::from_secs(10));
        // Each reading is close enough to the last for a rate to be measured.
        assert!(SWAP_SAMPLE_EVERY <= SWAP_SAMPLE_MAX_AGE);
        assert!(SWAP_SAMPLE_EVERY >= SWAP_SAMPLE_MIN_SPAN);
    }

    #[test]
    fn playback_window() {
        note_playback();
        assert!(playback_active());
        LAST_PLAYBACK_MS.store(0, Ordering::Relaxed);
        assert!(!playback_active());
    }
}
