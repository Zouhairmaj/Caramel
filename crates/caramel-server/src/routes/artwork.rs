//! Cached WebP artwork serving endpoint (`GET /api/v1/artwork/{filename}`).

use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;

use caramel_metadata::cache::encode_resized_webp;
use caramel_metadata::{TmdbClient, TmdbConfig};
use std::collections::VecDeque;
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

use tokio::sync::{Mutex, Semaphore};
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

/// At most this many person photo downloads run at once.
static PERSON_PHOTO_DOWNLOADS: Semaphore = Semaphore::const_new(3);

/// One TMDB client reused across photo downloads (one TLS pool, shared request pacing),
/// rebuilt only when the configured API key changes.
static TMDB_CLIENT: Mutex<Option<(String, TmdbClient)>> = Mutex::const_new(None);

/// Photos that recently failed to download are not retried for this long.
const PERSON_PHOTO_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
/// Bound on remembered failures (oldest are dropped first).
const PERSON_PHOTO_FAILURES_MAX: usize = 512;

/// Recently failed person photo filenames, so a missing image doesn't hit TMDB on every view.
static PERSON_PHOTO_FAILURES: StdMutex<VecDeque<(String, Instant)>> =
    StdMutex::new(VecDeque::new());

fn recently_failed(filename: &str) -> bool {
    let Ok(mut failures) = PERSON_PHOTO_FAILURES.lock() else {
        return false;
    };
    while failures
        .front()
        .is_some_and(|(_, at)| at.elapsed() >= PERSON_PHOTO_RETRY_AFTER)
    {
        failures.pop_front();
    }
    failures.iter().any(|(name, _)| name == filename)
}

fn remember_failure(filename: &str) {
    if let Ok(mut failures) = PERSON_PHOTO_FAILURES.lock() {
        if failures.len() >= PERSON_PHOTO_FAILURES_MAX {
            failures.pop_front();
        }
        failures.push_back((filename.to_owned(), Instant::now()));
    }
}

async fn shared_tmdb_client(api_key: String, data_dir: &std::path::Path) -> Option<TmdbClient> {
    let mut slot = TMDB_CLIENT.lock().await;
    if let Some((key, client)) = slot.as_ref()
        && *key == api_key
    {
        return Some(client.clone());
    }
    // The client re-reads the off switch before each call: a photo still queued when TMDB
    // is turned off is not fetched.
    let config = TmdbConfig::new(api_key.clone())
        .with_off_switch(data_dir.join(crate::metadata::TMDB_DISABLED_FILENAME));
    match TmdbClient::new(config) {
        Ok(client) => {
            *slot = Some((api_key, client.clone()));
            Some(client)
        }
        Err(err) => {
            warn!(error = %err, "failed to build TMDB client for person photo");
            None
        }
    }
}

/// Person photos are downloaded lazily: the first time a cast photo is requested, fetch it
/// from TMDB, convert it to WebP and keep it in the artwork cache. This also fills photos for
/// libraries scanned before photos existed, without a rescan. Returns `None` (→ 404, the UI
/// shows initials) when the name is not a person photo, TMDB is not configured, or the
/// download fails.
async fn fetch_person_photo(state: &AppState, filename: &str) -> Option<Vec<u8>> {
    let tmdb_path = person_photo_tmdb_path(filename)?;
    let api_key = load_tmdb_api_key(&state.data_dir)?;
    if recently_failed(filename) {
        return None;
    }

    // Only fetch photos of people credited in this library: the name alone must not let
    // anyone make the server download (and keep) arbitrary TMDB images.
    match state
        .db
        .credit_profile_file_exists(tmdb_path.trim_start_matches('/'))
        .await
    {
        Ok(true) => {}
        Ok(false) => return None,
        Err(err) => {
            warn!(error = %err, "failed to look up person photo credit");
            return None;
        }
    }

    // A handful of downloads at a time; a request that waited re-checks the cache first,
    // so concurrent views of the same cast fetch each photo once.
    let _permit = PERSON_PHOTO_DOWNLOADS.acquire().await.ok()?;
    if let Ok(bytes) = tokio::fs::read(state.artwork_dir().join(filename)).await {
        return Some(bytes);
    }

    let client = shared_tmdb_client(api_key, &state.data_dir).await?;
    let raw = match client
        .download_image(&tmdb_path, PERSON_PHOTO_TMDB_SIZE)
        .await
    {
        Ok(bytes) => bytes,
        Err(err) => {
            warn!(path = %tmdb_path, error = %err, "failed to download person photo");
            remember_failure(filename);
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
            remember_failure(filename);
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
