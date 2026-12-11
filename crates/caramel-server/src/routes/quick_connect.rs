//! Quick Connect from the Caramel web app (`CAR-228`).
//!
//! A TV app shows a 6-digit code (Jellyfin API, `jellyfin::quick_connect`). Someone signed
//! in to Caramel types it in Settings › Account: the web app first reads which device asked
//! (`GET`), then approves it (`POST …/approve`). Both share the Jellyfin limit of 5 unknown
//! codes per account in 10 minutes.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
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

fn quick_connect_error(err: &AuthorizeError) -> ApiError {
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
) -> ApiResult<Json<QuickConnectDevice>> {
    let code = code.trim().to_owned();
    let device = state
        .quick_connect
        .find(user.id, &code)
        .map_err(|err| quick_connect_error(&err))?;
    Ok(Json(QuickConnectDevice { code, device }))
}

/// `POST /api/v1/quick-connect/{code}/approve` — `{"userId": "…"}` (optional): the device
/// signs in as that account.
pub async fn approve(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(code): Path<String>,
    Json(payload): Json<ApproveRequest>,
) -> ApiResult<StatusCode> {
    let target = approval_target(&state, &user, payload.user_id)
        .await
        .map_err(|err| {
            // An account deleted since the list was shown: 410, as a 404 reads as "API
            // missing" in the web app.
            if err.status == StatusCode::NOT_FOUND {
                ApiError::gone("That account no longer exists.")
            } else {
                err
            }
        })?;
    state
        .quick_connect
        .authorize(user.id, target, &code)
        .map_err(|err| quick_connect_error(&err))?;
    tracing::info!(user = %user.username, "quick connect code approved from the web app");
    Ok(StatusCode::NO_CONTENT)
}
