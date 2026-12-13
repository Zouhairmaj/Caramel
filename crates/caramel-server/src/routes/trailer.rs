//! Trailer of a film or a series (`GET /api/v1/media/{id}/trailer`, CAR-312).
//!
//! The trailer is looked up on TMDB when a title page asks for it, not during the scan: no
//! database change, and libraries scanned by older versions get trailers without a rescan.
//! The answer is kept in memory, so TMDB is asked at most once a day per title.
//!
//! The server only reads TMDB's video list. The video itself is played from YouTube by the
//! viewer's browser, and only when they press the button.

use std::collections::HashMap;
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path as AxumPath, State};
use caramel_core::MediaKind;
use caramel_metadata::{TmdbClient, TmdbTrailer};
use serde::Serialize;
use tokio::sync::Mutex;
use tracing::warn;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::metadata::{load_tmdb_api_key, metadata_language, tmdb_config, tmdb_enabled};
use crate::state::AppState;

/// A found trailer (or the lack of one) is asked again after a day: TMDB adds trailers
/// before a release.
const FOUND_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// After a TMDB error, the title is asked again after this long, not on every page view.
const FAILED_TTL: Duration = Duration::from_secs(10 * 60);
/// Bound on remembered titles; the oldest answers are dropped first.
const CACHE_MAX: usize = 2048;

/// What the web app needs to play the trailer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrailerDto {
    /// YouTube video id: the player opens `https://www.youtube-nocookie.com/embed/<key>`.
    pub youtube_key: String,
    pub name: String,
    pub language: Option<String>,
}

impl From<TmdbTrailer> for TrailerDto {
    fn from(t: TmdbTrailer) -> Self {
        Self {
            youtube_key: t.youtube_key,
            name: t.name,
            language: t.language,
        }
    }
}

/// Cache key: the TMDB key and language (a change in Settings asks again), the TMDB id and
/// whether it is a series.
type CacheKey = (String, String, i64, bool);

/// The answer, when it was fetched, and how long it holds.
type CacheEntry = (Option<TrailerDto>, Instant, Duration);

static CACHE: StdMutex<Option<HashMap<CacheKey, CacheEntry>>> = StdMutex::new(None);

/// One TMDB client reused across trailer lookups (one TLS pool, shared request pacing),
/// rebuilt when the key or the language changes.
static CLIENT: Mutex<Option<(String, String, TmdbClient)>> = Mutex::const_new(None);

fn cached(key: &CacheKey) -> Option<Option<TrailerDto>> {
    let guard = CACHE.lock().ok()?;
    let (answer, at, ttl) = guard.as_ref()?.get(key)?;
    (at.elapsed() < *ttl).then(|| answer.clone())
}

fn remember(key: CacheKey, answer: Option<TrailerDto>, ttl: Duration) {
    let Ok(mut guard) = CACHE.lock() else {
        return;
    };
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() >= CACHE_MAX {
        map.retain(|_, (_, at, ttl)| at.elapsed() < *ttl);
        if map.len() >= CACHE_MAX
            && let Some(oldest) = map
                .iter()
                .min_by_key(|(_, (_, at, _))| *at)
                .map(|(k, _)| k.clone())
        {
            map.remove(&oldest);
        }
    }
    map.insert(key, (answer, Instant::now(), ttl));
}

async fn shared_client(
    api_key: &str,
    language: &str,
    data_dir: &std::path::Path,
) -> Option<TmdbClient> {
    let mut slot = CLIENT.lock().await;
    if let Some((key, lang, client)) = slot.as_ref()
        && key == api_key
        && lang == language
    {
        return Some(client.clone());
    }
    let config = tmdb_config(api_key.to_owned(), data_dir).with_language(language);
    match TmdbClient::new(config) {
        Ok(client) => {
            *slot = Some((api_key.to_owned(), language.to_owned(), client.clone()));
            Some(client)
        }
        Err(err) => {
            warn!(error = %err, "failed to build TMDB client for trailers");
            None
        }
    }
}

/// `GET /api/v1/media/{id}/trailer` — the YouTube trailer of a film or a series, or `null`
/// when there is none to show: an episode or a season, a title not matched on TMDB, TMDB
/// turned off or without a key, TMDB unreachable, or no trailer listed. The web app hides
/// the trailer button on `null`.
pub async fn get_media_trailer(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
    AxumPath(id): AxumPath<Uuid>,
) -> ApiResult<Json<Option<TrailerDto>>> {
    let item = state
        .db
        .get_media_item(id)
        .await?
        .ok_or_else(|| ApiError::not_found("media item not found"))?;
    let tv = match item.kind {
        MediaKind::Movie => false,
        MediaKind::Series => true,
        MediaKind::Season | MediaKind::Episode => return Ok(Json(None)),
    };
    let Some(tmdb_id) = item.tmdb_id else {
        return Ok(Json(None));
    };
    if !tmdb_enabled(&state.data_dir) {
        return Ok(Json(None));
    }
    let Some(api_key) = load_tmdb_api_key(&state.data_dir) else {
        return Ok(Json(None));
    };
    let language = metadata_language(&state.data_dir);
    let key: CacheKey = (api_key, language, tmdb_id, tv);
    if let Some(answer) = cached(&key) {
        return Ok(Json(answer));
    }

    let Some(client) = shared_client(&key.0, &key.1, &state.data_dir).await else {
        return Ok(Json(None));
    };
    let answer = match client.get_trailer(tmdb_id, tv).await {
        Ok(found) => {
            let found = found.map(TrailerDto::from);
            remember(key, found.clone(), FOUND_TTL);
            found
        }
        Err(err) => {
            warn!(tmdb_id, tv, error = %err, "failed to look up the trailer on TMDB");
            remember(key, None, FAILED_TTL);
            None
        }
    };
    Ok(Json(answer))
}
