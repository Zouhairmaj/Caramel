//! Jellyfin API compatibility layer (first minimal version).
//!
//! Lets Jellyfin clients such as Infuse, Swiftfin or Findroid sign in with a Caramel
//! account, browse movies and shows, Direct Play files and sync watch progress.
//! Transcoding, Live TV, music, favorites and the WebSocket are not offered.
//!
//! Jellyfin serves its API at the server root with case-insensitive paths, so every
//! request whose first path segment is a Jellyfin prefix is lowercased before routing
//! (see [`normalize_jellyfin_path`]) and the routes below are all lowercase.

pub mod auth;
pub mod dto;
mod items;
mod playback;
mod system;

use axum::Router;
use axum::extract::Request;
use axum::http::Uri;
use axum::routing::{get, post};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use uuid::Uuid;

use crate::error::ApiError;
use crate::state::AppState;

/// Jellyfin server version Caramel reports to clients.
pub const JELLYFIN_COMPAT_VERSION: &str = "10.11.11";

/// First path segments (lowercase) that belong to the Jellyfin API.
const JELLYFIN_PREFIXES: [&str; 13] = [
    "system",
    "users",
    "userviews",
    "useritems",
    "userplayeditems",
    "items",
    "shows",
    "videos",
    "sessions",
    "quickconnect",
    "branding",
    "displaypreferences",
    "playback",
];

/// Stable server id derived from the session secret (32 hex digits, like Jellyfin's).
#[must_use]
pub fn server_id(state: &AppState) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(state.secret.as_ref()).expect("HMAC accepts any key length");
    mac.update(b"caramel-jellyfin-server-id");
    let digest = mac.finalize().into_bytes();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    jf_uuid(Uuid::from_bytes(bytes))
}

fn jf_uuid(id: Uuid) -> String {
    dto::jf_id(id)
}

/// Parse a Jellyfin id (32 hex digits) or a dashed UUID.
pub(crate) fn parse_id(raw: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(raw.trim()).map_err(|_| ApiError::not_found("item not found"))
}

/// Rewrite `/Users/…/Items` to `/users/…/items` (query string untouched) when the first
/// segment is a Jellyfin prefix, so routing is case-insensitive like Jellyfin's.
pub fn normalize_jellyfin_path(mut request: Request) -> Request {
    let path = request.uri().path();
    let first = path
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    let is_jellyfin = JELLYFIN_PREFIXES
        .iter()
        .any(|p| first.eq_ignore_ascii_case(p));
    if !is_jellyfin || !path.bytes().any(|b| b.is_ascii_uppercase()) {
        return request;
    }

    let lowered = path.to_ascii_lowercase();
    let path_and_query = match request.uri().query() {
        Some(q) => format!("{lowered}?{q}"),
        None => lowered,
    };
    let mut parts = request.uri().clone().into_parts();
    if let Ok(pq) = path_and_query.parse() {
        parts.path_and_query = Some(pq);
        if let Ok(uri) = Uri::from_parts(parts) {
            *request.uri_mut() = uri;
        }
    }
    request
}

/// All Jellyfin-compatible routes, mounted at the server root.
pub fn router() -> Router<AppState> {
    Router::new()
        // System & discovery
        .route("/system/info/public", get(system::info_public))
        .route("/system/info", get(system::info))
        .route("/system/ping", get(system::ping).post(system::ping))
        .route("/branding/configuration", get(system::branding))
        .route("/branding/css", get(system::branding_css))
        .route("/branding/css.css", get(system::branding_css))
        .route("/quickconnect/enabled", get(system::quick_connect_enabled))
        .route("/displaypreferences/{id}", get(system::display_preferences))
        // Users & sessions
        .route(
            "/users/authenticatebyname",
            post(system::authenticate_by_name),
        )
        .route("/users/public", get(system::public_users))
        .route("/users/me", get(system::me))
        .route("/users/{user_id}", get(system::user_by_id))
        .route("/sessions/capabilities", post(system::no_content))
        .route("/sessions/capabilities/full", post(system::no_content))
        .route("/sessions/logout", post(system::no_content))
        // Libraries & items
        .route("/userviews", get(items::views))
        .route("/users/{user_id}/views", get(items::user_views))
        .route("/items", get(items::items))
        .route("/users/{user_id}/items", get(items::user_items))
        .route("/items/latest", get(items::latest))
        .route("/users/{user_id}/items/latest", get(items::user_latest))
        .route("/useritems/resume", get(items::resume))
        .route("/users/{user_id}/items/resume", get(items::user_resume))
        .route("/items/{id}", get(items::item))
        .route("/users/{user_id}/items/{id}", get(items::user_item))
        .route("/items/{id}/similar", get(items::empty_result))
        .route("/items/{id}/specialfeatures", get(items::empty_list))
        .route(
            "/users/{user_id}/items/{id}/specialfeatures",
            get(items::empty_list),
        )
        .route("/items/{id}/localtrailers", get(items::empty_list))
        .route(
            "/users/{user_id}/items/{id}/localtrailers",
            get(items::empty_list),
        )
        .route("/items/{id}/intros", get(items::empty_result))
        .route(
            "/users/{user_id}/items/{id}/intros",
            get(items::empty_result),
        )
        .route("/shows/nextup", get(items::next_up))
        .route("/shows/{id}/seasons", get(items::seasons))
        .route("/shows/{id}/episodes", get(items::episodes))
        .route(
            "/items/{id}/images/{image_type}",
            get(items::image).head(items::image),
        )
        .route(
            "/items/{id}/images/{image_type}/{index}",
            get(items::image_indexed).head(items::image_indexed),
        )
        // Playback & progress
        .route(
            "/items/{id}/playbackinfo",
            get(playback::playback_info).post(playback::playback_info),
        )
        .route(
            "/videos/{id}/{file}",
            get(playback::video_stream).head(playback::video_stream_head),
        )
        .route(
            "/items/{id}/download",
            get(playback::download).head(playback::download_head),
        )
        .route("/sessions/playing", post(playback::playing))
        .route("/sessions/playing/progress", post(playback::playing))
        .route("/sessions/playing/stopped", post(playback::playing))
        .route("/sessions/playing/ping", post(system::no_content))
        .route(
            "/users/{user_id}/playeditems/{id}",
            post(playback::user_mark_played).delete(playback::user_mark_unplayed),
        )
        .route(
            "/userplayeditems/{id}",
            post(playback::mark_played).delete(playback::mark_unplayed),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;

    fn normalized(uri: &str) -> String {
        let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
        normalize_jellyfin_path(req).uri().to_string()
    }

    #[test]
    fn lowercases_only_jellyfin_paths() {
        assert_eq!(
            normalized("/Users/ABC/Items?ParentId=XyZ"),
            "/users/abc/items?ParentId=XyZ"
        );
        assert_eq!(normalized("/System/Info/Public"), "/system/info/public");
        assert_eq!(normalized("/api/v1/Media"), "/api/v1/Media");
        assert_eq!(normalized("/Collections/Abc"), "/Collections/Abc");
    }
}
