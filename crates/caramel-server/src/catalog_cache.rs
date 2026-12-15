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

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use caramel_core::{MediaItem, MediaKind};
use caramel_db::ChangeCounters;
use serde::Serialize;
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
/// to about 5 000 movies on a 1 GB NAS; past that they are read from the database at each
/// request. On a machine with more RAM they get more room (see [`jellyfin_lists_scale`]).
/// Lists of the Jellyfin apps (titles, TV hierarchy and genres): 15 MiB together, per step,
/// shared 7 / 6 / 2 like the bytes they hold.
const JELLYFIN_LISTS_BYTES: usize = 15 * MIB;
/// `CARAMEL_LIST_CACHE_MB` sets the Jellyfin lists' budget by hand, in MiB (1 to 1024).
pub const LIST_CACHE_ENV: &str = "CARAMEL_LIST_CACHE_MB";
/// The budget chosen in Settings › Playback (`CAR-352`), in MiB, in the data folder. Absent:
/// Auto. The variable above wins over it.
const LIST_CACHE_FILENAME: &str = ".list_cache_mb";
/// Lists of the web app (cards, then the gzip bodies per account): 10 MiB together.
const CARDS_BYTES: usize = 9 * MIB;
const CARD_BODIES_BYTES: usize = MIB;

/// How many times the 15 MiB of the Jellyfin lists a machine gets: one step per 2 GiB of
/// RAM, from 1 (a 1 GB NAS, or RAM unknown) to 8 (120 MiB from 16 GiB). Chosen by Zouhair on
/// 2026-12-14 so that big libraries stay fast where there is room (`CAR-351`).
#[must_use]
pub fn jellyfin_lists_scale(total_ram_bytes: Option<u64>) -> usize {
    const STEP: u64 = 2 * 1024 * 1024 * 1024;
    total_ram_bytes.map_or(1, |bytes| {
        usize::try_from((bytes / STEP).clamp(1, 8)).unwrap_or(1)
    })
}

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
    /// Settings can change it while the server runs (`CAR-352`).
    max_bytes: AtomicUsize,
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
            max_bytes: AtomicUsize::new(max_bytes),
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
        let max_bytes = self.max_bytes();
        if bytes > max_bytes {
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
        trim(&mut entries, self.max_entries, max_bytes);
    }

    /// The most bytes its values may hold together.
    pub fn max_bytes(&self) -> usize {
        self.max_bytes.load(Ordering::Relaxed)
    }

    /// Hold at most `max_bytes` from now on: the least recently used values that no longer
    /// fit are let go at once.
    pub fn set_max_bytes(&self, max_bytes: usize) {
        self.max_bytes.store(max_bytes, Ordering::Relaxed);
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        trim(&mut entries, self.max_entries, max_bytes);
    }

    /// Bytes its values hold right now (what [`HeapSize`] counts).
    pub fn used_bytes(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|e| e.bytes)
            .sum()
    }

    /// Let go of every value: the next request reads the database again.
    pub fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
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

/// Let go of the least recently used values until `entries` fit both bounds.
fn trim<K, V, T>(entries: &mut Vec<Entry<K, V, T>>, max_entries: usize, max_bytes: usize) {
    let mut total: usize = entries.iter().map(|e| e.bytes).sum();
    while entries.len() > max_entries || total > max_bytes {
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
    /// Memory of the machine (a container's limit inside Docker), when known.
    memory_bytes: Option<u64>,
    /// The Jellyfin lists' budget the memory gives: Auto.
    lists_auto_bytes: usize,
    /// Set by `CARAMEL_LIST_CACHE_MB`, which Settings cannot change.
    lists_env_bytes: Option<usize>,
    /// Chosen in Settings (`None`: Auto).
    lists_chosen_bytes: Mutex<Option<usize>>,
}

/// Who decides the Jellyfin lists' budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ListBudgetSource {
    /// 15 MiB per 2 GiB of memory, from 15 to 120 MiB.
    Auto,
    /// A value chosen in Settings › Playback.
    Chosen,
    /// `CARAMEL_LIST_CACHE_MB`.
    Environment,
}

/// The Jellyfin lists' budget and what they hold now, for Settings › Playback (`CAR-352`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListBudget {
    pub source: ListBudgetSource,
    /// The ceiling in force. Nothing is reserved.
    pub limit_bytes: usize,
    /// What Auto gives on this machine.
    pub auto_bytes: usize,
    /// Bytes the lists hold right now.
    pub used_bytes: usize,
    /// Memory of the machine (a container's limit inside Docker), when known.
    pub memory_bytes: Option<u64>,
}

/// The budget chosen in Settings, saved in `data_dir` (`None`: Auto, or nothing valid saved).
#[must_use]
pub fn saved_list_budget(data_dir: &Path) -> Option<usize> {
    let raw = std::fs::read_to_string(data_dir.join(LIST_CACHE_FILENAME)).ok()?;
    list_cache_override(Some(&raw))
}

/// Save the budget chosen in Settings, in MiB (`None`: back to Auto).
///
/// # Errors
/// When the data folder cannot be written.
pub fn save_list_budget(data_dir: &Path, mib: Option<u32>) -> std::io::Result<()> {
    let path = data_dir.join(LIST_CACHE_FILENAME);
    match mib {
        Some(mib) => {
            std::fs::create_dir_all(data_dir)?;
            std::fs::write(path, format!("{mib}\n"))
        }
        None => match std::fs::remove_file(path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        },
    }
}

/// The Jellyfin lists' budget set by hand: `value` in MiB, between 1 and 1024.
#[must_use]
pub fn list_cache_override(value: Option<&str>) -> Option<usize> {
    value?
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|mib| (1..=1024).contains(mib))
        .map(|mib| mib * MIB)
}

impl CatalogCache {
    /// The caches of a machine with `total_ram_bytes` of RAM (`None` when unknown), or with
    /// the Jellyfin lists' budget set by hand (`lists_bytes`).
    #[must_use]
    pub fn for_memory(total_ram_bytes: Option<u64>, lists_bytes: Option<usize>) -> Self {
        let boot_id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        let lists_auto_bytes = JELLYFIN_LISTS_BYTES * jellyfin_lists_scale(total_ram_bytes);
        let lists = lists_bytes.unwrap_or(lists_auto_bytes);
        Self {
            boot_id,
            cards: Versioned::new(3, CARDS_BYTES),
            card_bodies: Versioned::new(8, CARD_BODIES_BYTES),
            jellyfin_titles: Versioned::new(1, lists / 15 * 7),
            jellyfin_tv: Versioned::new(1, lists / 15 * 6),
            jellyfin_genres: Versioned::new(1, lists / 15 * 2),
            memory_bytes: total_ram_bytes,
            lists_auto_bytes,
            lists_env_bytes: lists_bytes,
            lists_chosen_bytes: Mutex::new(None),
        }
    }

    /// The caches of the server whose data folder is `data_dir`: as [`Self::for_memory`],
    /// with the budget chosen in Settings, if any.
    #[must_use]
    pub fn for_data_dir(
        data_dir: &Path,
        total_ram_bytes: Option<u64>,
        lists_bytes: Option<usize>,
    ) -> Self {
        let cache = Self::for_memory(total_ram_bytes, lists_bytes);
        cache.choose_list_budget(saved_list_budget(data_dir));
        cache
    }

    /// [`Self::for_data_dir`] with this machine's memory and `CARAMEL_LIST_CACHE_MB`.
    #[must_use]
    pub fn for_server(data_dir: &Path) -> Self {
        let set = std::env::var(LIST_CACHE_ENV).ok();
        Self::for_data_dir(
            data_dir,
            crate::hardware::total_memory_bytes(),
            list_cache_override(set.as_deref()),
        )
    }

    /// The Jellyfin lists' budget, who sets it, and what they hold now.
    pub fn list_budget(&self) -> ListBudget {
        let chosen = *self
            .lists_chosen_bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (source, limit_bytes) = match (self.lists_env_bytes, chosen) {
            (Some(bytes), _) => (ListBudgetSource::Environment, bytes),
            (None, Some(bytes)) => (ListBudgetSource::Chosen, bytes),
            (None, None) => (ListBudgetSource::Auto, self.lists_auto_bytes),
        };
        ListBudget {
            source,
            limit_bytes,
            auto_bytes: self.lists_auto_bytes,
            used_bytes: self.jellyfin_titles.used_bytes()
                + self.jellyfin_tv.used_bytes()
                + self.jellyfin_genres.used_bytes(),
            memory_bytes: self.memory_bytes,
        }
    }

    /// Use `bytes` for the Jellyfin lists from now on (`None`: Auto). `false`, and nothing
    /// changes, while `CARAMEL_LIST_CACHE_MB` decides.
    pub fn choose_list_budget(&self, bytes: Option<usize>) -> bool {
        if self.lists_env_bytes.is_some() {
            return false;
        }
        *self
            .lists_chosen_bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = bytes;
        let lists = bytes.unwrap_or(self.lists_auto_bytes);
        self.jellyfin_titles.set_max_bytes(lists / 15 * 7);
        self.jellyfin_tv.set_max_bytes(lists / 15 * 6);
        self.jellyfin_genres.set_max_bytes(lists / 15 * 2);
        true
    }

    /// Let go of the Jellyfin lists: each is read from the database again the next time a
    /// TV app asks for it.
    pub fn clear_lists(&self) {
        self.jellyfin_titles.clear();
        self.jellyfin_tv.clear();
        self.jellyfin_genres.clear();
    }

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
    fn the_jellyfin_lists_get_more_room_on_a_machine_with_more_ram() {
        const GIB: u64 = 1024 * 1024 * 1024;
        assert_eq!(jellyfin_lists_scale(None), 1, "RAM unknown");
        assert_eq!(
            jellyfin_lists_scale(Some(GIB)),
            1,
            "a 1 GB NAS keeps 15 MiB"
        );
        assert_eq!(jellyfin_lists_scale(Some(8 * GIB)), 4, "60 MiB on 8 GiB");
        assert_eq!(jellyfin_lists_scale(Some(64 * GIB)), 8, "120 MiB at most");
        let nas = CatalogCache::for_memory(Some(GIB), None);
        let pc = CatalogCache::for_memory(Some(8 * GIB), None);
        assert_eq!(nas.jellyfin_titles.max_bytes(), 7 * MIB);
        assert_eq!(
            (
                pc.jellyfin_titles.max_bytes(),
                pc.jellyfin_tv.max_bytes(),
                pc.jellyfin_genres.max_bytes()
            ),
            (28 * MIB, 24 * MIB, 8 * MIB)
        );
        assert_eq!(
            pc.cards.max_bytes(),
            CARDS_BYTES,
            "the web lists do not grow"
        );
    }

    #[test]
    fn the_jellyfin_lists_budget_can_be_set_by_hand() {
        assert_eq!(list_cache_override(Some(" 30 ")), Some(30 * MIB));
        for wrong in [None, Some(""), Some("0"), Some("2000"), Some("lots")] {
            assert_eq!(list_cache_override(wrong), None, "{wrong:?}");
        }
        let set = CatalogCache::for_memory(Some(1024 * 1024 * 1024), Some(30 * MIB));
        assert_eq!(
            set.jellyfin_titles.max_bytes(),
            14 * MIB,
            "the variable wins over the RAM"
        );
    }

    #[test]
    fn a_smaller_budget_lets_go_of_what_no_longer_fits() {
        let cache = Versioned::<u32, i64, String>::new(8, 1_000);
        cache.put(0, 1, Arc::new("a".repeat(400)));
        cache.put(1, 1, Arc::new("b".repeat(400)));
        let both = cache.used_bytes();
        assert!(both >= 800, "{both}");
        cache.set_max_bytes(500);
        assert_eq!(cache.max_bytes(), 500);
        assert!(cache.get(&0, 1).is_none(), "the oldest one went");
        assert!(cache.get(&1, 1).is_some());
        assert!(cache.used_bytes() <= 500);
        cache.clear();
        assert_eq!(cache.used_bytes(), 0);
        assert!(cache.get(&1, 1).is_none());
    }

    #[test]
    fn settings_choose_the_budget_unless_the_variable_decides() {
        const GIB: u64 = 1024 * 1024 * 1024;
        let cache = CatalogCache::for_memory(Some(16 * GIB), None);
        let auto = cache.list_budget();
        assert_eq!(auto.source, ListBudgetSource::Auto);
        assert_eq!((auto.limit_bytes, auto.auto_bytes), (120 * MIB, 120 * MIB));
        assert_eq!(auto.used_bytes, 0);

        assert!(cache.choose_list_budget(Some(256 * MIB)));
        let chosen = cache.list_budget();
        assert_eq!(chosen.source, ListBudgetSource::Chosen);
        assert_eq!(
            (chosen.limit_bytes, chosen.auto_bytes),
            (256 * MIB, 120 * MIB)
        );
        assert_eq!(cache.jellyfin_titles.max_bytes(), 256 * MIB / 15 * 7);

        assert!(cache.choose_list_budget(None), "back to Auto");
        assert_eq!(cache.list_budget().source, ListBudgetSource::Auto);
        assert_eq!(cache.jellyfin_titles.max_bytes(), 56 * MIB);

        let set = CatalogCache::for_memory(Some(16 * GIB), Some(64 * MIB));
        assert!(
            !set.choose_list_budget(Some(256 * MIB)),
            "the variable wins"
        );
        let locked = set.list_budget();
        assert_eq!(locked.source, ListBudgetSource::Environment);
        assert_eq!(
            (locked.limit_bytes, locked.auto_bytes),
            (64 * MIB, 120 * MIB)
        );
    }

    #[test]
    fn clearing_the_lists_empties_them_and_counts_zero() {
        let cache = CatalogCache::for_memory(None, None);
        cache
            .jellyfin_genres
            .put((), 1, Arc::new(std::collections::HashMap::new()));
        assert!(cache.list_budget().used_bytes > 0);
        cache.clear_lists();
        assert_eq!(cache.list_budget().used_bytes, 0);
        assert!(cache.jellyfin_genres.get(&(), 1).is_none());
    }

    #[test]
    fn the_choice_is_saved_in_the_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(saved_list_budget(dir.path()), None);
        save_list_budget(dir.path(), Some(256)).unwrap();
        assert_eq!(saved_list_budget(dir.path()), Some(256 * MIB));
        let cache = CatalogCache::for_data_dir(dir.path(), Some(16 * 1024 * 1024 * 1024), None);
        assert_eq!(cache.list_budget().source, ListBudgetSource::Chosen);
        save_list_budget(dir.path(), None).unwrap();
        assert_eq!(saved_list_budget(dir.path()), None);
        save_list_budget(dir.path(), None).unwrap();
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
