//! Jellyfin library browsing: views, item queries, resume, latest, next up, shows and images.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use caramel_core::{MediaFile, MediaItem, MediaKind, MediaTrack, PersonCredit};
use uuid::Uuid;

use super::auth::JellyfinUser;
use super::dto::{
    BaseItemDto, ItemContext, ProgressMap, QueryResult, artwork_filename, build_item, build_view,
};
use super::{parse_id, server_id};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// Hard cap on items returned by one query, whatever `Limit` asks for.
const MAX_LIMIT: usize = 2_000;

/// Case-insensitive view over the query string (`ParentId`, `parentId`, …).
#[derive(Debug, Default)]
pub struct JfQuery(HashMap<String, String>);

impl JfQuery {
    fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        Self(
            pairs
                .into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect(),
        )
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(|s| s.trim()).filter(|s| !s.is_empty())
    }

    fn list(&self, key: &str) -> Vec<String> {
        self.get(key)
            .map(|v| {
                v.split([',', '|'])
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn bool(&self, key: &str) -> Option<bool> {
        self.get(key).map(|v| v.eq_ignore_ascii_case("true"))
    }

    fn usize(&self, key: &str) -> Option<usize> {
        self.get(key).and_then(|v| v.parse().ok())
    }

    fn wants_media_sources(&self) -> bool {
        self.list("fields").iter().any(|f| f == "mediasources")
    }
}

type Params = Query<Vec<(String, String)>>;

/// Item kinds requested by `IncludeItemTypes` / `MediaTypes` (only the ones Caramel has).
fn requested_kinds(q: &JfQuery) -> Option<Vec<MediaKind>> {
    let types = q.list("includeitemtypes");
    if !types.is_empty() {
        let kinds = types
            .iter()
            .filter_map(|t| match t.as_str() {
                "movie" => Some(MediaKind::Movie),
                "series" => Some(MediaKind::Series),
                "season" => Some(MediaKind::Season),
                "episode" => Some(MediaKind::Episode),
                _ => None,
            })
            .collect();
        return Some(kinds);
    }
    let media = q.list("mediatypes");
    if !media.is_empty() {
        return Some(if media.iter().any(|m| m == "video") {
            vec![MediaKind::Movie, MediaKind::Episode]
        } else {
            Vec::new()
        });
    }
    None
}

/// Per-request snapshot of the catalog and the user's progress, loaded on demand.
struct Catalog<'s> {
    state: &'s AppState,
    server_id: String,
    progress: ProgressMap,
    /// Series, seasons and episodes indexed by id (loaded once when needed).
    tv: Option<HashMap<Uuid, MediaItem>>,
}

impl<'s> Catalog<'s> {
    async fn load(state: &'s AppState, user_id: Uuid) -> ApiResult<Self> {
        let progress = state
            .db
            .list_user_watch_progress(user_id)
            .await?
            .into_iter()
            .map(|p| (p.media_item_id, p))
            .collect();
        Ok(Self {
            state,
            server_id: server_id(state),
            progress,
            tv: None,
        })
    }

    async fn tv(&mut self) -> ApiResult<&HashMap<Uuid, MediaItem>> {
        if self.tv.is_none() {
            let items = self
                .state
                .db
                .list_media_items_of_kinds(
                    None,
                    &[MediaKind::Series, MediaKind::Season, MediaKind::Episode],
                )
                .await?;
            self.tv = Some(items.into_iter().map(|i| (i.id, i)).collect());
        }
        Ok(self.tv.as_ref().expect("loaded above"))
    }

    /// Direct children of `parent_id`, sorted by season / episode number.
    async fn children(&mut self, parent_id: Uuid) -> ApiResult<Vec<MediaItem>> {
        let mut out: Vec<MediaItem> = self
            .tv()
            .await?
            .values()
            .filter(|i| i.parent_id == Some(parent_id))
            .cloned()
            .collect();
        out.sort_by(episode_order);
        Ok(out)
    }

    /// Episodes below a series or a season, in viewing order.
    async fn episodes_under(&mut self, root: Uuid) -> ApiResult<Vec<MediaItem>> {
        let tv = self.tv().await?;
        let seasons: HashSet<Uuid> = tv
            .values()
            .filter(|i| i.kind == MediaKind::Season && i.parent_id == Some(root))
            .map(|i| i.id)
            .collect();
        let mut out: Vec<MediaItem> = tv
            .values()
            .filter(|i| {
                i.kind == MediaKind::Episode
                    && i.parent_id
                        .is_some_and(|p| p == root || seasons.contains(&p))
            })
            .cloned()
            .collect();
        out.sort_by(episode_order);
        Ok(out)
    }

    fn is_played(&self, id: Uuid) -> bool {
        self.progress.get(&id).is_some_and(|p| p.completed)
    }

    /// Build the Jellyfin DTO for `item`, with series/season context and user data.
    async fn dto(
        &mut self,
        item: &MediaItem,
        detail: bool,
        sources: bool,
    ) -> ApiResult<BaseItemDto> {
        let (season, series) = match item.kind {
            MediaKind::Episode => {
                let tv = self.tv().await?;
                let season = item.parent_id.and_then(|id| tv.get(&id)).cloned();
                let series = season
                    .as_ref()
                    .and_then(|s| s.parent_id)
                    .and_then(|id| tv.get(&id))
                    .cloned();
                (season, series)
            }
            MediaKind::Season => {
                let tv = self.tv().await?;
                (None, item.parent_id.and_then(|id| tv.get(&id)).cloned())
            }
            _ => (None, None),
        };

        let (child_count, unplayed_count) = match item.kind {
            MediaKind::Series | MediaKind::Season => {
                let children = self.children(item.id).await?;
                let episodes = self.episodes_under(item.id).await?;
                let unplayed = episodes.iter().filter(|e| !self.is_played(e.id)).count();
                (
                    Some(i32::try_from(children.len()).unwrap_or(i32::MAX)),
                    Some(i32::try_from(unplayed).unwrap_or(i32::MAX)),
                )
            }
            _ => (None, None),
        };

        let playable = matches!(item.kind, MediaKind::Movie | MediaKind::Episode);
        let (files, tracks) = if playable && (detail || sources) {
            load_media(self.state, item.id).await?
        } else {
            (Vec::new(), Vec::new())
        };
        let credits: Vec<PersonCredit> = if detail {
            self.state.db.list_media_credits(item.id).await?
        } else {
            Vec::new()
        };

        Ok(build_item(&ItemContext {
            server_id: &self.server_id,
            item,
            season: season.as_ref(),
            series: series.as_ref(),
            progress: self.progress.get(&item.id),
            child_count,
            unplayed_count,
            media: (playable && (detail || sources)).then_some((&files[..], &tracks[..])),
            credits: detail.then_some(&credits[..]),
        }))
    }

    async fn dtos(&mut self, items: &[MediaItem], sources: bool) -> ApiResult<Vec<BaseItemDto>> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(self.dto(item, false, sources).await?);
        }
        Ok(out)
    }
}

pub(crate) async fn load_media(
    state: &AppState,
    item_id: Uuid,
) -> ApiResult<(Vec<MediaFile>, Vec<MediaTrack>)> {
    let files = state.db.list_media_files_for_item(item_id).await?;
    let mut tracks = Vec::new();
    for file in &files {
        tracks.extend(state.db.list_media_tracks(file.id).await?);
    }
    Ok((files, tracks))
}

fn episode_order(a: &MediaItem, b: &MediaItem) -> Ordering {
    (a.season_number, a.episode_number, &a.sort_title).cmp(&(
        b.season_number,
        b.episode_number,
        &b.sort_title,
    ))
}

fn paginate<T>(items: Vec<T>, q: &JfQuery) -> QueryResult<T> {
    let total = items.len();
    let start = q.usize("startindex").unwrap_or(0).min(total);
    let limit = q.usize("limit").unwrap_or(MAX_LIMIT).min(MAX_LIMIT);
    let items = items.into_iter().skip(start).take(limit).collect();
    QueryResult {
        items,
        total_record_count: total,
        start_index: start,
    }
}

fn sort_items(items: &mut [MediaItem], q: &JfQuery, catalog: &Catalog<'_>) {
    let sort_by = q.list("sortby");
    let descending = q
        .get("sortorder")
        .is_some_and(|o| o.to_ascii_lowercase().starts_with("desc"));
    let key = sort_by.first().map_or("sortname", String::as_str);
    let last_played = |i: &MediaItem| catalog.progress.get(&i.id).map(|p| p.last_watched_at);
    match key {
        "datecreated" => items.sort_by_key(|a| a.added_at),
        "productionyear" | "premieredate" => items.sort_by_key(|a| a.year),
        "communityrating" | "criticrating" => items.sort_by(|a, b| {
            a.rating
                .unwrap_or(0.0)
                .partial_cmp(&b.rating.unwrap_or(0.0))
                .unwrap_or(Ordering::Equal)
        }),
        "dateplayed" | "datelastcontentadded" => {
            items.sort_by_key(|a| last_played(a));
        }
        "runtime" => items.sort_by_key(|a| a.runtime_seconds),
        "random" => {
            let seed = chrono::Utc::now().timestamp_subsec_nanos();
            items.sort_by_key(|i| (i.id.as_u128() as u32) ^ seed);
        }
        "indexnumber" | "parentindexnumber" | "airedepisodeorder" => items.sort_by(episode_order),
        _ => items.sort_by(|a, b| {
            a.sort_title
                .to_lowercase()
                .cmp(&b.sort_title.to_lowercase())
        }),
    }
    if descending {
        items.reverse();
    }
}

/// Filters Caramel cannot honour (favorites, people, genres…) yield an empty result
/// rather than an unfiltered list.
fn has_unsupported_filter(q: &JfQuery) -> bool {
    let filters = q.list("filters");
    filters
        .iter()
        .any(|f| f == "isfavorite" || f == "likes" || f == "dislikes")
        || q.bool("isfavorite") == Some(true)
        || [
            "personids",
            "person",
            "genres",
            "genreids",
            "studioids",
            "studios",
            "tags",
            "artistids",
            "albumids",
        ]
        .iter()
        .any(|k| q.get(k).is_some())
}

async fn query_items(
    state: &AppState,
    user_id: Uuid,
    q: &JfQuery,
) -> ApiResult<QueryResult<BaseItemDto>> {
    let mut catalog = Catalog::load(state, user_id).await?;
    if has_unsupported_filter(q) {
        return Ok(paginate(Vec::new(), q));
    }
    let kinds = requested_kinds(q);
    let recursive = q.bool("recursive").unwrap_or(false);

    // Collection-type views first: an id that is a library returns its view.
    let mut items: Vec<MediaItem> = if let Some(ids) = q.get("ids") {
        let mut out = Vec::new();
        for raw in ids.split(',') {
            if let Ok(id) = Uuid::parse_str(raw.trim())
                && let Some(item) = state.db.get_media_item(id).await?
            {
                out.push(item);
            }
        }
        out
    } else if let Some(term) = q.get("searchterm") {
        let mut found = state.db.search_media_fts(term, 200).await?;
        let wanted = kinds
            .clone()
            .unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Series, MediaKind::Episode]);
        found.retain(|i| wanted.contains(&i.kind));
        found
    } else if let Some(parent) = q.get("parentid") {
        let parent_id = parse_id(parent)?;
        if state.db.get_library(parent_id).await?.is_some() {
            let wanted = kinds
                .clone()
                .unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Series]);
            state
                .db
                .list_media_items_of_kinds(Some(parent_id), &wanted)
                .await?
        } else if recursive {
            let mut out = catalog.episodes_under(parent_id).await?;
            if kinds
                .as_ref()
                .is_none_or(|k| k.contains(&MediaKind::Season))
            {
                out.extend(
                    catalog
                        .children(parent_id)
                        .await?
                        .into_iter()
                        .filter(|i| i.kind == MediaKind::Season),
                );
            }
            out
        } else {
            catalog.children(parent_id).await?
        }
    } else {
        let wanted = kinds
            .clone()
            .unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Series]);
        state.db.list_media_items_of_kinds(None, &wanted).await?
    };

    if let Some(kinds) = &kinds {
        items.retain(|i| kinds.contains(&i.kind));
    }

    let filters = q.list("filters");
    let only_played = filters.iter().any(|f| f == "isplayed") || q.bool("isplayed") == Some(true);
    let only_unplayed =
        filters.iter().any(|f| f == "isunplayed") || q.bool("isplayed") == Some(false);
    let only_resumable = filters.iter().any(|f| f == "isresumable");
    if only_played || only_unplayed || only_resumable {
        items.retain(|i| {
            let p = catalog.progress.get(&i.id);
            let played = p.is_some_and(|p| p.completed);
            let resumable = p.is_some_and(|p| !p.completed && p.position_seconds > 0);
            (!only_played || played)
                && (!only_unplayed || !played)
                && (!only_resumable || resumable)
        });
    }

    let explicit_sort = q.get("sortby").is_some() || q.get("searchterm").is_none();
    if explicit_sort {
        sort_items(&mut items, q, &catalog);
    }

    let page = paginate(items, q);
    let dtos = catalog.dtos(&page.items, q.wants_media_sources()).await?;
    Ok(QueryResult {
        items: dtos,
        total_record_count: page.total_record_count,
        start_index: page.start_index,
    })
}

/// `GET /Items`
pub async fn items(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    Query(params): Params,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    let q = JfQuery::from_pairs(params);
    Ok(Json(query_items(&state, user.id, &q).await?))
}

/// `GET /Users/{userId}/Items`
pub async fn user_items(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(_user_id): AxumPath<String>,
    Query(params): Params,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    let q = JfQuery::from_pairs(params);
    Ok(Json(query_items(&state, user.id, &q).await?))
}

async fn views_impl(state: &AppState) -> ApiResult<QueryResult<BaseItemDto>> {
    let sid = server_id(state);
    let mut out = Vec::new();
    for library in state.db.list_libraries().await? {
        let count = state.db.count_library_media_items(library.id).await?;
        out.push(build_view(
            &sid,
            &library,
            i32::try_from(count).unwrap_or(i32::MAX),
        ));
    }
    let total = out.len();
    Ok(QueryResult {
        items: out,
        total_record_count: total,
        start_index: 0,
    })
}

/// `GET /UserViews`
pub async fn views(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    Ok(Json(views_impl(&state).await?))
}

/// `GET /Users/{userId}/Views`
pub async fn user_views(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(_user_id): AxumPath<String>,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    Ok(Json(views_impl(&state).await?))
}

async fn item_impl(state: &AppState, user_id: Uuid, raw_id: &str) -> ApiResult<BaseItemDto> {
    let id = parse_id(raw_id)?;
    if let Some(item) = state.db.get_media_item(id).await? {
        let mut catalog = Catalog::load(state, user_id).await?;
        return catalog.dto(&item, true, true).await;
    }
    if let Some(library) = state.db.get_library(id).await? {
        let count = state.db.count_library_media_items(library.id).await?;
        return Ok(build_view(
            &server_id(state),
            &library,
            i32::try_from(count).unwrap_or(i32::MAX),
        ));
    }
    Err(ApiError::not_found("item not found"))
}

/// `GET /Items/{id}`
pub async fn item(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<BaseItemDto>> {
    Ok(Json(item_impl(&state, user.id, &id).await?))
}

/// `GET /Users/{userId}/Items/{id}`
pub async fn user_item(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath((_user_id, id)): AxumPath<(String, String)>,
) -> ApiResult<Json<BaseItemDto>> {
    Ok(Json(item_impl(&state, user.id, &id).await?))
}

async fn resume_impl(
    state: &AppState,
    user_id: Uuid,
    q: &JfQuery,
) -> ApiResult<QueryResult<BaseItemDto>> {
    let mut catalog = Catalog::load(state, user_id).await?;
    let kinds = requested_kinds(q).unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Episode]);
    let mut items = Vec::new();
    for progress in state.db.list_continue_watching(user_id, 100).await? {
        if let Some(item) = state.db.get_media_item(progress.media_item_id).await?
            && kinds.contains(&item.kind)
        {
            items.push(item);
        }
    }
    let page = paginate(items, q);
    let dtos = catalog.dtos(&page.items, q.wants_media_sources()).await?;
    Ok(QueryResult {
        items: dtos,
        total_record_count: page.total_record_count,
        start_index: page.start_index,
    })
}

/// `GET /UserItems/Resume`
pub async fn resume(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    Query(params): Params,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    let q = JfQuery::from_pairs(params);
    Ok(Json(resume_impl(&state, user.id, &q).await?))
}

/// `GET /Users/{userId}/Items/Resume`
pub async fn user_resume(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(_user_id): AxumPath<String>,
    Query(params): Params,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    let q = JfQuery::from_pairs(params);
    Ok(Json(resume_impl(&state, user.id, &q).await?))
}

async fn latest_impl(state: &AppState, user_id: Uuid, q: &JfQuery) -> ApiResult<Vec<BaseItemDto>> {
    let mut catalog = Catalog::load(state, user_id).await?;
    let library = match q.get("parentid") {
        Some(raw) => Some(parse_id(raw)?),
        None => None,
    };
    let kinds = requested_kinds(q).unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Series]);
    let mut items = state.db.list_media_items_of_kinds(library, &kinds).await?;
    if q.bool("isplayed") == Some(false) {
        items.retain(|i| !catalog.is_played(i.id));
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.added_at));
    items.truncate(q.usize("limit").unwrap_or(20).min(100));
    catalog.dtos(&items, q.wants_media_sources()).await
}

/// `GET /Items/Latest` — a plain array, not a `QueryResult`.
pub async fn latest(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    Query(params): Params,
) -> ApiResult<Json<Vec<BaseItemDto>>> {
    let q = JfQuery::from_pairs(params);
    Ok(Json(latest_impl(&state, user.id, &q).await?))
}

/// `GET /Users/{userId}/Items/Latest`
pub async fn user_latest(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(_user_id): AxumPath<String>,
    Query(params): Params,
) -> ApiResult<Json<Vec<BaseItemDto>>> {
    let q = JfQuery::from_pairs(params);
    Ok(Json(latest_impl(&state, user.id, &q).await?))
}

/// `GET /Shows/NextUp` — for each started series, the episode after the last one played.
pub async fn next_up(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    Query(params): Params,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    let q = JfQuery::from_pairs(params);
    let mut catalog = Catalog::load(&state, user.id).await?;
    let only_series = match q.get("seriesid") {
        Some(raw) => Some(parse_id(raw)?),
        None => None,
    };
    let series: Vec<MediaItem> = catalog
        .tv()
        .await?
        .values()
        .filter(|i| i.kind == MediaKind::Series && only_series.is_none_or(|s| s == i.id))
        .cloned()
        .collect();

    let mut picks = Vec::new();
    for show in series {
        let episodes = catalog.episodes_under(show.id).await?;
        let regular: Vec<&MediaItem> = episodes
            .iter()
            .filter(|e| e.season_number != Some(0))
            .collect();
        let last_played = regular
            .iter()
            .enumerate()
            .filter_map(|(idx, e)| {
                catalog
                    .progress
                    .get(&e.id)
                    .filter(|p| p.completed)
                    .map(|p| (idx, p.last_watched_at))
            })
            .max_by_key(|(_, at)| *at);
        let Some((idx, at)) = last_played else {
            continue;
        };
        if let Some(next) = regular[idx + 1..].iter().find(|e| !catalog.is_played(e.id)) {
            picks.push(((*next).clone(), at));
        }
    }
    picks.sort_by_key(|a| std::cmp::Reverse(a.1));
    let items: Vec<MediaItem> = picks.into_iter().map(|(i, _)| i).collect();
    let page = paginate(items, &q);
    let dtos = catalog.dtos(&page.items, q.wants_media_sources()).await?;
    Ok(Json(QueryResult {
        items: dtos,
        total_record_count: page.total_record_count,
        start_index: page.start_index,
    }))
}

/// `GET /Shows/{id}/Seasons`
pub async fn seasons(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    let series_id = parse_id(&id)?;
    let mut catalog = Catalog::load(&state, user.id).await?;
    let seasons: Vec<MediaItem> = catalog
        .children(series_id)
        .await?
        .into_iter()
        .filter(|i| i.kind == MediaKind::Season)
        .collect();
    let total = seasons.len();
    let dtos = catalog.dtos(&seasons, false).await?;
    Ok(Json(QueryResult {
        items: dtos,
        total_record_count: total,
        start_index: 0,
    }))
}

/// `GET /Shows/{id}/Episodes?SeasonId=…|Season=N`
pub async fn episodes(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
    Query(params): Params,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    let q = JfQuery::from_pairs(params);
    let series_id = parse_id(&id)?;
    let mut catalog = Catalog::load(&state, user.id).await?;
    let mut episodes = match q.get("seasonid") {
        Some(raw) => catalog.episodes_under(parse_id(raw)?).await?,
        None => catalog.episodes_under(series_id).await?,
    };
    if let Some(season) = q.get("season").and_then(|s| s.parse::<i32>().ok()) {
        episodes.retain(|e| e.season_number == Some(season));
    }
    if q.bool("isplayed") == Some(false) {
        episodes.retain(|e| !catalog.is_played(e.id));
    }
    if let Some(start) = q
        .get("startitemid")
        .and_then(|raw| Uuid::parse_str(raw).ok())
        && let Some(pos) = episodes.iter().position(|e| e.id == start)
    {
        episodes.drain(..pos);
    }
    let page = paginate(episodes, &q);
    let dtos = catalog.dtos(&page.items, q.wants_media_sources()).await?;
    Ok(Json(QueryResult {
        items: dtos,
        total_record_count: page.total_record_count,
        start_index: page.start_index,
    }))
}

/// `GET /Items/{id}/Similar`, `/Intros` — not supported yet, empty result.
pub async fn empty_result() -> Json<QueryResult<BaseItemDto>> {
    Json(QueryResult {
        items: Vec::new(),
        total_record_count: 0,
        start_index: 0,
    })
}

/// `GET /Items/{id}/SpecialFeatures`, `/LocalTrailers` — empty list.
pub async fn empty_list() -> Json<Vec<BaseItemDto>> {
    Json(Vec::new())
}

/// Persisted artwork path of `item` for a Jellyfin image type.
fn image_path(item: &MediaItem, image_type: &str) -> Option<String> {
    let raw = match image_type {
        "primary" => item.poster_path.as_deref(),
        "backdrop" | "thumb" | "art" | "banner" => item.backdrop_path.as_deref(),
        "logo" => item.logo_path.as_deref(),
        _ => None,
    };
    artwork_filename(raw)
}

async fn image_impl(state: &AppState, id: &str, image_type: &str) -> ApiResult<Response> {
    let image_type = image_type.to_ascii_lowercase();
    let mut current = state.db.get_media_item(parse_id(id)?).await?;
    let mut filename = None;
    // Fall back to the season / series art when an item has none of its own.
    while let Some(item) = current {
        if let Some(found) = image_path(&item, &image_type) {
            filename = Some(found);
            break;
        }
        current = match item.parent_id {
            Some(parent) => state.db.get_media_item(parent).await?,
            None => None,
        };
    }
    let filename = filename.ok_or_else(|| ApiError::not_found("image not found"))?;
    if !crate::metadata::is_valid_artwork_filename(&filename) {
        return Err(ApiError::not_found("image not found"));
    }

    let bytes = match tokio::fs::read(state.artwork_dir().join(&filename)).await {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError::not_found("image not found"));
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
        HeaderValue::from_static("public, max-age=31536000"),
    );
    if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
        headers.insert(header::CONTENT_LENGTH, v);
    }
    Ok(response)
}

/// `GET /Items/{id}/Images/{type}` — Primary, Backdrop, Logo (Thumb falls back to Backdrop).
pub async fn image(
    State(state): State<AppState>,
    AxumPath((id, image_type)): AxumPath<(String, String)>,
) -> ApiResult<Response> {
    image_impl(&state, &id, &image_type).await
}

/// `GET /Items/{id}/Images/{type}/{index}` — Caramel keeps a single image per type.
pub async fn image_indexed(
    State(state): State<AppState>,
    AxumPath((id, image_type, index)): AxumPath<(String, String, u32)>,
) -> ApiResult<Response> {
    if index > 0 {
        return Err(ApiError::not_found("image not found"));
    }
    image_impl(&state, &id, &image_type).await
}
