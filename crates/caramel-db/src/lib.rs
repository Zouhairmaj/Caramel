//! Embedded SQLite (WAL + FTS5) persistence layer and Argon2id authentication for Caramel.

pub mod auth;
mod repo;

use std::str::FromStr;
use std::time::Duration;

use caramel_core::{CaramelError, CaramelResult};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

pub use auth::{hash_password, verify_password};
pub use caramel_core::DEFAULT_DB_FILENAME;
pub use repo::{ActivePlayback, SegmentsCacheRow, SeriesEpisodeStat};

/// Async SQLite database handle configured with WAL mode, foreign keys, and embedded migrations.
#[derive(Debug, Clone)]
pub struct Database {
    pool: SqlitePool,
}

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
            .busy_timeout(Duration::from_millis(5000));

        let pool_options = if url.contains(":memory:") {
            SqlitePoolOptions::new()
                .max_connections(1)
                .idle_timeout(None)
                .max_lifetime(None)
        } else {
            SqlitePoolOptions::new().max_connections(8)
        };

        let pool = pool_options
            .connect_with(options)
            .await
            .map_err(repo::map_sqlx_err)?;

        Self::run_migrations(&pool).await?;

        Ok(Self { pool })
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
