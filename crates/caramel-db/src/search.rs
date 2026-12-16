//! Full-text search of the catalog: what people type, read the way they mean it (CAR-348).
//!
//! The words typed are first looked up as they are, each one as a prefix. Only when that
//! finds nothing does the search try again, in this order:
//!
//! 1. a year among other words ("dune 2021") is used as the release year instead of a word;
//! 2. a word missing from the index is corrected from the words of the titles: a typo
//!    ("dnue" → "dune") or a word typed without its hyphen ("spiderman" → "spider man").
//!
//! Nothing is kept in memory between searches: the words of the titles are read from the
//! index itself (`media_items_fts_vocab`, migration 0022), and only on the fallback path.

use std::collections::HashSet;

use caramel_core::{CaramelResult, MediaItem, MediaKind};
use uuid::Uuid;

use crate::Database;
use crate::repo::{map_sqlx_err, row_to_media_item};

/// Every kind of item, for the searches that are not limited to some kinds.
const ALL_KINDS: &[MediaKind] = &[
    MediaKind::Movie,
    MediaKind::Series,
    MediaKind::Season,
    MediaKind::Episode,
];

/// Rank, by the column a word is found in: title 10, original title 8, other titles 6,
/// names of cast and crew 4, tagline and genres 2, summary 1. The first weight is the
/// unindexed `media_item_id`; the others follow the columns of migration 0023.
const RANK: &str = "bm25(media_items_fts, 0.0, 10.0, 8.0, 1.0, 2.0, 4.0, 2.0, 6.0)";

/// Columns searched when only one or two letters are typed: a summary holds so many words
/// starting with "d" that searching it is slow and its matches are noise. Other titles
/// are left out too: with them one letter took 92 ms instead of 64 in 80 000 titles.
const TITLE_COLUMNS: &str = "{title original_title}";

/// Columns whose words a typo is corrected to: titles and names, not the summaries.
const CORRECTION_COLUMNS: &str = "('title', 'original_title', 'alt_titles', 'people', 'genres')";

/// The same columns, as an FTS5 column filter: a corrected word is looked for only where
/// it was found, so a title word is not matched in a summary.
const CORRECTION_FILTER: &str = "{title original_title alt_titles people genres}";

/// Shortest word a typo is corrected to. Three-letter words ("due", "man", "war") are so
/// many, in every language of the other titles, that one letter away from almost anything
/// typed is one of them: "dnue" found "due", the Italian title of Rush Hour (CAR-370).
const MIN_CORRECTION_CHARS: usize = 4;

/// Words that join two names in a title ("Fast & Furious", "Pirates and Kings"): the `&`
/// is not a word for the index, so these are dropped from the query when other words remain.
const CONNECTORS: &[&str] = &["and", "et", "und"];

/// Roman numerals of sequels, 2 to 20 ("Rocky II" for "rocky 2").
const ROMAN: [&str; 19] = [
    "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv", "xv",
    "xvi", "xvii", "xviii", "xix", "xx",
];

/// Most index words read for one start of word, so a huge library cannot make one
/// search slow.
const MAX_CANDIDATE_WORDS: i64 = 20_000;

/// Other titles kept for one film or series.
const MAX_ALT_TITLES: usize = 20;

/// Corrections kept for one word, best first.
const MAX_CORRECTIONS: usize = 3;

/// Longest word tried as two joined words ("spiderman").
const MAX_JOINED_WORD_CHARS: usize = 24;

/// The words typed, cleaned up.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Typed {
    /// Lowercase words without accents, in the order typed, connectors removed.
    words: Vec<String>,
    /// Index in `words` of a release year typed among other words.
    year_at: Option<usize>,
}

impl Typed {
    fn parse(raw: &str) -> Option<Self> {
        let mut words: Vec<String> = raw
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|word| !word.is_empty())
            .map(|word| fold(&word.to_lowercase()))
            .collect();
        if words.iter().any(|w| !CONNECTORS.contains(&w.as_str())) {
            words.retain(|w| !CONNECTORS.contains(&w.as_str()));
        }
        if words.is_empty() {
            return None;
        }
        let year_at = if words.len() > 1 {
            words.iter().rposition(|w| year_of(w).is_some())
        } else {
            None
        };
        Some(Self { words, year_at })
    }

    fn year(&self) -> Option<i64> {
        self.year_at.and_then(|i| year_of(&self.words[i]))
    }

    /// One or two letters in all: only the titles are searched.
    fn is_short(&self) -> bool {
        self.words.len() == 1 && self.words[0].chars().count() <= 2
    }
}

/// One way to read the words typed: an FTS5 expression and, maybe, a release year.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    matcher: String,
    year: Option<i64>,
}

/// The year a word stands for, when it looks like one.
fn year_of(word: &str) -> Option<i64> {
    if word.len() != 4 || !word.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    word.parse::<i64>()
        .ok()
        .filter(|year| (1880..=2100).contains(year))
}

/// The same word without the accents of Latin letters, as the index stores it
/// (`remove_diacritics 2`). Other letters are kept as they are.
fn fold(word: &str) -> String {
    word.chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ğ' => 'g',
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => 'i',
            'ł' | 'ľ' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ř' => 'r',
            'ś' | 'š' | 'ş' => 's',
            'ť' | 'ţ' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            other => other,
        })
        .collect()
}

/// The FTS5 expression of one word as typed: a prefix, and its other spelling for a
/// sequel number ("2" and "ii").
fn word_expr(word: &str) -> String {
    let other = word
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(2))
        .and_then(|i| ROMAN.get(i))
        .map(|roman| (*roman).to_owned())
        .or_else(|| {
            ROMAN
                .iter()
                .position(|roman| *roman == word)
                .map(|i| (i + 2).to_string())
        });
    match other {
        Some(other) => format!("(\"{word}\"* OR \"{other}\")"),
        None => format!("\"{word}\"*"),
    }
}

/// Join word expressions, limited to the titles for a short query.
fn matcher(parts: &[String], short: bool) -> String {
    let joined = parts.join(" AND ");
    if short {
        format!("{TITLE_COLUMNS} : {joined}")
    } else {
        joined
    }
}

/// Edit distance counting a swap of two neighbouring letters as one edit
/// (optimal string alignment), or `None` once it is sure to be above `max`.
fn edit_distance(a: &[char], b: &[char], max: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max {
        return None;
    }
    let width = b.len() + 1;
    let mut before: Vec<usize> = vec![0; width];
    let mut previous: Vec<usize> = (0..width).collect();
    let mut current: Vec<usize> = vec![0; width];
    for i in 1..=a.len() {
        current[0] = i;
        let mut row_min = current[0];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (previous[j] + 1)
                .min(current[j - 1] + 1)
                .min(previous[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            current[j] = best;
            row_min = row_min.min(best);
        }
        if row_min > max {
            return None;
        }
        std::mem::swap(&mut before, &mut previous);
        std::mem::swap(&mut previous, &mut current);
    }
    Some(previous[b.len()]).filter(|d| *d <= max)
}

/// How far a title word is from a typed word: the whole word, or its start when the
/// typed word may be unfinished ("intersetl" for "interstellar"). `None` when too far.
fn distance_to(typed: &[char], term: &str, max: usize) -> Option<(usize, usize)> {
    let term: Vec<char> = term.chars().collect();
    let whole = edit_distance(typed, &term, max);
    let start = (typed.len() >= 4 && term.len() > typed.len())
        .then(|| edit_distance(typed, &term[..typed.len()], max))
        .flatten();
    let best = match (whole, start) {
        (Some(w), Some(s)) => w.min(s),
        (Some(w), None) => w,
        (None, Some(s)) => s,
        (None, None) => return None,
    };
    Some((best, term.len().abs_diff(typed.len())))
}

/// End of the range of index words that start with `prefix`.
fn prefix_end(prefix: &str) -> String {
    format!("{prefix}\u{10FFFF}")
}

impl Database {
    /// Full-text search across titles, original titles, summaries and taglines of every
    /// kind of item, best match first.
    pub async fn search_media_fts(&self, query: &str, limit: u32) -> CaramelResult<Vec<MediaItem>> {
        self.search_media_fts_filtered(query, ALL_KINDS, None, 0, Some(limit))
            .await
    }

    /// Full-text search restricted to some item kinds and, optionally, one library.
    ///
    /// The kind and library filters apply before `LIMIT`, so relevant rows of the
    /// requested kinds are never crowded out by better-ranked rows of other kinds.
    /// Rows are ranked best first; `offset` skips that many, and `limit` (`None` = all)
    /// caps what is read, so a page costs one page of rows in memory.
    pub async fn search_media_fts_filtered(
        &self,
        query: &str,
        kinds: &[MediaKind],
        library_id: Option<Uuid>,
        offset: u32,
        limit: Option<u32>,
    ) -> CaramelResult<Vec<MediaItem>> {
        let Some(typed) = Typed::parse(query) else {
            return Ok(Vec::new());
        };
        if kinds.is_empty() || limit == Some(0) {
            return Ok(Vec::new());
        }
        for stage in 0..3 {
            let Some(plan) = self.plan(&typed, stage).await? else {
                continue;
            };
            let found = self
                .fetch_plan(&plan, kinds, library_id, offset, limit)
                .await?;
            // An empty later page of a reading that does match is the end of the list,
            // not a reason to read the words another way.
            if !found.is_empty()
                || (offset > 0 && self.plan_matches(&plan, kinds, library_id).await?)
            {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    /// Exact number of rows [`Self::search_media_fts_filtered`] can return for the same
    /// query, kinds and library, without reading them.
    pub async fn count_media_fts_filtered(
        &self,
        query: &str,
        kinds: &[MediaKind],
        library_id: Option<Uuid>,
    ) -> CaramelResult<u64> {
        let Some(typed) = Typed::parse(query) else {
            return Ok(0);
        };
        if kinds.is_empty() {
            return Ok(0);
        }
        for stage in 0..3 {
            let Some(plan) = self.plan(&typed, stage).await? else {
                continue;
            };
            let count = self.count_plan(&plan, kinds, library_id).await?;
            if count > 0 {
                return Ok(count);
            }
        }
        Ok(0)
    }

    /// Save the other titles of a film or series (other countries and languages, from
    /// TMDB) for search, and remember they were looked up, even when there are none.
    /// Blank and repeated titles are dropped, and at most 20 are kept (`MAX_ALT_TITLES`).
    pub async fn set_alt_titles(
        &self,
        media_item_id: Uuid,
        titles: &[String],
    ) -> CaramelResult<()> {
        let mut seen = HashSet::new();
        let kept: Vec<&str> = titles
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty() && seen.insert(t.to_lowercase()))
            .take(MAX_ALT_TITLES)
            .collect();
        let joined = (!kept.is_empty()).then(|| kept.join("\n"));
        sqlx::query("UPDATE media_items SET alt_titles = ?2, alt_titles_synced = 1 WHERE id = ?1")
            .bind(media_item_id.to_string())
            .bind(joined)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Movies and series of `library` matched on TMDB whose other titles were never looked
    /// up (added before 0.5.0-beta.8).
    pub async fn list_titles_without_alt_titles(
        &self,
        library_id: Uuid,
    ) -> CaramelResult<Vec<Uuid>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM media_items
             WHERE library_id = ?1 AND kind IN ('movie', 'series') AND tmdb_id IS NOT NULL
               AND alt_titles_synced = 0",
        )
        .bind(library_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        ids.iter()
            .map(|raw| {
                Uuid::parse_str(raw).map_err(|err| {
                    caramel_core::CaramelError::Database(format!("invalid media item id: {err}"))
                })
            })
            .collect()
    }

    /// The reading of `typed` tried at `stage`, or `None` when that stage has nothing new.
    async fn plan(&self, typed: &Typed, stage: u8) -> CaramelResult<Option<Plan>> {
        let short = typed.is_short();
        match stage {
            0 => {
                let parts: Vec<String> = typed.words.iter().map(|w| word_expr(w)).collect();
                Ok(Some(Plan {
                    matcher: matcher(&parts, short),
                    year: None,
                }))
            }
            1 => Ok(typed.year().map(|year| {
                let parts: Vec<String> = typed
                    .words
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| Some(*i) != typed.year_at)
                    .map(|(_, w)| word_expr(w))
                    .collect();
                Plan {
                    matcher: matcher(&parts, false),
                    year: Some(year),
                }
            })),
            _ => self.corrected_plan(typed).await,
        }
    }

    /// Words missing from the index replaced by the title words they most look like.
    /// `None` when every word is in the index, or one has no correction.
    async fn corrected_plan(&self, typed: &Typed) -> CaramelResult<Option<Plan>> {
        if typed.is_short() {
            return Ok(None);
        }
        let mut parts = Vec::with_capacity(typed.words.len());
        let mut corrected = false;
        for (i, word) in typed.words.iter().enumerate() {
            if Some(i) == typed.year_at {
                continue;
            }
            if self.index_has_prefix(word).await? {
                parts.push(word_expr(word));
                continue;
            }
            let mut options = self.joined_word_splits(word).await?;
            // A correction is a whole word of the index, not the start of one: `"due"*`
            // would also find "duel".
            options.extend(
                self.typo_corrections(word)
                    .await?
                    .into_iter()
                    .map(|term| format!("\"{term}\"")),
            );
            if options.is_empty() {
                return Ok(None);
            }
            corrected = true;
            parts.push(format!("{CORRECTION_FILTER} : ({})", options.join(" OR ")));
        }
        if !corrected {
            return Ok(None);
        }
        Ok(Some(Plan {
            matcher: matcher(&parts, false),
            year: typed.year(),
        }))
    }

    /// Whether some word of the index, in any column, starts with `prefix`.
    async fn index_has_prefix(&self, prefix: &str) -> CaramelResult<bool> {
        let found: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM media_items_fts_vocab WHERE term >= ?1 AND term < ?2 LIMIT 1",
        )
        .bind(prefix)
        .bind(prefix_end(prefix))
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(found.is_some())
    }

    /// Whether some title word is `term` exactly (`exact`) or starts with it.
    async fn titles_have(&self, term: &str, exact: bool) -> CaramelResult<bool> {
        let end = if exact {
            format!("{term}\0")
        } else {
            prefix_end(term)
        };
        let found: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT 1 FROM media_items_fts_vocab
                 WHERE term >= ?1 AND term < ?2 AND col IN {CORRECTION_COLUMNS} LIMIT 1"
        )))
        .bind(term)
        .bind(end)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(found.is_some())
    }

    /// Two title words that `word` joins ("spiderman" → `"spider man"*`), as phrases.
    async fn joined_word_splits(&self, word: &str) -> CaramelResult<Vec<String>> {
        let chars: Vec<char> = word.chars().collect();
        if chars.len() < 5 || chars.len() > MAX_JOINED_WORD_CHARS {
            return Ok(Vec::new());
        }
        let mut phrases = Vec::new();
        for cut in 2..=chars.len() - 2 {
            let left: String = chars[..cut].iter().collect();
            let right: String = chars[cut..].iter().collect();
            if self.titles_have(&left, true).await? && self.titles_have(&right, false).await? {
                phrases.push(format!("\"{left} {right}\"*"));
            }
        }
        Ok(phrases)
    }

    /// Title words a typo of `word` may stand for, best first. Only title words starting
    /// like the word typed are compared: the same two first letters, the two swapped, or
    /// the first and third (an extra second letter). That covers a wrong, missing or extra
    /// letter from the third on and two swapped letters anywhere, and reads about 1/400 of
    /// the index instead of 1/20 for one first letter (25 ms in 80 000 titles).
    async fn typo_corrections(&self, word: &str) -> CaramelResult<Vec<String>> {
        let typed: Vec<char> = word.chars().collect();
        if typed.len() < 3 {
            return Ok(Vec::new());
        }
        let max = if typed.len() >= 8 { 2 } else { 1 };
        let mut starts: Vec<String> = Vec::with_capacity(3);
        for pair in [
            [typed[0], typed[1]],
            [typed[1], typed[0]],
            [typed[0], typed[2]],
        ] {
            let start: String = pair.iter().collect();
            if !starts.contains(&start) {
                starts.push(start);
            }
        }
        let mut seen = HashSet::new();
        let mut scored: Vec<((usize, usize), String)> = Vec::new();
        for start in starts {
            let terms: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT term FROM media_items_fts_vocab
                     WHERE term >= ?1 AND term < ?2 AND col IN {CORRECTION_COLUMNS}
                     LIMIT ?3"
            )))
            .bind(&start)
            .bind(prefix_end(&start))
            .bind(MAX_CANDIDATE_WORDS)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
            for term in terms {
                if !seen.insert(term.clone()) {
                    continue;
                }
                if term.chars().count() < MIN_CORRECTION_CHARS {
                    continue;
                }
                if let Some(score) = distance_to(&typed, &term, max) {
                    scored.push((score, term));
                }
            }
        }
        scored.sort();
        // Only the closest words: "interstelar" is one letter from "interstellar", so a
        // word two letters away is not offered beside it.
        let best = scored.first().map(|(score, _)| score.0);
        Ok(scored
            .into_iter()
            .take_while(|(score, _)| Some(score.0) == best)
            .take(MAX_CORRECTIONS)
            .map(|(_, term)| term)
            .collect())
    }

    async fn fetch_plan(
        &self,
        plan: &Plan,
        kinds: &[MediaKind],
        library_id: Option<Uuid>,
        offset: u32,
        limit: Option<u32>,
    ) -> CaramelResult<Vec<MediaItem>> {
        let placeholders = kind_placeholders(kinds.len(), 6);
        let sql = format!(
            r#"
            SELECT
                m.id, m.library_id, m.parent_id, m.kind, m.title, m.sort_title, m.original_title,
                m.year, m.season_number, m.episode_number, m.overview, m.tagline, m.runtime_seconds,
                m.rating, m.rating_votes, m.tmdb_id, m.imdb_id, m.poster_path, m.backdrop_path, m.logo_path, m.release_date, m.added_at, m.updated_at
            FROM media_items_fts
            JOIN media_items m ON m.id = media_items_fts.media_item_id
            WHERE media_items_fts MATCH ?1
              AND (?2 IS NULL OR m.library_id = ?2)
              AND (?3 IS NULL OR m.year = ?3)
              AND m.kind IN ({placeholders})
            ORDER BY {RANK} ASC, m.id ASC
            LIMIT ?4 OFFSET ?5
            "#
        );
        // Only generated `?N` placeholders and constants are interpolated; every value is
        // bound. SQLite reads a negative LIMIT as "no limit".
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(&plan.matcher)
            .bind(library_id.map(|id| id.to_string()))
            .bind(plan.year)
            .bind(limit.map_or(-1, i64::from))
            .bind(i64::from(offset));
        for kind in kinds {
            query = query.bind(kind.as_str());
        }
        let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
        rows.iter().map(row_to_media_item).collect()
    }

    async fn count_plan(
        &self,
        plan: &Plan,
        kinds: &[MediaKind],
        library_id: Option<Uuid>,
    ) -> CaramelResult<u64> {
        let placeholders = kind_placeholders(kinds.len(), 4);
        let sql = format!(
            r#"
            SELECT COUNT(*)
            FROM media_items_fts
            JOIN media_items m ON m.id = media_items_fts.media_item_id
            WHERE media_items_fts MATCH ?1
              AND (?2 IS NULL OR m.library_id = ?2)
              AND (?3 IS NULL OR m.year = ?3)
              AND m.kind IN ({placeholders})
            "#
        );
        let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql))
            .bind(&plan.matcher)
            .bind(library_id.map(|id| id.to_string()))
            .bind(plan.year);
        for kind in kinds {
            query = query.bind(kind.as_str());
        }
        let count = query.fetch_one(&self.pool).await.map_err(map_sqlx_err)?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    async fn plan_matches(
        &self,
        plan: &Plan,
        kinds: &[MediaKind],
        library_id: Option<Uuid>,
    ) -> CaramelResult<bool> {
        let found = self.fetch_plan(plan, kinds, library_id, 0, Some(1)).await?;
        Ok(!found.is_empty())
    }
}

/// `?first, ?first+1, …` for `count` bound kinds.
fn kind_placeholders(count: usize, first: usize) -> String {
    (0..count)
        .map(|i| format!("?{}", i + first))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Build again the search row of one title from its texts, credits, genres and other
/// titles, inside the transaction that changed them (the triggers of migration 0023 only
/// see changes to `media_items`).
pub(crate) async fn reindex_search_row(
    conn: &mut sqlx::SqliteConnection,
    media_item_id: Uuid,
) -> CaramelResult<()> {
    let id = media_item_id.to_string();
    sqlx::query(
        "DELETE FROM media_items_fts
         WHERE rowid = (SELECT fts_rowid FROM media_items_fts_map WHERE media_item_id = ?1)",
    )
    .bind(&id)
    .execute(&mut *conn)
    .await
    .map_err(map_sqlx_err)?;
    sqlx::query("DELETE FROM media_items_fts_map WHERE media_item_id = ?1")
        .bind(&id)
        .execute(&mut *conn)
        .await
        .map_err(map_sqlx_err)?;
    let inserted = sqlx::query(
        "INSERT INTO media_items_fts(media_item_id, title, original_title, overview, tagline, people, genres, alt_titles)
         SELECT m.id, m.title, m.original_title, m.overview, m.tagline,
                (SELECT group_concat(c.person_name, ' ') FROM media_credits c WHERE c.media_item_id = m.id),
                (SELECT group_concat(g.name, ' ') FROM media_genres g WHERE g.media_item_id = m.id),
                m.alt_titles
         FROM media_items m WHERE m.id = ?1",
    )
    .bind(&id)
    .execute(&mut *conn)
    .await
    .map_err(map_sqlx_err)?;
    if inserted.rows_affected() > 0 {
        sqlx::query(
            "INSERT INTO media_items_fts_map(media_item_id, fts_rowid) VALUES (?1, last_insert_rowid())",
        )
        .bind(&id)
        .execute(&mut *conn)
        .await
        .map_err(map_sqlx_err)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn parse_drops_connectors_and_finds_the_year() {
        let typed = Typed::parse("Fast & Furious and Dune 2021").expect("words");
        assert_eq!(typed.words, ["fast", "furious", "dune", "2021"]);
        assert_eq!(typed.year(), Some(2021));
        assert_eq!(Typed::parse("2001").expect("words").year(), None);
        assert_eq!(Typed::parse("and").expect("words").words, ["and"]);
        assert!(Typed::parse(" \"\"*** - ' ").is_none());
    }

    #[test]
    fn parse_folds_accents() {
        assert_eq!(
            Typed::parse("Amélie Poulain").expect("words").words,
            ["amelie", "poulain"]
        );
    }

    #[test]
    fn sequel_numbers_match_both_spellings() {
        assert_eq!(word_expr("2"), "(\"2\"* OR \"ii\")");
        assert_eq!(word_expr("iv"), "(\"iv\"* OR \"4\")");
        assert_eq!(word_expr("1"), "\"1\"*");
        assert_eq!(word_expr("dune"), "\"dune\"*");
    }

    #[test]
    fn short_queries_only_search_titles() {
        let typed = Typed::parse("du").expect("words");
        assert!(typed.is_short());
        assert_eq!(
            matcher(&[word_expr("du")], typed.is_short()),
            "{title original_title} : \"du\"*"
        );
    }

    #[test]
    fn edit_distance_counts_a_swap_as_one() {
        assert_eq!(edit_distance(&chars("dnue"), &chars("dune"), 1), Some(1));
        assert_eq!(edit_distance(&chars("dune"), &chars("dune"), 1), Some(0));
        assert_eq!(edit_distance(&chars("xyz"), &chars("dune"), 1), None);
        assert_eq!(
            distance_to(&chars("intersetl"), "interstellar", 2),
            Some((1, 3))
        );
    }
}
