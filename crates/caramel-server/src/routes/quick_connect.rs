//! Quick Connect from the Caramel web app (`CAR-228`).
//!
//! A TV app shows a 6-digit code (Jellyfin API, `jellyfin::quick_connect`). Someone signed
//! in to Caramel types it in Settings › Account: the web app first reads which device asked
//! (`GET`), then approves it (`POST …/approve`). Both share the Jellyfin limit of 5 unknown
//! codes per account in 10 minutes.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::jellyfin::quick_connect::{AuthorizeError, approval_target};
use crate::state::AppState;

/// The device waiting behind a code.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickConnectDevice {
    pub code: String,
    pub device_name: String,
    pub app_name: String,
    pub app_version: String,
    pub requested_at: DateTime<Utc>,
    /// Someone already approved this code.
    pub approved: bool,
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
            "No device is waiting for this code. It may have a typo, or it expired after 10 minutes.",
        ),
        AuthorizeError::AlreadyApproved => ApiError::conflict("This code is already approved."),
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
    Ok(Json(QuickConnectDevice {
        code,
        device_name: device.device_name,
        app_name: device.app_name,
        app_version: device.app_version,
        requested_at: device.requested_at,
        approved: device.approved,
    }))
}

/// `POST /api/v1/quick-connect/{code}/approve` — `{"userId": "…"}` (optional): the device
/// signs in as that account.
pub async fn approve(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(code): Path<String>,
    Json(payload): Json<ApproveRequest>,
) -> ApiResult<StatusCode> {
    let target = approval_target(&state, &user, payload.user_id).await?;
    state
        .quick_connect
        .authorize(user.id, target, &code)
        .map_err(|err| quick_connect_error(&err))?;
    tracing::info!(user = %user.username, "quick connect code approved from the web app");
    Ok(StatusCode::NO_CONTENT)
}
