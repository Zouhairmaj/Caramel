//! Shared application state passed into all Axum route handlers.

use std::sync::Arc;
use std::time::Instant;

use caramel_db::Database;
use caramel_scanner::LibraryWatcher;
use tokio::sync::Mutex;

use crate::auth::generate_secret;

/// Shared state for Caramel's HTTP server.
#[derive(Clone)]
pub struct AppState {
    pub db: Database,
    pub secret: Arc<[u8; 32]>,
    pub started_at: Instant,
    pub watcher: Option<Arc<Mutex<LibraryWatcher>>>,
}

impl AppState {
    /// Construct a new [`AppState`] with an explicit HMAC signing secret and optional watcher.
    #[must_use]
    pub fn new(
        db: Database,
        secret: [u8; 32],
        watcher: Option<Arc<Mutex<LibraryWatcher>>>,
    ) -> Self {
        Self {
            db,
            secret: Arc::new(secret),
            started_at: Instant::now(),
            watcher,
        }
    }

    /// Construct a lightweight [`AppState`] with an ephemeral random secret (ideal for tests).
    #[must_use]
    pub fn for_tests(db: Database) -> Self {
        let secret = generate_secret().expect("system CSPRNG must be available");
        Self::new(db, secret, None)
    }

    /// Server uptime in whole seconds.
    #[must_use]
    pub fn uptime_seconds(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }
}
