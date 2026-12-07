//! First-run onboarding, authentication, session cookies, and password management.

use std::path::Path;

use axum::Json;
use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use caramel_core::{LibraryKind, User, UserRole};
use caramel_scanner::{ScanReport, scan_library};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::auth::{
    AuthUser, ClientIp, build_clear_session_cookie, build_session_cookie, forwarded_https,
    issue_session_token, password_sign_in, sign_session_token,
};
use crate::dto::{LibraryDto, ServerStatusDto, parse_library_kind};
use crate::error::{ApiError, ApiResult};
use crate::routes::system::build_server_status;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct OnboardingRequest {
    pub username: String,
    #[serde(alias = "displayName")]
    pub display_name: Option<String>,
    pub password: String,
    #[serde(alias = "libraryName")]
    pub library_name: Option<String>,
    #[serde(alias = "libraryType", alias = "library_kind", alias = "libraryKind")]
    pub library_type: Option<String>,
    #[serde(alias = "libraryPath", alias = "root_path", alias = "rootPath")]
    pub library_path: Option<String>,
    #[serde(alias = "scanNow")]
    pub scan_now: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct OnboardingResponse {
    pub token: String,
    pub user: User,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<LibraryDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scan_report: Option<ScanReport>,
    #[serde(flatten)]
    pub status: ServerStatusDto,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub user: User,
}

#[derive(Debug, Serialize)]
pub struct MeResponse {
    pub user: User,
}

#[derive(Debug, Deserialize)]
pub struct UpdatePasswordRequest {
    #[serde(alias = "currentPassword")]
    pub current_password: String,
    #[serde(alias = "nextPassword", alias = "new_password", alias = "newPassword")]
    pub next_password: String,
}

/// `POST /api/v1/onboarding` and `POST /api/v1/onboarding/complete`
///
/// Only permitted when no user exists in the database yet.
/// Creates the local admin account (Argon2id), optionally creates an initial library
/// (and scans it when `scan_now` is `true`), and issues a signed HttpOnly session cookie + bearer token.
pub async fn onboarding(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    request_headers: HeaderMap,
    Json(payload): Json<OnboardingRequest>,
) -> ApiResult<impl IntoResponse> {
    if state.db.has_any_user().await? {
        return Err(ApiError::conflict("onboarding has already been completed"));
    }

    let username = payload.username.trim();
    if username.is_empty() {
        return Err(ApiError::bad_request("username must not be empty"));
    }
    if payload.password.len() < 4 {
        return Err(ApiError::bad_request(
            "password must be at least 4 characters",
        ));
    }

    let display_name = payload
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(username);

    let user = state
        .db
        .create_user(username, display_name, &payload.password, UserRole::Admin)
        .await?;

    let mut created_library = None;
    let mut scan_report = None;

    if let Some(raw_path) = payload
        .library_path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let kind = payload
            .library_type
            .as_deref()
            .and_then(parse_library_kind)
            .unwrap_or(LibraryKind::Movies);

        let default_name = match kind {
            LibraryKind::Movies => "Movies",
            LibraryKind::Shows => "TV Shows",
        };
        let lib_name = payload
            .library_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_name);

        let lib = state.db.create_library(lib_name, kind, raw_path).await?;

        if let Some(watcher) = &state.watcher
            && Path::new(&lib.root_path).exists()
        {
            let mut guard = watcher.lock().await;
            if let Err(err) = guard.watch_library(lib.id, &lib.root_path) {
                warn!(library_id = %lib.id, error = %err, "failed to watch newly created library");
            }
        }

        if payload.scan_now.unwrap_or(false) && Path::new(&lib.root_path).is_dir() {
            let report = scan_library(&state.db, &lib).await?;
            crate::metadata::enrich_library_metadata(&state.db, &lib, &state.data_dir).await;
            scan_report = Some(report);
        }

        let count = state.db.count_library_media_items(lib.id).await?;
        created_library = Some(LibraryDto::from_library(&lib, count));
    }

    let token = issue_session_token(&state, &user).await?;
    let status = build_server_status(&state, Some(&user)).await?;

    let mut headers = HeaderMap::new();
    headers.insert(
        SET_COOKIE,
        build_session_cookie(&token, forwarded_https(&request_headers, client_ip)),
    );

    Ok((
        StatusCode::CREATED,
        headers,
        Json(OnboardingResponse {
            token,
            user,
            library: created_library,
            scan_report,
            status,
        }),
    ))
}

/// `POST /api/v1/auth/login` — Authenticate with username & Argon2id password.
///
/// Repeated failures for one username or client IP are refused with 429 for a while
/// (see [`crate::login_limit`]).
pub async fn login(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    request_headers: HeaderMap,
    Json(payload): Json<LoginRequest>,
) -> ApiResult<impl IntoResponse> {
    let (user, epoch) =
        password_sign_in(&state, &payload.username, &payload.password, client_ip).await?;
    let token = sign_session_token(&user, epoch, &state.secret)?;
    let mut headers = HeaderMap::new();
    headers.insert(
        SET_COOKIE,
        build_session_cookie(&token, forwarded_https(&request_headers, client_ip)),
    );

    Ok((StatusCode::OK, headers, Json(AuthResponse { token, user })))
}

/// `POST /api/v1/auth/logout` — Clear the HttpOnly session cookie.
pub async fn logout() -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    headers.insert(SET_COOKIE, build_clear_session_cookie());
    (
        StatusCode::OK,
        headers,
        Json(serde_json::json!({ "ok": true })),
    )
}

/// `GET /api/v1/auth/me` — Return the currently authenticated user.
pub async fn me(AuthUser(user): AuthUser) -> Json<MeResponse> {
    Json(MeResponse { user })
}

/// `POST /api/v1/account/password` — Update the authenticated user's password via Argon2id.
///
/// Every other session of this user (other browsers, Infuse…) is signed out; this browser
/// gets a fresh session cookie so it stays signed in.
pub async fn update_password(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    request_headers: HeaderMap,
    AuthUser(user): AuthUser,
    Json(payload): Json<UpdatePasswordRequest>,
) -> ApiResult<impl IntoResponse> {
    validate_new_password(&payload.next_password)?;

    // Same brute-force limit as sign-in: a stolen session must not be able to guess the password.
    password_sign_in(&state, &user.username, &payload.current_password, client_ip)
        .await
        .map_err(|err| {
            if err.status == StatusCode::UNAUTHORIZED {
                ApiError::unauthorized("current password is incorrect")
            } else {
                err
            }
        })?;

    // Sign with the epoch this change produced, not one read later (another change may land).
    let epoch = state
        .db
        .update_user_password(user.id, &payload.next_password)
        .await?
        .ok_or_else(|| ApiError::unauthorized("user account no longer exists"))?;
    let token = sign_session_token(&user, epoch, &state.secret)?;
    let mut headers = HeaderMap::new();
    headers.insert(
        SET_COOKIE,
        build_session_cookie(&token, forwarded_https(&request_headers, client_ip)),
    );
    Ok((StatusCode::NO_CONTENT, headers))
}

/// Minimum length for passwords chosen after onboarding (account page, admin-created users).
pub const MIN_PASSWORD_LEN: usize = 8;

/// Reject passwords shorter than [`MIN_PASSWORD_LEN`] characters.
pub fn validate_new_password(password: &str) -> ApiResult<()> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(ApiError::bad_request(format!(
            "password must be at least {MIN_PASSWORD_LEN} characters"
        )));
    }
    Ok(())
}
