//! How fast jemalloc hands freed memory back to the system (CAR-355).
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
//! [`RETURN_DELAY_ENV`] sets the delay by hand. Other builds keep their system allocator and
//! [`tune`] does nothing there.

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

/// What [`tune`] set, for the start-up log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tuning {
    /// Delay before freed memory goes back to the system, in ms.
    pub return_delay_ms: isize,
}

/// Starts jemalloc's background purge thread and sets the return delay for this machine.
/// Call it once, before the async runtime starts.
///
/// # Errors
///
/// A jemalloc control call failed; the allocator then keeps its defaults.
#[cfg(target_env = "musl")]
pub fn tune() -> Result<Option<Tuning>, String> {
    let delay = delay_from_env(std::env::var(RETURN_DELAY_ENV).ok().as_deref())
        .unwrap_or_else(|| return_delay_ms(crate::hardware::total_memory_bytes()));
    caramel_hwcodec::memory::tune_jemalloc(delay)?;
    Ok(Some(Tuning {
        return_delay_ms: delay,
    }))
}

/// The system allocator is left alone on builds without jemalloc.
///
/// # Errors
///
/// Never.
#[cfg(not(target_env = "musl"))]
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
    fn other_builds_are_left_alone() {
        if cfg!(not(target_env = "musl")) {
            assert_eq!(tune(), Ok(None));
        }
    }
}
