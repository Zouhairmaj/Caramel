//! Jellyfin API compatibility layer (first minimal version).
//!
//! Lets Jellyfin clients such as Infuse, Swiftfin or Findroid sign in with a Caramel
//! account, browse movies and shows, Direct Play files and sync watch progress.
//! Transcoding, Live TV, music, favorites and the WebSocket are not offered.
//!
//! Answers are compared with a real Jellyfin server of [`JELLYFIN_COMPAT_VERSION`] by
//! `tools/jellyfin-compat` (CI job "Jellyfin compatibility"): a new route needs a line in
//! its `scenarios.json`.
//!
//! Jellyfin serves its API at the server root with case-insensitive paths, so every
//! request whose first path segment is a Jellyfin prefix is lowercased before routing
//! (see [`normalize_jellyfin_path`]) and the routes below are all lowercase.

pub mod auth;
pub mod dto;
mod extras;
mod items;
pub(crate) use extras::language_name;
pub use items::Tv as TvSnapshot;
pub mod play_sessions;
mod playback;
pub mod quick_connect;
mod system;
mod video_profile;
pub use system::SERVER_NAME;
pub mod trickplay;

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
pub const JELLYFIN_COMPAT_VERSION: &str = "12.4.0";

/// First path segments (lowercase) of the Jellyfin API: every one in the OpenAPI
/// description of Jellyfin 10.11.11 and 12.4, plus `socket` (its WebSocket).
const JELLYFIN_PREFIXES: [&str; 54] = [
    "albums",
    "artists",
    "audio",
    "auth",
    "backup",
    "branding",
    "channels",
    "clientlog",
    "collections",
    "devices",
    "displaypreferences",
    "environment",
    "fallbackfont",
    "genres",
    "getutctime",
    "items",
    "libraries",
    "library",
    "livestreams",
    "livetv",
    "localization",
    "mediasegments",
    "movies",
    "musicgenres",
    "packages",
    "persons",
    "playback",
    "playingitems",
    "playlists",
    "plugins",
    "providers",
    "quickconnect",
    "repositories",
    "scheduledtasks",
    "search",
    "sessions",
    "shows",
    "socket",
    "songs",
    "startup",
    "studios",
    "syncplay",
    "system",
    "tmdb",
    "trailers",
    "userfavoriteitems",
    "userimage",
    "useritems",
    "userplayeditems",
    "users",
    "userviews",
    "videos",
    "web",
    "years",
];

/// Base paths older clients put in front of every call. Jellyfin 12 dropped them (404,
/// checked on 12.4); Caramel keeps them so apps made for Jellyfin 10 keep working.
const LEGACY_BASE_PATHS: [&str; 2] = ["emby", "mediabrowser"];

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

/// Parse a Jellyfin id (32 hex digits) or a dashed UUID. Like Jellyfin, anything else
/// is a `400 Bad Request`.
pub(crate) fn parse_id(raw: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(raw.trim()).map_err(|_| ApiError::bad_request("invalid id"))
}

/// Rewrite `/Users/…/Items` to `/users/…/items` (query string untouched) when the first
/// segment is a Jellyfin prefix, so routing is case-insensitive like Jellyfin's. A legacy
/// `/emby` or `/mediabrowser` base path is dropped first.
pub fn normalize_jellyfin_path(mut request: Request) -> Request {
    let original = request.uri().path();
    let trimmed = original.trim_start_matches('/');
    let (first, rest) = trimmed.split_once('/').unwrap_or((trimmed, ""));
    let stripped;
    let path = if !rest.is_empty()
        && LEGACY_BASE_PATHS
            .iter()
            .any(|p| first.eq_ignore_ascii_case(p))
    {
        stripped = format!("/{rest}");
        stripped.as_str()
    } else {
        original
    };
    let first = path
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    let is_jellyfin = JELLYFIN_PREFIXES
        .iter()
        .any(|p| first.eq_ignore_ascii_case(p));
    if !is_jellyfin || (path == original && !path.bytes().any(|b| b.is_ascii_uppercase())) {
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
        .route("/system/configuration", get(extras::empty_object))
        .route("/system/configuration/{key}", get(extras::empty_object))
        .route("/system/ping", get(system::ping).post(system::ping))
        .route("/system/endpoint", get(extras::endpoint))
        .route("/getutctime", get(extras::utc_time))
        .route("/localization/cultures", get(extras::cultures))
        .route("/localization/countries", get(extras::empty_list))
        .route("/localization/parentalratings", get(extras::empty_list))
        .route("/localization/options", get(extras::localization_options))
        .route("/branding/configuration", get(system::branding))
        .route("/branding/css", get(system::branding_css))
        .route("/branding/css.css", get(system::branding_css))
        .route("/quickconnect/enabled", get(quick_connect::enabled))
        .route("/quickconnect/initiate", post(quick_connect::initiate))
        .route("/quickconnect/connect", get(quick_connect::connect))
        .route("/quickconnect/authorize", post(quick_connect::authorize))
        .route(
            "/users/authenticatewithquickconnect",
            post(quick_connect::authenticate),
        )
        .route(
            "/displaypreferences/{id}",
            get(system::display_preferences).post(system::no_content),
        )
        // Users & sessions
        .route(
            "/users/authenticatebyname",
            post(system::authenticate_by_name),
        )
        .route("/users", get(system::users))
        .route("/users/public", get(system::public_users))
        .route("/users/me", get(system::me))
        .route("/users/configuration", post(system::no_content))
        .route("/users/{user_id}", get(system::user_by_id))
        .route("/users/{user_id}/configuration", post(system::no_content))
        .route("/users/{user_id}/items/root", get(extras::root_folder))
        .route("/users/{user_id}/suggestions", get(extras::empty_result))
        .route(
            "/users/{user_id}/groupingoptions",
            get(extras::grouping_options),
        )
        .route("/sessions", get(system::sessions))
        .route("/sessions/capabilities", post(system::no_content))
        .route("/sessions/capabilities/full", post(system::no_content))
        .route("/sessions/logout", post(system::no_content))
        // Libraries & items
        .route("/userviews", get(items::views))
        .route("/userviews/groupingoptions", get(extras::grouping_options))
        .route("/useritems/{id}/userdata", get(extras::user_item_data))
        .route("/search/hints", get(extras::search_hints))
        // Things Caramel has none of: a valid, empty answer rather than a 404.
        .route("/genres/{name}", get(extras::genre_by_name))
        .route("/studios/{name}", get(extras::studio_by_name))
        .route("/artists/{id}", get(extras::artist_by_name))
        .route("/artists/albumartists", get(extras::empty_result))
        .route("/artists/instantmix", get(extras::instant_mix_by_query))
        .route("/musicgenres/instantmix", get(extras::instant_mix_by_query))
        .route("/items/root", get(extras::root_folder))
        .route("/musicgenres", get(extras::empty_result))
        .route("/musicgenres/{name}", get(extras::music_genre_by_name))
        .route(
            "/musicgenres/{name}/instantmix",
            get(extras::empty_result_for_name),
        )
        .route("/years", get(extras::empty_result))
        .route("/trailers", get(extras::empty_result))
        .route("/channels/features", get(extras::empty_list))
        .route("/channels/items/latest", get(extras::empty_result))
        .route("/livetv/info", get(extras::live_tv_info))
        .route("/livetv/guideinfo", get(extras::live_tv_guide_info))
        .route("/livetv/programs", get(extras::empty_result))
        .route("/livetv/recordings/folders", get(extras::empty_result))
        .route("/livetv/recordings/groups", get(extras::empty_result))
        .route("/livetv/recordings/series", get(extras::empty_result))
        .route("/livetv/timers", get(extras::empty_result))
        .route("/livetv/seriestimers", get(extras::empty_result))
        .route("/syncplay/list", get(extras::empty_list))
        .route("/fallbackfont/fonts", get(extras::empty_list))
        .route("/items/{id}/criticreviews", get(extras::critic_reviews))
        .route("/items/{id}/collections", get(extras::item_collections))
        .route("/items/{id}/instantmix", get(extras::empty_result_for_item))
        .route(
            "/albums/{id}/instantmix",
            get(extras::empty_result_for_item),
        )
        .route("/songs/{id}/instantmix", get(extras::empty_result_for_item))
        .route(
            "/artists/{id}/instantmix",
            get(extras::empty_result_for_item),
        )
        .route("/albums/{id}/similar", get(extras::empty_result_for_item))
        .route("/artists/{id}/similar", get(extras::empty_result_for_item))
        .route("/trailers/{id}/similar", get(extras::empty_result_for_item))
        .route("/library/mediafolders", get(items::views))
        .route("/library/virtualfolders", get(items::virtual_folders))
        .route("/items/filters", get(extras::filters_legacy))
        .route("/items/filters2", get(extras::filters))
        .route("/items/counts", get(extras::item_counts))
        .route("/items/suggestions", get(extras::empty_result))
        .route("/genres", get(extras::genres))
        .route("/studios", get(extras::empty_result))
        .route("/persons", get(extras::empty_result))
        .route("/artists", get(extras::empty_result))
        .route("/channels", get(extras::empty_result))
        .route("/livetv/channels", get(extras::empty_result))
        .route("/livetv/programs/recommended", get(extras::empty_result))
        .route("/livetv/recordings", get(extras::empty_result))
        .route("/shows/upcoming", get(extras::empty_result))
        .route("/movies/recommendations", get(extras::empty_list))
        .route("/movies/{id}/similar", get(extras::empty_result_for_item))
        .route("/shows/{id}/similar", get(extras::empty_result_for_item))
        .route("/mediasegments/{id}", get(extras::media_segments))
        .route(
            "/videos/{id}/additionalparts",
            get(extras::empty_result_for_item),
        )
        .route("/items/{id}/thememedia", get(extras::theme_media))
        .route("/items/{id}/themesongs", get(extras::theme_items))
        .route("/items/{id}/themevideos", get(extras::theme_items))
        .route("/items/{id}/ancestors", get(extras::empty_list_for_item))
        .route("/items/{id}/images", get(extras::empty_list_for_item))
        .route("/playback/bitratetest", get(extras::bitrate_test))
        .route("/livestreams/close", post(extras::no_content))
        .route("/users/{user_id}/views", get(items::user_views))
        .route("/items", get(items::items))
        .route("/users/{user_id}/items", get(items::user_items))
        .route("/items/latest", get(items::latest))
        .route("/users/{user_id}/items/latest", get(items::user_latest))
        .route("/useritems/resume", get(items::resume))
        .route("/users/{user_id}/items/resume", get(items::user_resume))
        .route("/items/{id}", get(items::item))
        .route("/users/{user_id}/items/{id}", get(items::user_item))
        .route("/items/{id}/similar", get(extras::empty_result_for_item))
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
            "/videos/{id}/trickplay/{width}/{file}",
            get(trickplay::trickplay_file),
        )
        .route(
            "/videos/{id}/hls/{file}",
            get(playback::video_hls).head(playback::video_hls),
        )
        .route(
            "/videos/{id}/{source}/subtitles/{index}/{file}",
            get(playback::subtitle_stream),
        )
        .route(
            "/videos/{id}/{source}/subtitles/{index}/{ticks}/{file}",
            get(playback::subtitle_stream_at),
        )
        .route(
            "/videos/{id}/{file}",
            get(playback::video_stream).head(playback::video_stream_head),
        )
        .route(
            "/items/{id}/download",
            get(playback::download).head(playback::download_head),
        )
        .route(
            "/items/{id}/file",
            get(playback::download).head(playback::download_head),
        )
        .route("/sessions/playing", post(playback::playing_started))
        .route("/sessions/playing/progress", post(playback::playing))
        .route("/sessions/playing/stopped", post(playback::playing_stopped))
        .route("/sessions/playing/ping", post(system::no_content))
        .route(
            "/users/{user_id}/playeditems/{id}",
            post(playback::user_mark_played).delete(playback::user_mark_unplayed),
        )
        .route(
            "/userplayeditems/{id}",
            post(playback::mark_played).delete(playback::mark_unplayed),
        )
        .route(
            "/userfavoriteitems/{id}",
            post(extras::user_item_data).delete(extras::user_item_data),
        )
        .route(
            "/users/{user_id}/favoriteitems/{id}",
            post(extras::user_favorite_item).delete(extras::user_favorite_item),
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
        assert_eq!(normalized("/MediaSegments/Abc"), "/mediasegments/abc");
        assert_eq!(normalized("/emby/Users/Me?X=Y"), "/users/me?X=Y");
        assert_eq!(normalized("/mediabrowser/system/info"), "/system/info");
        assert_eq!(normalized("/emby"), "/emby");
        assert_eq!(normalized("/assets/Index-AbC.js"), "/assets/Index-AbC.js");
        assert_eq!(normalized("/media/Abc"), "/media/Abc");
    }
}
