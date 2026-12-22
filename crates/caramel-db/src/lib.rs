//! Embedded SQLite (WAL + FTS5) persistence layer and Argon2id authentication for Caramel.

mod artwork;
pub mod auth;
mod auto_subtitles;
mod repo;
mod search;

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use caramel_core::{CaramelError, CaramelResult};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

pub use artwork::ArtworkBlurHash;
pub use auth::{hash_password, verify_password};
pub use auto_subtitles::AutoSubtitleLookup;
pub use caramel_core::DEFAULT_DB_FILENAME;
pub use repo::{
    ActivePlayback, MediaPlaybackTarget, SegmentsCacheRow, SeriesEpisodeStat, SeriesTrackPrefs,
};

/// Two numbers that only grow, kept by triggers inside the database (migration 0013): one
/// moves with every write to the catalog (libraries, titles, files, tracks, genres, credits,
/// collections), the other with every write to what accounts watched. Equal numbers mean
/// nothing changed in between, so a value computed from those tables can be served again.
/// Ordered like time: a later reading never compares lower.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChangeCounters {
    pub catalog: i64,
    pub progress: i64,
}

/// Async SQLite database handle configured with WAL mode, foreign keys, and embedded migrations.
#[derive(Debug, Clone)]
pub struct Database {
    pool: SqlitePool,
    /// Signed-in users by id, so a burst of poster or segment requests does not ask SQLite
    /// who the user is each time (see [`repo::SessionCache`]).
    sessions: Arc<repo::SessionCache>,
}

/// Open connections at most (CAR-358). Each keeps its own page cache and prepared
/// statements: 8 held about 20 MB at rest after the lists of 2 000 films. 4 serve the same
/// lists in the same time (WAL: readers do not wait for each other) and keep 50 MB at rest
/// instead of 71.
pub const MAX_CONNECTIONS: u32 = 4;

/// SQLite page cache per connection: 512 KiB instead of SQLite's 2 MiB (CAR-358). Measured
/// with 2 000 films: the scan, the lists, the home page and 400 film pages took the same time.
pub const PAGE_CACHE_SIZE: &str = "-512";

impl Database {
    /// Connect to a SQLite database at `url`, configure WAL/foreign keys/busy timeout,
    /// and run all embedded migrations automatically.
    pub async fn connect(url: &str) -> CaramelResult<Self> {
        let options = SqliteConnectOptions::from_str(url)
            .map_err(|err| CaramelError::Database(format!("invalid sqlite URL '{url}': {err}")))?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_millis(5000))
            // Sorts and `IN (...)` lists stay in memory instead of temporary files on a slow disk.
            .pragma("temp_store", "MEMORY")
            // After a checkpoint the WAL file shrinks back instead of keeping its largest size.
            .pragma("journal_size_limit", "67108864")
            // Page cache per connection, in KiB when negative (SQLite's default: 2 MiB).
            .pragma("cache_size", PAGE_CACHE_SIZE);

        let pool_options = if url.contains(":memory:") {
            SqlitePoolOptions::new()
                .max_connections(1)
                .idle_timeout(None)
                .max_lifetime(None)
        } else {
            SqlitePoolOptions::new().max_connections(MAX_CONNECTIONS)
        };

        let pool = pool_options
            .connect_with(options)
            .await
            .map_err(repo::map_sqlx_err)?;

        Self::run_migrations(&pool).await?;

        let db = Self {
            pool,
            sessions: Arc::default(),
        };
        // Give the query planner its statistics: without them it picks poor join orders on
        // the episode tables. Cheap: it samples at most a few hundred rows per index.
        // Best effort: a failure only means the planner keeps its default guesses.
        let _ = db.optimize().await;
        Ok(db)
    }

    /// Refresh the query planner statistics where they are missing or out of date
    /// (`PRAGMA optimize`), at startup and after a scan.
    pub async fn optimize(&self) -> CaramelResult<()> {
        let mut conn = self.pool.acquire().await.map_err(repo::map_sqlx_err)?;
        // Bound the work on a big library: ANALYZE reads at most this many rows per index.
        sqlx::query("PRAGMA analysis_limit = 400")
            .execute(&mut *conn)
            .await
            .map_err(repo::map_sqlx_err)?;
        // 0x10000: look at every table. Without it SQLite only considers the tables this
        // one connection of the pool happened to query, which may be none of them.
        sqlx::query("PRAGMA optimize = 0x10002")
            .execute(&mut *conn)
            .await
            .map_err(repo::map_sqlx_err)?;
        Ok(())
    }

    /// Where the two change counters stand (see [`ChangeCounters`]). Read them *before*
    /// the rows a cached value is computed from: a write that lands in between then only
    /// makes that value look older than it is, never newer.
    pub async fn change_counters(&self) -> CaramelResult<ChangeCounters> {
        let (catalog, progress): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT version FROM catalog_state WHERE name = 'catalog'), \
                    (SELECT version FROM catalog_state WHERE name = 'progress')",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(repo::map_sqlx_err)?;
        Ok(ChangeCounters { catalog, progress })
    }

    /// Connect to a fresh in-memory SQLite database and run all embedded migrations.
    pub async fn connect_in_memory() -> CaramelResult<Self> {
        Self::connect("sqlite::memory:").await
    }

    /// Access the underlying `sqlx::SqlitePool`.
    #[must_use]
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    async fn run_migrations(pool: &SqlitePool) -> CaramelResult<()> {
        sqlx::migrate!("./migrations")
            .run(pool)
            .await
            .map_err(|err| CaramelError::Database(format!("migration failed: {err}")))
    }
}
