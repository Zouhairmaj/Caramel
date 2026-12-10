//! Quick Connect (`CAR-128`, Kroma idea 4): sign a TV in without typing a password on it.
//!
//! The TV asks for a code (`POST /QuickConnect/Initiate`) and shows it, then polls with its
//! secret (`GET /QuickConnect/Connect`). Someone already signed in approves the code from
//! another app (`POST /QuickConnect/Authorize`), and the TV trades its secret for a session
//! (`POST /Users/AuthenticateWithQuickConnect`). Same routes and answers as Jellyfin 12.4.
//!
//! Kept in memory only: a request lives 10 minutes (Jellyfin's timeout), a secret is 32
//! random bytes and can be traded once. Guarding the 6-digit code: approving needs a
//! signed-in account, and an account that enters 5 unknown codes waits 10 minutes.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use caramel_core::{User, UserRole};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::auth::JellyfinUser;
use super::dto::{UserDto, jf_date};
use super::items::{JfQuery, Params};
use super::server_id;
use super::system::{client_field, session_info};
use crate::auth::sign_session_token;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// How long a request (and an approved secret) stays usable.
const REQUEST_TTL: Duration = Duration::from_secs(10 * 60);
/// Pending requests kept at once; the oldest goes first. Starting a request needs no
/// account, so this bounds the memory anyone on the network can make Caramel use.
const MAX_REQUESTS: usize = 32;
/// Unknown codes one account may enter before waiting [`FAILURE_WINDOW`].
const MAX_FAILURES: u32 = 5;
const FAILURE_WINDOW: Duration = Duration::from_secs(10 * 60);

/// Jellyfin `QuickConnectResult`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct QuickConnectResult {
    pub authenticated: bool,
    pub secret: String,
    pub code: String,
    pub device_id: String,
    pub device_name: String,
    pub app_name: String,
    pub app_version: String,
    pub date_added: String,
}

#[derive(Debug)]
struct Request {
    secret: String,
    device_id: String,
    device_name: String,
    app_name: String,
    app_version: String,
    added_at: DateTime<Utc>,
    created: Instant,
    /// The account that approved the code.
    approved_by: Option<Uuid>,
}

impl Request {
    fn result(&self, code: &str) -> QuickConnectResult {
        QuickConnectResult {
            authenticated: self.approved_by.is_some(),
            secret: self.secret.clone(),
            code: code.to_owned(),
            device_id: self.device_id.clone(),
            device_name: self.device_name.clone(),
            app_name: self.app_name.clone(),
            app_version: self.app_version.clone(),
            date_added: jf_date(self.added_at),
        }
    }
}

#[derive(Debug, Default)]
struct Inner {
    /// Pending and approved requests by code.
    requests: HashMap<String, Request>,
    /// Unknown codes entered per account: count and time of the first one.
    failures: HashMap<Uuid, (u32, Instant)>,
}

/// Quick Connect requests of the server.
#[derive(Debug, Default)]
pub struct QuickConnect {
    inner: Mutex<Inner>,
}

/// Why a code could not be approved.
#[derive(Debug, PartialEq, Eq)]
enum AuthorizeError {
    UnknownCode,
    AlreadyApproved,
    TooManyFailures,
}

impl QuickConnect {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner
            .requests
            .retain(|_, r| r.created.elapsed() < REQUEST_TTL);
        inner
            .failures
            .retain(|_, (_, first)| first.elapsed() < FAILURE_WINDOW);
        inner
    }

    /// New request for a device; returns its result (code and secret).
    fn initiate(
        &self,
        device_id: String,
        device_name: String,
        app_name: String,
        app_version: String,
    ) -> Option<QuickConnectResult> {
        let secret = random_hex(32)?;
        let mut inner = self.lock();
        while inner.requests.len() >= MAX_REQUESTS {
            let oldest = inner
                .requests
                .iter()
                .min_by_key(|(_, r)| r.created)
                .map(|(code, _)| code.clone())?;
            inner.requests.remove(&oldest);
        }
        let code = loop {
            let code = random_code()?;
            if !inner.requests.contains_key(&code) {
                break code;
            }
        };
        let request = Request {
            secret,
            device_id,
            device_name,
            app_name,
            app_version,
            added_at: Utc::now(),
            created: Instant::now(),
            approved_by: None,
        };
        let result = request.result(&code);
        inner.requests.insert(code, request);
        Some(result)
    }

    /// State of the request holding `secret`.
    fn status(&self, secret: &str) -> Option<QuickConnectResult> {
        let inner = self.lock();
        inner
            .requests
            .iter()
            .find(|(_, r)| constant_time_eq(&r.secret, secret))
            .map(|(code, r)| r.result(code))
    }

    /// `user` approves `code`.
    fn authorize(&self, user: Uuid, code: &str) -> Result<(), AuthorizeError> {
        let mut inner = self.lock();
        if inner
            .failures
            .get(&user)
            .is_some_and(|(count, _)| *count >= MAX_FAILURES)
        {
            return Err(AuthorizeError::TooManyFailures);
        }
        let Some(request) = inner.requests.get_mut(code.trim()) else {
            let entry = inner.failures.entry(user).or_insert((0, Instant::now()));
            entry.0 += 1;
            return Err(AuthorizeError::UnknownCode);
        };
        if request.approved_by.is_some() {
            return Err(AuthorizeError::AlreadyApproved);
        }
        request.approved_by = Some(user);
        Ok(())
    }

    /// The account that approved the request holding `secret`. The request is used up.
    fn redeem(&self, secret: &str) -> Option<Uuid> {
        let mut inner = self.lock();
        let code = inner
            .requests
            .iter()
            .find(|(_, r)| r.approved_by.is_some() && constant_time_eq(&r.secret, secret))
            .map(|(code, _)| code.clone())?;
        inner.requests.remove(&code).and_then(|r| r.approved_by)
    }
}

/// `len` random bytes as uppercase hex, like Jellyfin's secrets.
fn random_hex(len: usize) -> Option<String> {
    let mut bytes = vec![0u8; len];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02X}")).collect())
}

/// A uniform 6-digit code, `100000` to `999999`.
fn random_code() -> Option<String> {
    const SPAN: u32 = 900_000;
    // Largest multiple of SPAN below 2^32: values above it would favour small codes.
    const LIMIT: u32 = u32::MAX - u32::MAX % SPAN;
    loop {
        let mut raw = [0u8; 4];
        getrandom::fill(&mut raw).ok()?;
        let value = u32::from_le_bytes(raw);
        if value < LIMIT {
            return Some((100_000 + value % SPAN).to_string());
        }
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// `GET /QuickConnect/Enabled`
pub async fn enabled() -> Json<bool> {
    Json(true)
}

/// `POST /QuickConnect/Initiate` — the device must name itself in its authorization header
/// (`Client`, `Device`, `DeviceId`, `Version`), like Jellyfin asks.
pub async fn initiate(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<QuickConnectResult>> {
    let field = |name: &str| {
        client_field(&headers, name)
            .map(|v| super::auth::percent_decode(&v))
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| ApiError::bad_request(format!("{name} is required")))
    };
    let device_id = field("DeviceId")?;
    let device_name = field("Device")?;
    let app_name = field("Client")?;
    let app_version = field("Version")?;
    let result = state
        .quick_connect
        .initiate(device_id, device_name, app_name, app_version)
        .ok_or_else(|| ApiError::internal("no random numbers for a Quick Connect code"))?;
    tracing::info!(
        device = %result.device_name,
        app = %result.app_name,
        "quick connect code requested"
    );
    Ok(Json(result))
}

/// `GET /QuickConnect/Connect?secret=…`
pub async fn connect(
    State(state): State<AppState>,
    Query(params): Params,
) -> ApiResult<Json<QuickConnectResult>> {
    let q = JfQuery::from_pairs(params);
    let secret = q
        .get("secret")
        .ok_or_else(|| ApiError::bad_request("secret is required"))?;
    state
        .quick_connect
        .status(secret)
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Unknown secret"))
}

/// `POST /QuickConnect/Authorize?code=…[&userId=…]` — an administrator may approve a code
/// for another account; anyone else only for themselves.
pub async fn authorize(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    Query(params): Params,
) -> ApiResult<Json<bool>> {
    let q = JfQuery::from_pairs(params);
    let code = q
        .get("code")
        .ok_or_else(|| ApiError::bad_request("code is required"))?;
    let target = match q.get("userid") {
        Some(raw) => {
            let id = super::parse_id(raw)?;
            if id != user.id && user.role != UserRole::Admin {
                return Err(ApiError::forbidden(
                    "only an administrator can approve a code for another account",
                ));
            }
            if state.db.get_user_session(id).await?.is_none() {
                return Err(ApiError::not_found("user not found"));
            }
            id
        }
        None => user.id,
    };
    match state.quick_connect.authorize(target, code) {
        Ok(()) => {
            tracing::info!(user = %user.username, "quick connect code approved");
            Ok(Json(true))
        }
        Err(AuthorizeError::UnknownCode) => Err(ApiError::not_found("Unable to find request")),
        Err(AuthorizeError::AlreadyApproved) => {
            Err(ApiError::bad_request("Request is already authorized"))
        }
        Err(AuthorizeError::TooManyFailures) => Err(ApiError::too_many_requests(
            "too many unknown codes; try again in a few minutes",
        )),
    }
}

/// `POST /Users/AuthenticateWithQuickConnect` — `{"Secret": "…"}`; answers like
/// `AuthenticateByName`.
pub async fn authenticate(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let payload: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::bad_request("invalid JSON body"))?;
    let secret = payload
        .as_object()
        .and_then(|o| o.iter().find(|(k, _)| k.eq_ignore_ascii_case("secret")))
        .and_then(|(_, v)| v.as_str())
        .ok_or_else(|| ApiError::bad_request("Secret is required"))?;
    let user_id = state
        .quick_connect
        .redeem(secret)
        .ok_or_else(|| ApiError::not_found("Unable to find request"))?;
    let (user, epoch): (User, i64) = state
        .db
        .get_user_session(user_id)
        .await?
        .ok_or_else(|| ApiError::not_found("user not found"))?;
    let token = sign_session_token(&user, epoch, &state.secret)?;
    let sid = server_id(&state);
    tracing::info!(user = %user.username, "signed in with quick connect");
    Ok(Json(json!({
        "User": UserDto::from_user(&sid, &user),
        "SessionInfo": session_info(&sid, &user, &headers),
        "AccessToken": token,
        "ServerId": sid,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(qc: &QuickConnect) -> QuickConnectResult {
        qc.initiate("dev".into(), "TV".into(), "App".into(), "1.0".into())
            .unwrap()
    }

    #[test]
    fn code_approved_then_secret_traded_once() {
        let qc = QuickConnect::default();
        let user = Uuid::new_v4();
        let r = start(&qc);
        assert_eq!(r.code.len(), 6);
        assert_eq!(r.secret.len(), 64);
        assert!(!qc.status(&r.secret).unwrap().authenticated);
        assert_eq!(qc.redeem(&r.secret), None, "not approved yet");

        qc.authorize(user, &r.code).unwrap();
        assert!(qc.status(&r.secret).unwrap().authenticated);
        assert_eq!(
            qc.authorize(user, &r.code),
            Err(AuthorizeError::AlreadyApproved)
        );
        assert_eq!(qc.redeem(&r.secret), Some(user));
        assert_eq!(qc.redeem(&r.secret), None, "a secret is used once");
        assert!(qc.status(&r.secret).is_none());
    }

    #[test]
    fn unknown_codes_lock_the_account_out() {
        let qc = QuickConnect::default();
        let user = Uuid::new_v4();
        let r = start(&qc);
        let wrong = if r.code == "100000" {
            "100001"
        } else {
            "100000"
        };
        for _ in 0..MAX_FAILURES {
            assert_eq!(qc.authorize(user, wrong), Err(AuthorizeError::UnknownCode));
        }
        assert_eq!(
            qc.authorize(user, &r.code),
            Err(AuthorizeError::TooManyFailures)
        );
        // Another account is not affected.
        qc.authorize(Uuid::new_v4(), &r.code).unwrap();
    }

    #[test]
    fn pending_requests_are_bounded() {
        let qc = QuickConnect::default();
        let first = start(&qc);
        for _ in 0..MAX_REQUESTS {
            start(&qc);
        }
        assert!(qc.status(&first.secret).is_none(), "the oldest went first");
        assert_eq!(qc.lock().requests.len(), MAX_REQUESTS);
    }

    #[test]
    fn codes_are_six_digits() {
        for _ in 0..1000 {
            let code: u32 = random_code().unwrap().parse().unwrap();
            assert!((100_000..=999_999).contains(&code));
        }
    }
}
