//! Pure-Rust HMAC-SHA256 session token signing, verification, and Axum extractors.
//!
//! Zero OpenSSL dependency for static `musl` builds.

use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use caramel_core::{CaramelError, CaramelResult, User, UserRole};
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::login_limit::retry_message;
use crate::state::AppState;
use tracing::warn;

type HmacSha256 = Hmac<Sha256>;

/// Name of the HttpOnly session cookie set by `/api/v1/onboarding` and `/api/v1/auth/login`.
pub const SESSION_COOKIE_NAME: &str = "caramel_session";

/// Default session token lifetime (30 days in seconds).
pub const SESSION_TTL_SECONDS: i64 = 30 * 24 * 60 * 60;

/// Short-lived Jellyfin stream ticket lifetime (12 hours in seconds).
/// Returned as `MediaSource.ETag` in `PlaybackInfo` and echoed in `?tag=…` on
/// `/Videos/{id}/stream` by Android TV / Wholphin ExoPlayer clients that omit auth headers.
pub const STREAM_TICKET_TTL_SECONDS: i64 = 12 * 60 * 60;

/// Domain-separation prefix so a stream ticket can never verify as a session token or vice versa.
const STREAM_TICKET_DOMAIN: &[u8] = b"caramel-stream-v1:";

const SECRET_FILENAME: &str = ".session_secret";

/// Claims embedded in a signed Caramel session token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionClaims {
    pub sub: Uuid,
    pub role: UserRole,
    pub iat: i64,
    pub exp: i64,
    /// The user's session epoch when the token was signed. Changing the password bumps the
    /// epoch, which invalidates every older token. Tokens from before epochs existed read 0.
    #[serde(default)]
    pub ep: i64,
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
        let raw = read_secret_file(&secret_path)?;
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
    write_secret_file(&secret_path, encoded.as_bytes())?;

    Ok(secret)
}

/// Reads an existing session secret and makes the file private again (0600) on Unix.
///
/// Installs from before 0.4.0-beta.7 wrote the file with the default umask, often 0644,
/// and an update keeps the file as it was (CAR-289). The mode is changed through the
/// handle already opened for reading, so it applies to the file whose key is used. A
/// failure to change it (a file owned by another account, a read-only volume) is logged
/// and does not stop the server: the key itself is still valid.
fn read_secret_file(path: &Path) -> CaramelResult<String> {
    use std::io::Read;

    let mut file = fs::File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = file.metadata()?.permissions().mode() & 0o777;
        if mode & 0o077 != 0
            && let Err(err) = file.set_permissions(fs::Permissions::from_mode(0o600))
        {
            tracing::warn!(
                path = %path.display(),
                mode = format_args!("{mode:o}"),
                "the session secret file is readable by other accounts and could not be made private: {err}"
            );
        }
    }
    let mut raw = String::new();
    file.read_to_string(&mut raw)?;
    Ok(raw)
}

/// Writes a secret (the session secret, a service account) so that no other local user can ever open it: the file is
/// created private (0600) before the first byte lands, through a temporary file renamed
/// into place. A `chmod` after `fs::write` would leave a window where the default umask
/// applies, and a reader who opened the file then keeps it.
pub(crate) fn write_secret_file(path: &Path, contents: &[u8]) -> CaramelResult<()> {
    use std::io::Write;

    let tmp = path.with_extension("tmp");
    // A leftover from an interrupted start: `create_new` below must own a fresh file.
    let _ = fs::remove_file(&tmp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let written = file.write_all(contents).and_then(|()| file.sync_all());
    drop(file);
    let saved = written.and_then(|()| fs::rename(&tmp, path));
    if saved.is_err() {
        // No copy of the secret stays behind under a name nothing looks at.
        let _ = fs::remove_file(&tmp);
    }
    Ok(saved?)
}

/// Signed claims embedded in a per-item Jellyfin stream ticket (`MediaSource.ETag` → `?tag=…`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamTicketClaims {
    pub item: Uuid,
    pub sub: Uuid,
    pub exp: i64,
    #[serde(default)]
    pub ep: i64,
}

/// Sign a short-lived HMAC-SHA256 stream ticket bound to one `(item_id, user, session_epoch)`.
///
/// `session_epoch` is the epoch of the session that asked for the ticket (see
/// [`resolve_session`]), never one read again from the database: a request authenticated
/// just before a password change must not come out with a ticket valid after it.
pub fn issue_stream_ticket(
    state: &AppState,
    item_id: Uuid,
    user: &User,
    session_epoch: i64,
) -> ApiResult<String> {
    Ok(sign_stream_ticket(
        item_id,
        user.id,
        session_epoch,
        &state.secret,
    )?)
}

/// Pure HMAC-SHA256 signer for per-item stream tickets (domain-separated from session tokens).
pub fn sign_stream_ticket(
    item_id: Uuid,
    user_id: Uuid,
    epoch: i64,
    secret: &[u8; 32],
) -> CaramelResult<String> {
    let claims = StreamTicketClaims {
        item: item_id,
        sub: user_id,
        exp: Utc::now().timestamp() + STREAM_TICKET_TTL_SECONDS,
        ep: epoch,
    };

    let payload_json = serde_json::to_vec(&claims).map_err(|err| {
        CaramelError::Internal(format!("failed to serialize stream ticket claims: {err}"))
    })?;
    let payload_b64 = URL_SAFE_NO_PAD.encode(payload_json);

    let mut mac = HmacSha256::new_from_slice(secret)
        .map_err(|err| CaramelError::Internal(format!("failed to initialize HMAC: {err}")))?;
    mac.update(STREAM_TICKET_DOMAIN);
    mac.update(payload_b64.as_bytes());
    let signature = mac.finalize().into_bytes();
    let sig_b64 = URL_SAFE_NO_PAD.encode(signature);

    Ok(format!("{payload_b64}.{sig_b64}"))
}

/// Verify signature, expiration, and target item ID of a stream ticket.
pub fn verify_stream_ticket_claims(
    ticket: &str,
    expected_item_id: Uuid,
    secret: &[u8; 32],
) -> CaramelResult<StreamTicketClaims> {
    let Some((payload_b64, sig_b64)) = ticket.split_once('.') else {
        return Err(CaramelError::Auth("malformed stream ticket".to_owned()));
    };

    if sig_b64.contains('.') {
        return Err(CaramelError::Auth("malformed stream ticket".to_owned()));
    }

    let signature = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| CaramelError::Auth("invalid stream ticket signature".to_owned()))?;

    let mut mac = HmacSha256::new_from_slice(secret)
        .map_err(|err| CaramelError::Internal(format!("failed to initialize HMAC: {err}")))?;
    mac.update(STREAM_TICKET_DOMAIN);
    mac.update(payload_b64.as_bytes());
    mac.verify_slice(&signature)
        .map_err(|_| CaramelError::Auth("invalid stream ticket signature".to_owned()))?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| CaramelError::Auth("invalid stream ticket payload".to_owned()))?;
    let claims: StreamTicketClaims = serde_json::from_slice(&payload_bytes)
        .map_err(|_| CaramelError::Auth("invalid stream ticket claims".to_owned()))?;

    if claims.exp < Utc::now().timestamp() {
        return Err(CaramelError::Auth("stream ticket expired".to_owned()));
    }

    if claims.item != expected_item_id {
        return Err(CaramelError::Auth(
            "stream ticket does not match requested item".to_owned(),
        ));
    }

    Ok(claims)
}

/// Verify a stream ticket against the database (user still exists and `session_epoch` matches).
pub async fn verify_stream_ticket(
    state: &AppState,
    ticket: &str,
    expected_item_id: Uuid,
) -> ApiResult<User> {
    let claims = verify_stream_ticket_claims(ticket, expected_item_id, &state.secret)?;
    let (user, current_epoch) = state
        .db
        .get_user_session(claims.sub)
        .await?
        .ok_or_else(|| ApiError::unauthorized("stream ticket user no longer exists"))?;
    if claims.ep != current_epoch {
        return Err(ApiError::unauthorized("stream ticket has been revoked"));
    }
    Ok(user)
}

/// Sign a new HMAC-SHA256 session token for `user` at their current session epoch.
pub async fn issue_session_token(state: &AppState, user: &User) -> ApiResult<String> {
    let (_, epoch) = state
        .db
        .get_user_session(user.id)
        .await?
        .ok_or_else(|| ApiError::unauthorized("user account no longer exists"))?;
    Ok(sign_session_token(user, epoch, &state.secret)?)
}

/// Sign a new HMAC-SHA256 session token for `user`, bound to session epoch `epoch`.
pub fn sign_session_token(user: &User, epoch: i64, secret: &[u8; 32]) -> CaramelResult<String> {
    let now = Utc::now().timestamp();
    let claims = SessionClaims {
        sub: user.id,
        role: user.role,
        iat: now,
        exp: now + SESSION_TTL_SECONDS,
        ep: epoch,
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
///
/// `secure` adds the `Secure` flag (cookie only sent over HTTPS): set it when the browser
/// reached Caramel over HTTPS (see [`forwarded_https`]). Plain-HTTP LAN access must not
/// get it, or the browser would drop the cookie.
#[must_use]
pub fn build_session_cookie(token: &str, secure: bool) -> HeaderValue {
    let secure_flag = if secure { "; Secure" } else { "" };
    let raw = format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={SESSION_TTL_SECONDS}{secure_flag}"
    );
    HeaderValue::from_str(&raw).expect("session token is URL-safe ASCII")
}

/// Whether the browser reached Caramel over HTTPS through a local reverse proxy
/// (Tailscale Funnel/Serve, Caddy…): `X-Forwarded-Proto: https`, trusted only when the TCP
/// peer is loopback. Anyone on the LAN could send that header themselves.
#[must_use]
pub fn forwarded_https(headers: &HeaderMap, client_ip: Option<IpAddr>) -> bool {
    client_ip.is_some_and(|ip| ip.is_loopback())
        && headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .is_some_and(|proto| proto.trim().eq_ignore_ascii_case("https"))
}

/// Build the `Set-Cookie` header value that clears the session cookie.
#[must_use]
pub fn build_clear_session_cookie() -> HeaderValue {
    HeaderValue::from_static("caramel_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0")
}

/// Resolve the user behind a session token: valid signature, not expired, account still
/// there, and password not changed since the token was signed.
pub async fn resolve_session_user(state: &AppState, token: &str) -> ApiResult<User> {
    Ok(resolve_session(state, token).await?.0)
}

/// [`resolve_session_user`], with the session epoch the token was checked against. Sign
/// anything derived from this session (a stream ticket) with that epoch.
pub async fn resolve_session(state: &AppState, token: &str) -> ApiResult<(User, i64)> {
    let claims = verify_session_token(token, &state.secret)?;
    let (user, epoch) = state
        .db
        .get_user_session(claims.sub)
        .await?
        .ok_or_else(|| ApiError::unauthorized("user account no longer exists"))?;
    if claims.ep != epoch {
        return Err(ApiError::unauthorized("session ended, sign in again"));
    }
    Ok((user, epoch))
}

/// Password checks (Argon2id, about 19 MiB each) allowed to run at the same time.
/// Bounds the memory a burst of sign-ins can take, whatever usernames it uses.
pub const MAX_CONCURRENT_PASSWORD_CHECKS: usize = 4;
/// How long a sign-in waits for a free slot before giving up with 503.
const PASSWORD_CHECK_QUEUE_WAIT: Duration = Duration::from_secs(5);

/// Check a username and password for sign-in, with brute-force protection
/// (see [`crate::login_limit`]) and a cap on concurrent Argon2 checks. Shared by the web and
/// Jellyfin sign-in routes and the current-password check of `/account/password`.
///
/// Returns the user and the session epoch read with the verified hash: sign new tokens with
/// that epoch, never with one read later.
pub async fn password_sign_in(
    state: &AppState,
    username: &str,
    password: &str,
    client_ip: Option<IpAddr>,
) -> ApiResult<(User, i64)> {
    let attempt = state
        .login_limiter
        .reserve(username, client_ip)
        .map_err(|wait| ApiError::too_many_requests(retry_message(wait)))?;
    let permit = match tokio::time::timeout(
        PASSWORD_CHECK_QUEUE_WAIT,
        Arc::clone(&state.password_checks).acquire_owned(),
    )
    .await
    {
        Ok(Ok(permit)) => permit,
        _ => {
            // Busy: the password was never checked, so the attempt does not count.
            state.login_limiter.cancel(attempt);
            warn!("sign-in refused: too many password checks in progress");
            return Err(ApiError::service_unavailable(
                "the server is busy, try again in a moment",
            ));
        }
    };
    // The permit rides along into the Argon2 task: it is released when the hash finishes,
    // not when this future is dropped by a client that hung up.
    match state
        .db
        .authenticate_user(username, password, permit)
        .await?
    {
        Some(found) => {
            state.login_limiter.succeeded(attempt);
            Ok(found)
        }
        None => {
            // The attempt stays counted.
            drop(attempt);
            warn!("failed sign-in attempt");
            Err(ApiError::unauthorized("invalid username or password"))
        }
    }
}

/// Client IP of the TCP peer, when the server runs with connect info (always in `main`).
#[must_use]
pub fn peer_ip(parts_extensions: &axum::http::Extensions) -> Option<IpAddr> {
    parts_extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().to_canonical())
}

/// Axum extractor giving the client IP (`None` in tests without connect info).
#[derive(Debug, Clone, Copy)]
pub struct ClientIp(pub Option<IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(peer_ip(&parts.extensions)))
    }
}

/// The user a request was authenticated as by [`require_session`], stored in the request
/// extensions so the handler's extractors don't look the session up a second time.
#[derive(Debug, Clone)]
struct SessionUser(User);

/// Route layer: reject requests without a valid session (401), before the handler runs.
pub async fn require_session(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(token) = extract_token_from_headers(request.headers()) else {
        return ApiError::unauthorized("authentication required").into_response();
    };
    match resolve_session_user(&state, &token).await {
        Ok(user) => {
            request.extensions_mut().insert(SessionUser(user));
            next.run(request).await
        }
        Err(err) => err.into_response(),
    }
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
        if let Some(SessionUser(user)) = parts.extensions.get::<SessionUser>() {
            return Ok(Self(user.clone()));
        }
        let token = extract_token_from_headers(&parts.headers)
            .ok_or_else(|| ApiError::unauthorized("authentication required"))?;
        Ok(Self(resolve_session_user(state, &token).await?))
    }
}

/// Axum extractor that requires a signed-in admin (403 for members).
#[derive(Debug, Clone)]
pub struct AdminUser(pub User);

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let AuthUser(user) = AuthUser::from_request_parts(parts, state).await?;
        if user.role != UserRole::Admin {
            return Err(ApiError::forbidden("admin access required"));
        }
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
        if let Some(SessionUser(user)) = parts.extensions.get::<SessionUser>() {
            return Ok(Self(Some(user.clone())));
        }
        let Some(token) = extract_token_from_headers(&parts.headers) else {
            return Ok(Self(None));
        };
        Ok(Self(resolve_session_user(state, &token).await.ok()))
    }
}

#[cfg(test)]
mod cookie_tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn secure_flag_only_for_https_through_a_local_proxy() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        let loopback = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        let lan = Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 9)));
        assert!(forwarded_https(&headers, loopback));
        assert!(!forwarded_https(&headers, lan), "spoofable from the LAN");
        assert!(!forwarded_https(&HeaderMap::new(), loopback));

        let cookie = build_session_cookie("a.b", true);
        assert!(cookie.to_str().unwrap().ends_with("; Secure"));
        assert!(
            !build_session_cookie("a.b", false)
                .to_str()
                .unwrap()
                .contains("Secure")
        );
    }
}

#[cfg(test)]
mod secret_file_tests {
    use super::*;

    #[test]
    fn the_secret_file_is_private_from_its_first_byte_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let created = load_or_create_secret(dir.path()).unwrap();
        let path = dir.path().join(SECRET_FILENAME);
        assert!(path.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "mode {mode:o}");
        }
        // No temporary file left behind, and the next start reads the same key.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(load_or_create_secret(dir.path()).unwrap(), created);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_no_copy_of_the_secret() {
        let dir = tempfile::tempdir().unwrap();
        // A folder in the way: the rename into place fails.
        let path = dir.path().join(".account");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("inside"), b"x").unwrap();
        assert!(write_secret_file(&path, b"password").is_err());
        assert!(!path.with_extension("tmp").exists());
    }

    #[test]
    fn a_leftover_temporary_file_never_lends_its_permissions_to_the_secret() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SECRET_FILENAME);
        let leftover = path.with_extension("tmp");
        fs::write(&leftover, "stale").unwrap();
        fs::set_permissions(&leftover, fs::Permissions::from_mode(0o644)).unwrap();

        load_or_create_secret(dir.path()).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "mode {mode:o}");
    }

    /// CAR-289: an install updated from before 0.4.0-beta.7 keeps a secret file written with
    /// the default umask (often 0644). Loading it must make it private again, and keep the key.
    #[cfg(unix)]
    #[test]
    fn an_existing_secret_left_readable_by_others_is_made_private_again_on_load() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let created = load_or_create_secret(dir.path()).unwrap();
        let path = dir.path().join(SECRET_FILENAME);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

        assert_eq!(load_or_create_secret(dir.path()).unwrap(), created);
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "mode {mode:o}");
    }
}
