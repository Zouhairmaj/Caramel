//! Pure-Rust HMAC-SHA256 session token signing, verification, and Axum extractors.
//!
//! Zero OpenSSL dependency for static `musl` builds.

use std::fs;
use std::path::Path;

use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use caramel_core::{CaramelError, CaramelResult, User, UserRole};
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use uuid::Uuid;

use crate::error::ApiError;
use crate::state::AppState;

type HmacSha256 = Hmac<Sha256>;

/// Name of the HttpOnly session cookie set by `/api/v1/onboarding` and `/api/v1/auth/login`.
pub const SESSION_COOKIE_NAME: &str = "caramel_session";

/// Default session token lifetime (30 days in seconds).
pub const SESSION_TTL_SECONDS: i64 = 30 * 24 * 60 * 60;

const SECRET_FILENAME: &str = ".session_secret";

/// Claims embedded in a signed Caramel session token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionClaims {
    pub sub: Uuid,
    pub role: UserRole,
    pub iat: i64,
    pub exp: i64,
}

/// Generate a cryptographically secure random 32-byte secret key.
pub fn generate_secret() -> CaramelResult<[u8; 32]> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|err| {
        CaramelError::Internal(format!("failed to generate random secret: {err}"))
    })?;
    Ok(secret)
}

/// Load a persisted 32-byte HMAC secret from `data_dir/.session_secret`,
/// or generate and persist a new one if it does not yet exist.
pub fn load_or_create_secret(data_dir: &Path) -> CaramelResult<[u8; 32]> {
    fs::create_dir_all(data_dir)?;
    let secret_path = data_dir.join(SECRET_FILENAME);

    if secret_path.exists() {
        let raw = fs::read_to_string(&secret_path)?;
        let decoded = URL_SAFE_NO_PAD
            .decode(raw.trim())
            .map_err(|err| CaramelError::Config(format!("invalid session secret file: {err}")))?;
        if decoded.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&decoded);
            return Ok(key);
        }
    }

    let secret = generate_secret()?;
    let encoded = URL_SAFE_NO_PAD.encode(secret);
    fs::write(&secret_path, encoded)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o600));
    }

    Ok(secret)
}

/// Sign a new HMAC-SHA256 session token for `user`.
pub fn sign_session_token(user: &User, secret: &[u8; 32]) -> CaramelResult<String> {
    let now = Utc::now().timestamp();
    let claims = SessionClaims {
        sub: user.id,
        role: user.role,
        iat: now,
        exp: now + SESSION_TTL_SECONDS,
    };

    let payload_json = serde_json::to_vec(&claims).map_err(|err| {
        CaramelError::Internal(format!("failed to serialize session claims: {err}"))
    })?;
    let payload_b64 = URL_SAFE_NO_PAD.encode(payload_json);

    let mut mac = HmacSha256::new_from_slice(secret)
        .map_err(|err| CaramelError::Internal(format!("failed to initialize HMAC: {err}")))?;
    mac.update(payload_b64.as_bytes());
    let signature = mac.finalize().into_bytes();
    let sig_b64 = URL_SAFE_NO_PAD.encode(signature);

    Ok(format!("{payload_b64}.{sig_b64}"))
}

/// Verify an HMAC-SHA256 session token and return its claims if valid and unexpired.
pub fn verify_session_token(token: &str, secret: &[u8; 32]) -> CaramelResult<SessionClaims> {
    let Some((payload_b64, sig_b64)) = token.split_once('.') else {
        return Err(CaramelError::Auth("malformed session token".to_owned()));
    };

    if sig_b64.contains('.') {
        return Err(CaramelError::Auth("malformed session token".to_owned()));
    }

    let signature = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| CaramelError::Auth("invalid session token signature".to_owned()))?;

    let mut mac = HmacSha256::new_from_slice(secret)
        .map_err(|err| CaramelError::Internal(format!("failed to initialize HMAC: {err}")))?;
    mac.update(payload_b64.as_bytes());
    mac.verify_slice(&signature)
        .map_err(|_| CaramelError::Auth("invalid session token signature".to_owned()))?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| CaramelError::Auth("invalid session token payload".to_owned()))?;
    let claims: SessionClaims = serde_json::from_slice(&payload_bytes)
        .map_err(|_| CaramelError::Auth("invalid session token claims".to_owned()))?;

    if claims.exp < Utc::now().timestamp() {
        return Err(CaramelError::Auth("session token expired".to_owned()));
    }

    Ok(claims)
}

/// Extract a raw session token from `Authorization: Bearer <token>` or `Cookie: caramel_session=<token>`.
#[must_use]
pub fn extract_token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(auth_val) = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(bearer) = auth_val
            .strip_prefix("Bearer ")
            .or_else(|| auth_val.strip_prefix("bearer "))
    {
        let token = bearer.trim();
        if !token.is_empty() {
            return Some(token.to_owned());
        }
    }

    if let Some(cookie_header) = headers.get(COOKIE).and_then(|v| v.to_str().ok()) {
        for pair in cookie_header.split(';') {
            let trimmed = pair.trim();
            if let Some((name, value)) = trimmed.split_once('=')
                && name.trim() == SESSION_COOKIE_NAME
                && !value.trim().is_empty()
            {
                return Some(value.trim().to_owned());
            }
        }
    }

    None
}

/// Build the `Set-Cookie` header value storing the signed session token.
#[must_use]
pub fn build_session_cookie(token: &str) -> HeaderValue {
    let raw = format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={SESSION_TTL_SECONDS}"
    );
    HeaderValue::from_str(&raw).expect("session token is URL-safe ASCII")
}

/// Build the `Set-Cookie` header value that clears the session cookie.
#[must_use]
pub fn build_clear_session_cookie() -> HeaderValue {
    HeaderValue::from_static("caramel_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0")
}

/// Axum extractor that requires a valid authenticated Caramel user.
#[derive(Debug, Clone)]
pub struct AuthUser(pub User);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_token_from_headers(&parts.headers)
            .ok_or_else(|| ApiError::unauthorized("authentication required"))?;

        let claims = verify_session_token(&token, &state.secret)?;
        let user = state
            .db
            .get_user_by_id(claims.sub)
            .await?
            .ok_or_else(|| ApiError::unauthorized("user account no longer exists"))?;

        Ok(Self(user))
    }
}

/// Axum extractor that resolves the authenticated user if a valid token is present,
/// or yields `None` without rejecting unauthenticated requests.
#[derive(Debug, Clone)]
pub struct OptionalAuthUser(pub Option<User>);

impl FromRequestParts<AppState> for OptionalAuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let Some(token) = extract_token_from_headers(&parts.headers) else {
            return Ok(Self(None));
        };

        let Ok(claims) = verify_session_token(&token, &state.secret) else {
            return Ok(Self(None));
        };

        let user = state.db.get_user_by_id(claims.sub).await?;
        Ok(Self(user))
    }
}
