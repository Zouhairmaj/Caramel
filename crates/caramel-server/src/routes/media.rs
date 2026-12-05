//! Media catalog, home feed, FTS5 search, collections, and watch progress endpoints.

use axum::Json;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use caramel_core::{MediaItem, MediaKind, WatchProgress};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::{AuthUser, OptionalAuthUser};
use crate::dto::{
    CollectionDto, ContinueWatchingItemDto, EpisodeDto, HomeResponse, MediaDetailDto,
    MediaSummaryDto, build_media_summary, parse_media_kind,
};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const DEFAULT_LIMIT: u32 = 100;
const MAX_LIMIT: u32 = 500;

#[derive(Debug, Deserialize)]
pub struct MediaListQuery {
    #[serde(alias = "type")]
    pub kind: Option<String>,
    pub q: Option<String>,
    pub limit: Option<u32>,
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
pub async fn list_media(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    Query(query): Query<MediaListQuery>,
) -> ApiResult<Json<Vec<MediaSummaryDto>>> {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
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

    let items = if let Some(q) = query.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let mut found = state.db.search_media_fts(q, limit).await?;
        if let Some(kind) = kind_filter {
            found.retain(|item| item.kind == kind);
        }
        found
    } else {
        state.db.list_media_items(kind_filter, limit).await?
    };

    let user_id = user.map(|u| u.id);
    let mut out = Vec::with_capacity(items.len());
    for item in &items {
        out.push(hydrate_summary(&state, item, user_id).await?);
    }

    Ok(Json(out))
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
    let mut tracks = Vec::new();
    for file in &files {
        tracks.extend(state.db.list_media_tracks(file.id).await?);
    }

    let credits = state.db.list_media_credits(item.id).await?;
    let collection_ids = state.db.list_collection_ids_for_item(item.id).await?;
    let user_id = user.map(|u| u.id);
    let watch_progress = match user_id {
        Some(uid) => state.db.get_watch_progress(uid, item.id).await?,
        None => None,
    };

    let summary = build_media_summary(
        &item,
        &files,
        &tracks,
        &credits,
        collection_ids,
        watch_progress.as_ref(),
    );

    let mut episodes = Vec::new();
    if item.kind == MediaKind::Series {
        let seasons = state.db.list_child_media_items(item.id).await?;
        for season in seasons {
            let eps = state.db.list_child_media_items(season.id).await?;
            for ep in eps {
                let ep_progress = match user_id {
                    Some(uid) => state
                        .db
                        .get_watch_progress(uid, ep.id)
                        .await?
                        .map(|p| p.position_seconds),
                    None => None,
                };
                episodes.push(EpisodeDto {
                    id: ep.id,
                    season_number: ep
                        .season_number
                        .unwrap_or(season.season_number.unwrap_or(1)),
                    episode_number: ep.episode_number.unwrap_or(1),
                    title: ep.title,
                    synopsis: ep.overview.unwrap_or_default(),
                    duration_seconds: ep.runtime_seconds.unwrap_or(0),
                    progress_seconds: ep_progress,
                });
            }
        }
    }

    Ok(Json(MediaDetailDto {
        summary,
        files,
        tracks,
        credits,
        watch_progress,
        episodes,
    }))
}

/// `GET /api/v1/search?q=...` — Instant FTS5 search across titles, original titles, taglines, and overviews.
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

    let items = state.db.search_media_fts(q, limit).await?;
    let user_id = user.map(|u| u.id);
    let mut out = Vec::with_capacity(items.len());
    for item in &items {
        out.push(hydrate_summary(&state, item, user_id).await?);
    }

    Ok(Json(out))
}

/// `GET /api/v1/home` — Home screen feed (hero, continue watching, recently added, collections).
pub async fn home(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
) -> ApiResult<Json<HomeResponse>> {
    let user_id = user.map(|u| u.id);

    let recent_raw = state.db.list_recent_media(24).await?;
    let mut recently_added = Vec::new();
    for item in &recent_raw {
        if matches!(item.kind, MediaKind::Movie | MediaKind::Series) {
            recently_added.push(hydrate_summary(&state, item, user_id).await?);
        }
    }

    let mut continue_watching = Vec::new();
    if let Some(uid) = user_id {
        let progress_rows = state.db.list_continue_watching(uid, 12).await?;
        for progress in progress_rows {
            if let Some(item) = state.db.get_media_item(progress.media_item_id).await? {
                let summary = hydrate_summary(&state, &item, Some(uid)).await?;
                continue_watching.push(ContinueWatchingItemDto {
                    item: summary,
                    watch_progress: progress,
                });
            }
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

async fn hydrate_summary(
    state: &AppState,
    item: &MediaItem,
    user_id: Option<Uuid>,
) -> ApiResult<MediaSummaryDto> {
    let files = state.db.list_media_files_for_item(item.id).await?;
    let mut tracks = Vec::new();
    if let Some(first_file) = files.first() {
        tracks = state.db.list_media_tracks(first_file.id).await?;
    }
    let credits = state.db.list_media_credits(item.id).await?;
    let collection_ids = state.db.list_collection_ids_for_item(item.id).await?;
    let progress = match user_id {
        Some(uid) => state.db.get_watch_progress(uid, item.id).await?,
        None => None,
    };

    Ok(build_media_summary(
        item,
        &files,
        &tracks,
        &credits,
        collection_ids,
        progress.as_ref(),
    ))
}
