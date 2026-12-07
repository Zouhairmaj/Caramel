//! Embedded static SPA (`web/dist`) served directly from the binary via `rust-embed`.

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;

use crate::error::ApiError;

#[derive(Embed)]
#[folder = "../../web/dist"]
struct WebAssets;

/// Fallback handler that serves embedded static files from `web/dist` and falls back
/// to `index.html` for client-side SPA routes.
///
/// The web page is only ever sent to a browser opening a page (a `GET` that accepts
/// `text/html`). Everything else that matched no route — an unknown `/api/*` path, a
/// Jellyfin call Caramel does not implement, a `POST` — gets a JSON `404`, so an API
/// client never has to parse HTML.
pub async fn serve_spa(method: Method, uri: Uri, headers: HeaderMap) -> Response {
    let raw_path = uri.path();
    let not_found = || ApiError::not_found("endpoint not found").into_response();

    if raw_path == "/api" || raw_path.starts_with("/api/") {
        return not_found();
    }
    if method != Method::GET && method != Method::HEAD {
        return not_found();
    }

    let trimmed = raw_path.trim_start_matches('/');
    let asset_path = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };

    if let Some(file) = WebAssets::get(asset_path) {
        return build_asset_response(asset_path, file.data.into_owned());
    }

    let accepts_html = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|accept| accept.to_ascii_lowercase().contains("text/html"));
    if !accepts_html {
        return not_found();
    }

    // Client-side SPA navigation routes (e.g. `/movies`, `/shows`, `/settings`).
    if let Some(index) = WebAssets::get("index.html") {
        return build_asset_response("index.html", index.data.into_owned());
    }

    StatusCode::NOT_FOUND.into_response()
}

fn build_asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_for_path(path);
    let cache_control = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else if path == "index.html" {
        "no-cache"
    } else {
        "public, max-age=3600"
    };

    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    response
}

fn mime_for_path(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();

    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        "map" => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}
