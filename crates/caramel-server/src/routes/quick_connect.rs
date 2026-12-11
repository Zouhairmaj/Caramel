//! Quick Connect from the Caramel web app (`CAR-228`).
//!
//! A TV app shows a 6-digit code (Jellyfin API, `jellyfin::quick_connect`). Someone signed
//! in to Caramel types it in Settings › Account: the web app first reads which device asked
//! (`GET`), then approves it (`POST …/approve`). Both share the Jellyfin limit of 5 unknown
//! codes per account in 10 minutes.

use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::ApiError;
use crate::jellyfin::quick_connect::{AuthorizeError, PendingDevice, approval_target};
use crate::state::AppState;

/// The device waiting behind a code.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickConnectDevice {
    pub code: String,
    #[serde(flatten)]
    pub device: PendingDevice,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApproveRequest {
    /// Account the device signs in as; the caller's own when missing. Admins only for
    /// another account.
    #[serde(default)]
    pub user_id: Option<Uuid>,
}

/// The answer to a failed lookup or approval. After too many wrong codes (429) it says
/// how long is left (`retryAfterSecs` and `Retry-After`), so the web app lifts its pause
/// when the server does, not a full 10 minutes later (CAR-254).
fn quick_connect_error(state: &AppState, user: Uuid, err: &AuthorizeError) -> Response {
    if *err == AuthorizeError::TooManyFailures {
        let wait = state
            .quick_connect
            .retry_after(user)
            .unwrap_or(Duration::from_secs(10 * 60));
        return too_many_failures(wait);
    }
    authorize_error(err).into_response()
}

fn too_many_failures(wait: Duration) -> Response {
    // Rounded up: never tell the web app to try again before the server allows it.
    let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    let secs = secs.max(1);
    let minutes = secs.div_ceil(60);
    let when = if minutes <= 1 {
        "1 minute".to_owned()
    } else {
        format!("{minutes} minutes")
    };
    let body = json!({
        "code": "too_many_requests",
        "error": format!("Too many wrong codes. Try again in {when}."),
        "retryAfterSecs": secs,
    });
    let mut response = (StatusCode::TOO_MANY_REQUESTS, Json(body)).into_response();
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(secs));
    response
}

fn authorize_error(err: &AuthorizeError) -> ApiError {
    match err {
        // 410, not 404: the web app reads a 404 as "API missing" (offline preview).
        AuthorizeError::UnknownCode => ApiError::gone(
            "No device is waiting for this code. It may have a typo, or it expired after 10 minutes. \
             Check the code on the TV, or start Quick Connect again there.",
        ),
        AuthorizeError::AlreadyApproved => ApiError::conflict(
            "This code is already approved. The device should be signing in. If it isn't, \
             start Quick Connect again on the device to get a new code.",
        ),
        AuthorizeError::TooManyFailures => {
            ApiError::too_many_requests("Too many wrong codes. Try again in 10 minutes.")
        }
    }
}

/// `GET /api/v1/quick-connect/{code}` — which device asked for this code.
pub async fn find_device(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(code): Path<String>,
) -> Result<Json<QuickConnectDevice>, Response> {
    let code = code.trim().to_owned();
    let device = state
        .quick_connect
        .find(user.id, &code)
        .map_err(|err| quick_connect_error(&state, user.id, &err))?;
    Ok(Json(QuickConnectDevice { code, device }))
}

/// `POST /api/v1/quick-connect/{code}/approve` — `{"userId": "…"}` (optional): the device
/// signs in as that account.
pub async fn approve(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(code): Path<String>,
    Json(payload): Json<ApproveRequest>,
) -> Result<StatusCode, Response> {
    let target = approval_target(&state, &user, payload.user_id)
        .await
        .map_err(|err| {
            // An account deleted since the list was shown: 410, as a 404 reads as "API
            // missing" in the web app.
            if err.status == StatusCode::NOT_FOUND {
                ApiError::gone("That account no longer exists.").into_response()
            } else {
                err.into_response()
            }
        })?;
    state
        .quick_connect
        .authorize(user.id, target, &code)
        .map_err(|err| quick_connect_error(&state, user.id, &err))?;
    tracing::info!(user = %user.username, "quick connect code approved from the web app");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod car254_tests {
    use super::*;

    #[tokio::test]
    async fn too_many_failures_says_how_long_is_left() {
        let response = too_many_failures(Duration::from_millis(61_500));
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "62");
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["retryAfterSecs"], 62);
        assert_eq!(json["code"], "too_many_requests");
        assert_eq!(
            json["error"],
            "Too many wrong codes. Try again in 2 minutes."
        );

        let response = too_many_failures(Duration::ZERO);
        assert_eq!(response.headers()[header::RETRY_AFTER], "1");
    }
}
