//! Jellyfin system, discovery, branding and sign-in endpoints.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::auth::JellyfinUser;
use super::dto::{UserDto, jf_id};
use super::{JELLYFIN_COMPAT_VERSION, server_id};
use crate::auth::sign_session_token;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const SERVER_NAME: &str = "Caramel";

/// `http://host:port` as seen by the client, for `LocalAddress`.
fn local_address(headers: &HeaderMap) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .filter(|h| !h.is_empty() && !h.contains(['/', ' ', '\\']))
        .unwrap_or("localhost");
    format!("http://{host}")
}

fn public_info(state: &AppState, headers: &HeaderMap) -> Value {
    json!({
        "LocalAddress": local_address(headers),
        "ServerName": SERVER_NAME,
        "Version": JELLYFIN_COMPAT_VERSION,
        "ProductName": "Jellyfin Server",
        "OperatingSystem": "",
        "Id": server_id(state),
        "StartupWizardCompleted": true,
    })
}

/// `GET /System/Info/Public` — what clients read before signing in.
pub async fn info_public(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    Json(public_info(&state, &headers))
}

/// `GET /System/Info`
pub async fn info(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    headers: HeaderMap,
) -> Json<Value> {
    let mut value = public_info(&state, &headers);
    if let Some(obj) = value.as_object_mut() {
        obj.insert("OperatingSystem".into(), json!(std::env::consts::OS));
        obj.insert(
            "OperatingSystemDisplayName".into(),
            json!(std::env::consts::OS),
        );
        obj.insert("HasPendingRestart".into(), json!(false));
        obj.insert("IsShuttingDown".into(), json!(false));
        obj.insert("SupportsLibraryMonitor".into(), json!(true));
        obj.insert("CanSelfRestart".into(), json!(false));
        obj.insert("CanLaunchWebBrowser".into(), json!(false));
        obj.insert("HasUpdateAvailable".into(), json!(false));
        obj.insert("CompletedInstallations".into(), json!([]));
        obj.insert("CastReceiverApplications".into(), json!([]));
    }
    Json(value)
}

/// `GET|POST /System/Ping`
pub async fn ping() -> Json<&'static str> {
    Json("Jellyfin Server")
}

/// `GET /Branding/Configuration`
pub async fn branding() -> Json<Value> {
    Json(json!({ "LoginDisclaimer": "", "CustomCss": "", "SplashscreenEnabled": false }))
}

/// `GET /Branding/Css`
pub async fn branding_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css")], "")
}

/// `GET /QuickConnect/Enabled` — Quick Connect is not offered.
pub async fn quick_connect_enabled() -> Json<bool> {
    Json(false)
}

/// `GET /DisplayPreferences/{id}` — default, non-persisted preferences.
pub async fn display_preferences(
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> Json<Value> {
    Json(json!({
        "Id": id,
        "SortBy": "SortName",
        "SortOrder": "Ascending",
        "RememberIndexing": false,
        "PrimaryImageHeight": 250,
        "PrimaryImageWidth": 250,
        "CustomPrefs": {},
        "ScrollDirection": "Horizontal",
        "ShowBackdrop": true,
        "RememberSorting": false,
        "ShowSidebar": false,
        "Client": "emby",
    }))
}

/// Generic `204 No Content` for client notifications Caramel does not need.
pub async fn no_content() -> StatusCode {
    StatusCode::NO_CONTENT
}

/// `GET /Users/Public` — Caramel never lists accounts on the sign-in screen.
pub async fn public_users() -> Json<Vec<Value>> {
    Json(Vec::new())
}

/// `GET /Users/Me`
pub async fn me(State(state): State<AppState>, JellyfinUser(user): JellyfinUser) -> Json<UserDto> {
    Json(UserDto::from_user(&server_id(&state), &user))
}

/// `GET /Users/{userId}` — only the signed-in user can be read.
pub async fn user_by_id(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(user_id): AxumPath<String>,
) -> ApiResult<Json<UserDto>> {
    if Uuid::parse_str(&user_id).ok() != Some(user.id) {
        return Err(ApiError::not_found("user not found"));
    }
    Ok(Json(UserDto::from_user(&server_id(&state), &user)))
}

/// First of `names` (in that priority order) present in `body`, keys compared without case.
fn field<'a>(body: &'a Value, names: &[&str]) -> Option<&'a str> {
    let obj = body.as_object()?;
    names.iter().find_map(|name| {
        obj.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| v.as_str())
    })
}

/// `POST /Users/AuthenticateByName` — `{"Username": "...", "Pw": "..."}`.
///
/// Returns a regular Caramel session token as the Jellyfin `AccessToken`.
///
/// Older Emby-style clients also send the legacy Emby `Password` field, which
/// holds a SHA-1 hash of the password. `Pw` holds the clear password and always wins.
pub async fn authenticate_by_name(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let payload: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::bad_request("invalid JSON body"))?;
    let username = field(&payload, &["Username"]).unwrap_or_default();
    let password = field(&payload, &["Pw", "Password"]).unwrap_or_default();
    if username.trim().is_empty() {
        return Err(ApiError::bad_request("username is required"));
    }

    let user = state
        .db
        .authenticate_user(username, password)
        .await?
        .ok_or_else(|| ApiError::unauthorized("invalid username or password"))?;
    let token = sign_session_token(&user, &state.secret)?;
    let sid = server_id(&state);

    let client = client_field(&headers, "Client").unwrap_or_else(|| "Unknown".to_owned());
    let device = client_field(&headers, "Device").unwrap_or_else(|| "Unknown".to_owned());
    let device_id = client_field(&headers, "DeviceId").unwrap_or_default();
    let version = client_field(&headers, "Version").unwrap_or_default();

    Ok(Json(json!({
        "User": UserDto::from_user(&sid, &user),
        "SessionInfo": {
            "Id": jf_id(Uuid::new_v4()),
            "UserId": jf_id(user.id),
            "UserName": user.display_name,
            "Client": client,
            "DeviceName": device,
            "DeviceId": device_id,
            "ApplicationVersion": version,
            "LastActivityDate": Utc::now().to_rfc3339(),
            "ServerId": sid,
            "IsActive": true,
            "SupportsMediaControl": false,
            "SupportsRemoteControl": false,
            "PlayableMediaTypes": ["Video"],
            "SupportedCommands": [],
        },
        "AccessToken": token,
        "ServerId": sid,
    })))
}

/// Read a field (`Client`, `Device`…) from the `MediaBrowser` authorization header.
fn client_field(headers: &HeaderMap, name: &str) -> Option<String> {
    ["authorization", "x-emby-authorization"]
        .iter()
        .filter_map(|h| headers.get(*h).and_then(|v| v.to_str().ok()))
        .find_map(|value| {
            let (_, params) = value.trim().split_once(char::is_whitespace)?;
            params.split(',').find_map(|pair| {
                let (key, raw) = pair.split_once('=')?;
                key.trim()
                    .eq_ignore_ascii_case(name)
                    .then(|| raw.trim().trim_matches('"').to_owned())
            })
        })
}
