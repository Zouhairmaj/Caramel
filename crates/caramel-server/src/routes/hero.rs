//! Picking the five slides of the home hero carousel.
//!
//! Rule chosen by the owner (7/12/2026), per account:
//! - with a title being watched: 1 « In progress » (last started), 2 « New » (latest addition
//!   not watched), 3 « For you » (well rated, from the user's favourite genre), 4 « For you »
//!   from another favourite genre, 5 « Random » (any title not watched);
//! - with nothing being watched: 1 « New », 2-3-4 « For you » from the 1st, 2nd and 3rd
//!   favourite genres, 5 « Random »;
//! - an account without history gets the best rated titles not watched as « For you ».
//!
//! Never twice the same main genre (first genre of a title). Every random choice comes from a
//! seed made of the day and the account, so the carousel stays the same all day and changes
//! the next day.

use std::collections::{HashMap, HashSet};

use caramel_core::MediaItem;
use chrono::NaiveDate;
use uuid::Uuid;

use crate::dto::HeroResumeDto;

/// Number of slides in the home hero carousel.
pub const HERO_SLIDES: usize = 5;
/// « For you » picks among this many best rated titles of the genre.
const FOR_YOU_POOL: usize = 5;
/// Weight kept by each older title of the history (the last watched title counts 1).
const HISTORY_DECAY: f64 = 0.85;
/// Genres after the first one of a title count this much of its weight.
const SECONDARY_GENRE_WEIGHT: f64 = 0.5;

/// What the carousel is picked from.
pub struct HeroInputs {
    /// Titles being watched, most recently watched first.
    pub watching: Vec<(MediaItem, HeroResumeDto)>,
    /// Latest additions the user has not finished, newest first.
    pub recent: Vec<MediaItem>,
    /// Titles the user has never started, best rated first.
    pub top_rated: Vec<MediaItem>,
    /// Genres of every title above, in stored order (first = main genre).
    pub genres: HashMap<Uuid, Vec<String>>,
    /// The user's genres, favourite first (see [`favourite_genres`]).
    pub taste: Vec<String>,
    /// See [`daily_seed`].
    pub seed: u64,
}

/// The user's genres, favourite first: each title of the history (most recent first) gives
/// its genres a weight that fades with age, the main genre counting double.
pub fn favourite_genres(history: &[Uuid], genres: &HashMap<Uuid, Vec<String>>) -> Vec<String> {
    let mut weights: HashMap<String, (f64, String)> = HashMap::new();
    let mut weight = 1.0;
    for id in history {
        if let Some(list) = genres.get(id) {
            for (n, genre) in list.iter().enumerate() {
                let share = if n == 0 {
                    weight
                } else {
                    weight * SECONDARY_GENRE_WEIGHT
                };
                let entry = weights
                    .entry(genre_key(genre))
                    .or_insert_with(|| (0.0, genre.trim().to_string()));
                entry.0 += share;
            }
        }
        weight *= HISTORY_DECAY;
    }
    let mut ranked: Vec<(String, f64)> = weights.into_iter().map(|(k, (w, _))| (k, w)).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.into_iter().map(|(k, _)| k).collect()
}

/// Same seed all day for one account, another one the next day or for another account.
pub fn daily_seed(user_id: Option<Uuid>, day: NaiveDate) -> u64 {
    // FNV-1a: stable across Rust versions (unlike `DefaultHasher`).
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let user = user_id.unwrap_or_default();
    for byte in user.as_bytes().iter().chain(day.to_string().as_bytes()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// A number from the seed for one slide (splitmix64), so each slide draws independently.
fn draw(seed: u64, slot: usize, len: usize) -> usize {
    let mut z = seed.wrapping_add((slot as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z % len as u64) as usize
}

fn genre_key(genre: &str) -> String {
    genre.trim().to_lowercase()
}

pub fn has_backdrop(item: &MediaItem) -> bool {
    item.backdrop_path
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty())
}

struct Picker<'a> {
    genres: &'a HashMap<Uuid, Vec<String>>,
    seed: u64,
    out: Vec<(MediaItem, Option<HeroResumeDto>)>,
    used_ids: HashSet<Uuid>,
    used_genres: HashSet<String>,
}

impl Picker<'_> {
    fn main_genre(&self, item: &MediaItem) -> Option<String> {
        self.genres
            .get(&item.id)
            .and_then(|list| list.first())
            .map(|g| genre_key(g))
    }

    fn has_genre(&self, item: &MediaItem, key: &str) -> bool {
        self.genres
            .get(&item.id)
            .is_some_and(|list| list.iter().any(|g| genre_key(g) == key))
    }

    /// Has a backdrop, is not on the carousel yet and its main genre is not either.
    fn fits(&self, item: &MediaItem) -> bool {
        has_backdrop(item)
            && !self.used_ids.contains(&item.id)
            && self
                .main_genre(item)
                .is_none_or(|g| !self.used_genres.contains(&g))
    }

    fn push(&mut self, item: MediaItem, resume: Option<HeroResumeDto>) {
        if let Some(genre) = self.main_genre(&item) {
            self.used_genres.insert(genre);
        }
        self.used_ids.insert(item.id);
        self.out.push((item, resume));
    }

    /// One title drawn with the seed among `pool`.
    fn push_drawn(&mut self, pool: Vec<&MediaItem>) -> bool {
        if pool.is_empty() {
            return false;
        }
        let item = pool[draw(self.seed, self.out.len(), pool.len())].clone();
        self.push(item, None);
        true
    }

    fn full(&self) -> bool {
        self.out.len() >= HERO_SLIDES
    }
}

/// The carousel slides, in order. Fewer than five only when the library has too few titles
/// with a backdrop.
pub fn pick_hero_items(input: HeroInputs) -> Vec<(MediaItem, Option<HeroResumeDto>)> {
    let HeroInputs {
        watching,
        recent,
        top_rated,
        genres,
        taste,
        seed,
    } = input;
    let mut p = Picker {
        genres: &genres,
        seed,
        out: Vec::with_capacity(HERO_SLIDES),
        used_ids: HashSet::new(),
        used_genres: HashSet::new(),
    };
    // Titles being watched stay in their own rail; only the last one gets a slide.
    let watching_ids: HashSet<Uuid> = watching.iter().map(|(i, _)| i.id).collect();
    let others: Vec<&MediaItem> = top_rated
        .iter()
        .filter(|i| !watching_ids.contains(&i.id))
        .collect();

    // 1. In progress.
    let in_progress = watching.into_iter().find(|(item, _)| has_backdrop(item));
    let for_you_slots = if in_progress.is_some() { 2 } else { 3 };
    if let Some((item, resume)) = in_progress {
        p.push(item, Some(resume));
    }

    // 2. New.
    if let Some(item) = recent
        .iter()
        .find(|i| !watching_ids.contains(&i.id) && p.fits(i))
    {
        p.push(item.clone(), None);
    }

    // 3-4 (and 2 without anything in progress). For you.
    let mut for_you = 0;
    for genre in &taste {
        if for_you >= for_you_slots {
            break;
        }
        if p.used_genres.contains(genre) {
            continue;
        }
        // Titles whose main genre is this one first, then titles that only have it.
        let mut pool: Vec<&MediaItem> = others
            .iter()
            .copied()
            .filter(|i| p.fits(i) && p.main_genre(i).as_deref() == Some(genre.as_str()))
            .take(FOR_YOU_POOL)
            .collect();
        if pool.is_empty() {
            pool = others
                .iter()
                .copied()
                .filter(|i| p.fits(i) && p.has_genre(i, genre))
                .take(FOR_YOU_POOL)
                .collect();
        }
        if p.push_drawn(pool) {
            p.used_genres.insert(genre.clone());
            for_you += 1;
        }
    }
    // No history (or not enough favourite genres): best rated titles not watched.
    while for_you < for_you_slots {
        let pool: Vec<&MediaItem> = others
            .iter()
            .copied()
            .filter(|i| p.fits(i))
            .take(FOR_YOU_POOL)
            .collect();
        if !p.push_drawn(pool) {
            break;
        }
        for_you += 1;
    }

    // 5. Random: any title not watched.
    if !p.full() {
        let pool: Vec<&MediaItem> = others.iter().copied().filter(|i| p.fits(i)).collect();
        p.push_drawn(pool);
    }

    // A small library can run out of genres: fill the rest without the genre rule.
    for item in recent.iter().chain(others.iter().copied()) {
        if p.full() {
            break;
        }
        if has_backdrop(item) && !p.used_ids.contains(&item.id) && !watching_ids.contains(&item.id)
        {
            p.push(item.clone(), None);
        }
    }
    p.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use caramel_core::MediaKind;
    use chrono::Utc;

    fn item(name: &str, backdrop: bool) -> MediaItem {
        MediaItem {
            id: Uuid::new_v4(),
            library_id: Uuid::nil(),
            parent_id: None,
            kind: MediaKind::Movie,
            title: name.into(),
            sort_title: name.into(),
            original_title: None,
            year: None,
            season_number: None,
            episode_number: None,
            overview: None,
            tagline: None,
            runtime_seconds: None,
            rating: None,
            rating_votes: None,
            tmdb_id: None,
            imdb_id: None,
            poster_path: None,
            backdrop_path: backdrop.then(|| format!("{name}.webp")),
            logo_path: None,
            release_date: None,
            added_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn resume() -> HeroResumeDto {
        HeroResumeDto {
            episode_id: None,
            season_number: None,
            episode_number: None,
            episode_title: None,
            position_seconds: 60,
            duration_seconds: 600,
        }
    }

    fn titles(picked: &[(MediaItem, Option<HeroResumeDto>)]) -> Vec<&str> {
        picked.iter().map(|(i, _)| i.title.as_str()).collect()
    }

    /// A library: `(name, genres)`, best rated first.
    struct Lib {
        items: Vec<MediaItem>,
        genres: HashMap<Uuid, Vec<String>>,
    }

    fn lib(spec: &[(&str, &[&str])]) -> Lib {
        let mut items = Vec::new();
        let mut genres = HashMap::new();
        for (name, list) in spec {
            let it = item(name, true);
            genres.insert(it.id, list.iter().map(|g| g.to_string()).collect());
            items.push(it);
        }
        Lib { items, genres }
    }

    impl Lib {
        fn get(&self, name: &str) -> MediaItem {
            self.items.iter().find(|i| i.title == name).unwrap().clone()
        }
    }

    fn main_genres(lib: &Lib, picked: &[(MediaItem, Option<HeroResumeDto>)]) -> Vec<String> {
        picked
            .iter()
            .filter_map(|(i, _)| lib.genres.get(&i.id).and_then(|g| g.first()).cloned())
            .collect()
    }

    fn sample() -> Lib {
        lib(&[
            ("Watching", &["Thriller"]),
            ("Newest", &["Comedy"]),
            ("Drama1", &["Drama"]),
            ("Drama2", &["Drama", "War"]),
            ("Action1", &["Action"]),
            ("Action2", &["Action", "Drama"]),
            ("Samurai1", &["Samurai"]),
            ("Horror1", &["Horror"]),
            ("Western1", &["Western"]),
            ("Family1", &["Family"]),
        ])
    }

    #[test]
    fn favourite_genres_weigh_recent_titles_and_main_genres_more() {
        let l = lib(&[
            ("a", &["Drama"]),
            ("b", &["Action", "Drama"]),
            ("c", &["Action"]),
            ("d", &["Western"]),
        ]);
        let ids = |names: &[&str]| names.iter().map(|n| l.get(n).id).collect::<Vec<_>>();
        // Last watched first: c, b (Action twice, Drama half once), then a.
        let taste = favourite_genres(&ids(&["c", "b", "a"]), &l.genres);
        assert_eq!(taste, ["action", "drama"]);
        // An old western does not beat a recent drama.
        let taste = favourite_genres(&ids(&["a", "c", "c", "c", "d"]), &l.genres);
        assert_eq!(taste[..2], ["action".to_string(), "drama".to_string()]);
        assert_eq!(taste[2], "western");
        assert!(favourite_genres(&[], &l.genres).is_empty());
    }

    #[test]
    fn with_a_title_in_progress() {
        let l = sample();
        let picked = pick_hero_items(HeroInputs {
            watching: vec![(l.get("Watching"), resume())],
            recent: vec![l.get("Newest"), l.get("Drama1")],
            top_rated: l.items.clone(),
            genres: l.genres.clone(),
            taste: vec!["drama".into(), "action".into(), "samurai".into()],
            seed: 42,
        });
        assert_eq!(picked.len(), 5);
        assert_eq!(titles(&picked)[..2], ["Watching", "Newest"]);
        assert!(picked[0].1.is_some() && picked[1..].iter().all(|(_, r)| r.is_none()));
        let genres = main_genres(&l, &picked);
        assert_eq!(genres[2], "Drama");
        assert_eq!(genres[3], "Action");
        // Never twice the same genre, and the random pick is outside the slides above.
        let unique: HashSet<_> = genres.iter().collect();
        assert_eq!(unique.len(), 5);
    }

    #[test]
    fn without_anything_in_progress_three_favourite_genres() {
        let l = sample();
        let picked = pick_hero_items(HeroInputs {
            watching: vec![],
            recent: vec![l.get("Newest")],
            top_rated: l.items.clone(),
            genres: l.genres.clone(),
            taste: vec!["action".into(), "drama".into(), "samurai".into()],
            seed: 7,
        });
        assert_eq!(titles(&picked)[0], "Newest");
        assert_eq!(
            main_genres(&l, &picked)[1..4],
            ["Action", "Drama", "Samurai"]
        );
        assert_eq!(picked.len(), 5);
    }

    #[test]
    fn account_without_history_gets_best_rated_titles() {
        let l = sample();
        let picked = pick_hero_items(HeroInputs {
            watching: vec![],
            recent: vec![l.get("Newest")],
            top_rated: l.items.clone(),
            genres: l.genres.clone(),
            taste: vec![],
            seed: 1,
        });
        assert_eq!(picked.len(), 5);
        let unique: HashSet<_> = main_genres(&l, &picked).into_iter().collect();
        assert_eq!(unique.len(), 5);
    }

    #[test]
    fn same_seed_same_carousel_other_day_can_differ() {
        let l = sample();
        let run = |seed| {
            let picked = pick_hero_items(HeroInputs {
                watching: vec![],
                recent: vec![],
                top_rated: l.items.clone(),
                genres: l.genres.clone(),
                taste: vec![],
                seed,
            });
            titles(&picked)
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(run(99), run(99));
        let day = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let next = day.succ_opt().unwrap();
        let user = Some(Uuid::new_v4());
        assert_eq!(daily_seed(user, day), daily_seed(user, day));
        assert_ne!(daily_seed(user, day), daily_seed(user, next));
        assert_ne!(daily_seed(user, day), daily_seed(None, day));
        // Over a few days the slides change.
        let days: HashSet<Vec<String>> = (0..10)
            .map(|n| run(daily_seed(user, day + chrono::Days::new(n))))
            .collect();
        assert!(days.len() > 1);
    }

    #[test]
    fn small_library_still_fills_and_skips_missing_backdrops() {
        let mut l = lib(&[("A", &["Drama"]), ("B", &["Drama"]), ("C", &["Drama"])]);
        let no_art = item("NoArt", false);
        l.genres.insert(no_art.id, vec!["Comedy".into()]);
        l.items.push(no_art);
        let picked = pick_hero_items(HeroInputs {
            watching: vec![(item("WatchNoArt", false), resume())],
            recent: vec![],
            top_rated: l.items.clone(),
            genres: l.genres.clone(),
            taste: vec!["drama".into()],
            seed: 3,
        });
        let mut got = titles(&picked);
        got.sort();
        assert_eq!(got, ["A", "B", "C"]);
    }

    #[test]
    fn for_you_prefers_titles_whose_main_genre_is_the_favourite() {
        // Action2 is better rated but its main genre is Action.
        let l = lib(&[("Action2", &["Action", "Drama"]), ("Drama1", &["Drama"])]);
        for seed in 0..20 {
            let picked = pick_hero_items(HeroInputs {
                watching: vec![],
                recent: vec![],
                top_rated: l.items.clone(),
                genres: l.genres.clone(),
                taste: vec!["drama".into()],
                seed,
            });
            assert_eq!(titles(&picked)[0], "Drama1");
        }
    }

    #[test]
    fn titles_being_watched_are_not_suggested_again() {
        let l = sample();
        let w2 = l.get("Drama1");
        let picked = pick_hero_items(HeroInputs {
            watching: vec![(l.get("Watching"), resume()), (w2.clone(), resume())],
            recent: vec![],
            top_rated: l.items.clone(),
            genres: l.genres.clone(),
            taste: vec!["drama".into()],
            seed: 5,
        });
        assert!(picked.iter().all(|(i, _)| i.id != w2.id));
        assert_eq!(titles(&picked)[0], "Watching");
    }
}
