//! Unified HTTP error responses for the Caramel REST API.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use caramel_core::CaramelError;
use serde::Serialize;
use tracing::error;

/// HTTP-ready API error type converted into JSON responses.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
struct ErrorBody<'a> {
    code: &'a str,
    error: &'a str,
}

impl ApiError {
    #[must_use]
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "bad_request",
            message: message.into(),
        }
    }

    #[must_use]
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized",
            message: message.into(),
        }
    }

    #[must_use]
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: message.into(),
        }
    }

    #[must_use]
    pub fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
            message: message.into(),
        }
    }

    /// The thing asked for existed or may have existed, and is no longer there (an expired
    /// Quick Connect code). Unlike 404, the web app does not read it as "API missing".
    #[must_use]
    pub fn gone(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::GONE,
            code: "gone",
            message: message.into(),
        }
    }

    #[must_use]
    pub fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code: "conflict",
            message: message.into(),
        }
    }

    #[must_use]
    pub fn too_many_requests(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "too_many_requests",
            message: message.into(),
        }
    }

    #[must_use]
    pub fn service_unavailable(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "service_unavailable",
            message: message.into(),
        }
    }

    #[must_use]
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error",
            message: message.into(),
        }
    }
}

impl From<CaramelError> for ApiError {
    fn from(err: CaramelError) -> Self {
        match err {
            CaramelError::NotFound(msg) => Self::not_found(msg),
            CaramelError::Validation(msg) => Self::bad_request(msg),
            CaramelError::Conflict(msg) => Self::conflict(msg),
            CaramelError::LimitReached(msg) => Self::too_many_requests(msg),
            CaramelError::Auth(msg) => Self::unauthorized(msg),
            CaramelError::Config(msg)
            | CaramelError::Database(msg)
            | CaramelError::Internal(msg) => {
                error!(error = %msg, "internal server error");
                Self::internal(msg)
            }
            CaramelError::Io(io_err) => {
                error!(error = %io_err, "I/O error");
                Self::internal(io_err.to_string())
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorBody {
            code: self.code,
            error: &self.message,
        };
        (self.status, Json(body)).into_response()
    }
}

/// Convenience result alias for HTTP handlers.
pub type ApiResult<T> = Result<T, ApiError>;
