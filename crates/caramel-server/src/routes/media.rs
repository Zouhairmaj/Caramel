//! Media catalog, home feed, FTS5 search, collections, and watch progress endpoints.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::{MediaItem, MediaKind, WatchProgress};
use caramel_db::{ChangeCounters, SeriesEpisodeStat};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::{AuthUser, OptionalAuthUser};
use crate::catalog_cache::CardListKey;
use crate::dto::{
    CollectionDto, ContinueWatchingItemDto, EpisodeDto, HeroItemDto, HeroResumeDto, HomeResponse,
    MediaDetailDto, MediaSummaryDto, apply_series_rollup, build_media_summary_with_options,
    parse_media_kind, resolution_for, resolution_rank,
};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

use super::hero;

const DEFAULT_LIMIT: u32 = 100;
const MAX_LIMIT: u32 = 2_000;

/// Every kind of item, for `/media?q=` without a kind.
const ALL_KINDS: &[MediaKind] = &[
    MediaKind::Movie,
    MediaKind::Series,
    MediaKind::Season,
    MediaKind::Episode,
];

/// What the web search box lists.
const SEARCH_KINDS: &[MediaKind] = &[MediaKind::Movie, MediaKind::Series];

fn resolve_list_limit(requested: Option<u32>) -> u32 {
    requested.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
}

#[derive(Debug, Deserialize)]
pub struct MediaListQuery {
    #[serde(alias = "type")]
    pub kind: Option<String>,
    pub q: Option<String>,
    pub limit: Option<u32>,
    /// `card`: only what a poster card shows (see `Hydration::Card`).
    pub fields: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RelatedQuery {
    pub limit: Option<u32>,
}

/// How much of each title a list answer carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hydration {
    /// Everything: cast, audio and subtitle tracks, synopsis.
    Full,
    /// What grids and rails show: poster, title, year, genres, badges, progress, and who
    /// directed or created the title. Actors, tracks and synopsis are left empty (the
    /// title's own page loads them), which makes the answer several times smaller.
    Card,
}

impl Hydration {
    fn from_fields(fields: Option<&str>) -> Self {
        match fields.map(str::trim) {
            Some(f) if f.eq_ignore_ascii_case("card") => Self::Card,
            _ => Self::Full,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateProgressRequest {
    #[serde(alias = "progressSeconds", alias = "positionSeconds")]
    pub position_seconds: i64,
    #[serde(alias = "durationSeconds")]
    pub duration_seconds: Option<i64>,
    pub completed: Option<bool>,
    #[serde(alias = "episodeId")]
    pub episode_id: Option<Uuid>,
}

/// `GET /api/v1/media` — List or search media items (`?kind=movie|series`, `?q=...`, `?limit=...`).
///
/// `?fields=card` answers with the light form of each title. That answer is kept in memory
/// and served again until the database changes, and carries an `ETag` so a browser that
/// already has it gets an empty `304`.
pub async fn list_media(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    Query(query): Query<MediaListQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let limit = resolve_list_limit(query.limit);
    let hydration = Hydration::from_fields(query.fields.as_deref());
    let kind_filter = match query
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(
            parse_media_kind(raw)
                .ok_or_else(|| ApiError::bad_request(format!("unsupported media kind '{raw}'")))?,
        ),
        None => None,
    };

    let search = query.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let show_night_mode_tracks = user.as_ref().is_none_or(|u| u.show_night_mode_tracks);
    let user_id = user.map(|u| u.id);

    if hydration == Hydration::Card && search.is_none() {
        let key = CardListKey {
            kind: kind_filter,
            limit,
        };
        return card_list(&state, user_id, key, &headers).await;
    }

    let items = if let Some(q) = search {
        // The kind filter applies before the limit, so a page of seasons cannot hide the
        // films asked for.
        let kinds = kind_filter.map_or_else(|| ALL_KINDS.to_vec(), |kind| vec![kind]);
        state
            .db
            .search_media_fts_filtered(q, &kinds, None, 0, Some(limit))
            .await?
    } else {
        state.db.list_media_items(kind_filter, limit).await?
    };

    let out = hydrate_summaries(&state, &items, user_id, show_night_mode_tracks, hydration).await?;
    Ok(Json(out).into_response())
}

/// The light list of titles every page of the web app shares, in two layers:
/// the cards themselves, computed once per change of the catalog, and what one account
/// watched laid over them, computed once per change of anyone's watch state. Saving a
/// playback position therefore costs the next list two small queries, not a full rebuild.
async fn card_list(
    state: &AppState,
    user_id: Option<Uuid>,
    key: CardListKey,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    // Read before any row: an answer computed while a write lands is then kept under the
    // older counters and never served for the newer ones.
    let counters = state.db.change_counters().await?;
    let cache = &state.catalog_cache;
    let etag = format!(
        "W/\"{:x}-{:x}-{:x}-{}\"",
        cache.boot_id,
        counters.catalog,
        counters.progress,
        user_id.map_or_else(|| "anon".to_owned(), |id| id.simple().to_string()),
    );
    let cache_headers = [
        (header::ETAG, etag.clone()),
        // The browser keeps the answer but asks each time whether it still holds.
        (header::CACHE_CONTROL, "private, no-cache".to_owned()),
        (header::VARY, "Accept-Encoding".to_owned()),
    ];
    if etag_matches(headers, &etag) {
        return Ok((StatusCode::NOT_MODIFIED, cache_headers).into_response());
    }

    // In its own task: a browser that gives up on a slow first load (the web app stops
    // waiting after a few seconds) must not throw the work away, or the next try would
    // start it all over again.
    let gzipped = tokio::spawn(card_body(state.clone(), user_id, key, counters))
        .await
        .map_err(|err| ApiError::internal(format!("list task failed: {err}")))??;

    let json = [(header::CONTENT_TYPE, "application/json")];
    if accepts_gzip(headers) {
        let gzip = [(header::CONTENT_ENCODING, "gzip")];
        return Ok((cache_headers, json, gzip, Bytes::clone(&gzipped)).into_response());
    }
    // A client that does not take gzip (rare: scripts): unpack what is kept.
    let mut plain = Vec::new();
    flate2::read::GzDecoder::new(&gzipped[..])
        .read_to_end(&mut plain)
        .map_err(|err| ApiError::internal(format!("failed to unpack the list: {err}")))?;
    Ok((cache_headers, json, plain).into_response())
}

/// The gzip-compressed JSON of a card list as one account sees it, from the cache or
/// computed now. `counters` were read before this call.
async fn card_body(
    state: AppState,
    user_id: Option<Uuid>,
    key: CardListKey,
    counters: ChangeCounters,
) -> ApiResult<Arc<Bytes>> {
    let state = &state;
    let cache = &state.catalog_cache;
    cache
        .card_bodies
        .get_or_load((user_id, key), counters, || async {
            let cards = cache
                .cards
                .get_or_load(key, counters.catalog, || async {
                    // The Movies and Series pages show a part of the list Home already
                    // has: take it from there when that list was not cut off at its limit.
                    let everything = CardListKey {
                        kind: None,
                        limit: key.limit,
                    };
                    if let Some(kind @ (MediaKind::Movie | MediaKind::Series)) = key.kind
                        && let Some(all) = cache.cards.get(&everything, counters.catalog)
                        && all.len() < key.limit as usize
                    {
                        return Ok(all.iter().filter(|c| c.kind == kind).cloned().collect());
                    }
                    let items = state.db.list_media_items(key.kind, key.limit).await?;
                    hydrate_summaries(state, &items, None, true, Hydration::Card).await
                })
                .await?;
            let cards = match user_id {
                Some(uid) => {
                    let mut mine = Vec::clone(&cards);
                    let user_state = UserState::load_all(state, uid).await?;
                    user_state.apply(&mut mine);
                    Arc::new(mine)
                }
                None => cards,
            };
            // Encoding and compressing a few megabytes takes a while on a NAS: off the
            // async threads.
            tokio::task::spawn_blocking(move || gzip_json(&cards))
                .await
                .map_err(|err| ApiError::internal(format!("list encoding task failed: {err}")))?
        })
        .await
}

fn gzip_json(cards: &[MediaSummaryDto]) -> ApiResult<Bytes> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    // The JSON encoder writes a few bytes at a time; handed to the compressor one by one
    // they made this several times slower than the compression itself.
    let mut buffered = std::io::BufWriter::with_capacity(64 * 1024, encoder);
    serde_json::to_writer(&mut buffered, cards)
        .map_err(|err| ApiError::internal(format!("failed to encode the list: {err}")))?;
    let body = buffered
        .into_inner()
        .map_err(|err| ApiError::internal(format!("failed to compress the list: {err}")))?
        .finish()
        .map_err(|err| ApiError::internal(format!("failed to compress the list: {err}")))?;
    Ok(Bytes::from(body))
}

/// Whether `If-None-Match` names `etag` (or `*`). Weak comparison: the gzip and plain
/// forms of an answer are the same list.
fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    let strip = |tag: &str| tag.trim().trim_start_matches("W/").to_owned();
    let wanted = strip(etag);
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|tag| tag.trim() == "*" || strip(tag) == wanted)
}

/// Whether the client takes `gzip`: named in `Accept-Encoding` without being refused
/// (`q=0`), or covered by `*` when it is not named at all.
fn accepts_gzip(headers: &HeaderMap) -> bool {
    let mut gzip = None;
    let mut any = None;
    for coding in headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
    {
        let mut parts = coding.split(';').map(str::trim);
        let name = parts.next().unwrap_or_default();
        let accepted = !parts.any(|p| {
            p.strip_prefix("q=")
                .and_then(|q| q.parse::<f32>().ok())
                .is_some_and(|q| q == 0.0)
        });
        if name.eq_ignore_ascii_case("gzip") || name.eq_ignore_ascii_case("x-gzip") {
            gzip = Some(accepted);
        } else if name == "*" {
            any = Some(accepted);
        }
    }
    gzip.or(any).unwrap_or(false)
}

/// `GET /api/v1/media/{id}/related?limit=8` — Movies and series that share the most genres
/// with a title, as cards (the "More like this" row of its page).
pub async fn related_media(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    AxumPath(id): AxumPath<Uuid>,
    Query(query): Query<RelatedQuery>,
) -> ApiResult<Json<Vec<MediaSummaryDto>>> {
    let limit = query.limit.unwrap_or(8).clamp(1, 50);
    if state.db.get_media_item(id).await?.is_none() {
        return Err(ApiError::not_found("media item not found"));
    }
    let items = state.db.list_related_titles(id, limit).await?;
    let show_night_mode_tracks = user.as_ref().is_none_or(|u| u.show_night_mode_tracks);
    let user_id = user.map(|u| u.id);
    let out = hydrate_summaries(
        &state,
        &items,
        user_id,
        show_night_mode_tracks,
        Hydration::Card,
    )
    .await?;
    Ok(Json(out))
}

/// One skippable part of a video, as the web player uses it.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipSegmentDto {
    /// `recap`, `intro`, `credits` or `preview`.
    pub kind: &'static str,
    pub start_seconds: f64,
    pub end_seconds: f64,
    /// `chapters` (the file's own chapters) or `the_intro_db`.
    pub source: caramel_core::SegmentSource,
}

/// `GET /api/v1/media/{id}/segments` — "Skip Intro" / "Skip Credits" times for a movie or
/// episode (CAR-26). Empty when nothing is known.
pub async fn get_media_segments(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
    AxumPath(id): AxumPath<Uuid>,
) -> ApiResult<Json<Vec<SkipSegmentDto>>> {
    let item = state
        .db
        .get_media_item(id)
        .await?
        .ok_or_else(|| ApiError::not_found("media item not found"))?;
    let segments = crate::skip_segments::segments_for_item(&state, &item).await?;
    Ok(Json(
        segments
            .into_iter()
            .map(|s| SkipSegmentDto {
                kind: s.kind.as_str(),
                start_seconds: s.start_ms as f64 / 1000.0,
                end_seconds: s.end_ms as f64 / 1000.0,
                source: s.source,
            })
            .collect(),
    ))
}

/// `GET /api/v1/media/{id}` — Full media item detail with files, tracks, credits (Director-first),
/// watch progress, and episodes (for series).
pub async fn get_media_detail(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    AxumPath(id): AxumPath<Uuid>,
) -> ApiResult<Json<MediaDetailDto>> {
    let item = state
        .db
        .get_media_item(id)
        .await?
        .ok_or_else(|| ApiError::not_found("media item not found"))?;

    let files = state.db.list_media_files_for_item(item.id).await?;
    if matches!(item.kind, MediaKind::Movie | MediaKind::Episode)
        && let Some(file) = files.first()
    {
        state.prewake.trigger(&file.path);
    }
    let file_ids: Vec<Uuid> = files.iter().map(|f| f.id).collect();
    let tracks_by_file = state.db.list_media_tracks_for_files(&file_ids).await?;
    let mut tracks = Vec::new();
    for file in &files {
        if let Some(file_tracks) = tracks_by_file.get(&file.id) {
            tracks.extend(file_tracks.iter().cloned());
        }
    }

    let credits = state.db.list_media_credits(item.id).await?;
    let collection_ids = state.db.list_collection_ids_for_item(item.id).await?;
    let show_night_mode_tracks = user.as_ref().is_none_or(|u| u.show_night_mode_tracks);
    let user_id = user.map(|u| u.id);
    let watch_progress = match user_id {
        Some(uid) => state.db.get_watch_progress(uid, item.id).await?,
        None => None,
    };

    let mut summary = build_media_summary_with_options(
        &item,
        &files,
        &tracks,
        &credits,
        collection_ids,
        watch_progress.as_ref(),
        show_night_mode_tracks,
    );
    summary.genres = state
        .db
        .list_media_genres_for_items(&[item.id])
        .await?
        .remove(&item.id)
        .unwrap_or_default();

    let mut episodes = Vec::new();
    if item.kind == MediaKind::Series {
        let mut rollups = series_rollups(&state, &[&item], show_night_mode_tracks).await?;
        let rollup = rollups.remove(&item.id).unwrap_or_default();
        rollup.apply(&mut summary);
        let resolutions: HashMap<Uuid, &'static str> = rollup
            .stats
            .iter()
            .filter(|s| s.file_count > 0)
            .filter_map(|s| SeriesRollup::episode_resolution(s).map(|r| (s.episode_id, r)))
            .collect();
        let season_episodes = state
            .db
            .list_episodes_for_series(&[item.id])
            .await?
            .remove(&item.id)
            .unwrap_or_default();
        let ep_ids: Vec<Uuid> = season_episodes.iter().map(|(_, ep)| ep.id).collect();
        let ep_progress_map = match user_id {
            Some(uid) => state.db.get_watch_progress_for_items(uid, &ep_ids).await?,
            None => HashMap::new(),
        };
        episodes.reserve(season_episodes.len());
        for (season_num, ep) in &season_episodes {
            let ep_progress = ep_progress_map.get(&ep.id);
            episodes.push(EpisodeDto {
                id: ep.id,
                season_number: ep.season_number.unwrap_or(season_num.unwrap_or(1)),
                episode_number: ep.episode_number.unwrap_or(1),
                title: ep.title.clone(),
                synopsis: ep.overview.clone().unwrap_or_default(),
                duration_seconds: ep.runtime_seconds.unwrap_or(0),
                progress_seconds: ep_progress.map(|p| p.position_seconds),
                watched: ep_progress.is_some_and(|p| p.completed),
                still_url: ep
                    .backdrop_path
                    .as_deref()
                    .and_then(crate::metadata::normalize_artwork_url),
                resolution: resolutions.get(&ep.id).copied(),
            });
        }
    }

    if item.kind == MediaKind::Series {
        summary.watched = !episodes.is_empty() && episodes.iter().all(|ep| ep.watched);
    }

    Ok(Json(MediaDetailDto {
        summary,
        files,
        tracks,
        credits,
        watch_progress,
        episodes,
        original_language: state.db.get_original_language(item.id).await?,
    }))
}

/// `GET /api/v1/search?q=...` — Instant FTS5 search of films and series across titles, original titles,
/// taglines, and overviews, with typos and years understood (see `caramel_db::search`).
pub async fn search_media(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    Query(query): Query<SearchQuery>,
) -> ApiResult<Json<Vec<MediaSummaryDto>>> {
    let limit = query.limit.unwrap_or(50).clamp(1, MAX_LIMIT);
    let q = query.q.as_deref().unwrap_or("").trim();
    if q.is_empty() {
        return Ok(Json(Vec::new()));
    }

    // Films and series only: a season card ("Season 1") or an episode card means nothing
    // on its own in the search box, and seasons matched every search for "season".
    let items = state
        .db
        .search_media_fts_filtered(q, SEARCH_KINDS, None, 0, Some(limit))
        .await?;
    let show_night_mode_tracks = user.as_ref().is_none_or(|u| u.show_night_mode_tracks);
    let user_id = user.map(|u| u.id);
    let out = hydrate_summaries(
        &state,
        &items,
        user_id,
        show_night_mode_tracks,
        Hydration::Full,
    )
    .await?;

    Ok(Json(out))
}

/// `GET /api/v1/home` — Home screen feed (hero, continue watching, recently added, collections).
pub async fn home(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
) -> ApiResult<Json<HomeResponse>> {
    let show_night_mode_tracks = user.as_ref().is_none_or(|u| u.show_night_mode_tracks);
    let user_id = user.map(|u| u.id);

    let recent_raw: Vec<MediaItem> = state
        .db
        .list_recent_media(24)
        .await?
        .into_iter()
        .filter(|item| matches!(item.kind, MediaKind::Movie | MediaKind::Series))
        .collect();
    let recently_added = hydrate_summaries(
        &state,
        &recent_raw,
        user_id,
        show_night_mode_tracks,
        Hydration::Full,
    )
    .await?;

    let mut continue_watching = Vec::new();
    if let Some(uid) = user_id {
        let progress_rows = state.db.list_continue_watching(uid, 12).await?;
        let ids: Vec<Uuid> = progress_rows.iter().map(|p| p.media_item_id).collect();
        let mut items_by_id = state.db.get_media_items(&ids).await?;
        let mut cw_pairs = Vec::with_capacity(progress_rows.len());
        for progress in progress_rows {
            if let Some(item) = items_by_id.remove(&progress.media_item_id) {
                cw_pairs.push((item, progress));
            }
        }
        let cw_items: Vec<MediaItem> = cw_pairs.iter().map(|(item, _)| item.clone()).collect();
        let summaries = hydrate_summaries(
            &state,
            &cw_items,
            Some(uid),
            show_night_mode_tracks,
            Hydration::Full,
        )
        .await?;
        for (summary, (_, progress)) in summaries.into_iter().zip(cw_pairs) {
            continue_watching.push(ContinueWatchingItemDto {
                item: summary,
                watch_progress: progress,
            });
        }
    }

    let collections = state
        .db
        .list_collections()
        .await?
        .into_iter()
        .map(|(c, ids)| CollectionDto::from_collection(&c, ids))
        .collect();

    let hero = recently_added.first().cloned();

    Ok(Json(HomeResponse {
        hero,
        continue_watching,
        recently_added,
        collections,
    }))
}

/// How many recent additions are looked at to find unwatched ones for the carousel.
const HERO_RECENT_WINDOW: u32 = 60;
/// How many best rated titles the « For you » and « Random » slides are drawn from.
const HERO_CANDIDATE_WINDOW: u32 = 500;
/// How many titles of the user's history shape their favourite genres.
const HERO_HISTORY_WINDOW: u32 = 50;

/// `GET /api/v1/home/featured` — The home hero carousel, five slides with a backdrop:
/// the title being watched, the latest addition, titles from the user's favourite genres and
/// one random title, never twice the same genre, same choice all day (see [`super::hero`]).
pub async fn home_featured(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
) -> ApiResult<Json<Vec<HeroItemDto>>> {
    let show_night_mode_tracks = user.as_ref().is_none_or(|u| u.show_night_mode_tracks);
    let user_id = user.map(|u| u.id);

    let mut watching = Vec::new();
    if let Some(uid) = user_id {
        // Same window as the Continue Watching rail: barely started or nearly done is skipped.
        let resumable: Vec<WatchProgress> = state
            .db
            .list_continue_watching(uid, 30)
            .await?
            .into_iter()
            .filter(|p| is_resumable(p.position_seconds, p.duration_seconds))
            .collect();
        let ids: Vec<Uuid> = resumable.iter().map(|p| p.media_item_id).collect();
        let mut items_by_id = state.db.get_media_items(&ids).await?;
        let episodes: Vec<&MediaItem> = items_by_id
            .values()
            .filter(|item| item.kind == MediaKind::Episode)
            .collect();
        let series_of = top_level_parents(&state, &episodes).await?;
        for progress in resumable {
            // Only the last one gets a slide; a small margin covers titles without art.
            if watching.len() >= 3 {
                break;
            }
            let Some(item) = items_by_id.remove(&progress.media_item_id) else {
                continue;
            };
            let resume = |episode: Option<&MediaItem>| HeroResumeDto {
                episode_id: episode.map(|e| e.id),
                season_number: episode.and_then(|e| e.season_number),
                episode_number: episode.and_then(|e| e.episode_number),
                episode_title: episode.map(|e| e.title.clone()),
                position_seconds: progress.position_seconds,
                duration_seconds: progress.duration_seconds,
            };
            match item.kind {
                MediaKind::Movie | MediaKind::Series => watching.push((item, resume(None))),
                MediaKind::Episode => {
                    if let Some(series) = series_of.get(&item.id) {
                        watching.push((series.clone(), resume(Some(&item))));
                    }
                }
                MediaKind::Season => {}
            }
        }
    }

    // Titles the user has already finished never get a slide: look further back so
    // the carousel stays full when the latest additions are all watched.
    let recent_candidates = state
        .db
        .list_recent_with_backdrop(HERO_RECENT_WINDOW)
        .await?;
    let watched_ids = match user_id {
        Some(uid) => watched_item_ids(&state, uid, &recent_candidates).await?,
        None => HashSet::new(),
    };
    let recent: Vec<MediaItem> = recent_candidates
        .into_iter()
        .filter(|item| !watched_ids.contains(&item.id))
        .take(hero::HERO_SLIDES * 2)
        .collect();

    // Every title the user has started or finished: they shape the favourite genres and are
    // never suggested in « For you » or « Random » (in progress ones have their own rail).
    let history = match user_id {
        Some(uid) => state.db.list_watched_titles(uid, u32::MAX).await?,
        None => Vec::new(),
    };
    let started: HashSet<Uuid> = history.iter().copied().collect();
    let top_rated: Vec<MediaItem> = state
        .db
        .list_top_rated(HERO_CANDIDATE_WINDOW)
        .await?
        .into_iter()
        .filter(|item| hero::has_backdrop(item) && !started.contains(&item.id))
        .collect();
    let history: Vec<Uuid> = history
        .into_iter()
        .take(HERO_HISTORY_WINDOW as usize)
        .collect();
    let genre_ids: Vec<Uuid> = history
        .iter()
        .copied()
        .chain(watching.iter().map(|(i, _)| i.id))
        .chain(recent.iter().map(|i| i.id))
        .chain(top_rated.iter().map(|i| i.id))
        .collect();
    let genres = state.db.list_media_genres_for_items(&genre_ids).await?;
    let taste = hero::favourite_genres(&history, &genres);

    let picked = hero::pick_hero_items(hero::HeroInputs {
        watching,
        recent,
        top_rated,
        genres,
        taste,
        seed: hero::daily_seed(user_id, Utc::now().date_naive()),
    });
    let picked_items: Vec<MediaItem> = picked.iter().map(|(item, _)| item.clone()).collect();
    let summaries = hydrate_summaries(
        &state,
        &picked_items,
        user_id,
        show_night_mode_tracks,
        Hydration::Full,
    )
    .await?;
    let out: Vec<HeroItemDto> = summaries
        .into_iter()
        .zip(picked.into_iter().map(|(_, resume)| resume))
        .map(|(item, resume)| HeroItemDto { item, resume })
        .collect();
    Ok(Json(out))
}

/// Number of titles in the home « Discover » rail.
const DISCOVER_ITEMS: usize = 30;
/// How many best-rated titles are looked at to find unwatched ones for « Discover ».
const DISCOVER_WINDOW: u32 = 300;

/// `GET /api/v1/home/discover` — The home « Discover » rail: movies and series from the
/// whole library, best rated first, without the titles the user has already finished.
pub async fn home_discover(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
) -> ApiResult<Json<Vec<MediaSummaryDto>>> {
    let show_night_mode_tracks = user.as_ref().is_none_or(|u| u.show_night_mode_tracks);
    let user_id = user.map(|u| u.id);
    let candidates = state.db.list_top_rated(DISCOVER_WINDOW).await?;
    let watched_ids = match user_id {
        Some(uid) => watched_item_ids(&state, uid, &candidates).await?,
        None => HashSet::new(),
    };
    let selected: Vec<MediaItem> = candidates
        .into_iter()
        .filter(|item| !watched_ids.contains(&item.id))
        .take(DISCOVER_ITEMS)
        .collect();
    // The rail shows posters only.
    let out = hydrate_summaries(
        &state,
        &selected,
        user_id,
        show_night_mode_tracks,
        Hydration::Card,
    )
    .await?;
    Ok(Json(out))
}

/// Walk episodes (or seasons) up to their series, keyed by the id of the item walked.
async fn top_level_parents(
    state: &AppState,
    items: &[&MediaItem],
) -> ApiResult<HashMap<Uuid, MediaItem>> {
    // One lookup per level (season, then series) for all the items at once, never one per
    // item: an episode climbs at most two levels to its series.
    let mut known: HashMap<Uuid, MediaItem> = HashMap::new();
    let mut wanted: Vec<Uuid> = items.iter().filter_map(|item| item.parent_id).collect();
    for _ in 0..2 {
        wanted.sort_unstable();
        wanted.dedup();
        wanted.retain(|id| !known.contains_key(id));
        if wanted.is_empty() {
            break;
        }
        let found = state.db.get_media_items(&wanted).await?;
        wanted = found.values().filter_map(|item| item.parent_id).collect();
        known.extend(found);
    }

    let mut out = HashMap::with_capacity(items.len());
    for item in items {
        let mut current: &MediaItem = item;
        for _ in 0..3 {
            if matches!(current.kind, MediaKind::Movie | MediaKind::Series) {
                out.insert(item.id, current.clone());
                break;
            }
            match current.parent_id.and_then(|id| known.get(&id)) {
                Some(parent) => current = parent,
                None => break,
            }
        }
    }
    Ok(out)
}

/// A title counts as being watched between 2 % and 94 % of a known duration.
fn is_resumable(position_seconds: i64, duration_seconds: i64) -> bool {
    if duration_seconds <= 0 || position_seconds <= 0 {
        return false;
    }
    let ratio = position_seconds as f64 / duration_seconds as f64;
    ratio > 0.02 && ratio < 0.94
}

/// Batch check of which items the user has finished: movies by `watch_progress.completed`,
/// series when every episode is completed (same rule as the "already watched" badge).
async fn watched_item_ids(
    state: &AppState,
    user_id: Uuid,
    items: &[MediaItem],
) -> ApiResult<HashSet<Uuid>> {
    if items.is_empty() {
        return Ok(HashSet::new());
    }
    let mut series_ids = Vec::new();
    let mut other_ids = Vec::new();
    for item in items {
        if item.kind == MediaKind::Series {
            series_ids.push(item.id);
        } else {
            other_ids.push(item.id);
        }
    }
    let mut watched = if series_ids.is_empty() {
        HashSet::new()
    } else {
        state.db.are_series_watched(user_id, &series_ids).await?
    };
    if !other_ids.is_empty() {
        let progress = state
            .db
            .get_watch_progress_for_items(user_id, &other_ids)
            .await?;
        for (id, wp) in progress {
            if wp.completed {
                watched.insert(id);
            }
        }
    }
    Ok(watched)
}

/// `GET /api/v1/collections` — List all curated collections.
pub async fn list_collections(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<CollectionDto>>> {
    let collections = state
        .db
        .list_collections()
        .await?
        .into_iter()
        .map(|(c, ids)| CollectionDto::from_collection(&c, ids))
        .collect();
    Ok(Json(collections))
}

/// `PUT /api/v1/media/{id}/progress` and `POST /api/v1/progress/{id}` — Save playback watch progress.
pub async fn update_progress(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    AxumPath(id): AxumPath<Uuid>,
    Json(payload): Json<UpdateProgressRequest>,
) -> ApiResult<(StatusCode, Json<WatchProgress>)> {
    let target_id = payload.episode_id.unwrap_or(id);

    let item = state
        .db
        .get_media_item(target_id)
        .await?
        .ok_or_else(|| ApiError::not_found("media item not found"))?;

    let position_seconds = payload.position_seconds.max(0);
    let duration_seconds = match payload.duration_seconds {
        Some(d) => d.max(0),
        None => {
            if let Some(runtime) = item.runtime_seconds {
                runtime.max(0)
            } else {
                let files = state.db.list_media_files_for_item(item.id).await?;
                files
                    .first()
                    .and_then(|f| f.duration_seconds)
                    .map(|d| (d.round() as i64).max(0))
                    .unwrap_or(0)
            }
        }
    };

    let completed = payload.completed.unwrap_or_else(|| {
        duration_seconds > 0
            && position_seconds.saturating_mul(100) >= duration_seconds.saturating_mul(95)
    });

    let progress = WatchProgress {
        user_id: user.id,
        media_item_id: target_id,
        position_seconds,
        duration_seconds,
        completed,
        last_watched_at: Utc::now(),
    };

    state.db.upsert_watch_progress(&progress).await?;

    Ok((StatusCode::OK, Json(progress)))
}

/// What a series page needs from its episodes (a series has no file of its own).
#[derive(Default)]
struct SeriesRollup {
    /// One light row per episode, in season then episode order.
    stats: Vec<SeriesEpisodeStat>,
    /// The best episode file, described with the series' own item.
    best: Option<MediaSummaryDto>,
}

impl SeriesRollup {
    /// Resolution badge of an episode, when one of its files has a probed video track.
    fn episode_resolution(stat: &SeriesEpisodeStat) -> Option<&'static str> {
        match (stat.width, stat.height) {
            (None, None) => None,
            (w, h) => Some(resolution_for(w.unwrap_or(0), h.unwrap_or(0))),
        }
    }

    fn apply(&self, summary: &mut MediaSummaryDto) {
        // Specials (season 0) are not counted as a season unless they are all there is.
        let seasons: HashSet<i32> = self
            .stats
            .iter()
            .map(|s| s.season_number.unwrap_or(1))
            .collect();
        let season_count = seasons
            .iter()
            .filter(|n| **n != 0)
            .count()
            .max(seasons.len().min(1));
        let lowest = self
            .stats
            .iter()
            .filter_map(Self::episode_resolution)
            .min_by_key(|r| resolution_rank(r));
        apply_series_rollup(
            summary,
            self.best.as_ref(),
            lowest,
            self.stats.iter().map(|s| s.size_bytes).sum(),
            season_count as i64,
            self.stats.len() as i64,
        );
    }
}

/// Describe several series by their episodes in a few batch queries. Only the best episode
/// of each series has its tracks loaded, so a list page stays light on a small NAS.
async fn series_rollups(
    state: &AppState,
    series: &[&MediaItem],
    show_night_mode_tracks: bool,
) -> ApiResult<HashMap<Uuid, SeriesRollup>> {
    let series_ids: Vec<Uuid> = series.iter().map(|s| s.id).collect();
    let stats = state.db.list_series_episode_stats(&series_ids).await?;
    let mut out: HashMap<Uuid, SeriesRollup> = HashMap::with_capacity(series.len());
    for stat in stats {
        out.entry(stat.series_id).or_default().stats.push(stat);
    }

    // Best episode: highest resolution, then tallest picture; the earliest wins a tie. An
    // episode with a file but no probed video only counts when nothing better exists.
    let mut best_episode: HashMap<Uuid, Uuid> = HashMap::with_capacity(out.len());
    for (series_id, rollup) in &out {
        let mut best: Option<(&SeriesEpisodeStat, (u8, i32))> = None;
        for stat in rollup.stats.iter().filter(|s| s.file_count > 0) {
            let key = (
                SeriesRollup::episode_resolution(stat).map_or(0, resolution_rank),
                stat.height.unwrap_or(0),
            );
            if best.is_none_or(|(_, best_key)| key > best_key) {
                best = Some((stat, key));
            }
        }
        if let Some((stat, _)) = best {
            best_episode.insert(*series_id, stat.episode_id);
        }
    }

    let ep_ids: Vec<Uuid> = best_episode.values().copied().collect();
    let files_by_ep = state.db.list_media_files_for_items(&ep_ids).await?;
    let file_ids: Vec<Uuid> = files_by_ep
        .values()
        .flat_map(|files| files.iter().map(|f| f.id))
        .collect();
    let tracks_by_file = state.db.list_media_tracks_for_files(&file_ids).await?;
    for item in series {
        let (Some(ep_id), Some(rollup)) = (best_episode.get(&item.id), out.get_mut(&item.id))
        else {
            continue;
        };
        let Some(files) = files_by_ep.get(ep_id) else {
            continue;
        };
        // Describe the file that won the ranking (its largest video track), not the one the
        // player would prefer: the series badge must match the episode's own badge.
        let file_key = |f: &&caramel_core::MediaFile| {
            tracks_by_file
                .get(&f.id)
                .into_iter()
                .flatten()
                .filter(|t| t.kind == caramel_core::TrackKind::Video)
                .map(|t| {
                    let (w, h) = (t.width.unwrap_or(0), t.height.unwrap_or(0));
                    (resolution_rank(resolution_for(w, h)), h)
                })
                .max()
                .unwrap_or((0, 0))
        };
        let mut winner: Option<&caramel_core::MediaFile> = None;
        for file in files {
            if winner.is_none_or(|w| file_key(&file) > file_key(&w)) {
                winner = Some(file);
            }
        }
        let Some(winner) = winner else {
            continue;
        };
        let tracks: Vec<_> = tracks_by_file.get(&winner.id).cloned().unwrap_or_default();
        rollup.best = Some(build_media_summary_with_options(
            item,
            std::slice::from_ref(winner),
            &tracks,
            &[],
            Vec::new(),
            None,
            show_night_mode_tracks,
        ));
    }
    Ok(out)
}

async fn hydrate_summaries(
    state: &AppState,
    items: &[MediaItem],
    user_id: Option<Uuid>,
    show_night_mode_tracks: bool,
    hydration: Hydration,
) -> ApiResult<Vec<MediaSummaryDto>> {
    if items.is_empty() {
        return Ok(Vec::new());
    }

    let item_ids: Vec<Uuid> = items.iter().map(|i| i.id).collect();
    let series_ids: Vec<Uuid> = items
        .iter()
        .filter(|i| i.kind == MediaKind::Series)
        .map(|i| i.id)
        .collect();
    let series_items: Vec<&MediaItem> = items
        .iter()
        .filter(|i| i.kind == MediaKind::Series)
        .collect();

    // One lookup after the other, on purpose. Side by side (`try_join!`) was measured on a
    // list of 2000 titles: no faster (592 ms against 595 ms), but every result set is then
    // in memory at once, and the musl build of the NAS kept 65 MB more after it.
    let files_by_item = state.db.list_media_files_for_items(&item_ids).await?;
    let file_ids: Vec<Uuid> = files_by_item
        .values()
        .flat_map(|files| files.iter().map(|f| f.id))
        .collect();
    let tracks_by_file = state.db.list_media_tracks_for_files(&file_ids).await?;
    // A card names who made the title (the search suggestions show it), not its actors.
    let credits_by_item = match hydration {
        Hydration::Full => state.db.list_media_credits_for_items(&item_ids).await?,
        Hydration::Card => state.db.list_media_makers_for_items(&item_ids).await?,
    };
    let collections_by_item = state.db.list_collection_ids_for_items(&item_ids).await?;
    let mut genres_by_item = state.db.list_media_genres_for_items(&item_ids).await?;
    let user_state = match user_id {
        Some(uid) => Some(UserState::load_for(state, uid, &item_ids, &series_ids).await?),
        None => None,
    };
    let mut rollups = series_rollups(state, &series_items, show_night_mode_tracks).await?;

    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let files = files_by_item.get(&item.id).map_or(&[][..], Vec::as_slice);
        let mut tracks = Vec::new();
        for file in files {
            if let Some(file_tracks) = tracks_by_file.get(&file.id) {
                tracks.extend(file_tracks.iter().cloned());
            }
        }
        let credits = credits_by_item.get(&item.id).map_or(&[][..], Vec::as_slice);
        let collection_ids = collections_by_item
            .get(&item.id)
            .cloned()
            .unwrap_or_default();

        // Watch state is laid over the whole list at the end (see `UserState`).
        let mut summary = build_media_summary_with_options(
            item,
            files,
            &tracks,
            credits,
            collection_ids,
            None,
            show_night_mode_tracks,
        );
        summary.genres = genres_by_item.remove(&item.id).unwrap_or_default();
        if item.kind == MediaKind::Series {
            // A series without episodes still gets its zero counts.
            rollups
                .remove(&item.id)
                .unwrap_or_default()
                .apply(&mut summary);
        }
        if hydration == Hydration::Card {
            summary.cast.retain(|person| person.is_director_or_creator);
            summary.audio_tracks = Vec::new();
            summary.subtitle_tracks = Vec::new();
            summary.synopsis = String::new();
            summary.overview = None;
        }
        out.push(summary);
    }
    if let Some(user_state) = user_state {
        user_state.apply(&mut out);
    }

    Ok(out)
}

/// What one account watched among a list of titles: the only part of a summary that
/// differs from one account to the next.
struct UserState {
    progress_by_item: HashMap<Uuid, WatchProgress>,
    /// Series whose every episode is watched.
    watched_series: HashSet<Uuid>,
}

impl UserState {
    /// Everything the account watched, whatever the list: two lookups whose cost follows
    /// the account's history, not the size of the catalog.
    async fn load_all(state: &AppState, user_id: Uuid) -> ApiResult<Self> {
        let progress_by_item = state
            .db
            .list_user_watch_progress(user_id)
            .await?
            .into_iter()
            .map(|p| (p.media_item_id, p))
            .collect();
        Ok(Self {
            progress_by_item,
            watched_series: state.db.list_watched_series(user_id).await?,
        })
    }

    /// What the account watched among `item_ids` (`series_ids` being the series in it).
    async fn load_for(
        state: &AppState,
        user_id: Uuid,
        item_ids: &[Uuid],
        series_ids: &[Uuid],
    ) -> ApiResult<Self> {
        Ok(Self {
            progress_by_item: state
                .db
                .get_watch_progress_for_items(user_id, item_ids)
                .await?,
            watched_series: state.db.are_series_watched(user_id, series_ids).await?,
        })
    }

    fn apply(&self, summaries: &mut [MediaSummaryDto]) {
        for summary in summaries {
            let progress = self.progress_by_item.get(&summary.id);
            summary.progress_seconds = progress.map(|p| p.position_seconds);
            summary.watched = if summary.kind == MediaKind::Series {
                self.watched_series.contains(&summary.id)
            } else {
                progress.is_some_and(|p| p.completed)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resumable_window_matches_continue_watching_rail() {
        assert!(!is_resumable(5, 6000));
        assert!(is_resumable(3000, 6000));
        assert!(!is_resumable(5700, 6000));
        assert!(!is_resumable(300, 0));
    }

    fn with(name: header::HeaderName, values: &[&'static str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(name.clone(), header::HeaderValue::from_static(value));
        }
        headers
    }

    #[test]
    fn gzip_is_sent_only_to_clients_that_take_it() {
        let accepts =
            |values: &[&'static str]| accepts_gzip(&with(header::ACCEPT_ENCODING, values));
        assert!(accepts(&["gzip, deflate, br, zstd"]));
        assert!(accepts(&["deflate", "GZIP;q=0.5"]));
        assert!(accepts(&["*"]), "anything goes");
        assert!(accepts(&["gzip, *;q=0"]));
        assert!(!accepts(&[]), "no header: plain");
        assert!(!accepts(&["identity"]));
        assert!(!accepts(&["br, deflate"]));
        assert!(!accepts(&["gzip;q=0"]));
        assert!(
            !accepts(&["gzip;q=0, *"]),
            "refused by name beats the wildcard"
        );
        assert!(!accepts(&["*;q=0"]));
    }

    #[test]
    fn if_none_match_compares_weakly_and_reads_lists() {
        let etag = "W/\"1f-2-3-anon\"";
        let matches =
            |values: &[&'static str]| etag_matches(&with(header::IF_NONE_MATCH, values), etag);
        assert!(matches(&["W/\"1f-2-3-anon\""]));
        assert!(matches(&["\"1f-2-3-anon\""]), "strong form of the same tag");
        assert!(matches(&["\"other\", W/\"1f-2-3-anon\""]));
        assert!(matches(&["\"other\"", "W/\"1f-2-3-anon\""]));
        assert!(matches(&["*"]));
        assert!(!matches(&[]));
        assert!(
            !matches(&["W/\"1f-2-4-anon\""]),
            "the progress counter moved"
        );
        assert!(!matches(&["1f-2-3-anon"]), "not a quoted tag");
    }

    #[test]
    fn list_limit_allows_up_to_2000_titles() {
        assert_eq!(resolve_list_limit(None), DEFAULT_LIMIT);
        assert_eq!(resolve_list_limit(Some(0)), 1);
        assert_eq!(resolve_list_limit(Some(750)), 750);
        assert_eq!(resolve_list_limit(Some(2_000)), 2_000);
        assert_eq!(resolve_list_limit(Some(5_000)), 2_000);
    }
}
