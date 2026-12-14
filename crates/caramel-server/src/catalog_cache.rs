//! Small in-memory caches of things computed from the whole catalog, reused only while
//! the database says nothing changed (see [`caramel_db::Database::change_counters`]).
//!
//! A TV app opens a screen with ten to twenty requests, and each one used to load every
//! series, season and episode again; every page of the web app asked for the whole list of
//! titles. The catalog only changes during a scan or a metadata refresh, so the first
//! request pays and the others reuse its work. Nothing here can go stale: the counters are
//! kept by triggers inside the database, a write moves them in its own transaction, and a
//! different counter is a miss. Entries nobody used for a few minutes are dropped, so an
//! idle server gives the memory back (a 1 GB NAS has none to spare). Each cache also keeps
//! to a byte budget (`CAR-351`): a value bigger than its budget is not kept, and the request
//! after it reads the database again, as before the cache existed.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use caramel_core::{MediaItem, MediaKind};
use caramel_db::ChangeCounters;
use uuid::Uuid;

use crate::dto::MediaSummaryDto;
use crate::heap_size::HeapSize;

/// Entries unused for this long are dropped by [`CatalogCache::purge_idle`].
pub const IDLE_TTL: Duration = Duration::from_secs(5 * 60);

const MIB: usize = 1024 * 1024;
/// Byte budgets chosen by Zouhair on 2026-12-14 (`CAR-351`). Ceilings only: nothing is
/// reserved. Measured with 2 000 movies and 1 500 episodes, the titles held 2.8 MiB, the TV
/// hierarchy 1.8 MiB, the genres 0.4 MiB and the three web lists 5.3 MiB ([`HeapSize`]
/// counts within 5 % of the bytes really allocated). So the Jellyfin lists stay cached up
/// to about 5 000 movies; past that they are read from the database at each request.
/// Lists of the Jellyfin apps (titles, TV hierarchy and genres): 15 MiB together.
const JELLYFIN_TITLES_BYTES: usize = 7 * MIB;
const JELLYFIN_TV_BYTES: usize = 6 * MIB;
const JELLYFIN_GENRES_BYTES: usize = 2 * MIB;
/// Lists of the web app (cards, then the gzip bodies per account): 10 MiB together.
const CARDS_BYTES: usize = 9 * MIB;
const CARD_BODIES_BYTES: usize = MIB;

struct Entry<K, V, T> {
    key: K,
    version: V,
    last_used: Instant,
    /// What [`HeapSize`] counts for the value, plus the value itself.
    bytes: usize,
    value: Arc<T>,
}

/// A few values computed from the database, each kept with the change counter it was
/// computed at. Only values of the newest counter seen are kept.
pub struct Versioned<K, V, T> {
    max_entries: usize,
    max_bytes: usize,
    entries: Mutex<Vec<Entry<K, V, T>>>,
    /// One load at a time: the requests of a burst wait for the first one's work instead
    /// of each doing it again (on a small NAS, side by side would only be slower).
    loading: tokio::sync::Mutex<()>,
}

impl<K: PartialEq, V: Ord + Copy, T: HeapSize> Versioned<K, V, T> {
    /// At most `max_entries` values, holding at most `max_bytes` together.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            max_bytes,
            entries: Mutex::new(Vec::new()),
            loading: tokio::sync::Mutex::new(()),
        }
    }

    /// The value kept for `key`, when it was computed at `version`.
    pub fn get(&self, key: &K, version: V) -> Option<Arc<T>> {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = entries
            .iter_mut()
            .find(|e| e.version == version && &e.key == key)?;
        entry.last_used = Instant::now();
        Some(Arc::clone(&entry.value))
    }

    /// The value kept for `key` when it was computed at `version` or later.
    fn get_at_least(&self, key: &K, version: V) -> Option<Arc<T>> {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = entries
            .iter_mut()
            .find(|e| e.version >= version && &e.key == key)?;
        entry.last_used = Instant::now();
        Some(Arc::clone(&entry.value))
    }

    /// Keep `value`, computed from a database whose counter was `version` *before* it was read.
    pub fn put(&self, key: K, version: V, value: Arc<T>) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        // A slow request that started before a write must not push out what a later
        // request already computed after it.
        if entries.iter().any(|e| e.version > version) {
            return;
        }
        // Counters only grow: an older one will never be asked again.
        entries.retain(|e| e.version == version && e.key != key);
        let bytes = std::mem::size_of::<T>() + value.heap_size();
        if bytes > self.max_bytes {
            // Too big for its budget: the next request reads the database again.
            return;
        }
        entries.push(Entry {
            key,
            version,
            last_used: Instant::now(),
            bytes,
            value,
        });
        let mut total: usize = entries.iter().map(|e| e.bytes).sum();
        while entries.len() > self.max_entries || total > self.max_bytes {
            let Some(oldest) = entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(i, _)| i)
            else {
                break;
            };
            total -= entries.remove(oldest).bytes;
        }
    }

    /// The value for `key` at `version`, computed with `load` when it is not there.
    /// `version` is the counter read *before* calling this.
    pub async fn get_or_load<E, F, Fut>(&self, key: K, version: V, load: F) -> Result<Arc<T>, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        if let Some(value) = self.get(&key, version) {
            return Ok(value);
        }
        let _loading = self.loading.lock().await;
        // Whoever held the lock may have read the database after this request read its
        // counter: that answer is at least as fresh, take it. Without this, every request
        // queued during a scan (the counter moves with each write) would load again, one
        // after the other.
        if let Some(value) = self.get_at_least(&key, version) {
            return Ok(value);
        }
        let value = Arc::new(load().await?);
        self.put(key, version, Arc::clone(&value));
        Ok(value)
    }

    fn purge_idle(&self, max_idle: Duration) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|e| e.last_used.elapsed() < max_idle);
    }
}

/// Which light list of titles (`GET /api/v1/media?fields=card`) is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardListKey {
    pub kind: Option<MediaKind>,
    pub limit: u32,
}

/// Every catalog-wide cache of the server.
pub struct CatalogCache {
    /// Differs at each start of the server: part of the `ETag` of the card lists, so a
    /// browser never matches an answer of an earlier run (the counters of a restored or
    /// rebuilt database could come back to the same numbers).
    pub boot_id: u64,
    /// The cards of a list as nobody in particular sees them (no watch state). Moves with
    /// the catalog only, so watching something does not throw it away. The web app asks
    /// three lists (everything, movies, series).
    pub cards: Versioned<CardListKey, i64, Vec<MediaSummaryDto>>,
    /// The same lists as one account sees them, as gzip-compressed JSON ready to send.
    pub card_bodies: Versioned<(Option<Uuid>, CardListKey), ChangeCounters, Bytes>,
    /// Series, seasons and episodes as the Jellyfin API indexes them.
    pub jellyfin_tv: Versioned<(), i64, crate::jellyfin::TvSnapshot>,
    /// Every movie and series, A to Z, for the Jellyfin API.
    pub jellyfin_titles: Versioned<(), i64, Vec<MediaItem>>,
    /// Genres of every movie and series, for the Jellyfin API.
    pub jellyfin_genres: Versioned<(), i64, std::collections::HashMap<Uuid, Vec<String>>>,
}

impl Default for CatalogCache {
    fn default() -> Self {
        let boot_id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        Self {
            boot_id,
            cards: Versioned::new(3, CARDS_BYTES),
            card_bodies: Versioned::new(8, CARD_BODIES_BYTES),
            jellyfin_tv: Versioned::new(1, JELLYFIN_TV_BYTES),
            jellyfin_titles: Versioned::new(1, JELLYFIN_TITLES_BYTES),
            jellyfin_genres: Versioned::new(1, JELLYFIN_GENRES_BYTES),
        }
    }
}

impl CatalogCache {
    /// Drop what nobody used for `max_idle` (called once a minute by the server).
    pub fn purge_idle(&self, max_idle: Duration) {
        self.cards.purge_idle(max_idle);
        self.card_bodies.purge_idle(max_idle);
        self.jellyfin_tv.purge_idle(max_idle);
        self.jellyfin_titles.purge_idle(max_idle);
        self.jellyfin_genres.purge_idle(max_idle);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[test]
    fn a_value_is_only_reused_at_the_same_counter() {
        let cache = Versioned::<(), i64, u32>::new(1, MIB);
        assert!(cache.get(&(), 1).is_none());
        cache.put((), 1, Arc::new(7));
        assert_eq!(cache.get(&(), 1).as_deref(), Some(&7));
        assert!(cache.get(&(), 2).is_none(), "the database changed");
        cache.put((), 2, Arc::new(8));
        assert!(
            cache.get(&(), 1).is_none(),
            "an old counter never comes back"
        );
    }

    #[test]
    fn a_late_answer_does_not_replace_a_newer_one() {
        let cache = Versioned::<(), i64, u32>::new(1, MIB);
        cache.put((), 2, Arc::new(8));
        cache.put((), 1, Arc::new(7));
        assert_eq!(cache.get(&(), 2).as_deref(), Some(&8));
        assert!(cache.get(&(), 1).is_none());
    }

    #[tokio::test]
    async fn a_burst_loads_once_and_a_failed_load_keeps_nothing() {
        let cache = Versioned::<(), i64, u32>::new(1, MIB);
        let loads = AtomicU32::new(0);
        let load = || async {
            loads.fetch_add(1, Ordering::SeqCst);
            Ok::<_, ()>(7)
        };
        let (a, b) = tokio::join!(
            cache.get_or_load((), 1, load),
            cache.get_or_load((), 1, load)
        );
        assert_eq!((a.as_deref(), b.as_deref()), (Ok(&7), Ok(&7)));
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        let failed: Result<Arc<u32>, &str> = cache.get_or_load((), 2, || async { Err("no") }).await;
        assert!(failed.is_err());
        assert!(cache.get(&(), 2).is_none());
    }

    #[tokio::test]
    async fn a_request_that_waited_takes_the_fresher_answer() {
        let cache = Versioned::<(), i64, u32>::new(1, MIB);
        // Loaded by someone else, at a later counter, while this request waited its turn.
        cache.put((), 2, Arc::new(8));
        let loads = AtomicU32::new(0);
        let got = cache
            .get_or_load((), 1, || async {
                loads.fetch_add(1, Ordering::SeqCst);
                Ok::<_, ()>(7)
            })
            .await;
        assert_eq!(got.as_deref(), Ok(&8));
        assert_eq!(loads.load(Ordering::SeqCst), 0, "nothing was read again");
        assert_eq!(cache.get(&(), 2).as_deref(), Some(&8));
    }

    #[test]
    fn idle_values_are_dropped() {
        let cache = Versioned::<(), i64, u32>::new(1, MIB);
        cache.put((), 1, Arc::new(7));
        cache.purge_idle(Duration::from_secs(60));
        assert!(cache.get(&(), 1).is_some(), "used a moment ago");
        cache.purge_idle(Duration::ZERO);
        assert!(cache.get(&(), 1).is_none());
    }

    #[test]
    fn several_keys_live_side_by_side_up_to_the_bound() {
        let cache = Versioned::<u32, i64, u32>::new(3, MIB);
        for key in 0..10 {
            cache.put(key, 1, Arc::new(key));
        }
        assert_eq!(cache.entries.lock().unwrap().len(), 3);
        assert_eq!(
            cache.get(&9, 1).as_deref(),
            Some(&9),
            "the newest one stays"
        );
        // A new counter replaces everything computed before it.
        cache.put(0, 2, Arc::new(100));
        assert!(cache.get(&9, 1).is_none());
        assert_eq!(cache.get(&0, 2).as_deref(), Some(&100));
    }

    #[test]
    fn a_value_over_its_byte_budget_is_not_kept() {
        let cache = Versioned::<(), i64, String>::new(1, 1_000);
        cache.put((), 1, Arc::new("x".repeat(2_000)));
        assert!(cache.get(&(), 1).is_none(), "read from the database again");
        cache.put((), 1, Arc::new("x".repeat(100)));
        assert!(cache.get(&(), 1).is_some());
    }

    #[test]
    fn the_least_recently_used_values_make_room_within_the_byte_budget() {
        let cache = Versioned::<u32, i64, String>::new(8, 1_000);
        cache.put(0, 1, Arc::new("a".repeat(400)));
        cache.put(1, 1, Arc::new("b".repeat(400)));
        assert!(
            cache.get(&0, 1).is_some(),
            "0 is now the most recently used"
        );
        cache.put(2, 1, Arc::new("c".repeat(400)));
        assert!(cache.get(&1, 1).is_none(), "1 went first");
        assert!(cache.get(&0, 1).is_some());
        assert!(cache.get(&2, 1).is_some());
    }

    #[test]
    fn change_counters_order_follows_time() {
        let older = ChangeCounters {
            catalog: 4,
            progress: 9,
        };
        let more_watched = ChangeCounters {
            catalog: 4,
            progress: 10,
        };
        let rescanned = ChangeCounters {
            catalog: 5,
            progress: 9,
        };
        assert!(more_watched > older);
        assert!(rescanned > older);
    }
}
