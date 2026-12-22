//! Caramel HTTP server library: Axum REST API v0.1, HMAC-SHA256 sessions, Direct Play streaming,
//! and embedded `web/` SPA via `rust-embed`.

pub mod allocator;
pub mod auth;
pub mod auto_subtitles;
pub mod autostart;
pub mod avatar;
pub mod blurhash;
pub mod catalog_cache;
pub mod cli;
pub mod csrf;
pub mod discovery;
pub mod dto;
pub mod error;
pub mod hardware;
pub mod heap_size;
pub mod jellyfin;
pub mod logfile;
pub mod login_limit;
pub mod macos_app;
pub mod mdns;
pub mod metadata;
pub mod playback;
pub mod port80;
pub mod prewake;
pub mod request_log;
pub mod routes;
pub mod scan_job;
pub mod showcase;
pub mod skip_segments;
pub mod state;
pub mod streams;
pub mod track_prefs;
pub mod tray;
#[cfg(all(feature = "tray", any(target_os = "macos", target_os = "windows")))]
mod tray_native;
pub mod tray_panel;
pub mod updates;
pub mod windows_app;

use axum::Router;
use axum::body::HttpBody;
use axum::extract::Request;
use axum::http::{Response, StatusCode, header};
use axum::middleware::{from_fn, from_fn_with_state, map_request};
use axum::routing::{delete, get, patch, post, put};
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{DefaultPredicate, Predicate};
use tower_http::cors::CorsLayer;

pub use state::AppState;

/// Construct the complete Axum [`Router`] with all REST API v0.1 endpoints,
/// Direct Play streaming routes, pure-Rust MKV → fMP4/HLS remux routes,
/// cached WebP artwork serving, and embedded static SPA fallback.
pub fn build_router(state: AppState) -> Router {
    // Reachable without a session: health, status (onboarding detection), onboarding,
    // sign-in/out, `/auth/me` (answers 401 itself) and the folder picker (see its module).
    let public_v1 = Router::new()
        .route("/health", get(routes::system::health))
        .route("/status", get(routes::system::status))
        .route("/system/status", get(routes::system::status))
        .route("/onboarding", post(routes::auth::onboarding))
        .route("/onboarding/complete", post(routes::auth::onboarding))
        .route("/auth/login", post(routes::auth::login))
        .route("/auth/logout", post(routes::auth::logout))
        .route("/auth/me", get(routes::auth::me))
        // Welcome screen poster wall (public TMDB artwork, fetched only before the first account).
        .route("/onboarding/posters", get(routes::onboarding::poster_wall))
        .route(
            "/onboarding/posters/{file}",
            get(routes::onboarding::poster_image),
        )
        // Folder picker: checks itself (local-only during first-run onboarding, admin-only after).
        .route(
            "/filesystem/directories",
            get(routes::filesystem::list_directories),
        )
        // Native Finder/Explorer dialog: also checks the request comes from this computer.
        .route(
            "/filesystem/native-picker",
            get(routes::native_picker::availability).post(routes::native_picker::open),
        )
        .route(
            "/filesystem/video-count",
            get(routes::filesystem::count_videos),
        );

    // Everything else needs a signed-in user: once the server is reachable from the
    // Internet (Tailscale Funnel), nothing in the library may be browsed or streamed
    // anonymously. Admin-only handlers additionally check the role (`AdminUser`).
    let private_v1 = Router::new()
        .route("/system/logs", get(routes::system::logs))
        // Active Streams (CAR-114): admin views, plus the web player's heartbeat.
        .route("/streams", get(routes::streams::list))
        .route("/streams/heartbeat", post(routes::streams::heartbeat))
        .route("/streams/{id}/logs", get(routes::streams::logs))
        .route("/streams/{id}/graph", get(routes::streams::graph))
        .route("/streams/{id}/stop", post(routes::streams::stop))
        .route(
            "/settings/streams",
            get(routes::streams::get_settings).put(routes::streams::put_settings),
        )
        // Settings
        .route(
            "/settings/metadata",
            get(routes::settings::get_metadata_settings)
                .put(routes::settings::update_metadata_settings),
        )
        .route(
            "/settings/hardware",
            get(routes::settings::get_hardware_settings)
                .put(routes::settings::update_hardware_settings),
        )
        .route(
            "/settings/list-cache",
            get(routes::settings::get_list_cache_settings)
                .put(routes::settings::update_list_cache_settings),
        )
        .route(
            "/settings/list-cache/clear",
            post(routes::settings::clear_list_cache),
        )
        .route(
            "/settings/opensubtitles-account",
            get(routes::opensubtitles_account::get_account)
                .put(routes::opensubtitles_account::put_account)
                .delete(routes::opensubtitles_account::delete_account),
        )
        .route(
            "/settings/auto-subtitles",
            get(auto_subtitles::get_settings).put(auto_subtitles::put_settings),
        )
        .route(
            "/settings/network",
            get(routes::settings::get_network_addresses),
        )
        .route(
            "/settings/updates",
            get(routes::settings::get_update_settings)
                .put(routes::settings::update_update_settings),
        )
        .route("/account/password", post(routes::auth::update_password))
        .route(
            "/quick-connect/{code}",
            get(routes::quick_connect::find_device),
        )
        .route(
            "/quick-connect/{code}/approve",
            post(routes::quick_connect::approve),
        )
        // Users (self preferences + admin management)
        .route("/users/me", patch(routes::users::update_me))
        .route(
            "/users",
            get(routes::users::list_users).post(routes::users::create_user),
        )
        .route("/users/{id}", delete(routes::users::delete_user))
        .route("/users/{id}/password", put(routes::users::reset_password))
        // Libraries
        .route(
            "/libraries",
            get(routes::libraries::list_libraries).post(routes::libraries::create_library),
        )
        .route(
            "/libraries/scan",
            get(scan_job::scan_all_status).post(scan_job::start_scan_all),
        )
        .route("/libraries/{id}", delete(routes::libraries::delete_library))
        .route(
            "/libraries/{id}/scan",
            post(routes::libraries::scan_library_handler),
        )
        // Media, Home, Search, Collections, Progress
        .route("/media", get(routes::media::list_media))
        .route("/media/{id}", get(routes::media::get_media_detail))
        .route("/media/{id}/related", get(routes::media::related_media))
        .route(
            "/media/{id}/thumbnail",
            get(routes::trickplay::media_thumbnail),
        )
        .route("/media/{id}/progress", put(routes::media::update_progress))
        .route(
            "/media/{id}/track-prefs",
            get(routes::track_prefs::get_track_prefs).put(routes::track_prefs::put_track_prefs),
        )
        .route(
            "/media/{id}/segments",
            get(routes::media::get_media_segments),
        )
        .route(
            "/media/{id}/trailer",
            get(routes::trailer::get_media_trailer),
        )
        .route("/progress/{id}", post(routes::media::update_progress))
        .route("/home", get(routes::media::home))
        .route("/home/featured", get(routes::media::home_featured))
        .route("/home/discover", get(routes::media::home_discover))
        .route("/search", get(routes::media::search_media))
        .route("/collections", get(routes::media::list_collections))
        // Cached WebP artwork
        .route("/artwork/{filename}", get(routes::artwork::serve_artwork))
        // Direct Play Streaming
        .route(
            "/stream/{id}",
            get(routes::stream::stream_get).head(routes::stream::stream_head),
        )
        // Pure-Rust MKV → fMP4/HLS remuxing (+ automatic Dolby Vision P7 → 8.1)
        .route("/hls/{id}/master.m3u8", get(routes::hls::hls_master))
        .route("/hls/{id}/media.m3u8", get(routes::hls::hls_media))
        .route("/hls/{id}/init.mp4", get(routes::hls::hls_init))
        .route("/hls/{id}/{segment}", get(routes::hls::hls_segment))
        // Subtitles & MKV embedded fonts (text cues, raw ASS, Blu-ray PGS .sup & RGBA PNG cues)
        .route(
            "/subtitles/{track_id}",
            get(routes::subtitles::subtitle_cues),
        )
        .route(
            "/media/{id}/fonts",
            get(routes::subtitles::list_embedded_fonts),
        )
        .route(
            "/media/{id}/fonts/{index}",
            get(routes::subtitles::serve_embedded_font),
        )
        .route(
            "/media/{id}/subtitles/{track_spec}",
            get(routes::subtitles::media_subtitle_file),
        )
        .route(
            "/media/{id}/subtitles/{track_id}/pgs",
            get(routes::subtitles::pgs_cues),
        )
        // Subtitles found on OpenSubtitles.com / SubDL and saved next to the video (CAR-169)
        .route(
            "/media/{id}/online-subtitles",
            get(routes::online_subtitles::search_online_subtitles)
                .post(routes::online_subtitles::download_online_subtitle),
        );

    let legacy_stream = Router::new().route(
        "/api/stream/{id}",
        get(routes::stream::stream_get).head(routes::stream::stream_head),
    );

    let require_session = from_fn_with_state(state.clone(), auth::require_session);

    let app = Router::new()
        .nest(
            "/api/v1",
            public_v1
                .merge(private_v1.route_layer(require_session.clone()))
                // Sign-out, scans and every other write: never on behalf of another website.
                .layer(from_fn(csrf::reject_forged_browser_writes)),
        )
        .merge(legacy_stream.route_layer(require_session))
        // Jellyfin-compatible API at the server root (Infuse, Swiftfin, Findroid…)
        // Its writes never use the web session cookie on behalf of another website.
        .merge(jellyfin::router().layer(from_fn(csrf::drop_cookies_on_forged_browser_writes)))
        .fallback(routes::spa::serve_spa)
        .with_state(state.clone());

    // Jellyfin paths are case-insensitive: lowercase them *before* routing, which a
    // layer on `app` itself could not do (router layers run after route matching).
    Router::new()
        .fallback_service(app)
        // Settings › Active Streams: sees every film answer (Caramel and Jellyfin routes).
        .layer(from_fn_with_state(state, streams::observe))
        .layer(map_request(jellyfin_path_layer))
        .layer(CompressionLayer::new().compress_when(CaramelCompressionPredicate::default()))
        .layer(CorsLayer::permissive())
        // Outermost: one log line per request (path only, never the query string).
        .layer(from_fn(request_log::log_request))
}

async fn jellyfin_path_layer(request: Request) -> Request {
    jellyfin::normalize_jellyfin_path(request)
}

/// Gzip-compress JSON API responses and embedded SPA assets while skipping
/// already-compressed media streams, WebP artwork, and HTTP Range responses.
#[derive(Clone, Default)]
struct CaramelCompressionPredicate {
    default: DefaultPredicate,
}

impl Predicate for CaramelCompressionPredicate {
    fn should_compress<B>(&self, response: &Response<B>) -> bool
    where
        B: HttpBody,
    {
        if response.status() == StatusCode::PARTIAL_CONTENT
            || response.headers().contains_key(header::CONTENT_RANGE)
        {
            return false;
        }
        if let Some(ct) = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
        {
            let ct = ct.trim().to_ascii_lowercase();
            if ct.starts_with("video/")
                || ct.starts_with("audio/")
                || ct.starts_with("image/")
                || ct.starts_with("application/octet-stream")
                || ct.starts_with("font/woff2")
            {
                return false;
            }
        }
        self.default.should_compress(response)
    }
}
