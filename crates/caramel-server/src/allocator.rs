//! How the memory allocator hands freed memory back to the system (CAR-355, CAR-357).
//!
//! ## jemalloc (static musl builds)
//!
//! The static musl builds (Synology package, Linux arm64, Docker arm64) use jemalloc
//! (CAR-342). Out of the box it has no background thread: freed pages are only purged when
//! the program allocates again, so an idle server kept about 200 MB one minute after 8 HLS
//! players stopped. [`tune`] starts one background thread and sets how long freed pages wait
//! before going back to the system:
//!
//! - 1 s on a machine with more than 2 GiB of RAM: no measured cost in speed;
//! - at once on a machine with 2 GiB or less (a 1 GB DS223j): peaks a third lower, for an
//!   HLS remux of about 8 ms per piece instead of 3 ms, which a NAS disk hides.
//!
//! [`RETURN_DELAY_ENV`] sets the delay by hand.
//!
//! ## jemalloc (Mac app)
//!
//! The Mac app uses jemalloc too (CAR-363): macOS's allocator kept about 250 MB one minute
//! after 4 HLS players, jemalloc 40 MB, with a lower peak (253 → 201 MB). jemalloc has no
//! background thread on macOS, and an arena purges only when a thread using it allocates
//! again: the idle threads of a scan kept about 35 MB at rest with 3 000 titles. So [`tune`]
//! starts Caramel's own purge thread there, which asks every arena once per delay to hand
//! back the pages freed longer ago than the delay (CAR-372).
//!
//! ## glibc (Linux x86_64 download, Docker amd64, x86_64 Synology video chip build)
//!
//! glibc's malloc opens up to 8 arenas per core, and each keeps the memory freed in it: after
//! 4 players of a 4K film a server kept 502 MB. [`tune`] caps the arenas at
//! [`GLIBC_ARENA_MAX`] and returns free memory above [`GLIBC_TRIM_THRESHOLD`] at the top of
//! the heap, which also keeps each large buffer in its own mapping. glibc's own variables
//! `MALLOC_ARENA_MAX` and `MALLOC_TRIM_THRESHOLD_`, when set, win.
//!
//! The Windows app keeps its system allocator and [`tune`] does nothing there.

/// Sets the delay by hand, in ms (0 to [`MAX_RETURN_DELAY_MS`]), whatever the RAM.
pub const RETURN_DELAY_ENV: &str = "CARAMEL_MEMORY_RETURN_MS";

/// Longest delay [`RETURN_DELAY_ENV`] accepts, in ms.
pub const MAX_RETURN_DELAY_MS: isize = 60_000;

/// RAM at or under which freed memory goes back to the system at once.
pub const SMALL_MACHINE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Delay before freed memory goes back to the system on a larger machine, in ms.
pub const RETURN_DELAY_MS: isize = 1000;

/// How long freed pages wait before going back to the system, in ms, for a machine with
/// `total_memory` bytes of RAM (`None`: unknown, treated as a larger machine).
#[must_use]
pub fn return_delay_ms(total_memory: Option<u64>) -> isize {
    match total_memory {
        Some(total) if total <= SMALL_MACHINE_BYTES => 0,
        _ => RETURN_DELAY_MS,
    }
}

/// The delay set by hand in [`RETURN_DELAY_ENV`], if it holds a valid number of ms.
#[must_use]
pub fn delay_from_env(value: Option<&str>) -> Option<isize> {
    value?
        .trim()
        .parse::<isize>()
        .ok()
        .filter(|ms| (0..=MAX_RETURN_DELAY_MS).contains(ms))
}

/// Arenas glibc's malloc may open (its default: 8 per core).
pub const GLIBC_ARENA_MAX: i32 = 2;

/// Free memory at the top of glibc's heap above which it goes back to the system, in bytes.
pub const GLIBC_TRIM_THRESHOLD: i32 = 1024 * 1024;

/// What [`tune`] set, for the start-up log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tuning {
    /// jemalloc's background thread runs.
    Jemalloc {
        /// Delay before freed memory goes back to the system, in ms.
        return_delay_ms: isize,
    },
    /// glibc's malloc settings, `None` where its own variable was set.
    Glibc {
        arena_max: Option<i32>,
        trim_threshold: Option<i32>,
    },
}

/// glibc's settings for [`tune`]: ours, except where glibc's own variable is set.
#[must_use]
pub fn glibc_settings(arena_env_set: bool, trim_env_set: bool) -> Tuning {
    Tuning::Glibc {
        arena_max: (!arena_env_set).then_some(GLIBC_ARENA_MAX),
        trim_threshold: (!trim_env_set).then_some(GLIBC_TRIM_THRESHOLD),
    }
}

/// Starts a background purge thread (jemalloc's own, or Caramel's on macOS where jemalloc has
/// none) and sets the return delay for this machine. Call it once, before the async runtime starts.
///
/// # Errors
///
/// A jemalloc control call failed; the settings made before it stay, so the allocator may
/// be only partly tuned.
#[cfg(any(target_env = "musl", target_os = "macos"))]
pub fn tune() -> Result<Option<Tuning>, String> {
    let delay = delay_from_env(std::env::var(RETURN_DELAY_ENV).ok().as_deref())
        .unwrap_or_else(|| return_delay_ms(crate::hardware::total_memory_bytes()));
    caramel_hwcodec::memory::tune_jemalloc(delay)?;
    Ok(Some(Tuning::Jemalloc {
        return_delay_ms: delay,
    }))
}

/// Caps glibc's arenas and sets when it returns free memory. Call it once, before the async
/// runtime starts, so the runtime's threads share the capped arenas.
///
/// # Errors
///
/// glibc refused a setting; the ones before it are kept.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn tune() -> Result<Option<Tuning>, String> {
    let tuning = glibc_settings(
        std::env::var_os("MALLOC_ARENA_MAX").is_some(),
        std::env::var_os("MALLOC_TRIM_THRESHOLD_").is_some(),
    );
    if let Tuning::Glibc {
        arena_max,
        trim_threshold,
    } = tuning
    {
        caramel_hwcodec::memory::tune_glibc_malloc(arena_max, trim_threshold)?;
    }
    Ok(Some(tuning))
}

/// The system allocator is left alone on the Windows app.
///
/// # Errors
///
/// Never.
#[cfg(not(any(
    target_env = "musl",
    target_os = "macos",
    all(target_os = "linux", target_env = "gnu")
)))]
pub fn tune() -> Result<Option<Tuning>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_machines_return_memory_at_once() {
        let gib = 1024 * 1024 * 1024;
        assert_eq!(return_delay_ms(Some(gib)), 0);
        assert_eq!(return_delay_ms(Some(2 * gib)), 0);
        assert_eq!(return_delay_ms(Some(2 * gib + 1)), RETURN_DELAY_MS);
        assert_eq!(return_delay_ms(Some(16 * gib)), RETURN_DELAY_MS);
    }

    #[test]
    fn unknown_ram_keeps_the_faster_delay() {
        assert_eq!(return_delay_ms(None), RETURN_DELAY_MS);
    }

    #[test]
    fn the_delay_can_be_set_by_hand() {
        assert_eq!(delay_from_env(Some("0")), Some(0));
        assert_eq!(delay_from_env(Some(" 250 ")), Some(250));
        assert_eq!(delay_from_env(Some("60000")), Some(MAX_RETURN_DELAY_MS));
        assert_eq!(delay_from_env(Some("60001")), None);
        assert_eq!(delay_from_env(Some("-1")), None);
        assert_eq!(delay_from_env(Some("soon")), None);
        assert_eq!(delay_from_env(None), None);
    }

    #[test]
    fn glibc_variables_set_by_hand_win() {
        assert_eq!(
            glibc_settings(false, false),
            Tuning::Glibc {
                arena_max: Some(GLIBC_ARENA_MAX),
                trim_threshold: Some(GLIBC_TRIM_THRESHOLD),
            }
        );
        assert_eq!(
            glibc_settings(true, false),
            Tuning::Glibc {
                arena_max: None,
                trim_threshold: Some(GLIBC_TRIM_THRESHOLD),
            }
        );
        assert_eq!(
            glibc_settings(true, true),
            Tuning::Glibc {
                arena_max: None,
                trim_threshold: None,
            }
        );
    }

    #[test]
    fn each_build_tunes_its_own_allocator() {
        let tuning = tune();
        if cfg!(all(target_os = "linux", target_env = "gnu")) {
            assert!(
                matches!(tuning, Ok(Some(Tuning::Glibc { .. }))),
                "{tuning:?}"
            );
        } else if cfg!(any(target_env = "musl", target_os = "macos")) {
            assert!(
                matches!(tuning, Ok(Some(Tuning::Jemalloc { .. }))),
                "{tuning:?}"
            );
        } else {
            assert_eq!(tuning, Ok(None));
        }
    }
}
