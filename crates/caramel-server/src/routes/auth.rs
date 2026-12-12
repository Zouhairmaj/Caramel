//! First-run onboarding, authentication, session cookies, and password management.

use std::net::IpAddr;
use std::path::Path;

use axum::Json;
use axum::extract::State;
use axum::http::header::{HOST, ORIGIN, SET_COOKIE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use caramel_core::{LibraryKind, User};
use caramel_scanner::ScanReport;
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::auth::{
    AuthUser, ClientIp, build_clear_session_cookie, build_session_cookie, forwarded_https,
    issue_session_token, password_sign_in, sign_session_token,
};
use crate::dto::{LibraryDto, ServerStatusDto, parse_library_kind};
use crate::error::{ApiError, ApiResult};
use crate::routes::native_picker::{has_proxy_headers, is_same_origin_post, strip_port};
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

/// Onboarding is accepted from this computer or a private network address (home LAN,
/// link-local, IPv6 ULA), never from a public address nor through a proxy. Without a known
/// client address the answer is no: `main` always serves with connect info, so `None` would
/// mean a server wired differently, and whoever completes onboarding becomes admin.
pub(crate) fn is_setup_network(client_ip: Option<IpAddr>, headers: &HeaderMap) -> bool {
    if has_proxy_headers(headers) {
        return false;
    }
    // A browser always sends `Origin` on this JSON POST: another website the owner visits
    // (permissive CORS) must not create the admin account through their browser.
    if headers.contains_key(ORIGIN) && !is_same_origin_post(headers) {
        return false;
    }
    // DNS rebinding: a public website whose name is pointed at this server's private address
    // reaches it "same-origin" from the owner's browser, with the site's name as `Host`.
    let host = headers.get(HOST).and_then(|v| v.to_str().ok());
    if host.is_some_and(|h| !is_private_network_host(strip_port(h))) {
        return false;
    }
    client_ip.is_some_and(is_private_network_ip)
}

fn is_private_network_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// A `Host` (port removed) that can only name a machine of the home network: a private or
/// loopback address, `localhost`, a bare name (`mynas`), or a name under a suffix reserved
/// for local use (`mynas.local`, `nas.lan`, `nas.home.arpa`…). A public domain name is not.
fn is_private_network_host(host: &str) -> bool {
    const LOCAL_SUFFIXES: [&str; 6] = [
        ".local",
        ".lan",
        ".home",
        ".home.arpa",
        ".internal",
        ".localdomain",
    ];
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Ok(ip) = host.parse::<IpAddr>() {
        return is_private_network_ip(ip);
    }
    !host.is_empty()
        && (!host.contains('.') || LOCAL_SUFFIXES.iter().any(|suffix| host.ends_with(suffix)))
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
    // Whoever completes onboarding becomes admin: never someone from the Internet (open port,
    // Tailscale Funnel, reverse proxy), only this computer or the home network (CAR-153).
    if !is_setup_network(client_ip, &request_headers) {
        return Err(ApiError::forbidden(
            "First-time setup only works from the network Caramel is on. Open Caramel from a device at home, with its local address (like http://192.168.1.20:8096).",
        ));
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

    // Checked again inside the insert: of two setups sent at the same moment, one wins.
    let user = state
        .db
        .create_first_admin(username, display_name, &payload.password)
        .await?
        .ok_or_else(|| ApiError::conflict("onboarding has already been completed"))?;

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
            LibraryKind::Shows => "Series",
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
            let report = crate::routes::libraries::scan_and_enrich_detached(&state, &lib).await?;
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

#[cfg(test)]
mod setup_network_tests {
    use super::*;
    use axum::http::HeaderValue;

    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    #[test]
    fn home_network_may_set_up_internet_may_not() {
        let none = HeaderMap::new();
        for ok in [
            "127.0.0.1",
            "::1",
            "192.168.1.20",
            "10.0.0.5",
            "172.20.1.2",
            "169.254.3.4",
            "fd12::1",
            "fe80::1",
            "::ffff:192.168.1.2",
        ] {
            assert!(is_setup_network(ip(ok), &none), "{ok}");
        }
        for bad in [
            "203.0.113.9",
            "8.8.8.8",
            "100.101.102.103",
            "2001:db8::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_setup_network(ip(bad), &none), "{bad}");
        }
        // Tailscale Funnel / reverse proxy on the same machine: loopback peer + proxy header.
        let mut proxied = HeaderMap::new();
        proxied.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.9"));
        assert!(!is_setup_network(ip("127.0.0.1"), &proxied));
        // Another website posting through the owner's browser.
        let mut cross = HeaderMap::new();
        cross.insert("host", HeaderValue::from_static("192.168.1.70:8096"));
        cross.insert("origin", HeaderValue::from_static("https://evil.example"));
        assert!(!is_setup_network(ip("192.168.1.20"), &cross));
        cross.insert(
            "origin",
            HeaderValue::from_static("http://192.168.1.70:8096"),
        );
        assert!(is_setup_network(ip("192.168.1.20"), &cross));
    }

    #[test]
    fn setup_is_refused_without_a_client_address() {
        assert!(!is_setup_network(None, &HeaderMap::new()));
    }

    #[test]
    fn setup_is_refused_through_a_rebound_public_name() {
        let with_host = |host: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert("host", HeaderValue::from_static(host));
            // A rebinding page is "same-origin": its `Origin` matches its `Host`.
            headers.insert(
                "origin",
                HeaderValue::from_str(&format!("http://{host}")).unwrap(),
            );
            headers
        };
        let lan = "192.168.1.20".parse().ok();
        for ok in [
            "192.168.1.70:8096",
            "localhost:8096",
            "[::1]:8096",
            "[fd12::1]:8096",
            "mynas:8096",
            "MyNAS.local:8096",
            "nas.lan",
            "nas.home.arpa:8096",
        ] {
            assert!(is_setup_network(lan, &with_host(ok)), "{ok}");
        }
        for bad in [
            "evil.example:8096",
            "rebind.attacker.com",
            "8.8.8.8:8096",
            "local.evil.example:8096",
        ] {
            assert!(!is_setup_network(lan, &with_host(bad)), "{bad}");
        }
    }
}
