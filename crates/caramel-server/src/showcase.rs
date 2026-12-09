//! Poster wall of the first-run welcome screen (`CAR-150`).
//!
//! 30 posters: 6 titles chosen by the Caramel team plus the 24 most popular movies of the
//! current year on TMDB. For each title the best-rated official English poster is used, so
//! the title is written on it. The server makes the TMDB calls (the browser never talks to
//! TMDB) and keeps the result under `<data_dir>/cache/showcase/` for a week.
//!
//! Without a TMDB key or without Internet the list is empty and the web app shows cards in
//! Caramel colours instead. Once the first account exists nothing is fetched any more: the
//! welcome screen is only shown before that.

use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

use caramel_metadata::{TmdbClient, TmdbConfig};
use chrono::{Datelike, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::task::JoinSet;
use tracing::{info, warn};

use crate::metadata::{load_tmdb_api_key, redact_secrets};

/// Titles always on the wall: `(is_tv, tmdb_id, title)`. Their posters go in the slots that
/// are visible first.
pub const FIXED_TITLES: [(bool, i64, &str); 6] = [
    (false, 438_631, "Dune"),
    (false, 335_984, "Blade Runner 2049"),
    (false, 1_233_413, "Sinners"),
    (false, 1_368_337, "The Odyssey"),
    (true, 270_476, "Widow's Bay"),
    (true, 220_102, "Spider-Noir"),
];

/// Movies of the current year added to the fixed titles (30 posters in all).
pub const YEAR_TITLES: usize = 24;
/// TMDB poster size: shown 190 px wide, so 500 px covers 2× screens.
const POSTER_SIZE: &str = "w500";
/// How long a fetched wall is kept.
const CACHE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// Pause after a failed fetch (no Internet, TMDB down) before trying again.
const RETRY_AFTER: Duration = Duration::from_secs(15 * 60);
/// Upper bound on one whole fetch, so the welcome screen never waits long.
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
/// Fewer posters than this: the fetch counts as failed (retried after [`RETRY_AFTER`]).
const MIN_CACHED_POSTERS: usize = 12;
/// Poster language: official posters with the English title on them.
const POSTER_LANGUAGE: &str = "en";

/// One poster of the wall, as stored in the cache and sent to the web app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallPoster {
    pub title: String,
    /// Image file name in the cache folder (`movie-438631.jpg`).
    pub file: String,
    /// One of [`FIXED_TITLES`].
    pub fixed: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedWall {
    /// Unix time of the fetch, in seconds.
    fetched_at: i64,
    year: i32,
    posters: Vec<WallPoster>,
}

/// Fetches and caches the wall; one fetch at a time.
pub struct Showcase {
    tmdb_base_url: String,
    tmdb_image_base_url: String,
    refresh: Mutex<()>,
    last_failure: StdMutex<Option<Instant>>,
}

impl Default for Showcase {
    fn default() -> Self {
        Self::new(
            caramel_metadata::DEFAULT_TMDB_BASE_URL,
            caramel_metadata::DEFAULT_TMDB_IMAGE_BASE_URL,
        )
    }
}

impl Showcase {
    /// Use other TMDB endpoints (tests).
    #[must_use]
    pub fn new(base_url: &str, image_base_url: &str) -> Self {
        Self {
            tmdb_base_url: base_url.to_owned(),
            tmdb_image_base_url: image_base_url.to_owned(),
            refresh: Mutex::new(()),
            last_failure: StdMutex::new(None),
        }
    }

    /// Folder of the cached wall: `<data_dir>/cache/showcase`.
    #[must_use]
    pub fn dir(data_dir: &Path) -> PathBuf {
        data_dir.join("cache").join("showcase")
    }

    /// The wall to show. `may_fetch`: TMDB may be called when the cache is missing or old
    /// (only before the first account exists). Never fails: an empty list means "no posters".
    pub async fn wall(&self, data_dir: &Path, may_fetch: bool) -> Vec<WallPoster> {
        let dir = Self::dir(data_dir);
        let year = Utc::now().year();
        let cached = read_cache(&dir).await;
        if cached.as_ref().is_some_and(|c| is_fresh(c, year)) || !may_fetch {
            return cached.map(|c| c.posters).unwrap_or_default();
        }
        let Some(api_key) = load_tmdb_api_key(data_dir) else {
            return cached.map(|c| c.posters).unwrap_or_default();
        };

        // One fetch at a time: a second request waits, then reads what the first one wrote.
        let _guard = self.refresh.lock().await;
        if let Some(fresh) = read_cache(&dir).await.filter(|c| is_fresh(c, year)) {
            return fresh.posters;
        }
        let recently_failed = self
            .last_failure
            .lock()
            .ok()
            .and_then(|f| *f)
            .is_some_and(|at| at.elapsed() < RETRY_AFTER);
        if recently_failed {
            return cached.map(|c| c.posters).unwrap_or_default();
        }

        let fetched =
            tokio::time::timeout(FETCH_TIMEOUT, self.fetch(&api_key, data_dir, &dir, year)).await;
        match fetched {
            Ok(Ok(posters)) if !posters.is_empty() => {
                info!(
                    count = posters.len(),
                    "welcome poster wall fetched from TMDB"
                );
                posters
            }
            other => {
                match other {
                    Ok(Err(err)) => warn!(
                        error = %redact_secrets(&err.to_string()),
                        "welcome poster wall: TMDB fetch failed"
                    ),
                    Err(_) => warn!("welcome poster wall: TMDB fetch timed out"),
                    Ok(Ok(_)) => warn!("welcome poster wall: TMDB returned no poster"),
                }
                if let Ok(mut failure) = self.last_failure.lock() {
                    *failure = Some(Instant::now());
                }
                cached.map(|c| c.posters).unwrap_or_default()
            }
        }
    }

    async fn fetch(
        &self,
        api_key: &str,
        data_dir: &Path,
        dir: &Path,
        year: i32,
    ) -> caramel_core::CaramelResult<Vec<WallPoster>> {
        let client = TmdbClient::new(
            TmdbConfig::new(api_key)
                .with_base_url(self.tmdb_base_url.clone())
                .with_image_base_url(self.tmdb_image_base_url.clone())
                // Re-read before each call: a wall being collected stops when TMDB is turned off.
                .with_off_switch(data_dir.join(crate::metadata::TMDB_DISABLED_FILENAME)),
        )?;

        // The year's most popular movies, the fixed titles left out. Two pages are plenty:
        // a few titles may lack an English poster.
        let mut candidates: Vec<(bool, i64, String)> = Vec::new();
        for page in 1..=2u32 {
            for movie in client.discover_popular_movies(year, page).await? {
                let is_fixed = FIXED_TITLES
                    .iter()
                    .any(|(tv, id, _)| !tv && *id == movie.id);
                let seen = candidates.iter().any(|(_, id, _)| *id == movie.id);
                if !is_fixed && !seen && movie.poster_path.is_some() {
                    candidates.push((false, movie.id, movie.title));
                }
            }
        }

        tokio::fs::create_dir_all(dir).await?;

        // Fixed titles first, then the year's titles in popularity order. Lookups run
        // together (the client still spaces requests out).
        let mut wanted: Vec<(bool, i64, String, bool)> = FIXED_TITLES
            .iter()
            .map(|(tv, id, title)| (*tv, *id, (*title).to_owned(), true))
            .collect();
        // A few spare titles in case some lack an English poster, not the whole list.
        wanted.extend(
            candidates
                .into_iter()
                .take(YEAR_TITLES + 6)
                .map(|(tv, id, t)| (tv, id, t, false)),
        );

        let mut jobs = JoinSet::new();
        for (index, (tv, id, title, fixed)) in wanted.into_iter().enumerate() {
            let client = client.clone();
            let dir = dir.to_path_buf();
            jobs.spawn(async move {
                let poster = fetch_poster(&client, &dir, tv, id).await;
                (index, poster.map(|file| WallPoster { title, file, fixed }))
            });
        }
        let mut found: Vec<(usize, WallPoster)> = Vec::new();
        while let Some(joined) = jobs.join_next().await {
            if let Ok((index, Some(poster))) = joined {
                found.push((index, poster));
            }
        }
        found.sort_by_key(|(index, _)| *index);

        let mut year_count = 0usize;
        let posters: Vec<WallPoster> = found
            .into_iter()
            .map(|(_, p)| p)
            .filter(|p| {
                if p.fixed {
                    return true;
                }
                year_count += 1;
                year_count <= YEAR_TITLES
            })
            .collect();

        // A wall with many holes (flaky link) is not kept for a week: retried later.
        if posters.len() < MIN_CACHED_POSTERS {
            return Err(caramel_core::CaramelError::Internal(format!(
                "only {} posters downloaded",
                posters.len()
            )));
        }
        let cache = CachedWall {
            fetched_at: Utc::now().timestamp(),
            year,
            posters: posters.clone(),
        };
        write_cache(dir, &cache).await;
        remove_unused_images(dir, &posters).await;
        Ok(posters)
    }
}

/// Best English poster of one title, saved as `<movie|tv>-<id>.jpg`. `None` when the title
/// has no English poster or the download fails.
async fn fetch_poster(client: &TmdbClient, dir: &Path, tv: bool, id: i64) -> Option<String> {
    let file = poster_file_name(tv, id);
    let path = dir.join(&file);
    let poster_path = match client
        .best_poster_in_language(id, tv, POSTER_LANGUAGE)
        .await
    {
        Ok(Some(p)) => p,
        Ok(None) => return None,
        Err(err) => {
            warn!(tmdb_id = id, error = %redact_secrets(&err.to_string()), "poster lookup failed");
            return None;
        }
    };
    match client.download_image(&poster_path, POSTER_SIZE).await {
        Ok(bytes) if !bytes.is_empty() => {
            if let Err(err) = tokio::fs::write(&path, &bytes).await {
                warn!(error = %err, "failed to save welcome poster");
                return None;
            }
            Some(file)
        }
        Ok(_) => None,
        Err(err) => {
            warn!(tmdb_id = id, error = %redact_secrets(&err.to_string()), "poster download failed");
            None
        }
    }
}

fn poster_file_name(tv: bool, id: i64) -> String {
    format!("{}-{id}.jpg", if tv { "tv" } else { "movie" })
}

/// `movie-123.jpg` or `tv-123.jpg`, nothing else (no path, no other extension).
#[must_use]
pub fn is_valid_poster_file(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".jpg") else {
        return false;
    };
    let digits = stem
        .strip_prefix("movie-")
        .or_else(|| stem.strip_prefix("tv-"));
    digits.is_some_and(|d| !d.is_empty() && d.len() <= 12 && d.bytes().all(|b| b.is_ascii_digit()))
}

fn is_fresh(cache: &CachedWall, year: i32) -> bool {
    let age = Utc::now().timestamp() - cache.fetched_at;
    cache.year == year
        && !cache.posters.is_empty()
        && (0..i64::try_from(CACHE_TTL.as_secs()).unwrap_or(i64::MAX)).contains(&age)
}

async fn read_cache(dir: &Path) -> Option<CachedWall> {
    let raw = tokio::fs::read(dir.join("wall.json")).await.ok()?;
    let mut cache: CachedWall = serde_json::from_slice(&raw).ok()?;
    // A poster whose image went missing is left out rather than shown broken.
    let mut kept = Vec::with_capacity(cache.posters.len());
    for poster in cache.posters {
        if is_valid_poster_file(&poster.file)
            && tokio::fs::try_exists(dir.join(&poster.file))
                .await
                .unwrap_or(false)
        {
            kept.push(poster);
        }
    }
    cache.posters = kept;
    Some(cache)
}

async fn write_cache(dir: &Path, cache: &CachedWall) {
    let Ok(json) = serde_json::to_vec(cache) else {
        return;
    };
    let tmp = dir.join("wall.json.tmp");
    if tokio::fs::write(&tmp, json).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, dir.join("wall.json")).await;
    }
}

/// Delete poster images no longer on the wall (last year's movies).
async fn remove_unused_images(dir: &Path, posters: &[WallPoster]) {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_valid_poster_file(&name) && !posters.iter().any(|p| p.file == name) {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poster_file_names_are_strict() {
        assert!(is_valid_poster_file("movie-438631.jpg"));
        assert!(is_valid_poster_file("tv-220102.jpg"));
        assert!(!is_valid_poster_file("movie-.jpg"));
        assert!(!is_valid_poster_file("movie-1.png"));
        assert!(!is_valid_poster_file("../movie-1.jpg"));
        assert!(!is_valid_poster_file("movie-1/2.jpg"));
        assert!(!is_valid_poster_file("wall.json"));
        assert_eq!(poster_file_name(true, 7), "tv-7.jpg");
    }

    #[test]
    fn freshness_needs_same_year_and_recent_fetch() {
        let poster = WallPoster {
            title: "Dune".into(),
            file: "movie-1.jpg".into(),
            fixed: true,
        };
        let now = Utc::now().timestamp();
        let wall = |fetched_at, year| CachedWall {
            fetched_at,
            year,
            posters: vec![poster.clone()],
        };
        assert!(is_fresh(&wall(now - 60, 2026), 2026));
        assert!(!is_fresh(&wall(now - 60, 2025), 2026));
        assert!(!is_fresh(&wall(now - 8 * 24 * 3600, 2026), 2026));
    }
}
