//! Cached WebP artwork serving endpoint (`GET /api/v1/artwork/{filename}`).

use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;

use crate::error::{ApiError, ApiResult};
use crate::metadata::is_valid_artwork_filename;
use crate::state::AppState;

/// `GET /api/v1/artwork/{filename}` — Serve cached WebP artwork from `<data_dir>/cache/artwork/<filename>`.
///
/// Strictly validates that `filename` is a single `.webp` segment (rejecting `/`, `\`, `..`, etc.).
pub async fn serve_artwork(
    State(state): State<AppState>,
    AxumPath(filename): AxumPath<String>,
) -> ApiResult<Response> {
    if !is_valid_artwork_filename(&filename) {
        return Err(ApiError::bad_request("invalid artwork filename"));
    }

    let path = state.artwork_dir().join(&filename);
    let bytes = match tokio::fs::read(&path).await {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError::not_found("artwork not found"));
        }
        Err(err) => return Err(ApiError::internal(format!("failed to read artwork: {err}"))),
    };

    let len = bytes.len();
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/webp"));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    if let Ok(len_val) = HeaderValue::from_str(&len.to_string()) {
        headers.insert(header::CONTENT_LENGTH, len_val);
    }

    Ok(response)
}
