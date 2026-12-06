//! Cached WebP artwork serving endpoint (`GET /api/v1/artwork/{filename}`).

use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;

use caramel_metadata::cache::encode_resized_webp;
use caramel_metadata::{TmdbClient, TmdbConfig};
use tracing::warn;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::metadata::{is_valid_artwork_filename, load_tmdb_api_key, person_photo_tmdb_path};
use crate::state::AppState;

/// TMDB profile size fetched for person photos (portrait, ~421×632).
const PERSON_PHOTO_TMDB_SIZE: &str = "h632";
/// Cached person photos are shown in 120px circles; 320px wide covers 2× screens.
const PERSON_PHOTO_MAX_WIDTH: u32 = 320;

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
            match fetch_person_photo(&state, &filename).await {
                Some(bytes) => bytes,
                None => return Err(ApiError::not_found("artwork not found")),
            }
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

/// Person photos are downloaded lazily: the first time a cast photo is requested, fetch it
/// from TMDB, convert it to WebP and keep it in the artwork cache. This also fills photos for
/// libraries scanned before photos existed, without a rescan. Returns `None` (→ 404, the UI
/// shows initials) when the name is not a person photo, TMDB is not configured, or the
/// download fails.
async fn fetch_person_photo(state: &AppState, filename: &str) -> Option<Vec<u8>> {
    let tmdb_path = person_photo_tmdb_path(filename)?;
    let api_key = load_tmdb_api_key(&state.data_dir)?;
    let client = match TmdbClient::new(TmdbConfig::new(api_key)) {
        Ok(c) => c,
        Err(err) => {
            warn!(error = %err, "failed to build TMDB client for person photo");
            return None;
        }
    };
    let raw = match client
        .download_image(&tmdb_path, PERSON_PHOTO_TMDB_SIZE)
        .await
    {
        Ok(bytes) => bytes,
        Err(err) => {
            warn!(path = %tmdb_path, error = %err, "failed to download person photo");
            return None;
        }
    };
    let webp = match tokio::task::spawn_blocking(move || {
        encode_resized_webp(&raw, PERSON_PHOTO_MAX_WIDTH)
    })
    .await
    {
        Ok(Ok(webp)) => webp,
        Ok(Err(err)) => {
            warn!(path = %tmdb_path, error = %err, "failed to convert person photo to WebP");
            return None;
        }
        Err(err) => {
            warn!(error = %err, "person photo conversion task failed");
            return None;
        }
    };

    // Best effort cache write (temp file + rename so concurrent requests never see half a file).
    let dir = state.artwork_dir();
    let final_path = dir.join(filename);
    let tmp_path = dir.join(format!("{filename}.{}.tmp", Uuid::new_v4()));
    let write = async {
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(&tmp_path, &webp).await?;
        tokio::fs::rename(&tmp_path, &final_path).await
    };
    if let Err(err) = write.await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        warn!(error = %err, "failed to cache person photo");
    }
    Some(webp)
}
