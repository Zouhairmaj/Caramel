//! Typed error definitions for Caramel Media Server.

use thiserror::Error;

/// Unified domain and infrastructure error type for Caramel.
#[derive(Debug, Error)]
pub enum CaramelError {
    /// Invalid or unreadable server configuration.
    #[error("configuration error: {0}")]
    Config(String),

    /// Requested entity does not exist.
    #[error("not found: {0}")]
    NotFound(String),

    /// Input failed domain validation.
    #[error("validation error: {0}")]
    Validation(String),

    /// Uniqueness or state conflict (e.g. duplicate username or path).
    #[error("conflict: {0}")]
    Conflict(String),

    /// A quota is used up, Caramel's own or the one of a service it asked.
    #[error("limit reached: {0}")]
    LimitReached(String),

    /// Authentication or password hashing failure.
    #[error("authentication error: {0}")]
    Auth(String),

    /// Database or persistence layer error.
    #[error("database error: {0}")]
    Database(String),

    /// Filesystem or OS I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Unexpected internal runtime error.
    #[error("internal error: {0}")]
    Internal(String),
}

/// Convenience result alias using [`CaramelError`].
pub type CaramelResult<T> = Result<T, CaramelError>;
