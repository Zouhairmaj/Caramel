//! Cached artwork serving endpoint (`GET /api/v1/artwork/{filename}`).

use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;

use caramel_metadata::TmdbClient;
use caramel_metadata::cache::encode_resized_jpeg;
use std::collections::VecDeque;
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

use tokio::sync::{Mutex, Semaphore};
use tracing::warn;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::metadata::{
    artwork_content_type, is_valid_artwork_filename, legacy_person_photo_filename,
    load_tmdb_api_key, person_photo_tmdb_path,
};
use crate::state::AppState;

/// TMDB profile size fetched for person photos (portrait, ~421×632).
const PERSON_PHOTO_TMDB_SIZE: &str = "h632";
/// Cached person photos are shown in 120px circles; 320px wide covers 2× screens.
const PERSON_PHOTO_MAX_WIDTH: u32 = 320;

/// `GET /api/v1/artwork/{filename}` — Serve cached artwork from `<data_dir>/cache/artwork/<filename>`.
///
/// Strictly validates that `filename` is a single `.jpg` or `.webp` segment (rejecting `/`,
/// `\`, `..`, etc.). A `.webp` name that is no longer cached answers with its `.jpg`
/// successor, so addresses from before photographs became JPEG keep working.
pub async fn serve_artwork(
    State(state): State<AppState>,
    AxumPath(filename): AxumPath<String>,
) -> ApiResult<Response> {
    if !is_valid_artwork_filename(&filename) {
        return Err(ApiError::bad_request("invalid artwork filename"));
    }

    let (bytes, served) = match read_cached(&state, &filename).await? {
        Some(bytes) => (bytes, filename),
        None => {
            // A photograph cached as WebP by an older version is a JPEG now: an address a
            // browser or an app still holds keeps answering, with the new file.
            let current = match filename.strip_suffix(".webp") {
                Some(stem) => format!("{stem}.jpg"),
                None => filename,
            };
            let bytes = match read_cached(&state, &current).await? {
                Some(bytes) => bytes,
                None => fetch_person_photo(&state, &current)
                    .await
                    .ok_or_else(|| ApiError::not_found("artwork not found"))?,
            };
            (bytes, current)
        }
    };

    let len = bytes.len();
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(artwork_content_type(&served)),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    if let Ok(len_val) = HeaderValue::from_str(&len.to_string()) {
        headers.insert(header::CONTENT_LENGTH, len_val);
    }

    Ok(response)
}

/// The cached file `filename`, or `None` when the cache does not hold it.
async fn read_cached(state: &AppState, filename: &str) -> ApiResult<Option<Vec<u8>>> {
    match tokio::fs::read(state.artwork_dir().join(filename)).await {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(ApiError::internal(format!("failed to read artwork: {err}"))),
    }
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
    let config = crate::metadata::tmdb_config(api_key.clone(), data_dir);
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
/// from TMDB, resize it and keep it in the artwork cache as a JPEG (a photo cached as WebP by
/// an older version is converted instead, without asking TMDB). This also fills photos for
/// libraries scanned before photos existed, without a rescan. Returns `None` (→ 404, the UI
/// shows initials) when the name is not a person photo, TMDB is not configured, or the
/// download fails.
async fn fetch_person_photo(state: &AppState, filename: &str) -> Option<Vec<u8>> {
    let tmdb_path = person_photo_tmdb_path(filename)?;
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

    // The photo this server already cached as WebP, if any: no download, and no need for
    // TMDB to be configured or turned on.
    let legacy_path =
        legacy_person_photo_filename(filename).map(|name| state.artwork_dir().join(name));
    let legacy = match &legacy_path {
        Some(path) => tokio::fs::read(path).await.ok(),
        None => None,
    };
    let from_legacy = legacy.is_some();
    let raw = match legacy {
        Some(bytes) => bytes,
        None => {
            let api_key = load_tmdb_api_key(&state.data_dir)?;
            let client = shared_tmdb_client(api_key, &state.data_dir).await?;
            match client
                .download_image(&tmdb_path, PERSON_PHOTO_TMDB_SIZE)
                .await
            {
                Ok(bytes) => bytes,
                Err(err) => {
                    warn!(path = %tmdb_path, error = %err, "failed to download person photo");
                    remember_failure(filename);
                    return None;
                }
            }
        }
    };
    let jpeg = match tokio::task::spawn_blocking(move || {
        encode_resized_jpeg(&raw, PERSON_PHOTO_MAX_WIDTH)
    })
    .await
    {
        Ok(Ok(jpeg)) => jpeg,
        Ok(Err(err)) => {
            warn!(path = %tmdb_path, error = %err, "failed to convert person photo");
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
        tokio::fs::write(&tmp_path, &jpeg).await?;
        tokio::fs::rename(&tmp_path, &final_path).await
    };
    if let Err(err) = write.await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        warn!(error = %err, "failed to cache person photo");
    } else if from_legacy && let Some(path) = legacy_path {
        // The JPEG is in place: the WebP it came from is not needed any more.
        let _ = tokio::fs::remove_file(path).await;
    }
    Some(jpeg)
}
