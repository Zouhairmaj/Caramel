//! Caramel HTTP server library: Axum REST API v0.1, HMAC-SHA256 sessions, Direct Play streaming,
//! and embedded `web/` SPA via `rust-embed`.

pub mod auth;
pub mod autostart;
pub mod cli;
pub mod dto;
pub mod error;
pub mod jellyfin;
pub mod metadata;
pub mod playback;
pub mod routes;
pub mod state;
pub mod tray;

use axum::Router;
use axum::extract::Request;
use axum::middleware::map_request;
use axum::routing::{delete, get, post, put};
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

pub use state::AppState;

/// Construct the complete Axum [`Router`] with all REST API v0.1 endpoints,
/// Direct Play streaming routes, pure-Rust MKV → fMP4/HLS remux routes,
/// cached WebP artwork serving, and embedded static SPA fallback.
pub fn build_router(state: AppState) -> Router {
    let api_v1 = Router::new()
        // System & health
        .route("/health", get(routes::system::health))
        .route("/status", get(routes::system::status))
        .route("/system/status", get(routes::system::status))
        // Settings
        .route(
            "/settings/metadata",
            get(routes::settings::get_metadata_settings)
                .put(routes::settings::update_metadata_settings),
        )
        // Onboarding & Auth
        .route("/onboarding", post(routes::auth::onboarding))
        .route("/onboarding/complete", post(routes::auth::onboarding))
        .route("/auth/login", post(routes::auth::login))
        .route("/auth/logout", post(routes::auth::logout))
        .route("/auth/me", get(routes::auth::me))
        .route("/account/password", post(routes::auth::update_password))
        // Libraries
        .route(
            "/libraries",
            get(routes::libraries::list_libraries).post(routes::libraries::create_library),
        )
        .route("/libraries/{id}", delete(routes::libraries::delete_library))
        .route(
            "/libraries/{id}/scan",
            post(routes::libraries::scan_library_handler),
        )
        // Media, Home, Search, Collections, Progress
        .route("/media", get(routes::media::list_media))
        .route("/media/{id}", get(routes::media::get_media_detail))
        .route("/media/{id}/progress", put(routes::media::update_progress))
        .route("/progress/{id}", post(routes::media::update_progress))
        .route("/home", get(routes::media::home))
        .route("/home/featured", get(routes::media::home_featured))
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
        // Text subtitles (MP4 mov_text / WebVTT, MKV SRT / ASS) by time window
        .route(
            "/subtitles/{track_id}",
            get(routes::subtitles::subtitle_cues),
        );

    let app = Router::new()
        .nest("/api/v1", api_v1)
        .route(
            "/api/stream/{id}",
            get(routes::stream::stream_get).head(routes::stream::stream_head),
        )
        // Jellyfin-compatible API at the server root (Infuse, Swiftfin, Findroid…)
        .merge(jellyfin::router())
        .fallback(routes::spa::serve_spa)
        .with_state(state);

    // Jellyfin paths are case-insensitive: lowercase them *before* routing, which a
    // layer on `app` itself could not do (router layers run after route matching).
    Router::new()
        .fallback_service(app)
        .layer(map_request(jellyfin_path_layer))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http().make_span_with(path_only_span))
}

/// Request span without the query string: Jellyfin clients may pass their session
/// token as `?api_key=…`, which must never reach the logs.
fn path_only_span(request: &Request) -> tracing::Span {
    tracing::debug_span!(
        "request",
        method = %request.method(),
        path = %request.uri().path(),
        version = ?request.version(),
    )
}

async fn jellyfin_path_layer(request: Request) -> Request {
    jellyfin::normalize_jellyfin_path(request)
}
