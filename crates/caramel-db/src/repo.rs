//! Async repository methods on [`Database`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, SecondsFormat, Utc};
use sqlx::{Row, sqlite::SqliteRow};
use uuid::Uuid;

use caramel_core::{
    CaramelError, CaramelResult, Collection, CreditRole, HdrFormat, Library, LibraryKind,
    MediaFile, MediaItem, MediaKind, MediaTrack, MkvCuePoint, PersonCredit, TrackKind, User,
    UserPreferences, UserRole, WatchProgress, decode_mkv_cues, encode_mkv_cues,
};

use crate::Database;

/// Someone watching right now, as shown in the menu bar "Now Playing" list (CAR-147):
/// a watch progress saved in the last minute and not finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivePlayback {
    pub user_name: String,
    /// Login name, which picks the account's avatar colour (CAR-206).
    pub username: String,
    pub title: String,
    /// Series name when the item is an episode.
    pub series_title: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub position_seconds: i64,
    pub duration_seconds: i64,
}

/// What Direct Play needs to serve one file (`CAR-309`), read by [`Database::get_playback_target`]
/// in a single query.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaPlaybackTarget {
    pub file: MediaFile,
    pub item_title: String,
    pub library_id: Uuid,
    /// The root the file must stay inside (`resolve_safe_media_path`).
    pub library_root_path: String,
    /// A video track of the file is Dolby Vision Profile 7: Direct Play sends it as 8.1.
    pub has_dv_profile_7: bool,
}

/// One row of the skippable segments cache (CAR-26).
/// One episode of a series, summarised for list pages (see `list_series_episode_stats`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesEpisodeStat {
    pub series_id: Uuid,
    /// The episode's season number, else its season's.
    pub season_number: Option<i32>,
    pub episode_id: Uuid,
    pub file_count: i64,
    /// Total size of the episode's files.
    pub size_bytes: i64,
    /// Largest probed video track; `None` when no file has a probed video track.
    pub width: Option<i32>,
    pub height: Option<i32>,
}

/// Audio and subtitle languages an account chose last in a series (CAR-111).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeriesTrackPrefs {
    /// Language of the audio track, as stored on tracks (`fre`, `en`…), if known.
    pub audio_language: Option<String>,
    /// Language of the subtitle track, if subtitles were on and the track had one.
    pub subtitle_language: Option<String>,
    /// Subtitles were turned off.
    pub subtitles_off: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentsCacheRow {
    /// JSON array of `caramel_core::MediaSegment`.
    pub segments_json: String,
    /// Unix seconds of the last TheIntroDB answer, if any.
    pub online_checked_at: Option<i64>,
    /// Unix seconds of the last failed TheIntroDB attempt, if any.
    pub online_failed_at: Option<i64>,
}
use crate::auth::{hash_password, verify_password};

/// How long a signed-in user is trusted from memory before SQLite is asked again.
///
/// Every account write empties the cache, so this only bounds what a missed invalidation
/// could cost: a session that ended would be refused after a minute at the latest.
const SESSION_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// Signed-in users kept in memory by id, with their session epoch.
///
/// Every request with a session asks who the user is; a page of posters asks fifty times.
/// The answer only changes when the account does, and each of those writes goes through
/// [`Database::update_user_password`], [`Database::update_user_preferences`] or
/// [`Database::delete_user`], which empty this cache before and after they write (see
/// [`Database::account_write`]).
#[derive(Debug, Default)]
pub(crate) struct SessionCache {
    inner: std::sync::RwLock<SessionCacheInner>,
}

#[derive(Debug, Default)]
struct SessionCacheInner {
    /// Bumped by every invalidation: a row read before a write never enters after it.
    generation: u64,
    users: HashMap<Uuid, CachedSession>,
}

#[derive(Debug)]
struct CachedSession {
    session: (User, i64),
    read_at: std::time::Instant,
}

impl SessionCache {
    fn get(&self, id: Uuid) -> Option<(User, i64)> {
        let inner = self.inner.read().ok()?;
        let cached = inner.users.get(&id)?;
        (cached.read_at.elapsed() < SESSION_CACHE_TTL).then(|| cached.session.clone())
    }

    fn generation(&self) -> u64 {
        self.inner.read().map_or(0, |inner| inner.generation)
    }

    /// Keep `session` unless an account changed since `generation` was read.
    fn insert_if_unchanged(&self, generation: u64, id: Uuid, session: (User, i64)) {
        if let Ok(mut inner) = self.inner.write()
            && inner.generation == generation
        {
            inner.users.insert(
                id,
                CachedSession {
                    session,
                    read_at: std::time::Instant::now(),
                },
            );
        }
    }

    fn invalidate(&self) {
        // A poisoned lock still has to be emptied: a stale session must never survive.
        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.generation = inner.generation.wrapping_add(1);
        inner.users.clear();
    }
}

/// Empties the session cache when created and again when dropped, so the second emptying
/// happens however the write in between ends (success, error or panic).
struct ForgetSessions(Arc<SessionCache>);

impl ForgetSessions {
    fn around_a_write(sessions: Arc<SessionCache>) -> Self {
        sessions.invalidate();
        Self(sessions)
    }
}

impl Drop for ForgetSessions {
    fn drop(&mut self) {
        self.0.invalidate();
    }
}

/// Smallest number of items a collection needs before users see it.
///
/// Automatic collections come from TMDB `belongs_to_collection`: with a single
/// film in the library, the collection adds nothing.
pub const MIN_VISIBLE_COLLECTION_ITEMS: usize = 2;

/// Maximum number of IDs bound in a single `IN (...)` query, staying well below
/// SQLite's `SQLITE_MAX_VARIABLE_NUMBER` limit.
const BATCH_CHUNK_SIZE: usize = 500;

fn bind_placeholders(count: usize, start_index: usize) -> String {
    (0..count)
        .map(|i| format!("?{}", i + start_index))
        .collect::<Vec<_>>()
        .join(", ")
}

fn unique_ids(ids: &[Uuid]) -> Vec<Uuid> {
    let mut seen = HashSet::with_capacity(ids.len());
    ids.iter().copied().filter(|id| seen.insert(*id)).collect()
}

fn fmt_ts(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Micros, true)
}

fn parse_uuid(raw: &str, field: &str) -> CaramelResult<Uuid> {
    Uuid::parse_str(raw)
        .map_err(|err| CaramelError::Database(format!("invalid UUID in column '{field}': {err}")))
}

fn parse_opt_uuid(raw: Option<String>, field: &str) -> CaramelResult<Option<Uuid>> {
    raw.map(|v| parse_uuid(&v, field)).transpose()
}

fn parse_ts(raw: &str, field: &str) -> CaramelResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|err| {
            CaramelError::Database(format!("invalid timestamp in column '{field}': {err}"))
        })
}

pub(crate) fn map_sqlx_err(err: sqlx::Error) -> CaramelError {
    if let sqlx::Error::Database(ref db_err) = err
        && db_err.is_unique_violation()
    {
        return CaramelError::Conflict(db_err.message().to_owned());
    }
    CaramelError::Database(err.to_string())
}

fn row_to_library(row: &SqliteRow) -> CaramelResult<Library> {
    let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
    let kind_str: String = row.try_get("kind").map_err(map_sqlx_err)?;
    let created_str: String = row.try_get("created_at").map_err(map_sqlx_err)?;
    let updated_str: String = row.try_get("updated_at").map_err(map_sqlx_err)?;

    Ok(Library {
        id: parse_uuid(&id_str, "libraries.id")?,
        name: row.try_get("name").map_err(map_sqlx_err)?,
        kind: kind_str.parse::<LibraryKind>()?,
        root_path: row.try_get("root_path").map_err(map_sqlx_err)?,
        created_at: parse_ts(&created_str, "libraries.created_at")?,
        updated_at: parse_ts(&updated_str, "libraries.updated_at")?,
    })
}

fn row_to_media_item(row: &SqliteRow) -> CaramelResult<MediaItem> {
    let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
    let library_id_str: String = row.try_get("library_id").map_err(map_sqlx_err)?;
    let parent_id_str: Option<String> = row.try_get("parent_id").map_err(map_sqlx_err)?;
    let kind_str: String = row.try_get("kind").map_err(map_sqlx_err)?;
    let added_str: String = row.try_get("added_at").map_err(map_sqlx_err)?;
    let updated_str: String = row.try_get("updated_at").map_err(map_sqlx_err)?;

    Ok(MediaItem {
        id: parse_uuid(&id_str, "media_items.id")?,
        library_id: parse_uuid(&library_id_str, "media_items.library_id")?,
        parent_id: parse_opt_uuid(parent_id_str, "media_items.parent_id")?,
        kind: kind_str.parse::<MediaKind>()?,
        title: row.try_get("title").map_err(map_sqlx_err)?,
        sort_title: row.try_get("sort_title").map_err(map_sqlx_err)?,
        original_title: row.try_get("original_title").map_err(map_sqlx_err)?,
        year: row.try_get("year").map_err(map_sqlx_err)?,
        season_number: row.try_get("season_number").map_err(map_sqlx_err)?,
        episode_number: row.try_get("episode_number").map_err(map_sqlx_err)?,
        overview: row.try_get("overview").map_err(map_sqlx_err)?,
        tagline: row.try_get("tagline").map_err(map_sqlx_err)?,
        runtime_seconds: row.try_get("runtime_seconds").map_err(map_sqlx_err)?,
        rating: row.try_get("rating").map_err(map_sqlx_err)?,
        rating_votes: row.try_get("rating_votes").map_err(map_sqlx_err)?,
        tmdb_id: row.try_get("tmdb_id").map_err(map_sqlx_err)?,
        imdb_id: row.try_get("imdb_id").map_err(map_sqlx_err)?,
        poster_path: row.try_get("poster_path").map_err(map_sqlx_err)?,
        backdrop_path: row.try_get("backdrop_path").map_err(map_sqlx_err)?,
        logo_path: row.try_get("logo_path").map_err(map_sqlx_err)?,
        release_date: row.try_get("release_date").map_err(map_sqlx_err)?,
        added_at: parse_ts(&added_str, "media_items.added_at")?,
        updated_at: parse_ts(&updated_str, "media_items.updated_at")?,
    })
}

fn row_to_media_file(row: &SqliteRow) -> CaramelResult<MediaFile> {
    let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
    let item_id_str: String = row.try_get("media_item_id").map_err(map_sqlx_err)?;
    let modified_str: String = row.try_get("modified_at").map_err(map_sqlx_err)?;
    let created_str: String = row.try_get("created_at").map_err(map_sqlx_err)?;

    Ok(MediaFile {
        id: parse_uuid(&id_str, "media_files.id")?,
        media_item_id: parse_uuid(&item_id_str, "media_files.media_item_id")?,
        path: row.try_get("path").map_err(map_sqlx_err)?,
        size_bytes: row.try_get("size_bytes").map_err(map_sqlx_err)?,
        container: row.try_get("container").map_err(map_sqlx_err)?,
        duration_seconds: row.try_get("duration_seconds").map_err(map_sqlx_err)?,
        bitrate_bps: row.try_get("bitrate_bps").map_err(map_sqlx_err)?,
        modified_at: parse_ts(&modified_str, "media_files.modified_at")?,
        created_at: parse_ts(&created_str, "media_files.created_at")?,
    })
}

fn row_to_media_track(row: &SqliteRow) -> CaramelResult<MediaTrack> {
    let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
    let file_id_str: String = row.try_get("media_file_id").map_err(map_sqlx_err)?;
    let kind_str: String = row.try_get("kind").map_err(map_sqlx_err)?;
    let hdr_str: Option<String> = row.try_get("hdr_format").map_err(map_sqlx_err)?;
    let is_default: i64 = row.try_get("is_default").map_err(map_sqlx_err)?;
    let is_forced: i64 = row.try_get("is_forced").map_err(map_sqlx_err)?;

    Ok(MediaTrack {
        id: parse_uuid(&id_str, "media_tracks.id")?,
        media_file_id: parse_uuid(&file_id_str, "media_tracks.media_file_id")?,
        stream_index: row.try_get("stream_index").map_err(map_sqlx_err)?,
        kind: kind_str.parse::<TrackKind>()?,
        codec: row.try_get("codec").map_err(map_sqlx_err)?,
        language: row.try_get("language").map_err(map_sqlx_err)?,
        title: row.try_get("title").map_err(map_sqlx_err)?,
        is_default: is_default != 0,
        is_forced: is_forced != 0,
        width: row.try_get("width").map_err(map_sqlx_err)?,
        height: row.try_get("height").map_err(map_sqlx_err)?,
        hdr_format: hdr_str.map(|s| s.parse::<HdrFormat>()).transpose()?,
        dv_profile: row.try_get("dv_profile").map_err(map_sqlx_err)?,
        channels: row.try_get("channels").map_err(map_sqlx_err)?,
        bitrate_bps: row.try_get("bitrate_bps").map_err(map_sqlx_err)?,
        atmos: row.try_get::<i64, _>("atmos").map_err(map_sqlx_err)? != 0,
        external_path: row.try_get("external_path").map_err(map_sqlx_err)?,
    })
}

fn row_to_credit(row: &SqliteRow) -> CaramelResult<PersonCredit> {
    let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
    let item_id_str: String = row.try_get("media_item_id").map_err(map_sqlx_err)?;
    let role_str: String = row.try_get("role").map_err(map_sqlx_err)?;

    Ok(PersonCredit {
        id: parse_uuid(&id_str, "media_credits.id")?,
        media_item_id: parse_uuid(&item_id_str, "media_credits.media_item_id")?,
        person_name: row.try_get("person_name").map_err(map_sqlx_err)?,
        role: role_str.parse::<CreditRole>()?,
        character_name: row.try_get("character_name").map_err(map_sqlx_err)?,
        profile_path: row.try_get("profile_path").map_err(map_sqlx_err)?,
        display_order: row.try_get("display_order").map_err(map_sqlx_err)?,
    })
}

/// A fixed Argon2id hash, computed once, checked against when the username is unknown.
fn dummy_password_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| hash_password("caramel-timing-equalizer").unwrap_or_default())
}

fn row_to_user(row: &SqliteRow) -> CaramelResult<User> {
    let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
    let role_str: String = row.try_get("role").map_err(map_sqlx_err)?;
    let flag = |column: &str| -> CaramelResult<bool> {
        let value: i64 = row.try_get(column).map_err(map_sqlx_err)?;
        Ok(value != 0)
    };
    let created_str: String = row.try_get("created_at").map_err(map_sqlx_err)?;
    let updated_str: String = row.try_get("updated_at").map_err(map_sqlx_err)?;

    Ok(User {
        id: parse_uuid(&id_str, "users.id")?,
        username: row.try_get("username").map_err(map_sqlx_err)?,
        display_name: row.try_get("display_name").map_err(map_sqlx_err)?,
        role: role_str.parse::<UserRole>()?,
        show_night_mode_tracks: flag("show_night_mode_tracks")?,
        prefer_direct_play: flag("prefer_direct_play")?,
        prefer_original_audio: flag("prefer_original_audio")?,
        auto_subtitles: flag("auto_subtitles")?,
        created_at: parse_ts(&created_str, "users.created_at")?,
        updated_at: parse_ts(&updated_str, "users.updated_at")?,
    })
}

fn row_to_collection(row: &SqliteRow) -> CaramelResult<Collection> {
    let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
    let created_str: String = row.try_get("created_at").map_err(map_sqlx_err)?;
    let updated_str: String = row.try_get("updated_at").map_err(map_sqlx_err)?;

    Ok(Collection {
        id: parse_uuid(&id_str, "collections.id")?,
        name: row.try_get("name").map_err(map_sqlx_err)?,
        overview: row.try_get("overview").map_err(map_sqlx_err)?,
        poster_path: row.try_get("poster_path").map_err(map_sqlx_err)?,
        created_at: parse_ts(&created_str, "collections.created_at")?,
        updated_at: parse_ts(&updated_str, "collections.updated_at")?,
    })
}

fn row_to_watch_progress(row: &SqliteRow) -> CaramelResult<WatchProgress> {
    let user_id_str: String = row.try_get("user_id").map_err(map_sqlx_err)?;
    let item_id_str: String = row.try_get("media_item_id").map_err(map_sqlx_err)?;
    let completed: i64 = row.try_get("completed").map_err(map_sqlx_err)?;
    let last_watched_str: String = row.try_get("last_watched_at").map_err(map_sqlx_err)?;

    Ok(WatchProgress {
        user_id: parse_uuid(&user_id_str, "watch_progress.user_id")?,
        media_item_id: parse_uuid(&item_id_str, "watch_progress.media_item_id")?,
        position_seconds: row.try_get("position_seconds").map_err(map_sqlx_err)?,
        duration_seconds: row.try_get("duration_seconds").map_err(map_sqlx_err)?,
        completed: completed != 0,
        last_watched_at: parse_ts(&last_watched_str, "watch_progress.last_watched_at")?,
    })
}

/// `?first, ?first+1, …` for `count` bound kinds.
fn fts_kind_placeholders(count: usize, first: usize) -> String {
    (0..count)
        .map(|i| format!("?{}", i + first))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Sanitize a free-text user query into a safe FTS5 prefix MATCH expression.
///
/// Splits on any non-alphanumeric / non-underscore character (matching `unicode61`
/// token boundaries such as hyphens and apostrophes) so inputs like `"Dune - Part Two"`
/// or `"L'Homme"` never trigger FTS5 syntax errors or miss matches.
fn build_fts5_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|token| !token.is_empty())
        .map(|token| format!("\"{token}\"*"))
        .collect();

    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

impl Database {
    // -------------------------------------------------------------------------
    // Libraries CRUD
    // -------------------------------------------------------------------------

    /// Create and persist a new media library.
    pub async fn create_library(
        &self,
        name: &str,
        kind: LibraryKind,
        root_path: &str,
    ) -> CaramelResult<Library> {
        let now = Utc::now();
        let library = Library {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            kind,
            root_path: root_path.to_owned(),
            created_at: now,
            updated_at: now,
        };

        sqlx::query(
            r#"
            INSERT INTO libraries (id, name, kind, root_path, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            "#,
        )
        .bind(library.id.to_string())
        .bind(&library.name)
        .bind(library.kind.as_str())
        .bind(&library.root_path)
        .bind(fmt_ts(library.created_at))
        .bind(fmt_ts(library.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(library)
    }

    /// List all configured libraries ordered alphabetically by name.
    pub async fn list_libraries(&self) -> CaramelResult<Vec<Library>> {
        let rows = sqlx::query(
            r#"
            SELECT id, name, kind, root_path, created_at, updated_at
            FROM libraries
            ORDER BY name COLLATE NOCASE ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_library).collect()
    }

    /// Fetch a single library by ID.
    pub async fn get_library(&self, id: Uuid) -> CaramelResult<Option<Library>> {
        let row = sqlx::query(
            r#"
            SELECT id, name, kind, root_path, created_at, updated_at
            FROM libraries
            WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.as_ref().map(row_to_library).transpose()
    }

    /// Delete a library by ID (cascades to its media items). Returns `true` if a row was deleted.
    pub async fn delete_library(&self, id: Uuid) -> CaramelResult<bool> {
        let res = sqlx::query("DELETE FROM libraries WHERE id = ?1")
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Media items CRUD & FTS5 search
    // -------------------------------------------------------------------------

    /// Insert or update a media item. FTS5 triggers automatically synchronize the search index.
    pub async fn upsert_media_item(&self, item: &MediaItem) -> CaramelResult<()> {
        sqlx::query(
            r#"
            INSERT INTO media_items (
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            )
            VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                ?8, ?9, ?10, ?11, ?12, ?13,
                ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23
            )
            ON CONFLICT(id) DO UPDATE SET
                library_id = excluded.library_id,
                parent_id = excluded.parent_id,
                kind = excluded.kind,
                title = excluded.title,
                sort_title = excluded.sort_title,
                original_title = excluded.original_title,
                year = excluded.year,
                season_number = excluded.season_number,
                episode_number = excluded.episode_number,
                overview = excluded.overview,
                tagline = excluded.tagline,
                runtime_seconds = excluded.runtime_seconds,
                rating = excluded.rating,
                rating_votes = excluded.rating_votes,
                tmdb_id = excluded.tmdb_id,
                imdb_id = excluded.imdb_id,
                poster_path = excluded.poster_path,
                backdrop_path = excluded.backdrop_path,
                logo_path = excluded.logo_path,
                release_date = excluded.release_date,
                updated_at = excluded.updated_at
            "#,
        )
        .bind(item.id.to_string())
        .bind(item.library_id.to_string())
        .bind(item.parent_id.map(|id| id.to_string()))
        .bind(item.kind.as_str())
        .bind(&item.title)
        .bind(&item.sort_title)
        .bind(&item.original_title)
        .bind(item.year)
        .bind(item.season_number)
        .bind(item.episode_number)
        .bind(&item.overview)
        .bind(&item.tagline)
        .bind(item.runtime_seconds)
        .bind(item.rating)
        .bind(item.rating_votes)
        .bind(item.tmdb_id)
        .bind(&item.imdb_id)
        .bind(&item.poster_path)
        .bind(&item.backdrop_path)
        .bind(&item.logo_path)
        .bind(&item.release_date)
        .bind(fmt_ts(item.added_at))
        .bind(fmt_ts(item.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(())
    }

    /// Fetch a media item by ID.
    pub async fn get_media_item(&self, id: Uuid) -> CaramelResult<Option<MediaItem>> {
        let row = sqlx::query(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.as_ref().map(row_to_media_item).transpose()
    }

    /// Fetch several media items in one query, keyed by id (unknown ids are left out).
    pub async fn get_media_items(&self, ids: &[Uuid]) -> CaramelResult<HashMap<Uuid, MediaItem>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = unique_ids(ids);
        let mut out = HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 1);
            let sql = format!(
                r#"
                SELECT
                    id, library_id, parent_id, kind, title, sort_title, original_title,
                    year, season_number, episode_number, overview, tagline, runtime_seconds,
                    rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
                FROM media_items
                WHERE id IN ({placeholders})
                "#
            );
            // Only generated `?N` placeholders are interpolated; every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let item = row_to_media_item(row)?;
                out.insert(item.id, item);
            }
        }
        Ok(out)
    }

    /// Movies and series that share the most genres with `item_id`, closest first, then by
    /// title. When fewer than `limit` share a genre, the list is completed in title order.
    pub async fn list_related_titles(
        &self,
        item_id: Uuid,
        limit: u32,
    ) -> CaramelResult<Vec<MediaItem>> {
        let rows = sqlx::query(
            r#"
            SELECT
                m.id, m.library_id, m.parent_id, m.kind, m.title, m.sort_title, m.original_title,
                m.year, m.season_number, m.episode_number, m.overview, m.tagline, m.runtime_seconds,
                m.rating, m.rating_votes, m.tmdb_id, m.imdb_id, m.poster_path, m.backdrop_path, m.logo_path,
                m.release_date, m.added_at, m.updated_at
            FROM media_items m
            LEFT JOIN (
                SELECT other.media_item_id AS id, COUNT(*) AS shared
                FROM media_genres own
                JOIN media_genres other ON other.name = own.name
                WHERE own.media_item_id = ?1
                GROUP BY other.media_item_id
            ) g ON g.id = m.id
            WHERE m.kind IN ('movie', 'series') AND m.id <> ?1
            ORDER BY COALESCE(g.shared, 0) DESC, m.sort_title COLLATE NOCASE ASC
            LIMIT ?2
            "#,
        )
        .bind(item_id.to_string())
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// Date the titles of `library_id` by when their files arrived, as Jellyfin's
    /// `DateCreated` does, instead of by the scan that first saw them.
    ///
    /// `files` pairs a file path with its arrival date. A movie or episode takes the
    /// earliest date of its files (a date only ever moves back, so a new version of a film
    /// does not make it new again). A season, then a series, takes the latest date of its
    /// children, so a new episode brings its series back to the top of « recently added ».
    /// Only rows whose date changes are written, so an unchanged library leaves the
    /// catalog version (and the caches keyed on it) alone. Returns the rows changed.
    pub async fn sync_added_dates(
        &self,
        library_id: Uuid,
        files: &[(String, DateTime<Utc>)],
    ) -> CaramelResult<u64> {
        // Files go in by batches (one statement each, not one per file): a full library
        // is thousands of files on a small NAS, and the write lock is held meanwhile.
        const BATCH: usize = 400;
        let library = library_id.to_string();
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        let mut changed = 0;
        for batch in files.chunks(BATCH) {
            let values = vec!["(?, ?)"; batch.len()].join(", ");
            let sql = format!(
                r#"
                WITH f(path, at) AS (VALUES {values}),
                d(id, at) AS MATERIALIZED (
                    SELECT mf.media_item_id, MIN(f.at)
                    FROM f JOIN media_files mf ON mf.path = f.path
                    GROUP BY mf.media_item_id
                )
                UPDATE media_items SET added_at = (SELECT d.at FROM d WHERE d.id = media_items.id)
                WHERE id IN (SELECT d.id FROM d WHERE d.at < media_items.added_at)
                  AND library_id = ?
                  AND kind IN ('movie', 'episode')
                "#
            );
            // Only placeholders are built here; every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for (path, added_at) in batch {
                query = query.bind(path).bind(fmt_ts(*added_at));
            }
            changed += query
                .bind(&library)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_err)?
                .rows_affected();
        }
        // Seasons from their episodes first, then series from their seasons.
        for kind in ["season", "series"] {
            changed += sqlx::query(
                r#"
                UPDATE media_items
                SET added_at = (SELECT MAX(c.added_at) FROM media_items c WHERE c.parent_id = media_items.id)
                WHERE library_id = ?1
                  AND kind = ?2
                  AND added_at IS NOT (SELECT MAX(c.added_at) FROM media_items c WHERE c.parent_id = media_items.id)
                  AND EXISTS (SELECT 1 FROM media_items c WHERE c.parent_id = media_items.id)
                "#,
            )
            .bind(&library)
            .bind(kind)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?
            .rows_affected();
        }
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(changed)
    }

    /// List the most recently added media items.
    pub async fn list_recent_media(&self, limit: u32) -> CaramelResult<Vec<MediaItem>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            ORDER BY added_at DESC
            LIMIT ?1
            "#,
        )
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// List the most recently added movies and series (no seasons or episodes).
    pub async fn list_recent_titles(&self, limit: u32) -> CaramelResult<Vec<MediaItem>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            WHERE kind IN ('movie', 'series')
            ORDER BY added_at DESC
            LIMIT ?1
            "#,
        )
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// List the most recently added movies and series that have a backdrop image,
    /// newest first (home hero carousel).
    pub async fn list_recent_with_backdrop(&self, limit: u32) -> CaramelResult<Vec<MediaItem>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            WHERE kind IN ('movie', 'series')
              AND backdrop_path IS NOT NULL AND backdrop_path <> ''
            ORDER BY added_at DESC
            LIMIT ?1
            "#,
        )
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// List movies and series from the whole library, best rated first (unrated last),
    /// then newest release (home « Discover » rail).
    pub async fn list_top_rated(&self, limit: u32) -> CaramelResult<Vec<MediaItem>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            WHERE kind IN ('movie', 'series')
            ORDER BY
                COALESCE(rating, 0) DESC,
                COALESCE(release_date, printf('%04d', COALESCE(year, 0))) DESC,
                sort_title COLLATE NOCASE ASC
            LIMIT ?1
            "#,
        )
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// Instant full-text search across media titles, original titles, taglines, and overviews via FTS5.
    pub async fn search_media_fts(&self, query: &str, limit: u32) -> CaramelResult<Vec<MediaItem>> {
        let Some(fts_query) = build_fts5_query(query) else {
            return Ok(Vec::new());
        };

        let rows = sqlx::query(
            r#"
            SELECT
                m.id, m.library_id, m.parent_id, m.kind, m.title, m.sort_title, m.original_title,
                m.year, m.season_number, m.episode_number, m.overview, m.tagline, m.runtime_seconds,
                m.rating, m.rating_votes, m.tmdb_id, m.imdb_id, m.poster_path, m.backdrop_path, m.logo_path, m.release_date, m.added_at, m.updated_at
            FROM media_items_fts
            JOIN media_items m ON m.id = media_items_fts.media_item_id
            WHERE media_items_fts MATCH ?1
            ORDER BY bm25(media_items_fts) ASC
            LIMIT ?2
            "#,
        )
        .bind(fts_query)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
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
        let Some(fts_query) = build_fts5_query(query) else {
            return Ok(Vec::new());
        };
        if kinds.is_empty() || limit == Some(0) {
            return Ok(Vec::new());
        }
        let placeholders = fts_kind_placeholders(kinds.len(), 5);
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
              AND m.kind IN ({placeholders})
            ORDER BY bm25(media_items_fts) ASC, m.id ASC
            LIMIT ?3 OFFSET ?4
            "#
        );
        // Only generated `?N` placeholders are interpolated; every value is bound.
        // SQLite reads a negative LIMIT as "no limit".
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(fts_query)
            .bind(library_id.map(|id| id.to_string()))
            .bind(limit.map_or(-1, i64::from))
            .bind(i64::from(offset));
        for kind in kinds {
            query = query.bind(kind.as_str());
        }
        let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// Exact number of rows [`Self::search_media_fts_filtered`] can return for the same
    /// query, kinds and library, without reading them.
    pub async fn count_media_fts_filtered(
        &self,
        query: &str,
        kinds: &[MediaKind],
        library_id: Option<Uuid>,
    ) -> CaramelResult<u64> {
        let Some(fts_query) = build_fts5_query(query) else {
            return Ok(0);
        };
        if kinds.is_empty() {
            return Ok(0);
        }
        let placeholders = fts_kind_placeholders(kinds.len(), 3);
        let sql = format!(
            r#"
            SELECT COUNT(*)
            FROM media_items_fts
            JOIN media_items m ON m.id = media_items_fts.media_item_id
            WHERE media_items_fts MATCH ?1
              AND (?2 IS NULL OR m.library_id = ?2)
              AND m.kind IN ({placeholders})
            "#
        );
        // Only generated `?N` placeholders are interpolated; every value is bound.
        let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql))
            .bind(fts_query)
            .bind(library_id.map(|id| id.to_string()));
        for kind in kinds {
            query = query.bind(kind.as_str());
        }
        let count = query.fetch_one(&self.pool).await.map_err(map_sqlx_err)?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// List all media items belonging to a library.
    pub async fn list_library_media_items(
        &self,
        library_id: Uuid,
    ) -> CaramelResult<Vec<MediaItem>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            WHERE library_id = ?1
            ORDER BY sort_title COLLATE NOCASE ASC
            "#,
        )
        .bind(library_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// Delete orphaned media items in a library that no longer have any physical files
    /// (movies and episodes without `media_files`, then empty seasons, then empty series).
    pub async fn delete_orphaned_media_items(&self, library_id: Uuid) -> CaramelResult<u64> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        let lib_id = library_id.to_string();

        // An empty movie can be a duplicate left by older builds of the same TMDB title as a
        // file-backed movie. Carry its watch progress and collection membership over before
        // deleting it, so the user keeps them.
        sqlx::query(
            r#"
            INSERT INTO watch_progress
                (user_id, media_item_id, position_seconds, duration_seconds, completed, last_watched_at)
            SELECT wp.user_id, t.id, wp.position_seconds, wp.duration_seconds, wp.completed, wp.last_watched_at
            FROM watch_progress wp
            JOIN media_items o ON o.id = wp.media_item_id
            JOIN media_items t ON t.library_id = o.library_id AND t.kind = 'movie'
                AND t.id <> o.id AND t.tmdb_id = o.tmdb_id
            WHERE o.library_id = ?1 AND o.kind = 'movie' AND o.tmdb_id IS NOT NULL
              AND NOT EXISTS (SELECT 1 FROM media_files f WHERE f.media_item_id = o.id)
              AND EXISTS (SELECT 1 FROM media_files f WHERE f.media_item_id = t.id)
            ORDER BY wp.last_watched_at ASC
            ON CONFLICT (user_id, media_item_id) DO UPDATE SET
                position_seconds = excluded.position_seconds,
                duration_seconds = excluded.duration_seconds,
                completed = MAX(watch_progress.completed, excluded.completed),
                last_watched_at = excluded.last_watched_at
            WHERE excluded.last_watched_at > watch_progress.last_watched_at
            "#,
        )
        .bind(&lib_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        sqlx::query(
            r#"
            INSERT OR IGNORE INTO collection_items (collection_id, media_item_id, position, added_at)
            SELECT ci.collection_id, t.id, ci.position, ci.added_at
            FROM collection_items ci
            JOIN media_items o ON o.id = ci.media_item_id
            JOIN media_items t ON t.library_id = o.library_id AND t.kind = 'movie'
                AND t.id <> o.id AND t.tmdb_id = o.tmdb_id
            WHERE o.library_id = ?1 AND o.kind = 'movie' AND o.tmdb_id IS NOT NULL
              AND NOT EXISTS (SELECT 1 FROM media_files f WHERE f.media_item_id = o.id)
              AND EXISTS (SELECT 1 FROM media_files f WHERE f.media_item_id = t.id)
            "#,
        )
        .bind(&lib_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        let leaf = sqlx::query(
            r#"
            DELETE FROM media_items
            WHERE library_id = ?1
              AND kind IN ('movie', 'episode')
              AND NOT EXISTS (
                  SELECT 1 FROM media_files f WHERE f.media_item_id = media_items.id
              )
            "#,
        )
        .bind(&lib_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        let seasons = sqlx::query(
            r#"
            DELETE FROM media_items
            WHERE library_id = ?1
              AND kind = 'season'
              AND NOT EXISTS (
                  SELECT 1 FROM media_items child WHERE child.parent_id = media_items.id
              )
            "#,
        )
        .bind(&lib_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        let series = sqlx::query(
            r#"
            DELETE FROM media_items
            WHERE library_id = ?1
              AND kind = 'series'
              AND NOT EXISTS (
                  SELECT 1 FROM media_items child WHERE child.parent_id = media_items.id
              )
            "#,
        )
        .bind(&lib_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        tx.commit().await.map_err(map_sqlx_err)?;

        Ok(leaf.rows_affected() + seasons.rows_affected() + series.rows_affected())
    }

    // -------------------------------------------------------------------------
    // Media files & tracks
    // -------------------------------------------------------------------------

    /// List all physical media files associated with items in a library.
    pub async fn list_library_files(&self, library_id: Uuid) -> CaramelResult<Vec<MediaFile>> {
        let rows = sqlx::query(
            r#"
            SELECT
                f.id, f.media_item_id, f.path, f.size_bytes, f.container,
                f.duration_seconds, f.bitrate_bps, f.modified_at, f.created_at
            FROM media_files f
            JOIN media_items m ON m.id = f.media_item_id
            WHERE m.library_id = ?1
            "#,
        )
        .bind(library_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_file).collect()
    }

    /// Ids of every indexed media file, in every library (cache cleanup).
    pub async fn list_media_file_ids(&self) -> CaramelResult<std::collections::HashSet<Uuid>> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM media_files")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(ids
            .iter()
            .filter_map(|id| Uuid::parse_str(id).ok())
            .collect())
    }

    /// The series an episode (or season) belongs to, if any.
    pub async fn series_of(&self, item_id: Uuid) -> CaramelResult<Option<Uuid>> {
        let found: Option<String> = sqlx::query_scalar(
            r#"
            SELECT COALESCE(
                (SELECT s.id FROM media_items e
                    JOIN media_items p ON p.id = e.parent_id
                    JOIN media_items s ON s.id = p.parent_id AND s.kind = 'series'
                    WHERE e.id = ?1),
                (SELECT s.id FROM media_items e
                    JOIN media_items s ON s.id = e.parent_id AND s.kind = 'series'
                    WHERE e.id = ?1)
            )
            "#,
        )
        .bind(item_id.to_string())
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        found
            .map(|id| parse_uuid(&id, "media_items.id"))
            .transpose()
    }

    /// Languages `user_id` chose last in `series_id` (CAR-111).
    pub async fn get_series_track_prefs(
        &self,
        user_id: Uuid,
        series_id: Uuid,
    ) -> CaramelResult<Option<SeriesTrackPrefs>> {
        let row = sqlx::query(
            r#"
            SELECT audio_language, subtitle_language, subtitles_off
            FROM series_track_prefs
            WHERE user_id = ?1 AND series_id = ?2
            "#,
        )
        .bind(user_id.to_string())
        .bind(series_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        row.map(|row| {
            let off: i64 = row.try_get("subtitles_off").map_err(map_sqlx_err)?;
            Ok(SeriesTrackPrefs {
                audio_language: row.try_get("audio_language").map_err(map_sqlx_err)?,
                subtitle_language: row.try_get("subtitle_language").map_err(map_sqlx_err)?,
                subtitles_off: off != 0,
            })
        })
        .transpose()
    }

    /// Remember the languages `user_id` just chose in `series_id`. A `None` audio or
    /// subtitle language keeps the one stored before (a track without a language tag says
    /// nothing about what the user wants), except that turning subtitles off is kept.
    pub async fn save_series_track_prefs(
        &self,
        user_id: Uuid,
        series_id: Uuid,
        prefs: &SeriesTrackPrefs,
    ) -> CaramelResult<()> {
        sqlx::query(
            r#"
            INSERT INTO series_track_prefs
                (user_id, series_id, audio_language, subtitle_language, subtitles_off, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT (user_id, series_id) DO UPDATE SET
                audio_language = COALESCE(excluded.audio_language, series_track_prefs.audio_language),
                subtitle_language = CASE WHEN excluded.subtitles_off = 1 THEN NULL
                    ELSE COALESCE(excluded.subtitle_language, series_track_prefs.subtitle_language) END,
                subtitles_off = excluded.subtitles_off,
                updated_at = excluded.updated_at
            "#,
        )
        .bind(user_id.to_string())
        .bind(series_id.to_string())
        .bind(prefs.audio_language.as_deref())
        .bind(prefs.subtitle_language.as_deref().filter(|_| !prefs.subtitles_off))
        .bind(i64::from(prefs.subtitles_off))
        .bind(fmt_ts(Utc::now()))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Delete a physical media file by its exact path (cascades to its tracks).
    /// Returns `true` if a row was deleted.
    pub async fn delete_media_file_by_path(&self, path: &str) -> CaramelResult<bool> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        let now = fmt_ts(Utc::now());

        // A file of a movie or episode: note its fingerprint with what each account did
        // with the title, so a move or a rename can give it back (CAR-129, see
        // `restore_moved_history`). Every file of the title is noted, not only the last
        // one: when two versions vanish in one scan, either may be the one that moved. A
        // note only acts once its title is gone. Only titles with something to keep.
        let noted = sqlx::query(
            r#"
            INSERT INTO vanished_files
                (source_item_id, kind, size_bytes, container, duration_seconds, vanished_at)
            SELECT f.media_item_id, m.kind, f.size_bytes, f.container, f.duration_seconds, ?2
            FROM media_files f
            JOIN media_items m ON m.id = f.media_item_id
            WHERE f.path = ?1
              AND m.kind IN ('movie', 'episode')
              AND f.size_bytes > 0
              AND f.duration_seconds > 0
              AND (
                  EXISTS (SELECT 1 FROM watch_progress wp WHERE wp.media_item_id = f.media_item_id)
                  OR EXISTS (SELECT 1 FROM collection_items ci WHERE ci.media_item_id = f.media_item_id)
              )
            "#,
        )
        .bind(path)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        if noted.rows_affected() > 0 {
            let note_id = noted.last_insert_rowid();
            sqlx::query(
                r#"
                INSERT INTO vanished_watch_progress
                    (vanished_file_id, user_id, position_seconds, duration_seconds, completed, last_watched_at)
                SELECT v.id, wp.user_id, wp.position_seconds, wp.duration_seconds, wp.completed, wp.last_watched_at
                FROM vanished_files v
                JOIN watch_progress wp ON wp.media_item_id = v.source_item_id
                WHERE v.id = ?1
                "#,
            )
            .bind(note_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
            sqlx::query(
                r#"
                INSERT INTO vanished_collection_items (vanished_file_id, collection_id, position, added_at)
                SELECT v.id, ci.collection_id, ci.position, ci.added_at
                FROM vanished_files v
                JOIN collection_items ci ON ci.media_item_id = v.source_item_id
                WHERE v.id = ?1
                "#,
            )
            .bind(note_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        }

        let res = sqlx::query("DELETE FROM media_files WHERE path = ?1")
            .bind(path)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        tx.commit().await.map_err(map_sqlx_err)?;

        Ok(res.rows_affected() > 0)
    }

    /// Give a moved or renamed file back what each account did with its title (CAR-129).
    ///
    /// Matches the notes written by [`Self::delete_media_file_by_path`] whose title is gone
    /// with indexed files of the same exact size (not 0), container, kind and duration
    /// (within a second, both read), in any library, and
    /// copies progress (the most recent wins, "watched" is kept) and collections to their
    /// titles. Applied notes are forgotten; notes older than 30 days too. Returns how many
    /// notes were applied.
    ///
    /// A note can give its history to several titles when identical copies are indexed
    /// (a hard link in a download library, for example). A file replaced by another one
    /// (an upgrade, a new size) is a different file and gets nothing.
    ///
    /// `library_id` is the library whose scan just pruned its empty titles: notes of its
    /// titles that are still there (a version deleted, a rename onto the same title) have
    /// nothing to give back and are forgotten. Scans of one library never overlap, so a
    /// note is never forgotten while its title waits to be pruned.
    pub async fn restore_moved_history(&self, library_id: Uuid) -> CaramelResult<u64> {
        sqlx::query(
            r#"
            DELETE FROM vanished_files
            WHERE source_item_id IN (SELECT id FROM media_items WHERE library_id = ?1)
            "#,
        )
        .bind(library_id.to_string())
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        // Nearly always empty: then nothing else is read (every library scan calls this).
        let any: i64 = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM vanished_files)")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        if any == 0 {
            return Ok(0);
        }
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;

        // Notes whose title is gone, and the titles now holding a file with that fingerprint:
        // same exact size (never 0), container, kind, and duration (within a second; a file
        // whose duration could not be read matches nothing). Same size alone is not enough:
        // empty, truncated or preallocated files can share one.
        const MATCHES: &str = r#"
            SELECT v.id AS note_id, f.media_item_id AS target_id
            FROM vanished_files v
            JOIN media_files f ON f.size_bytes = v.size_bytes AND f.container = v.container
            JOIN media_items t ON t.id = f.media_item_id AND t.kind = v.kind
            WHERE NOT EXISTS (SELECT 1 FROM media_items s WHERE s.id = v.source_item_id)
              AND v.size_bytes > 0
              AND v.duration_seconds > 0
              AND f.duration_seconds > 0
              AND ABS(f.duration_seconds - v.duration_seconds) < 1.0
        "#;

        sqlx::query(sqlx::AssertSqlSafe(format!(
            r#"
            WITH matches AS ({MATCHES})
            INSERT INTO watch_progress
                (user_id, media_item_id, position_seconds, duration_seconds, completed, last_watched_at)
            SELECT vp.user_id, mt.target_id, vp.position_seconds, vp.duration_seconds,
                   vp.completed, vp.last_watched_at
            FROM matches mt
            JOIN vanished_watch_progress vp ON vp.vanished_file_id = mt.note_id
            WHERE true
            ORDER BY vp.last_watched_at ASC
            ON CONFLICT (user_id, media_item_id) DO UPDATE SET
                position_seconds = CASE WHEN excluded.last_watched_at > watch_progress.last_watched_at
                    THEN excluded.position_seconds ELSE watch_progress.position_seconds END,
                duration_seconds = CASE WHEN excluded.last_watched_at > watch_progress.last_watched_at
                    THEN excluded.duration_seconds ELSE watch_progress.duration_seconds END,
                completed = MAX(watch_progress.completed, excluded.completed),
                last_watched_at = MAX(watch_progress.last_watched_at, excluded.last_watched_at)
            "#
        )))
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        sqlx::query(sqlx::AssertSqlSafe(format!(
            r#"
            WITH matches AS ({MATCHES})
            INSERT OR IGNORE INTO collection_items (collection_id, media_item_id, position, added_at)
            SELECT vc.collection_id, mt.target_id, vc.position, vc.added_at
            FROM matches mt
            JOIN vanished_collection_items vc ON vc.vanished_file_id = mt.note_id
            "#
        )))
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        let applied = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM vanished_files WHERE id IN (SELECT note_id FROM ({MATCHES}))"
        )))
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?
        .rows_affected();

        sqlx::query("DELETE FROM vanished_files WHERE vanished_at < ?1")
            .bind(fmt_ts(Utc::now() - chrono::Duration::days(30)))
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;

        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(applied)
    }

    /// Insert or update a physical media file record.
    pub async fn upsert_media_file(&self, file: &MediaFile) -> CaramelResult<()> {
        sqlx::query(
            r#"
            INSERT INTO media_files (
                id, media_item_id, path, size_bytes, container,
                duration_seconds, bitrate_bps, modified_at, created_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(id) DO UPDATE SET
                media_item_id = excluded.media_item_id,
                path = excluded.path,
                size_bytes = excluded.size_bytes,
                container = excluded.container,
                duration_seconds = excluded.duration_seconds,
                bitrate_bps = excluded.bitrate_bps,
                modified_at = excluded.modified_at
            "#,
        )
        .bind(file.id.to_string())
        .bind(file.media_item_id.to_string())
        .bind(&file.path)
        .bind(file.size_bytes)
        .bind(&file.container)
        .bind(file.duration_seconds)
        .bind(file.bitrate_bps)
        .bind(fmt_ts(file.modified_at))
        .bind(fmt_ts(file.created_at))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(())
    }

    /// Atomically replace all tracks for a given media file.
    pub async fn replace_media_tracks(
        &self,
        media_file_id: Uuid,
        tracks: &[MediaTrack],
    ) -> CaramelResult<()> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;

        sqlx::query("DELETE FROM media_tracks WHERE media_file_id = ?1")
            .bind(media_file_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        insert_media_tracks(&mut tx, media_file_id, tracks).await?;

        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Atomically replace only the external subtitle tracks (files next to the video) of a
    /// media file, keeping the streams read from the container.
    pub async fn replace_external_subtitle_tracks(
        &self,
        media_file_id: Uuid,
        tracks: &[MediaTrack],
    ) -> CaramelResult<()> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;

        sqlx::query(
            "DELETE FROM media_tracks WHERE media_file_id = ?1 AND external_path IS NOT NULL",
        )
        .bind(media_file_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;
        insert_media_tracks(&mut tx, media_file_id, tracks).await?;

        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    /// External subtitle paths of every file in a library, keyed by `media_files.id`.
    pub async fn list_library_external_subtitle_paths(
        &self,
        library_id: Uuid,
    ) -> CaramelResult<HashMap<Uuid, Vec<String>>> {
        let rows = sqlx::query(
            r#"
            SELECT t.media_file_id, t.external_path
            FROM media_tracks t
            JOIN media_files f ON f.id = t.media_file_id
            JOIN media_items m ON m.id = f.media_item_id
            WHERE m.library_id = ?1 AND t.external_path IS NOT NULL
            ORDER BY t.stream_index ASC
            "#,
        )
        .bind(library_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut out: HashMap<Uuid, Vec<String>> = HashMap::new();
        for row in &rows {
            let file_id: String = row.try_get("media_file_id").map_err(map_sqlx_err)?;
            let path: String = row.try_get("external_path").map_err(map_sqlx_err)?;
            out.entry(parse_uuid(&file_id, "media_tracks.media_file_id")?)
                .or_default()
                .push(path);
        }
        Ok(out)
    }

    /// Fetch one elementary stream by its ID.
    pub async fn get_media_track(&self, id: Uuid) -> CaramelResult<Option<MediaTrack>> {
        let row = sqlx::query(
            r#"
            SELECT
                id, media_file_id, stream_index, kind, codec, language, title,
                is_default, is_forced, width, height, hdr_format, dv_profile,
                channels, bitrate_bps, atmos, external_path
            FROM media_tracks
            WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.as_ref().map(row_to_media_track).transpose()
    }

    /// List all elementary streams for a media file ordered by `stream_index`.
    pub async fn list_media_tracks(&self, media_file_id: Uuid) -> CaramelResult<Vec<MediaTrack>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, media_file_id, stream_index, kind, codec, language, title,
                is_default, is_forced, width, height, hdr_format, dv_profile,
                channels, bitrate_bps, atmos, external_path
            FROM media_tracks
            WHERE media_file_id = ?1
            ORDER BY stream_index ASC
            "#,
        )
        .bind(media_file_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_track).collect()
    }

    /// Batch-load all elementary streams for multiple media files, grouped by `media_file_id`
    /// and ordered by `stream_index` within each file.
    pub async fn list_media_tracks_for_files(
        &self,
        file_ids: &[Uuid],
    ) -> CaramelResult<HashMap<Uuid, Vec<MediaTrack>>> {
        if file_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = unique_ids(file_ids);
        let mut out: HashMap<Uuid, Vec<MediaTrack>> = HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 1);
            let sql = format!(
                r#"
                SELECT
                    id, media_file_id, stream_index, kind, codec, language, title,
                    is_default, is_forced, width, height, hdr_format, dv_profile,
                    channels, bitrate_bps, atmos, external_path
                FROM media_tracks
                WHERE media_file_id IN ({placeholders})
                ORDER BY stream_index ASC
                "#
            );
            // Only generated `?N` placeholders are interpolated; every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let track = row_to_media_track(row)?;
                out.entry(track.media_file_id).or_default().push(track);
            }
        }
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // Genres
    // -------------------------------------------------------------------------

    /// Atomically replace the genres of a media item (in the given order) and remember that
    /// they have been looked up, even when the list is empty.
    pub async fn replace_media_genres(
        &self,
        media_item_id: Uuid,
        genres: &[String],
    ) -> CaramelResult<()> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;

        sqlx::query("DELETE FROM media_genres WHERE media_item_id = ?1")
            .bind(media_item_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;

        let mut order: i64 = 0;
        for genre in genres {
            let name = genre.trim();
            if name.is_empty() {
                continue;
            }
            // The same name twice (any letter case) is stored once.
            sqlx::query(
                r#"
                INSERT OR IGNORE INTO media_genres (media_item_id, name, display_order)
                VALUES (?1, ?2, ?3)
                "#,
            )
            .bind(media_item_id.to_string())
            .bind(name)
            .bind(order)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
            order += 1;
        }

        sqlx::query("UPDATE media_items SET genres_synced = 1 WHERE id = ?1")
            .bind(media_item_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;

        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Batch-load genres for multiple media items, grouped by `media_item_id`, in stored order.
    pub async fn list_media_genres_for_items(
        &self,
        item_ids: &[Uuid],
    ) -> CaramelResult<HashMap<Uuid, Vec<String>>> {
        if item_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = unique_ids(item_ids);
        let mut out: HashMap<Uuid, Vec<String>> = HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 1);
            let sql = format!(
                r#"
                SELECT media_item_id, name
                FROM media_genres
                WHERE media_item_id IN ({placeholders})
                ORDER BY media_item_id, display_order ASC, name ASC
                "#
            );
            // Only generated `?N` placeholders are interpolated; every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let id_str: String = row.try_get("media_item_id").map_err(map_sqlx_err)?;
                let id = parse_uuid(&id_str, "media_genres.media_item_id")?;
                out.entry(id)
                    .or_default()
                    .push(row.try_get("name").map_err(map_sqlx_err)?);
            }
        }
        Ok(out)
    }

    /// Genres of every media item that has some, grouped by `media_item_id`, in stored order.
    pub async fn list_all_media_genres(&self) -> CaramelResult<HashMap<Uuid, Vec<String>>> {
        let rows = sqlx::query(
            r#"
            SELECT media_item_id, name
            FROM media_genres
            ORDER BY media_item_id, display_order ASC, name ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut out: HashMap<Uuid, Vec<String>> = HashMap::new();
        for row in &rows {
            let id_str: String = row.try_get("media_item_id").map_err(map_sqlx_err)?;
            let id = parse_uuid(&id_str, "media_genres.media_item_id")?;
            out.entry(id)
                .or_default()
                .push(row.try_get("name").map_err(map_sqlx_err)?);
        }
        Ok(out)
    }

    /// Languages of the audio or subtitle tracks (`kind` is `audio` or `subtitle`) of every
    /// title, by title id: the codes as stored, lowercased; a track without one counts as `und`
    /// (as in Jellyfin 12.4).
    pub async fn list_item_track_languages(
        &self,
        kind: &str,
    ) -> CaramelResult<HashMap<Uuid, Vec<String>>> {
        let rows = sqlx::query(
            r#"
            SELECT DISTINCT f.media_item_id AS media_item_id,
                   CASE WHEN t.language IS NULL OR trim(t.language) = '' THEN 'und' ELSE lower(trim(t.language)) END AS language
            FROM media_tracks t
            JOIN media_files f ON f.id = t.media_file_id
            WHERE t.kind = ?1
            ORDER BY media_item_id, language
            "#,
        )
        .bind(kind)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut out: HashMap<Uuid, Vec<String>> = HashMap::new();
        for row in &rows {
            let id_str: String = row.try_get("media_item_id").map_err(map_sqlx_err)?;
            let id = parse_uuid(&id_str, "media_files.media_item_id")?;
            out.entry(id)
                .or_default()
                .push(row.try_get("language").map_err(map_sqlx_err)?);
        }
        Ok(out)
    }

    /// Distinct languages (lowercased; `und` for a track without one) of the audio or subtitle
    /// tracks (`kind` is `audio` or `subtitle`) of the titles of `item_kinds`, in one
    /// library or in all of them. One query: no title is loaded.
    pub async fn list_track_languages_of(
        &self,
        kind: &str,
        library_id: Option<Uuid>,
        item_kinds: &[MediaKind],
    ) -> CaramelResult<Vec<String>> {
        if item_kinds.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = (0..item_kinds.len())
            .map(|i| format!("?{}", i + 3))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            r#"
            SELECT DISTINCT CASE WHEN t.language IS NULL OR trim(t.language) = '' THEN 'und' ELSE lower(trim(t.language)) END AS language
            FROM media_tracks t
            JOIN media_files f ON f.id = t.media_file_id
            JOIN media_items i ON i.id = f.media_item_id
            WHERE t.kind = ?1
              AND (?2 IS NULL OR i.library_id = ?2)
              AND i.kind IN ({placeholders})
            ORDER BY language
            "#
        );
        // Only generated `?N` placeholders are interpolated; every value is bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(kind)
            .bind(library_id.map(|id| id.to_string()));
        for k in item_kinds {
            query = query.bind(k.as_str());
        }
        let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
        rows.iter()
            .map(|row| row.try_get("language").map_err(map_sqlx_err))
            .collect()
    }

    /// Movies and series of `library` matched on TMDB whose texts are in another language
    /// than `language` (`NULL` counts as `en-US`, the only language before the setting).
    pub async fn list_titles_in_other_language(
        &self,
        library_id: Uuid,
        language: &str,
    ) -> CaramelResult<Vec<Uuid>> {
        let rows = sqlx::query(
            "SELECT id FROM media_items \
             WHERE library_id = ?1 AND kind IN ('movie', 'series') AND tmdb_id IS NOT NULL \
             AND COALESCE(metadata_language, 'en-US') <> ?2",
        )
        .bind(library_id.to_string())
        .bind(language)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        rows.iter()
            .map(|row| {
                let raw: String = row.try_get("id").map_err(map_sqlx_err)?;
                Uuid::parse_str(&raw)
                    .map_err(|err| CaramelError::Database(format!("invalid media item id: {err}")))
            })
            .collect()
    }

    /// The original language of a movie or series (ISO 639-1), `None` when unknown (`CAR-313`).
    pub async fn get_original_language(
        &self,
        media_item_id: Uuid,
    ) -> CaramelResult<Option<String>> {
        let language: Option<Option<String>> =
            sqlx::query_scalar("SELECT original_language FROM media_items WHERE id = ?1")
                .bind(media_item_id.to_string())
                .fetch_optional(&self.pool)
                .await
                .map_err(map_sqlx_err)?;
        // `""`: TMDB gave none (stored so it is not asked again).
        Ok(language.flatten().filter(|l| !l.is_empty()))
    }

    /// Record a title's original language (`None` clears it).
    pub async fn set_original_language(
        &self,
        media_item_id: Uuid,
        language: Option<&str>,
    ) -> CaramelResult<()> {
        sqlx::query("UPDATE media_items SET original_language = ?2 WHERE id = ?1")
            .bind(media_item_id.to_string())
            .bind(language)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Movies and series of `library` matched on TMDB whose original language is not stored
    /// yet (enriched before it was).
    pub async fn list_titles_without_original_language(
        &self,
        library_id: Uuid,
    ) -> CaramelResult<Vec<Uuid>> {
        let rows = sqlx::query(
            "SELECT id FROM media_items \
             WHERE library_id = ?1 AND kind IN ('movie', 'series') AND tmdb_id IS NOT NULL \
             AND original_language IS NULL",
        )
        .bind(library_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        rows.iter()
            .map(|row| {
                let raw: String = row.try_get("id").map_err(map_sqlx_err)?;
                Uuid::parse_str(&raw)
                    .map_err(|err| CaramelError::Database(format!("invalid media item id: {err}")))
            })
            .collect()
    }

    /// Record the language of a title's texts (see [`Self::list_titles_in_other_language`]).
    pub async fn set_metadata_language(
        &self,
        media_item_id: Uuid,
        language: &str,
    ) -> CaramelResult<()> {
        sqlx::query("UPDATE media_items SET metadata_language = ?2 WHERE id = ?1")
            .bind(media_item_id.to_string())
            .bind(language)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Replace a title's texts, touching nothing else, so a pass running beside a scan cannot
    /// overwrite what the scan just saved. `None` keeps the stored value.
    pub async fn set_title_texts(
        &self,
        media_item_id: Uuid,
        title: Option<&str>,
        sort_title: Option<&str>,
        overview: Option<&str>,
        tagline: Option<&str>,
        language: &str,
    ) -> CaramelResult<()> {
        sqlx::query(
            "UPDATE media_items SET \
             title = COALESCE(?2, title), sort_title = COALESCE(?3, sort_title), \
             overview = COALESCE(?4, overview), tagline = COALESCE(?5, tagline), \
             metadata_language = ?6, updated_at = ?7 \
             WHERE id = ?1",
        )
        .bind(media_item_id.to_string())
        .bind(title)
        .bind(sort_title)
        .bind(overview)
        .bind(tagline)
        .bind(language)
        .bind(fmt_ts(Utc::now()))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Remember that a title's genres were looked up and none was found, without touching
    /// its genres: a title whose genres were saved in the meantime keeps them.
    pub async fn mark_genres_looked_up(&self, media_item_id: Uuid) -> CaramelResult<()> {
        sqlx::query("UPDATE media_items SET genres_synced = 1 WHERE id = ?1 AND genres_synced = 0")
            .bind(media_item_id.to_string())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Store TMDB's score and vote count for a title, touching nothing else, so a backfill
    /// running beside a scan cannot overwrite what the scan just saved.
    pub async fn set_tmdb_rating(
        &self,
        media_item_id: Uuid,
        rating: f64,
        votes: i64,
    ) -> CaramelResult<()> {
        sqlx::query("UPDATE media_items SET rating = ?2, rating_votes = ?3 WHERE id = ?1")
            .bind(media_item_id.to_string())
            .bind(rating)
            .bind(votes)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Ask for a title's genres again at the next genre backfill, unless it has some.
    pub async fn clear_genre_sync_if_no_genres(&self, media_item_id: Uuid) -> CaramelResult<()> {
        sqlx::query(
            "UPDATE media_items SET genres_synced = 0 \
             WHERE id = ?1 AND genres_synced = 1 \
               AND NOT EXISTS (SELECT 1 FROM media_genres g WHERE g.media_item_id = media_items.id)",
        )
        .bind(media_item_id.to_string())
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// How many movies and series of a library never had their genres looked up.
    pub async fn count_library_items_without_genre_sync(
        &self,
        library_id: Uuid,
    ) -> CaramelResult<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM media_items \
             WHERE library_id = ?1 AND kind IN ('movie', 'series') AND genres_synced = 0",
        )
        .bind(library_id.to_string())
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx_err)
    }

    /// Forget that the genres of the titles left without any were looked up, so the next
    /// genre backfill asks again (used when the TMDB key changes). Returns how many titles.
    pub async fn reset_genre_sync_for_items_without_genres(&self) -> CaramelResult<u64> {
        let result = sqlx::query(
            "UPDATE media_items SET genres_synced = 0 \
             WHERE genres_synced = 1 AND kind IN ('movie', 'series') \
               AND NOT EXISTS (SELECT 1 FROM media_genres g WHERE g.media_item_id = media_items.id)",
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(result.rows_affected())
    }

    /// Movies and series of a library whose genres have never been looked up.
    pub async fn list_library_items_without_genre_sync(
        &self,
        library_id: Uuid,
    ) -> CaramelResult<Vec<MediaItem>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            WHERE library_id = ?1 AND kind IN ('movie', 'series') AND genres_synced = 0
            ORDER BY sort_title COLLATE NOCASE ASC
            "#,
        )
        .bind(library_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    // -------------------------------------------------------------------------
    // Credits (Director / Creator always first)
    // -------------------------------------------------------------------------

    /// Atomically replace all credits for a media item.
    pub async fn replace_media_credits(
        &self,
        media_item_id: Uuid,
        credits: &[PersonCredit],
    ) -> CaramelResult<()> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;

        sqlx::query("DELETE FROM media_credits WHERE media_item_id = ?1")
            .bind(media_item_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;

        for credit in credits {
            sqlx::query(
                r#"
                INSERT INTO media_credits (
                    id, media_item_id, person_name, role, character_name, profile_path, display_order
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                "#,
            )
            .bind(credit.id.to_string())
            .bind(media_item_id.to_string())
            .bind(&credit.person_name)
            .bind(credit.role.as_str())
            .bind(&credit.character_name)
            .bind(&credit.profile_path)
            .bind(credit.display_order)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        }

        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    /// List credits for a media item with Directors and Creators always sorted first,
    /// followed by Actors ordered by `display_order`.
    pub async fn list_media_credits(
        &self,
        media_item_id: Uuid,
    ) -> CaramelResult<Vec<PersonCredit>> {
        let rows = sqlx::query(
            r#"
            SELECT id, media_item_id, person_name, role, character_name, profile_path, display_order
            FROM media_credits
            WHERE media_item_id = ?1
            ORDER BY
                CASE role
                    WHEN 'director' THEN 0
                    WHEN 'creator' THEN 1
                    ELSE 2
                END ASC,
                display_order ASC,
                person_name COLLATE NOCASE ASC
            "#,
        )
        .bind(media_item_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_credit).collect()
    }

    /// Batch-load credits for multiple media items, grouped by `media_item_id`, with Directors
    /// and Creators always sorted first followed by Actors ordered by `display_order`.
    pub async fn list_media_credits_for_items(
        &self,
        item_ids: &[Uuid],
    ) -> CaramelResult<HashMap<Uuid, Vec<PersonCredit>>> {
        self.credits_for_items(item_ids, "").await
    }

    /// Directors and creators only, grouped by `media_item_id`: what a card of a list names
    /// (a film has one or two of them and dozens of actors).
    pub async fn list_media_makers_for_items(
        &self,
        item_ids: &[Uuid],
    ) -> CaramelResult<HashMap<Uuid, Vec<PersonCredit>>> {
        self.credits_for_items(item_ids, "AND role IN ('director', 'creator')")
            .await
    }

    /// `role_filter` is one of the two fixed SQL fragments above, never user input.
    async fn credits_for_items(
        &self,
        item_ids: &[Uuid],
        role_filter: &'static str,
    ) -> CaramelResult<HashMap<Uuid, Vec<PersonCredit>>> {
        if item_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = unique_ids(item_ids);
        let mut out: HashMap<Uuid, Vec<PersonCredit>> = HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 1);
            let sql = format!(
                r#"
                SELECT id, media_item_id, person_name, role, character_name, profile_path, display_order
                FROM media_credits
                WHERE media_item_id IN ({placeholders}) {role_filter}
                ORDER BY
                    CASE role
                        WHEN 'director' THEN 0
                        WHEN 'creator' THEN 1
                        ELSE 2
                    END ASC,
                    display_order ASC,
                    person_name COLLATE NOCASE ASC
                "#
            );
            // Only generated `?N` placeholders and a fixed role filter are interpolated;
            // every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let credit = row_to_credit(row)?;
                out.entry(credit.media_item_id).or_default().push(credit);
            }
        }
        Ok(out)
    }

    /// Whether any credit references the TMDB image `file_name` (e.g. `abc123.jpg`), either as a
    /// bare TMDB path (`/abc123.jpg`) or as a full CDN URL ending in `/abc123.jpg`.
    ///
    /// Used to only fetch person photos that belong to the library. `file_name` must be
    /// validated by the caller (alphanumeric stem and extension) so it holds no `LIKE` wildcards.
    pub async fn credit_profile_file_exists(&self, file_name: &str) -> CaramelResult<bool> {
        let found: Option<i64> = sqlx::query_scalar(
            r#"
            SELECT 1 FROM media_credits
            WHERE profile_path = ?1 OR profile_path LIKE ?2
            LIMIT 1
            "#,
        )
        .bind(format!("/{file_name}"))
        .bind(format!("%/{file_name}"))
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(found.is_some())
    }

    // -------------------------------------------------------------------------
    // Users & Argon2id authentication
    // -------------------------------------------------------------------------

    /// Create a new user account, hashing the password with Argon2id.
    pub async fn create_user(
        &self,
        username: &str,
        display_name: &str,
        password: &str,
        role: UserRole,
    ) -> CaramelResult<User> {
        self.insert_user(username, display_name, password, role, false)
            .await?
            .ok_or_else(|| CaramelError::Internal("user insert affected no row".to_owned()))
    }

    /// Create the very first account, as admin, only while the server has no user at all.
    ///
    /// `None` when an account already exists. The check and the insert are one SQL
    /// statement: two first-run setups racing each other cannot both get an admin account
    /// (the password hash, which takes a while, is computed before it).
    pub async fn create_first_admin(
        &self,
        username: &str,
        display_name: &str,
        password: &str,
    ) -> CaramelResult<Option<User>> {
        self.insert_user(username, display_name, password, UserRole::Admin, true)
            .await
    }

    async fn insert_user(
        &self,
        username: &str,
        display_name: &str,
        password: &str,
        role: UserRole,
        only_if_no_user: bool,
    ) -> CaramelResult<Option<User>> {
        let username = username.trim();
        if username.is_empty() {
            return Err(CaramelError::Validation(
                "username must not be empty".to_owned(),
            ));
        }

        let password_owned = password.to_owned();
        let password_hash = tokio::task::spawn_blocking(move || hash_password(&password_owned))
            .await
            .map_err(|err| {
                CaramelError::Internal(format!("password hashing task panicked: {err}"))
            })??;
        let now = Utc::now();
        let user = User {
            id: Uuid::new_v4(),
            username: username.to_owned(),
            display_name: display_name.to_owned(),
            role,
            show_night_mode_tracks: true,
            prefer_direct_play: true,
            prefer_original_audio: true,
            auto_subtitles: true,
            created_at: now,
            updated_at: now,
        };

        let result = sqlx::query(
            r#"
            INSERT INTO users (id, username, display_name, password_hash, role, show_night_mode_tracks, created_at, updated_at)
            SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8
            WHERE ?9 = 0 OR NOT EXISTS (SELECT 1 FROM users)
            "#,
        )
        .bind(user.id.to_string())
        .bind(&user.username)
        .bind(&user.display_name)
        .bind(password_hash)
        .bind(user.role.as_str())
        .bind(i64::from(user.show_night_mode_tracks))
        .bind(fmt_ts(user.created_at))
        .bind(fmt_ts(user.updated_at))
        .bind(i64::from(only_if_no_user))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok((result.rows_affected() > 0).then_some(user))
    }

    /// Look up a user by username (case-insensitive).
    pub async fn get_user_by_username(&self, username: &str) -> CaramelResult<Option<User>> {
        let row = sqlx::query(
            r#"
            SELECT id, username, display_name, role, show_night_mode_tracks,
                   prefer_direct_play, prefer_original_audio, auto_subtitles, created_at, updated_at
            FROM users
            WHERE username = ?1
            "#,
        )
        .bind(username.trim())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.as_ref().map(row_to_user).transpose()
    }

    /// Authenticate a user by username and plaintext password via Argon2id.
    ///
    /// Returns `Ok(Some((user, session_epoch)))` on valid credentials, or `Ok(None)` if the
    /// user does not exist or the password does not match. The epoch comes from the same row
    /// as the verified hash, so a token signed with it dies with that password: a password
    /// change that lands while Argon2 runs cannot hand the old password a fresh session.
    ///
    /// `guard` is moved into the blocking Argon2 task and dropped only when the hash is done,
    /// even if the caller's future is dropped first (client gone). Pass a semaphore permit to
    /// bound concurrent checks, or `()`.
    pub async fn authenticate_user<G: Send + 'static>(
        &self,
        username: &str,
        password: &str,
        guard: G,
    ) -> CaramelResult<Option<(User, i64)>> {
        let row = sqlx::query(
            r#"
            SELECT id, username, display_name, password_hash, role, show_night_mode_tracks,
                   prefer_direct_play, prefer_original_audio, auto_subtitles,
                   created_at, updated_at, session_epoch
            FROM users
            WHERE username = ?1
            "#,
        )
        .bind(username.trim())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let Some(row) = row else {
            // Spend the same Argon2id time as a real check, so response timing does not
            // reveal which usernames exist.
            let password_owned = password.to_owned();
            let _ = tokio::task::spawn_blocking(move || {
                let _guard = guard;
                verify_password(&password_owned, dummy_password_hash())
            })
            .await;
            return Ok(None);
        };

        let password_hash: String = row.try_get("password_hash").map_err(map_sqlx_err)?;
        let password_owned = password.to_owned();
        let valid = tokio::task::spawn_blocking(move || {
            let _guard = guard;
            verify_password(&password_owned, &password_hash)
        })
        .await
        .map_err(|err| {
            CaramelError::Internal(format!("password verification task panicked: {err}"))
        })??;
        if !valid {
            return Ok(None);
        }

        let epoch: i64 = row.try_get("session_epoch").map_err(map_sqlx_err)?;
        Ok(Some((row_to_user(&row)?, epoch)))
    }

    /// Returns `true` if at least one user account exists (used for first-run setup detection).
    pub async fn has_any_user(&self) -> CaramelResult<bool> {
        let exists: i64 = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users LIMIT 1)")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        Ok(exists != 0)
    }

    // -------------------------------------------------------------------------
    // Watch progress
    // -------------------------------------------------------------------------

    /// Insert or update a user's playback progress for a media item.
    pub async fn upsert_watch_progress(&self, progress: &WatchProgress) -> CaramelResult<()> {
        sqlx::query(
            r#"
            INSERT INTO watch_progress (
                user_id, media_item_id, position_seconds, duration_seconds, completed, last_watched_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(user_id, media_item_id) DO UPDATE SET
                position_seconds = excluded.position_seconds,
                duration_seconds = excluded.duration_seconds,
                completed = excluded.completed,
                last_watched_at = excluded.last_watched_at
            "#,
        )
        .bind(progress.user_id.to_string())
        .bind(progress.media_item_id.to_string())
        .bind(progress.position_seconds)
        .bind(progress.duration_seconds)
        .bind(i64::from(progress.completed))
        .bind(fmt_ts(progress.last_watched_at))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(())
    }

    /// Fetch watch progress for a specific `(user_id, media_item_id)` pair.
    pub async fn get_watch_progress(
        &self,
        user_id: Uuid,
        media_item_id: Uuid,
    ) -> CaramelResult<Option<WatchProgress>> {
        let row = sqlx::query(
            r#"
            SELECT user_id, media_item_id, position_seconds, duration_seconds, completed, last_watched_at
            FROM watch_progress
            WHERE user_id = ?1 AND media_item_id = ?2
            "#,
        )
        .bind(user_id.to_string())
        .bind(media_item_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.as_ref().map(row_to_watch_progress).transpose()
    }

    /// Batch-load watch progress for a user across multiple media items, keyed by `media_item_id`.
    pub async fn get_watch_progress_for_items(
        &self,
        user_id: Uuid,
        item_ids: &[Uuid],
    ) -> CaramelResult<HashMap<Uuid, WatchProgress>> {
        if item_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = unique_ids(item_ids);
        let user_id_str = user_id.to_string();
        let mut out: HashMap<Uuid, WatchProgress> = HashMap::new();
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 2);
            let sql = format!(
                r#"
                SELECT user_id, media_item_id, position_seconds, duration_seconds, completed, last_watched_at
                FROM watch_progress
                WHERE user_id = ?1 AND media_item_id IN ({placeholders})
                "#
            );
            // Only generated `?N` placeholders are interpolated; every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(&user_id_str);
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let wp = row_to_watch_progress(row)?;
                out.insert(wp.media_item_id, wp);
            }
        }
        Ok(out)
    }

    /// Whether a user has watched every episode of a series (and the series has at least one).
    pub async fn is_series_watched(&self, user_id: Uuid, series_id: Uuid) -> CaramelResult<bool> {
        let row = sqlx::query(
            r#"
            SELECT
                COUNT(*) AS total,
                COALESCE(SUM(CASE WHEN wp.completed != 0 THEN 1 ELSE 0 END), 0) AS watched
            FROM media_items season
            CROSS JOIN media_items ep ON ep.parent_id = season.id AND ep.kind = 'episode'
            LEFT JOIN watch_progress wp
                ON wp.media_item_id = ep.id AND wp.user_id = ?1
            WHERE season.parent_id = ?2
            "#,
        )
        .bind(user_id.to_string())
        .bind(series_id.to_string())
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let total: i64 = row.try_get("total").map_err(map_sqlx_err)?;
        let watched: i64 = row.try_get("watched").map_err(map_sqlx_err)?;
        Ok(total > 0 && watched == total)
    }

    /// Batch version of [`Self::is_series_watched`]: returns the subset of `series_ids`
    /// where the user has watched every episode (and the series has at least one episode).
    pub async fn are_series_watched(
        &self,
        user_id: Uuid,
        series_ids: &[Uuid],
    ) -> CaramelResult<HashSet<Uuid>> {
        if series_ids.is_empty() {
            return Ok(HashSet::new());
        }
        let ids = unique_ids(series_ids);
        let user_id_str = user_id.to_string();
        let mut out = HashSet::new();
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 2);
            let sql = format!(
                r#"
                SELECT season.parent_id AS series_id
                FROM media_items season
                CROSS JOIN media_items ep ON ep.parent_id = season.id AND ep.kind = 'episode'
                LEFT JOIN watch_progress wp
                    ON wp.media_item_id = ep.id AND wp.user_id = ?1
                WHERE season.parent_id IN ({placeholders})
                GROUP BY season.parent_id
                HAVING COUNT(*) > 0
                   AND COALESCE(SUM(CASE WHEN wp.completed != 0 THEN 1 ELSE 0 END), 0) = COUNT(*)
                "#
            );
            // Only generated `?N` placeholders are interpolated; every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(&user_id_str);
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let id_str: String = row.try_get("series_id").map_err(map_sqlx_err)?;
                out.insert(parse_uuid(&id_str, "media_items.parent_id")?);
            }
        }
        Ok(out)
    }

    /// List every watch progress row of a user (used to fill per-item user data in bulk).
    pub async fn list_user_watch_progress(
        &self,
        user_id: Uuid,
    ) -> CaramelResult<Vec<WatchProgress>> {
        let rows = sqlx::query(
            r#"
            SELECT user_id, media_item_id, position_seconds, duration_seconds, completed, last_watched_at
            FROM watch_progress
            WHERE user_id = ?1
            "#,
        )
        .bind(user_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_watch_progress).collect()
    }

    /// Every series a user has watched to the end (each of its episodes is completed).
    ///
    /// Starts from what the user watched, not from the catalog: its cost follows the
    /// user's history, where [`Database::are_series_watched`] reads every episode of the
    /// series it is asked about.
    pub async fn list_watched_series(&self, user_id: Uuid) -> CaramelResult<HashSet<Uuid>> {
        let rows = sqlx::query(
            r#"
            SELECT season.parent_id AS series_id
            FROM watch_progress wp
            CROSS JOIN media_items ep ON ep.id = wp.media_item_id AND ep.kind = 'episode'
            CROSS JOIN media_items season ON season.id = ep.parent_id
            WHERE wp.user_id = ?1 AND wp.completed != 0 AND season.parent_id IS NOT NULL
            GROUP BY season.parent_id
            HAVING COUNT(*) = (
                SELECT COUNT(*)
                FROM media_items s
                CROSS JOIN media_items e ON e.parent_id = s.id AND e.kind = 'episode'
                WHERE s.parent_id = season.parent_id
            )
            "#,
        )
        .bind(user_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut out = HashSet::with_capacity(rows.len());
        for row in &rows {
            let id_str: String = row.try_get("series_id").map_err(map_sqlx_err)?;
            out.insert(parse_uuid(&id_str, "media_items.parent_id")?);
        }
        Ok(out)
    }

    /// Count user accounts (0 before the first-run setup).
    pub async fn count_users(&self) -> CaramelResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx_err)
    }

    /// Playback sessions whose progress was saved at or after `since` and that are not
    /// finished, newest first (players save progress every few seconds while playing).
    pub async fn list_active_playback(
        &self,
        since: DateTime<Utc>,
        limit: i64,
    ) -> CaramelResult<Vec<ActivePlayback>> {
        let rows = sqlx::query(
            r#"
            SELECT
                u.display_name AS user_name,
                u.username AS username,
                m.title AS title,
                CASE
                    WHEN gp.kind = 'series' THEN gp.title
                    WHEN p.kind = 'series' THEN p.title
                END AS series_title,
                COALESCE(m.season_number, p.season_number) AS season_number,
                m.episode_number AS episode_number,
                wp.position_seconds AS position_seconds,
                wp.duration_seconds AS duration_seconds
            FROM watch_progress wp
            JOIN users u ON u.id = wp.user_id
            JOIN media_items m ON m.id = wp.media_item_id
            LEFT JOIN media_items p ON p.id = m.parent_id
            LEFT JOIN media_items gp ON gp.id = p.parent_id
            WHERE wp.completed = 0 AND wp.last_watched_at >= ?1
            ORDER BY wp.last_watched_at DESC
            LIMIT ?2
            "#,
        )
        .bind(fmt_ts(since))
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter()
            .map(|row| {
                Ok(ActivePlayback {
                    user_name: row.try_get("user_name").map_err(map_sqlx_err)?,
                    username: row.try_get("username").map_err(map_sqlx_err)?,
                    title: row.try_get("title").map_err(map_sqlx_err)?,
                    series_title: row.try_get("series_title").map_err(map_sqlx_err)?,
                    season_number: row.try_get("season_number").map_err(map_sqlx_err)?,
                    episode_number: row.try_get("episode_number").map_err(map_sqlx_err)?,
                    position_seconds: row.try_get("position_seconds").map_err(map_sqlx_err)?,
                    duration_seconds: row.try_get("duration_seconds").map_err(map_sqlx_err)?,
                })
            })
            .collect()
    }

    /// List media items of the given kinds, optionally restricted to one library, sorted by title.
    pub async fn list_media_items_of_kinds(
        &self,
        library_id: Option<Uuid>,
        kinds: &[MediaKind],
    ) -> CaramelResult<Vec<MediaItem>> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = (0..kinds.len())
            .map(|i| format!("?{}", i + 2))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            WHERE (?1 IS NULL OR library_id = ?1) AND kind IN ({placeholders})
            ORDER BY sort_title COLLATE NOCASE ASC
            "#
        );
        // Only generated `?N` placeholders are interpolated; every value is bound.
        let mut query =
            sqlx::query(sqlx::AssertSqlSafe(sql)).bind(library_id.map(|id| id.to_string()));
        for kind in kinds {
            query = query.bind(kind.as_str());
        }
        let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// Movies and series a user has started or finished, most recently watched first. An
    /// episode counts for its series (each title appears once). Used to learn the user's
    /// favourite genres for the home hero.
    pub async fn list_watched_titles(&self, user_id: Uuid, limit: u32) -> CaramelResult<Vec<Uuid>> {
        let rows = sqlx::query(
            r#"
            SELECT title_id, MAX(last_watched_at) AS last_watched
            FROM (
                SELECT
                    CASE
                        WHEN m.kind IN ('movie', 'series') THEN m.id
                        WHEN p.kind IN ('movie', 'series') THEN p.id
                        WHEN g.kind IN ('movie', 'series') THEN g.id
                    END AS title_id,
                    wp.last_watched_at AS last_watched_at
                FROM watch_progress wp
                JOIN media_items m ON m.id = wp.media_item_id
                LEFT JOIN media_items p ON p.id = m.parent_id
                LEFT JOIN media_items g ON g.id = p.parent_id
                WHERE wp.user_id = ?1 AND (wp.completed = 1 OR wp.position_seconds > 0)
            )
            WHERE title_id IS NOT NULL
            GROUP BY title_id
            ORDER BY last_watched DESC
            LIMIT ?2
            "#,
        )
        .bind(user_id.to_string())
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter()
            .map(|row| {
                let id: String = row.try_get("title_id").map_err(map_sqlx_err)?;
                parse_uuid(&id, "watch_progress.title_id")
            })
            .collect()
    }

    /// List in-progress (not completed, `position_seconds > 0`) items for a user, most recent first.
    pub async fn list_continue_watching(
        &self,
        user_id: Uuid,
        limit: u32,
    ) -> CaramelResult<Vec<WatchProgress>> {
        let rows = sqlx::query(
            r#"
            SELECT user_id, media_item_id, position_seconds, duration_seconds, completed, last_watched_at
            FROM watch_progress
            WHERE user_id = ?1 AND completed = 0 AND position_seconds > 0
            ORDER BY last_watched_at DESC
            LIMIT ?2
            "#,
        )
        .bind(user_id.to_string())
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_watch_progress).collect()
    }

    // -------------------------------------------------------------------------
    // Additional queries for caramel-server REST API
    // -------------------------------------------------------------------------

    /// Count total configured libraries.
    pub async fn count_libraries(&self) -> CaramelResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM libraries")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx_err)
    }

    /// Count total top-level media items (movies and series).
    pub async fn count_media_items(&self) -> CaramelResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM media_items WHERE kind IN ('movie', 'series')")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx_err)
    }

    /// Count top-level media items (movies and series) belonging to a library.
    pub async fn count_library_media_items(&self, library_id: Uuid) -> CaramelResult<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM media_items WHERE library_id = ?1 AND kind IN ('movie', 'series')",
        )
        .bind(library_id.to_string())
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx_err)
    }

    /// Count top-level media items (`movie` and `series`) grouped by `library_id`.
    pub async fn count_top_level_media_by_library(&self) -> CaramelResult<HashMap<Uuid, i64>> {
        let rows = sqlx::query(
            r#"
            SELECT library_id, COUNT(*) AS cnt
            FROM media_items
            WHERE kind IN ('movie', 'series')
            GROUP BY library_id
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut out = HashMap::with_capacity(rows.len());
        for row in &rows {
            let id_str: String = row.try_get("library_id").map_err(map_sqlx_err)?;
            let count: i64 = row.try_get("cnt").map_err(map_sqlx_err)?;
            out.insert(parse_uuid(&id_str, "media_items.library_id")?, count);
        }
        Ok(out)
    }

    /// Count media items grouped by [`MediaKind`], optionally restricted to one library.
    pub async fn count_media_by_kind(
        &self,
        library_id: Option<Uuid>,
    ) -> CaramelResult<HashMap<MediaKind, i64>> {
        let rows = sqlx::query(
            r#"
            SELECT kind, COUNT(*) AS cnt
            FROM media_items
            WHERE (?1 IS NULL OR library_id = ?1)
            GROUP BY kind
            "#,
        )
        .bind(library_id.map(|id| id.to_string()))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut out = HashMap::with_capacity(rows.len());
        for row in &rows {
            let kind_str: String = row.try_get("kind").map_err(map_sqlx_err)?;
            let count: i64 = row.try_get("cnt").map_err(map_sqlx_err)?;
            out.insert(kind_str.parse::<MediaKind>()?, count);
        }
        Ok(out)
    }

    /// List distinct non-null release years for media items of the given kinds,
    /// optionally restricted to one library, sorted ascending.
    pub async fn list_distinct_years(
        &self,
        library_id: Option<Uuid>,
        kinds: &[MediaKind],
    ) -> CaramelResult<Vec<i32>> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = bind_placeholders(kinds.len(), 2);
        let sql = format!(
            r#"
            SELECT DISTINCT year
            FROM media_items
            WHERE (?1 IS NULL OR library_id = ?1)
              AND kind IN ({placeholders})
              AND year IS NOT NULL
            ORDER BY year ASC
            "#
        );
        // Only generated `?N` placeholders are interpolated; every value is bound.
        let mut query =
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(library_id.map(|id| id.to_string()));
        for kind in kinds {
            query = query.bind(kind.as_str());
        }
        query.fetch_all(&self.pool).await.map_err(map_sqlx_err)
    }

    /// List media items optionally filtered by [`MediaKind`], ordered by `sort_title`.
    /// When `kind` is `None`, returns top-level items (`movie` and `series`).
    pub async fn list_media_items(
        &self,
        kind: Option<MediaKind>,
        limit: u32,
    ) -> CaramelResult<Vec<MediaItem>> {
        let rows = if let Some(kind) = kind {
            sqlx::query(
                r#"
                SELECT
                    id, library_id, parent_id, kind, title, sort_title, original_title,
                    year, season_number, episode_number, overview, tagline, runtime_seconds,
                    rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
                FROM media_items
                WHERE kind = ?1
                ORDER BY sort_title COLLATE NOCASE ASC
                LIMIT ?2
                "#,
            )
            .bind(kind.as_str())
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?
        } else {
            sqlx::query(
                r#"
                SELECT
                    id, library_id, parent_id, kind, title, sort_title, original_title,
                    year, season_number, episode_number, overview, tagline, runtime_seconds,
                    rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
                FROM media_items
                WHERE kind IN ('movie', 'series')
                ORDER BY sort_title COLLATE NOCASE ASC
                LIMIT ?1
                "#,
            )
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?
        };

        rows.iter().map(row_to_media_item).collect()
    }

    /// List direct child media items for a parent (e.g., seasons of a series or episodes of a season).
    pub async fn list_child_media_items(&self, parent_id: Uuid) -> CaramelResult<Vec<MediaItem>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            WHERE parent_id = ?1
            ORDER BY
                COALESCE(season_number, 0) ASC,
                COALESCE(episode_number, 0) ASC,
                sort_title COLLATE NOCASE ASC
            "#,
        )
        .bind(parent_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// List the episodes of several series in one query, keyed by series ID.
    ///
    /// Each episode comes with its season's number (episodes are children of seasons, which are
    /// children of the series), ordered by season then episode.
    pub async fn list_episodes_for_series(
        &self,
        series_ids: &[Uuid],
    ) -> CaramelResult<HashMap<Uuid, Vec<(Option<i32>, MediaItem)>>> {
        if series_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = unique_ids(series_ids);
        let mut out: HashMap<Uuid, Vec<(Option<i32>, MediaItem)>> =
            HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 1);
            let sql = format!(
                r#"
                SELECT
                    s.parent_id AS series_id, s.season_number AS season_parent_number,
                    e.id, e.library_id, e.parent_id, e.kind, e.title, e.sort_title,
                    e.original_title, e.year, e.season_number, e.episode_number, e.overview,
                    e.tagline, e.runtime_seconds, e.rating, e.rating_votes, e.tmdb_id, e.imdb_id,
                    e.poster_path, e.backdrop_path, e.logo_path, e.release_date,
                    e.added_at, e.updated_at
                FROM media_items s
                CROSS JOIN media_items e ON e.parent_id = s.id AND e.kind = 'episode'
                WHERE s.parent_id IN ({placeholders}) AND s.kind = 'season'
                ORDER BY
                    COALESCE(s.season_number, 0) ASC,
                    s.sort_title COLLATE NOCASE ASC,
                    s.id ASC,
                    COALESCE(e.episode_number, 0) ASC,
                    e.sort_title COLLATE NOCASE ASC
                "#
            );
            // Only generated `?N` placeholders are interpolated; every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let series_id: String = row.try_get("series_id").map_err(map_sqlx_err)?;
                let series_id = parse_uuid(&series_id, "series_id")?;
                let season: Option<i32> =
                    row.try_get("season_parent_number").map_err(map_sqlx_err)?;
                out.entry(series_id)
                    .or_default()
                    .push((season, row_to_media_item(row)?));
            }
        }
        Ok(out)
    }

    /// One light row per episode of several series: its files' total size and the largest
    /// video track, without loading the episodes' tracks. Ordered like
    /// [`Self::list_episodes_for_series`].
    pub async fn list_series_episode_stats(
        &self,
        series_ids: &[Uuid],
    ) -> CaramelResult<Vec<SeriesEpisodeStat>> {
        if series_ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = unique_ids(series_ids);
        let mut out = Vec::new();
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 1);
            let sql = format!(
                r#"
                SELECT
                    s.parent_id AS series_id,
                    COALESCE(e.season_number, s.season_number) AS season_number,
                    e.id AS episode_id,
                    (SELECT COUNT(*) FROM media_files f WHERE f.media_item_id = e.id)
                        AS file_count,
                    (SELECT COALESCE(SUM(f.size_bytes), 0) FROM media_files f
                        WHERE f.media_item_id = e.id) AS size_bytes,
                    (SELECT MAX(t.width) FROM media_files f
                        JOIN media_tracks t ON t.media_file_id = f.id AND t.kind = 'video'
                        WHERE f.media_item_id = e.id) AS width,
                    (SELECT MAX(t.height) FROM media_files f
                        JOIN media_tracks t ON t.media_file_id = f.id AND t.kind = 'video'
                        WHERE f.media_item_id = e.id) AS height
                FROM media_items s
                CROSS JOIN media_items e ON e.parent_id = s.id AND e.kind = 'episode'
                WHERE s.parent_id IN ({placeholders}) AND s.kind = 'season'
                ORDER BY
                    COALESCE(s.season_number, 0) ASC,
                    s.sort_title COLLATE NOCASE ASC,
                    s.id ASC,
                    COALESCE(e.episode_number, 0) ASC,
                    e.sort_title COLLATE NOCASE ASC
                "#
            );
            // Only generated `?N` placeholders are interpolated; every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let series_id: String = row.try_get("series_id").map_err(map_sqlx_err)?;
                let episode_id: String = row.try_get("episode_id").map_err(map_sqlx_err)?;
                out.push(SeriesEpisodeStat {
                    series_id: parse_uuid(&series_id, "series_id")?,
                    season_number: row.try_get("season_number").map_err(map_sqlx_err)?,
                    episode_id: parse_uuid(&episode_id, "episode_id")?,
                    file_count: row.try_get("file_count").map_err(map_sqlx_err)?,
                    size_bytes: row.try_get("size_bytes").map_err(map_sqlx_err)?,
                    width: row.try_get("width").map_err(map_sqlx_err)?,
                    height: row.try_get("height").map_err(map_sqlx_err)?,
                });
            }
        }
        Ok(out)
    }

    /// The file `file_id`, its title's name, its library and whether it carries Dolby Vision
    /// Profile 7, in one query (`CAR-309`): Direct Play reads this on every range request,
    /// that is at the start and at each seek. `None` when the file, its title or its library
    /// does not exist.
    pub async fn get_playback_target(
        &self,
        file_id: Uuid,
    ) -> CaramelResult<Option<MediaPlaybackTarget>> {
        let row = sqlx::query(
            r#"
            SELECT
                f.id, f.media_item_id, f.path, f.size_bytes, f.container,
                f.duration_seconds, f.bitrate_bps, f.modified_at, f.created_at,
                i.title AS item_title,
                l.id AS library_id,
                l.root_path AS library_root_path,
                EXISTS (
                    SELECT 1 FROM media_tracks t
                    WHERE t.media_file_id = f.id AND t.kind = 'video' AND t.dv_profile = 7
                ) AS has_dv_profile_7
            FROM media_files f
            JOIN media_items i ON i.id = f.media_item_id
            JOIN libraries l ON l.id = i.library_id
            WHERE f.id = ?1
            "#,
        )
        .bind(file_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let library_id: String = row.try_get("library_id").map_err(map_sqlx_err)?;
        let has_dv_profile_7: i64 = row.try_get("has_dv_profile_7").map_err(map_sqlx_err)?;
        Ok(Some(MediaPlaybackTarget {
            file: row_to_media_file(&row)?,
            item_title: row.try_get("item_title").map_err(map_sqlx_err)?,
            library_id: parse_uuid(&library_id, "libraries.id")?,
            library_root_path: row.try_get("library_root_path").map_err(map_sqlx_err)?,
            has_dv_profile_7: has_dv_profile_7 != 0,
        }))
    }

    /// Fetch a single physical media file by its ID.
    pub async fn get_media_file(&self, id: Uuid) -> CaramelResult<Option<MediaFile>> {
        let row = sqlx::query(
            r#"
            SELECT
                id, media_item_id, path, size_bytes, container,
                duration_seconds, bitrate_bps, modified_at, created_at
            FROM media_files
            WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.as_ref().map(row_to_media_file).transpose()
    }

    /// List all physical media files associated with a specific media item.
    pub async fn list_media_files_for_item(
        &self,
        media_item_id: Uuid,
    ) -> CaramelResult<Vec<MediaFile>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, media_item_id, path, size_bytes, container,
                duration_seconds, bitrate_bps, modified_at, created_at
            FROM media_files
            WHERE media_item_id = ?1
            ORDER BY created_at ASC
            "#,
        )
        .bind(media_item_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_file).collect()
    }

    /// Batch-load all physical media files for multiple media items, grouped by `media_item_id`
    /// and ordered by `created_at ASC` within each item.
    pub async fn list_media_files_for_items(
        &self,
        item_ids: &[Uuid],
    ) -> CaramelResult<HashMap<Uuid, Vec<MediaFile>>> {
        if item_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = unique_ids(item_ids);
        let mut out: HashMap<Uuid, Vec<MediaFile>> = HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 1);
            let sql = format!(
                r#"
                SELECT
                    id, media_item_id, path, size_bytes, container,
                    duration_seconds, bitrate_bps, modified_at, created_at
                FROM media_files
                WHERE media_item_id IN ({placeholders})
                ORDER BY created_at ASC
                "#
            );
            // Only generated `?N` placeholders are interpolated; every value is bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let file = row_to_media_file(row)?;
                out.entry(file.media_item_id).or_default().push(file);
            }
        }
        Ok(out)
    }

    /// Look up a user by ID.
    pub async fn get_user_by_id(&self, id: Uuid) -> CaramelResult<Option<User>> {
        Ok(self.get_user_session(id).await?.map(|(user, _)| user))
    }

    /// Fetch a user together with their current session epoch (see migration 0004).
    ///
    /// A session token is only valid while the epoch it was signed with still matches.
    pub async fn get_user_session(&self, id: Uuid) -> CaramelResult<Option<(User, i64)>> {
        if let Some(session) = self.sessions.get(id) {
            return Ok(Some(session));
        }
        let generation = self.sessions.generation();
        let row = sqlx::query(
            r#"
            SELECT id, username, display_name, role, show_night_mode_tracks,
                   prefer_direct_play, prefer_original_audio, auto_subtitles,
                   created_at, updated_at, session_epoch
            FROM users
            WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let epoch: i64 = row.try_get("session_epoch").map_err(map_sqlx_err)?;
        let session = (row_to_user(&row)?, epoch);
        self.sessions
            .insert_if_unchanged(generation, id, session.clone());
        Ok(Some(session))
    }

    /// List every user account, oldest first (the first admin stays on top).
    pub async fn list_users(&self) -> CaramelResult<Vec<User>> {
        let rows = sqlx::query(
            r#"
            SELECT id, username, display_name, role, show_night_mode_tracks,
                   prefer_direct_play, prefer_original_audio, auto_subtitles, created_at, updated_at
            FROM users
            ORDER BY created_at ASC, username ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_user).collect()
    }

    /// Number of admin accounts (used to never remove the last one).
    pub async fn count_admins(&self) -> CaramelResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role = 'admin'")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx_err)
    }

    /// Delete a user account. Their watch progress goes with it (`ON DELETE CASCADE`).
    ///
    /// Returns `false` when no such user exists. Refuses to delete the last admin.
    pub async fn delete_user(&self, user_id: Uuid) -> CaramelResult<bool> {
        self.account_write(move |db| async move { db.delete_user_row(user_id).await })
            .await
    }

    /// Run a write to the `users` table to its end, with the session cache emptied before
    /// and after it.
    ///
    /// The write runs in its own task: a request that goes away while SQLite is still
    /// working (client gone, timeout) would otherwise skip the second emptying, and a
    /// session read in between would stay trusted although the account just changed.
    async fn account_write<T, F, Fut>(&self, write: F) -> CaramelResult<T>
    where
        T: Send + 'static,
        F: FnOnce(Self) -> Fut + Send + 'static,
        Fut: Future<Output = CaramelResult<T>> + Send + 'static,
    {
        let db = self.clone();
        tokio::spawn(async move {
            let _forget = ForgetSessions::around_a_write(Arc::clone(&db.sessions));
            write(db).await
        })
        .await
        .map_err(|err| CaramelError::Internal(format!("account write task failed: {err}")))?
    }

    async fn delete_user_row(&self, user_id: Uuid) -> CaramelResult<bool> {
        // IMMEDIATE: take the write lock before counting admins, so two admins deleting each
        // other at once cannot both pass the "not the last admin" check.
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_err)?;
        let role: Option<String> = sqlx::query_scalar("SELECT role FROM users WHERE id = ?1")
            .bind(user_id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        let Some(role) = role else {
            return Ok(false);
        };
        if role == UserRole::Admin.as_str() {
            let admins: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role = 'admin'")
                .fetch_one(&mut *tx)
                .await
                .map_err(map_sqlx_err)?;
            if admins <= 1 {
                return Err(CaramelError::Validation(
                    "the last admin account cannot be deleted".to_owned(),
                ));
            }
        }
        sqlx::query("DELETE FROM users WHERE id = ?1")
            .bind(user_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(true)
    }

    /// Fetch the earliest created admin user (used for server status overview).
    pub async fn get_primary_admin(&self) -> CaramelResult<Option<User>> {
        let row = sqlx::query(
            r#"
            SELECT id, username, display_name, role, show_night_mode_tracks,
                   prefer_direct_play, prefer_original_audio, auto_subtitles, created_at, updated_at
            FROM users
            WHERE role = 'admin'
            ORDER BY created_at ASC
            LIMIT 1
            "#,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        row.as_ref().map(row_to_user).transpose()
    }

    /// Update per-user playback preferences (Night Mode tracks, Settings › Playback and
    /// Subtitles & Audio switches). Returns the updated [`User`], or `None` if the user does
    /// not exist.
    pub async fn update_user_preferences(
        &self,
        user_id: Uuid,
        preferences: UserPreferences,
    ) -> CaramelResult<Option<User>> {
        let res = self
            .account_write(move |db| async move {
                sqlx::query(
                    r#"
                    UPDATE users
                    SET show_night_mode_tracks = ?1, prefer_direct_play = ?2,
                        prefer_original_audio = ?3, auto_subtitles = ?4, updated_at = ?5
                    WHERE id = ?6
                    "#,
                )
                .bind(i64::from(preferences.show_night_mode_tracks))
                .bind(i64::from(preferences.prefer_direct_play))
                .bind(i64::from(preferences.prefer_original_audio))
                .bind(i64::from(preferences.auto_subtitles))
                .bind(fmt_ts(Utc::now()))
                .bind(user_id.to_string())
                .execute(&db.pool)
                .await
                .map_err(map_sqlx_err)
            })
            .await?;

        if res.rows_affected() == 0 {
            return Ok(None);
        }
        self.get_user_by_id(user_id).await
    }

    /// Update a user's password hash using Argon2id and end their sessions. Returns the new
    /// session epoch, or `None` if the user does not exist.
    pub async fn update_user_password(
        &self,
        user_id: Uuid,
        new_password: &str,
    ) -> CaramelResult<Option<i64>> {
        let password_owned = new_password.to_owned();
        let password_hash = tokio::task::spawn_blocking(move || hash_password(&password_owned))
            .await
            .map_err(|err| {
                CaramelError::Internal(format!("password hashing task panicked: {err}"))
            })??;

        // Old sessions end with this write: no token signed with the previous epoch may
        // pass again once it is done.
        self.account_write(move |db| async move {
            sqlx::query_scalar::<_, i64>(
                r#"
                UPDATE users
                SET password_hash = ?1, updated_at = ?2, session_epoch = session_epoch + 1
                WHERE id = ?3
                RETURNING session_epoch
                "#,
            )
            .bind(password_hash)
            .bind(fmt_ts(Utc::now()))
            .bind(user_id.to_string())
            .fetch_optional(&db.pool)
            .await
            .map_err(map_sqlx_err)
        })
        .await
    }

    /// List the collections shown to users, with their ordered member media item IDs.
    ///
    /// Collections holding fewer than `MIN_VISIBLE_COLLECTION_ITEMS` items are
    /// left out (a "saga" of one film is noise). They stay in the database, so a
    /// collection shows up as soon as a second film joins it.
    pub async fn list_collections(&self) -> CaramelResult<Vec<(Collection, Vec<Uuid>)>> {
        let rows = sqlx::query(
            r#"
            SELECT
                c.id, c.name, c.overview, c.poster_path, c.created_at, c.updated_at,
                ci.media_item_id
            FROM collections c
            LEFT JOIN collection_items ci ON ci.collection_id = c.id
            ORDER BY c.name COLLATE NOCASE ASC, c.id ASC, ci.position ASC, ci.added_at ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut grouped: Vec<(Collection, Vec<Uuid>)> = Vec::new();
        for row in &rows {
            let id_str: String = row.try_get("id").map_err(map_sqlx_err)?;
            let col_id = parse_uuid(&id_str, "collections.id")?;
            let item_id_str: Option<String> = row.try_get("media_item_id").map_err(map_sqlx_err)?;
            let item_id = parse_opt_uuid(item_id_str, "collection_items.media_item_id")?;

            if let Some((last_col, last_items)) = grouped.last_mut()
                && last_col.id == col_id
            {
                if let Some(mid) = item_id {
                    last_items.push(mid);
                }
            } else {
                let collection = row_to_collection(row)?;
                let mut items = Vec::new();
                if let Some(mid) = item_id {
                    items.push(mid);
                }
                grouped.push((collection, items));
            }
        }

        grouped.retain(|(_, ids)| ids.len() >= MIN_VISIBLE_COLLECTION_ITEMS);
        Ok(grouped)
    }

    /// List all top-level media items (`movie` and `series`) belonging to a specific library.
    pub async fn list_library_top_level_items(
        &self,
        library_id: Uuid,
    ) -> CaramelResult<Vec<MediaItem>> {
        let rows = sqlx::query(
            r#"
            SELECT
                id, library_id, parent_id, kind, title, sort_title, original_title,
                year, season_number, episode_number, overview, tagline, runtime_seconds,
                rating, rating_votes, tmdb_id, imdb_id, poster_path, backdrop_path, logo_path, release_date, added_at, updated_at
            FROM media_items
            WHERE library_id = ?1 AND kind IN ('movie', 'series')
            ORDER BY sort_title COLLATE NOCASE ASC
            "#,
        )
        .bind(library_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(row_to_media_item).collect()
    }

    /// Create or update a collection matched case-insensitively by `name`.
    pub async fn upsert_collection(
        &self,
        name: &str,
        overview: Option<&str>,
        poster_path: Option<&str>,
    ) -> CaramelResult<Collection> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CaramelError::Validation(
                "collection name must not be empty".to_owned(),
            ));
        }

        let existing = sqlx::query(
            r#"
            SELECT id, name, overview, poster_path, created_at, updated_at
            FROM collections
            WHERE name = ?1 COLLATE NOCASE
            LIMIT 1
            "#,
        )
        .bind(trimmed)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let now = Utc::now();
        if let Some(row) = existing {
            let mut col = row_to_collection(&row)?;
            let next_overview = overview.map(str::to_owned).or(col.overview);
            let next_poster = poster_path.map(str::to_owned).or(col.poster_path);

            sqlx::query(
                r#"
                UPDATE collections
                SET overview = ?1, poster_path = ?2, updated_at = ?3
                WHERE id = ?4
                "#,
            )
            .bind(&next_overview)
            .bind(&next_poster)
            .bind(fmt_ts(now))
            .bind(col.id.to_string())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

            col.overview = next_overview;
            col.poster_path = next_poster;
            col.updated_at = now;
            return Ok(col);
        }

        let col = Collection {
            id: Uuid::new_v4(),
            name: trimmed.to_owned(),
            overview: overview.map(str::to_owned),
            poster_path: poster_path.map(str::to_owned),
            created_at: now,
            updated_at: now,
        };

        sqlx::query(
            r#"
            INSERT INTO collections (id, name, overview, poster_path, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            "#,
        )
        .bind(col.id.to_string())
        .bind(&col.name)
        .bind(&col.overview)
        .bind(&col.poster_path)
        .bind(fmt_ts(col.created_at))
        .bind(fmt_ts(col.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(col)
    }

    /// Link a media item into a collection (idempotent; preserves existing link).
    pub async fn add_item_to_collection(
        &self,
        collection_id: Uuid,
        media_item_id: Uuid,
        position: i32,
    ) -> CaramelResult<()> {
        sqlx::query(
            r#"
            INSERT INTO collection_items (collection_id, media_item_id, position, added_at)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(collection_id, media_item_id) DO NOTHING
            "#,
        )
        .bind(collection_id.to_string())
        .bind(media_item_id.to_string())
        .bind(position)
        .bind(fmt_ts(Utc::now()))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        Ok(())
    }

    /// List ordered media item IDs belonging to a collection.
    pub async fn list_collection_items(&self, collection_id: Uuid) -> CaramelResult<Vec<Uuid>> {
        let rows = sqlx::query(
            r#"
            SELECT media_item_id
            FROM collection_items
            WHERE collection_id = ?1
            ORDER BY position ASC, added_at ASC
            "#,
        )
        .bind(collection_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut ids = Vec::with_capacity(rows.len());
        for row in &rows {
            let id_str: String = row.try_get("media_item_id").map_err(map_sqlx_err)?;
            ids.push(parse_uuid(&id_str, "collection_items.media_item_id")?);
        }
        Ok(ids)
    }

    /// List the visible collection IDs that contain the given media item.
    ///
    /// Like [`Self::list_collections`], collections with fewer than
    /// `MIN_VISIBLE_COLLECTION_ITEMS` items are left out.
    pub async fn list_collection_ids_for_item(
        &self,
        media_item_id: Uuid,
    ) -> CaramelResult<Vec<Uuid>> {
        let rows = sqlx::query(
            r#"
            SELECT collection_id
            FROM collection_items
            WHERE media_item_id = ?1
              AND collection_id IN (
                  SELECT collection_id
                  FROM collection_items
                  GROUP BY collection_id
                  HAVING COUNT(*) >= ?2
              )
            ORDER BY added_at ASC
            "#,
        )
        .bind(media_item_id.to_string())
        .bind(MIN_VISIBLE_COLLECTION_ITEMS as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut ids = Vec::with_capacity(rows.len());
        for row in &rows {
            let id_str: String = row.try_get("collection_id").map_err(map_sqlx_err)?;
            ids.push(parse_uuid(&id_str, "collection_items.collection_id")?);
        }
        Ok(ids)
    }

    /// Batch version of [`Self::list_collection_ids_for_item`]: returns visible collection IDs
    /// grouped by `media_item_id`, ordered by `added_at ASC` within each item.
    pub async fn list_collection_ids_for_items(
        &self,
        item_ids: &[Uuid],
    ) -> CaramelResult<HashMap<Uuid, Vec<Uuid>>> {
        if item_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = unique_ids(item_ids);
        let mut out: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for chunk in ids.chunks(BATCH_CHUNK_SIZE) {
            let placeholders = bind_placeholders(chunk.len(), 2);
            let sql = format!(
                r#"
                SELECT media_item_id, collection_id
                FROM collection_items
                WHERE media_item_id IN ({placeholders})
                  AND collection_id IN (
                      SELECT collection_id
                      FROM collection_items
                      GROUP BY collection_id
                      HAVING COUNT(*) >= ?1
                  )
                ORDER BY added_at ASC
                "#
            );
            // Only generated `?N` placeholders are interpolated; every value is bound.
            let mut query =
                sqlx::query(sqlx::AssertSqlSafe(sql)).bind(MIN_VISIBLE_COLLECTION_ITEMS as i64);
            for id in chunk {
                query = query.bind(id.to_string());
            }
            let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_err)?;
            for row in &rows {
                let item_id_str: String = row.try_get("media_item_id").map_err(map_sqlx_err)?;
                let col_id_str: String = row.try_get("collection_id").map_err(map_sqlx_err)?;
                let item_id = parse_uuid(&item_id_str, "collection_items.media_item_id")?;
                let col_id = parse_uuid(&col_id_str, "collection_items.collection_id")?;
                out.entry(item_id).or_default().push(col_id);
            }
        }
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // MKV Cues Seek Index Cache (CAR-90)
    // -------------------------------------------------------------------------

    /// Store or refresh the compact binary MKV `Cues` seek index for a media file.
    ///
    /// When `cues` is empty, any stale cached index for `media_file_id` is removed instead.
    pub async fn upsert_media_seek_index(
        &self,
        media_file_id: Uuid,
        file_mtime: i64,
        file_size: i64,
        cues: &[MkvCuePoint],
    ) -> CaramelResult<()> {
        if cues.is_empty() {
            return self.delete_media_seek_index(media_file_id).await;
        }
        let blob = encode_mkv_cues(cues);
        sqlx::query(
            r#"
            INSERT INTO media_seek_index (media_file_id, file_mtime, file_size, cues_blob)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(media_file_id) DO UPDATE SET
                file_mtime = excluded.file_mtime,
                file_size = excluded.file_size,
                cues_blob = excluded.cues_blob
            "#,
        )
        .bind(media_file_id.to_string())
        .bind(file_mtime)
        .bind(file_size)
        .bind(blob)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Retrieve cached MKV `Cues` for `media_file_id` when `(file_mtime, file_size)` still match.
    ///
    /// Returns `Ok(None)` if no index is cached, the file was modified since indexing, or the
    /// stored blob is corrupt.
    pub async fn get_media_seek_index(
        &self,
        media_file_id: Uuid,
        expected_mtime: i64,
        expected_size: i64,
    ) -> CaramelResult<Option<Vec<MkvCuePoint>>> {
        let row = sqlx::query(
            r#"
            SELECT file_mtime, file_size, cues_blob
            FROM media_seek_index
            WHERE media_file_id = ?1
            "#,
        )
        .bind(media_file_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let Some(row) = row else {
            return Ok(None);
        };

        let cached_mtime: i64 = row.try_get("file_mtime").map_err(map_sqlx_err)?;
        let cached_size: i64 = row.try_get("file_size").map_err(map_sqlx_err)?;
        if cached_mtime != expected_mtime || cached_size != expected_size {
            return Ok(None);
        }

        let blob: Vec<u8> = row.try_get("cues_blob").map_err(map_sqlx_err)?;
        Ok(decode_mkv_cues(&blob))
    }

    /// Delete any cached MKV `Cues` seek index for `media_file_id`.
    pub async fn delete_media_seek_index(&self, media_file_id: Uuid) -> CaramelResult<()> {
        sqlx::query("DELETE FROM media_seek_index WHERE media_file_id = ?1")
            .bind(media_file_id.to_string())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Skippable segments cache (CAR-26)
    // -------------------------------------------------------------------------

    /// Cached skippable segments for `media_file_id`, if the file is unchanged since they were
    /// computed.
    pub async fn get_media_segments_cache(
        &self,
        media_file_id: Uuid,
        expected_mtime: i64,
        expected_size: i64,
    ) -> CaramelResult<Option<SegmentsCacheRow>> {
        let row = sqlx::query(
            r#"
            SELECT segments_json, online_checked_at, online_failed_at
            FROM media_segments_cache
            WHERE media_file_id = ?1 AND file_mtime = ?2 AND file_size = ?3
            "#,
        )
        .bind(media_file_id.to_string())
        .bind(expected_mtime)
        .bind(expected_size)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(SegmentsCacheRow {
            segments_json: row.try_get("segments_json").map_err(map_sqlx_err)?,
            online_checked_at: row.try_get("online_checked_at").map_err(map_sqlx_err)?,
            online_failed_at: row.try_get("online_failed_at").map_err(map_sqlx_err)?,
        }))
    }

    /// Store or replace the skippable segments computed for `media_file_id`.
    pub async fn put_media_segments_cache(
        &self,
        media_file_id: Uuid,
        file_mtime: i64,
        file_size: i64,
        row: &SegmentsCacheRow,
    ) -> CaramelResult<()> {
        sqlx::query(
            r#"
            INSERT INTO media_segments_cache
                (media_file_id, file_mtime, file_size, segments_json, online_checked_at,
                 online_failed_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(media_file_id) DO UPDATE SET
                file_mtime = excluded.file_mtime,
                file_size = excluded.file_size,
                segments_json = excluded.segments_json,
                online_checked_at = excluded.online_checked_at,
                online_failed_at = excluded.online_failed_at
            "#,
        )
        .bind(media_file_id.to_string())
        .bind(file_mtime)
        .bind(file_size)
        .bind(&row.segments_json)
        .bind(row.online_checked_at)
        .bind(row.online_failed_at)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }
}

/// Insert `tracks` for `media_file_id` inside an open transaction.
async fn insert_media_tracks(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    media_file_id: Uuid,
    tracks: &[MediaTrack],
) -> CaramelResult<()> {
    for track in tracks {
        sqlx::query(
            r#"
            INSERT INTO media_tracks (
                id, media_file_id, stream_index, kind, codec, language, title,
                is_default, is_forced, width, height, hdr_format, dv_profile,
                channels, bitrate_bps, atmos, external_path
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
            "#,
        )
        .bind(track.id.to_string())
        .bind(media_file_id.to_string())
        .bind(track.stream_index)
        .bind(track.kind.as_str())
        .bind(&track.codec)
        .bind(&track.language)
        .bind(&track.title)
        .bind(i64::from(track.is_default))
        .bind(i64::from(track.is_forced))
        .bind(track.width)
        .bind(track.height)
        .bind(track.hdr_format.map(HdrFormat::as_str))
        .bind(track.dv_profile)
        .bind(track.channels)
        .bind(track.bitrate_bps)
        .bind(i64::from(track.atmos))
        .bind(&track.external_path)
        .execute(&mut **tx)
        .await
        .map_err(map_sqlx_err)?;
    }
    Ok(())
}
