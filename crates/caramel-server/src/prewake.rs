//! Predictive NAS HDD pre-wake helper (CAR-90).
//!
//! When a user opens a single movie or episode detail page, spawns a fire-and-forget
//! 4 KiB read on a blocking thread so a sleeping NAS HDD begins spinning up *before*
//! the user presses Play.
//!
//! **Zero-Spinup guarantee:** callers must invoke [`HddPreWaker::trigger`] *only* on
//! single-item detail endpoints — never on list, catalog, home, or search endpoints.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::Semaphore;

/// Cooldown window per file path to prevent rapid UI clicks from spamming disk I/O.
pub const DEFAULT_PREWAKE_COOLDOWN: Duration = Duration::from_secs(60);

/// Maximum concurrent blocking HDD pre-wake reads in flight at once.
pub const MAX_CONCURRENT_PREWAKES: usize = 2;

/// Maximum number of paths remembered in the cooldown table (tiny bounded RAM footprint).
const MAX_TRACKED_PATHS: usize = 256;

/// Size of the predictive read issued to wake a sleeping spindle (4 KiB = 1 filesystem page).
const PREWAKE_READ_BYTES: usize = 4096;

/// Rate-limited, deduplicated async HDD pre-wake coordinator.
#[derive(Debug)]
pub struct HddPreWaker {
    cooldown: Duration,
    recent: Mutex<HashMap<PathBuf, Instant>>,
    slots: Arc<Semaphore>,
}

impl Default for HddPreWaker {
    fn default() -> Self {
        Self::new(DEFAULT_PREWAKE_COOLDOWN, MAX_CONCURRENT_PREWAKES)
    }
}

impl HddPreWaker {
    /// Creates a new [`HddPreWaker`] with explicit `cooldown` and `max_concurrency`.
    #[must_use]
    pub fn new(cooldown: Duration, max_concurrency: usize) -> Self {
        Self {
            cooldown,
            recent: Mutex::new(HashMap::new()),
            slots: Arc::new(Semaphore::new(max_concurrency.max(1))),
        }
    }

    /// Triggers a non-blocking 4 KiB read of `path` to wake a sleeping NAS HDD.
    ///
    /// Returns `true` if a pre-wake task was scheduled, or `false` if deduplicated by
    /// the per-path cooldown or throttled by the concurrency cap.
    pub fn trigger(&self, path: impl Into<PathBuf>) -> bool {
        let path = path.into();
        if path.as_os_str().is_empty() {
            return false;
        }

        let Ok(permit) = Arc::clone(&self.slots).try_acquire_owned() else {
            return false;
        };

        let now = Instant::now();
        {
            let mut recent = self
                .recent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(&last) = recent.get(&path)
                && now.saturating_duration_since(last) < self.cooldown
            {
                return false;
            }
            if recent.len() >= MAX_TRACKED_PATHS {
                recent.retain(|_, ts| now.saturating_duration_since(*ts) < self.cooldown);
                if recent.len() >= MAX_TRACKED_PATHS
                    && let Some(oldest_key) = recent
                        .iter()
                        .min_by_key(|(_, ts)| **ts)
                        .map(|(k, _)| k.clone())
                {
                    recent.remove(&oldest_key);
                }
            }
            recent.insert(path.clone(), now);
        }

        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(move || {
                let _permit = permit;
                prewake_read_4k(&path);
            });
            true
        } else {
            drop(permit);
            false
        }
    }
}

/// Performs a single 4 KiB read at offset 0 to wake a sleeping disk without loading the file.
fn prewake_read_4k(path: &Path) {
    if let Ok(mut file) = File::open(path) {
        let mut buf = [0u8; PREWAKE_READ_BYTES];
        let _ = file.read(&mut buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[tokio::test]
    async fn deduplicates_within_cooldown_and_allows_after_expiry() {
        let mut tmp = NamedTempFile::new().unwrap();
        tmp.write_all(&vec![0xAB; 8192]).unwrap();
        let path = tmp.path().to_path_buf();

        let waker = HddPreWaker::new(Duration::from_millis(80), 2);

        assert!(waker.trigger(&path), "first trigger must schedule pre-wake");
        assert!(
            !waker.trigger(&path),
            "second trigger within cooldown must be deduplicated"
        );

        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            waker.trigger(&path),
            "trigger after cooldown expiry must schedule pre-wake again"
        );
    }

    #[tokio::test]
    async fn ignores_empty_path_and_handles_missing_file_gracefully() {
        let waker = HddPreWaker::default();
        assert!(!waker.trigger(""));
        // Missing file schedules fire-and-forget read and silently ignores ENOENT.
        assert!(waker.trigger("/nonexistent/caramel/nas/movie.mkv"));
        // Deduplicated on immediate repeat.
        assert!(!waker.trigger("/nonexistent/caramel/nas/movie.mkv"));
    }

    #[tokio::test]
    async fn respects_concurrency_cap() {
        let waker = HddPreWaker::new(Duration::from_secs(60), 1);
        // Hold the sole semaphore permit to simulate an in-flight slow NAS spin-up.
        let held = Arc::clone(&waker.slots).try_acquire_owned().unwrap();
        assert!(
            !waker.trigger("/mnt/nas/movie.mkv"),
            "must throttle when concurrency cap is saturated"
        );
        drop(held);
        // Because the throttled attempt was not recorded in cooldown, retrying now succeeds.
        assert!(waker.trigger("/mnt/nas/movie.mkv"));
    }
}
