//! Jellyfin library browsing: views, item queries, resume, latest, next up, shows and images.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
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
pub(crate) const MAX_LIMIT: usize = 2_000;

/// Case-insensitive view over the query string (`ParentId`, `parentId`, …).
#[derive(Debug, Default)]
pub struct JfQuery(HashMap<String, String>);

impl JfQuery {
    pub(crate) fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        Self(
            pairs
                .into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect(),
        )
    }

    /// The same query with one parameter removed.
    fn without(&self, key: &str) -> Self {
        let mut pairs = self.0.clone();
        pairs.remove(key);
        Self(pairs)
    }

    pub(crate) fn get(&self, key: &str) -> Option<&str> {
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

pub(crate) type Params = Query<Vec<(String, String)>>;

/// Item kinds requested by `IncludeItemTypes` / `MediaTypes` (only the ones Caramel has).
pub(crate) fn requested_kinds(q: &JfQuery) -> Option<Vec<MediaKind>> {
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

/// Series, seasons and episodes of every library, indexed by id and by parent. Shared by
/// the requests that come while the database does not change (see `catalog_cache`).
pub struct Tv {
    items: HashMap<Uuid, MediaItem>,
    /// Children ids of each parent, in viewing order (season / episode number).
    children: HashMap<Uuid, Vec<Uuid>>,
}

impl crate::heap_size::HeapSize for Tv {
    fn heap_size(&self) -> usize {
        self.items.heap_size() + self.children.heap_size()
    }
}

impl Tv {
    fn new(list: Vec<MediaItem>) -> Self {
        let items: HashMap<Uuid, MediaItem> = list.into_iter().map(|i| (i.id, i)).collect();
        let mut children: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for item in items.values() {
            if let Some(parent) = item.parent_id {
                children.entry(parent).or_default().push(item.id);
            }
        }
        for ids in children.values_mut() {
            ids.sort_by(|a, b| episode_order(&items[a], &items[b]));
        }
        Self { items, children }
    }

    fn children(&self, parent: Uuid) -> &[Uuid] {
        self.children.get(&parent).map_or(&[], Vec::as_slice)
    }

    /// Episode ids below a series or a season, in viewing order. Episodes may hang
    /// directly off a series or off one of its seasons.
    fn episode_ids_under(&self, root: Uuid) -> Vec<Uuid> {
        let mut out = Vec::new();
        for id in self.children(root) {
            match self.items[id].kind {
                MediaKind::Episode => out.push(*id),
                MediaKind::Season => out.extend(
                    self.children(*id)
                        .iter()
                        .filter(|e| self.items[*e].kind == MediaKind::Episode),
                ),
                _ => {}
            }
        }
        out.sort_by(|a, b| episode_order(&self.items[a], &self.items[b]));
        out
    }
}

/// Per-request snapshot of the catalog and the user's progress, loaded on demand.
struct Catalog<'s> {
    state: &'s AppState,
    server_id: String,
    progress: ProgressMap,
    show_night_mode_tracks: bool,
    /// Catalog change counter, read before anything else: what makes the catalog-wide
    /// parts below reusable from one request to the next.
    version: i64,
    /// TV hierarchy, taken once per request when needed.
    tv: Option<Arc<Tv>>,
    /// Genres of every movie and series, taken once per request when needed.
    genres: Option<Arc<HashMap<Uuid, Vec<String>>>>,
}

/// Every movie and series, A to Z, shared by the requests that come while the catalog
/// does not change. `version` is the catalog change counter read before anything else.
pub(crate) async fn shared_titles(
    state: &AppState,
    version: i64,
) -> ApiResult<Arc<Vec<MediaItem>>> {
    state
        .catalog_cache
        .jellyfin_titles
        .get_or_load((), version, || async {
            Ok::<_, ApiError>(
                state
                    .db
                    .list_media_items_of_kinds(None, &[MediaKind::Movie, MediaKind::Series])
                    .await?,
            )
        })
        .await
}

/// Genres of every movie and series, shared the same way as [`shared_titles`].
pub(crate) async fn shared_genres(
    state: &AppState,
    version: i64,
) -> ApiResult<Arc<HashMap<Uuid, Vec<String>>>> {
    state
        .catalog_cache
        .jellyfin_genres
        .get_or_load((), version, || async {
            Ok::<_, ApiError>(state.db.list_all_media_genres().await?)
        })
        .await
}

impl<'s> Catalog<'s> {
    async fn load(state: &'s AppState, user_id: Uuid) -> ApiResult<Self> {
        let version = state.db.change_counters().await?.catalog;
        let progress = state
            .db
            .list_user_watch_progress(user_id)
            .await?
            .into_iter()
            .map(|p| (p.media_item_id, p))
            .collect();
        let show_night_mode_tracks = state
            .db
            .get_user_by_id(user_id)
            .await?
            .is_none_or(|u| u.show_night_mode_tracks);
        Ok(Self {
            state,
            server_id: server_id(state),
            progress,
            show_night_mode_tracks,
            version,
            tv: None,
            genres: None,
        })
    }

    async fn ensure_genres(&mut self) -> ApiResult<&HashMap<Uuid, Vec<String>>> {
        if self.genres.is_none() {
            self.genres = Some(shared_genres(self.state, self.version).await?);
        }
        Ok(self.genres.as_deref().expect("loaded above"))
    }

    /// Keep the items that have one of the genres named in `Genres` (names separated by
    /// `|`) or in `GenreIds` (ids of `/Genres` items), as Jellyfin does.
    async fn retain_genres(&mut self, items: &mut Vec<MediaItem>, q: &JfQuery) -> ApiResult<()> {
        let names: Vec<String> = q
            .get("genres")
            .map(|raw| {
                raw.split('|')
                    .map(|g| g.trim().to_lowercase())
                    .filter(|g| !g.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let ids: Vec<String> = q
            .get("genreids")
            .map(|raw| {
                raw.split([',', '|'])
                    .map(|id| id.trim().replace('-', "").to_lowercase())
                    .filter(|id| !id.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if names.is_empty() && ids.is_empty() {
            // No genre asked for (`Genres=|` included): no filter, as in Jellyfin.
            return Ok(());
        }
        let genres = self.ensure_genres().await?;
        items.retain(|item| {
            genres.get(&item.id).is_some_and(|own| {
                own.iter().any(|g| {
                    names.contains(&g.to_lowercase()) || ids.contains(&super::extras::genre_id(g))
                })
            })
        });
        Ok(())
    }

    /// Keep the items with an audio (`AudioLanguages`) or subtitle (`SubtitleLanguages`)
    /// track in one of the languages asked for (comma-separated codes, compared as stored
    /// in the files, as Jellyfin 12.4 does: `fre` does not match `fra`). A series or a
    /// season matches when one of its episodes does.
    async fn retain_languages(&mut self, items: &mut Vec<MediaItem>, q: &JfQuery) -> ApiResult<()> {
        for (key, kind) in [
            ("audiolanguages", "audio"),
            ("subtitlelanguages", "subtitle"),
        ] {
            let wanted: Vec<String> = q
                .get(key)
                .map(|raw| {
                    raw.split(',')
                        .map(|c| c.trim().to_lowercase())
                        .filter(|c| !c.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            if wanted.is_empty() {
                continue;
            }
            let by_item = self.state.db.list_item_track_languages(kind).await?;
            let matches = |id: &Uuid| {
                by_item
                    .get(id)
                    .is_some_and(|langs| langs.iter().any(|l| wanted.contains(l)))
            };
            if items
                .iter()
                .any(|i| matches!(i.kind, MediaKind::Series | MediaKind::Season))
            {
                self.ensure_tv().await?;
            }
            let tv = self.tv.as_deref();
            items.retain(|item| match item.kind {
                MediaKind::Movie | MediaKind::Episode => matches(&item.id),
                MediaKind::Series | MediaKind::Season => {
                    tv.is_some_and(|tv| tv.episode_ids_under(item.id).iter().any(&matches))
                }
            });
        }
        Ok(())
    }

    async fn ensure_tv(&mut self) -> ApiResult<&Tv> {
        if self.tv.is_none() {
            let db = &self.state.db;
            let tv = self
                .state
                .catalog_cache
                .jellyfin_tv
                .get_or_load((), self.version, || async {
                    let items = db
                        .list_media_items_of_kinds(
                            None,
                            &[MediaKind::Series, MediaKind::Season, MediaKind::Episode],
                        )
                        .await?;
                    Ok::<_, ApiError>(Tv::new(items))
                })
                .await?;
            self.tv = Some(tv);
        }
        Ok(self.tv.as_deref().expect("loaded above"))
    }

    /// Movies and series of one library (or of all), A to Z. Taken from one list shared by
    /// the requests that come while the catalog does not change, instead of reading every
    /// row again for each page of twenty.
    async fn titles(
        &mut self,
        library: Option<Uuid>,
        kinds: &[MediaKind],
    ) -> ApiResult<Vec<MediaItem>> {
        let db = &self.state.db;
        if kinds
            .iter()
            .any(|k| !matches!(k, MediaKind::Movie | MediaKind::Series))
        {
            return Ok(db.list_media_items_of_kinds(library, kinds).await?);
        }
        let all = shared_titles(self.state, self.version).await?;
        Ok(all
            .iter()
            .filter(|i| library.is_none_or(|l| i.library_id == l) && kinds.contains(&i.kind))
            .cloned()
            .collect())
    }

    /// Direct children of `parent_id`, sorted by season / episode number.
    async fn children(&mut self, parent_id: Uuid) -> ApiResult<Vec<MediaItem>> {
        let tv = self.ensure_tv().await?;
        Ok(tv
            .children(parent_id)
            .iter()
            .map(|id| tv.items[id].clone())
            .collect())
    }

    /// Episodes below a series or a season, in viewing order.
    async fn episodes_under(&mut self, root: Uuid) -> ApiResult<Vec<MediaItem>> {
        let tv = self.ensure_tv().await?;
        Ok(tv
            .episode_ids_under(root)
            .iter()
            .map(|id| tv.items[id].clone())
            .collect())
    }

    /// Ids of every season and episode below a series or season.
    async fn ids_below(&mut self, root: Uuid) -> ApiResult<std::collections::HashSet<Uuid>> {
        let tv = self.ensure_tv().await?;
        let mut out: std::collections::HashSet<Uuid> =
            tv.episode_ids_under(root).into_iter().collect();
        out.extend(tv.children(root).iter().copied());
        Ok(out)
    }

    fn is_played(&self, id: Uuid) -> bool {
        self.progress.get(&id).is_some_and(|p| p.completed)
    }

    /// Unplayed and total episode counts below a series or season (TV must be loaded).
    fn episode_counts(&self, root: Uuid) -> (usize, usize) {
        let Some(tv) = self.tv.as_deref() else {
            return (0, 0);
        };
        let episodes = tv.episode_ids_under(root);
        let unplayed = episodes.iter().filter(|id| !self.is_played(**id)).count();
        (unplayed, episodes.len())
    }

    /// Played state as clients see it: stored for movies and episodes, derived from the
    /// episodes for series and seasons (all played, and at least one).
    async fn is_item_played(&mut self, item: &MediaItem) -> ApiResult<bool> {
        match item.kind {
            MediaKind::Movie | MediaKind::Episode => Ok(self.is_played(item.id)),
            MediaKind::Series | MediaKind::Season => {
                self.ensure_tv().await?;
                let (unplayed, total) = self.episode_counts(item.id);
                Ok(total > 0 && unplayed == 0)
            }
        }
    }

    /// Keep only items whose played state matches `played`.
    async fn retain_played(&mut self, items: &mut Vec<MediaItem>, played: bool) -> ApiResult<()> {
        let mut keep = Vec::with_capacity(items.len());
        for item in items.drain(..) {
            if self.is_item_played(&item).await? == played {
                keep.push(item);
            }
        }
        *items = keep;
        Ok(())
    }

    /// Build the Jellyfin DTO for `item`, with series/season context and user data.
    async fn dto_with_media(
        &mut self,
        item: &MediaItem,
        detail: bool,
        media: Option<(&[MediaFile], &[MediaTrack])>,
    ) -> ApiResult<BaseItemDto> {
        let mut season = None;
        let mut series = None;
        let mut child_count = None;
        let mut unplayed_count = None;
        let mut episode_count = None;
        if item.kind != MediaKind::Movie {
            let tv = self.ensure_tv().await?;
            match item.kind {
                MediaKind::Episode => {
                    season = item.parent_id.and_then(|id| tv.items.get(&id)).cloned();
                    // An episode may sit directly under its series.
                    let series_id = match &season {
                        Some(s) if s.kind == MediaKind::Season => s.parent_id,
                        Some(s) => {
                            let id = s.id;
                            season = None;
                            Some(id)
                        }
                        None => None,
                    };
                    series = series_id.and_then(|id| tv.items.get(&id)).cloned();
                }
                MediaKind::Season => {
                    series = item.parent_id.and_then(|id| tv.items.get(&id)).cloned();
                }
                _ => {}
            }
            if matches!(item.kind, MediaKind::Series | MediaKind::Season) {
                let children = tv.children(item.id).len();
                child_count = Some(i32::try_from(children).unwrap_or(i32::MAX));
                let (unplayed, total) = self.episode_counts(item.id);
                unplayed_count = Some(i32::try_from(unplayed).unwrap_or(i32::MAX));
                episode_count = Some(i32::try_from(total).unwrap_or(i32::MAX));
            }
        }

        // Cast only on item details: in lists it would cost one query per item.
        let credits: Vec<PersonCredit> = if detail {
            self.state.db.list_media_credits(item.id).await?
        } else {
            Vec::new()
        };

        let genres: Vec<String> = if matches!(item.kind, MediaKind::Movie | MediaKind::Series) {
            self.ensure_genres()
                .await?
                .get(&item.id)
                .cloned()
                .unwrap_or_default()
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
            episode_count,
            media,
            credits: detail.then_some(&credits[..]),
            genres: &genres,
            show_night_mode_tracks: self.show_night_mode_tracks,
            blur_hashes: Some(self.state.blur_hashes.as_ref()),
        }))
    }

    async fn dtos(&mut self, items: &[MediaItem], sources: bool) -> ApiResult<Vec<BaseItemDto>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let (files_by_item, tracks_by_file) = if sources {
            let playable_ids: Vec<Uuid> = items
                .iter()
                .filter(|item| matches!(item.kind, MediaKind::Movie | MediaKind::Episode))
                .map(|item| item.id)
                .collect();
            let files_by_item = self
                .state
                .db
                .list_media_files_for_items(&playable_ids)
                .await?;
            let file_ids: Vec<Uuid> = files_by_item
                .values()
                .flat_map(|files| files.iter().map(|f| f.id))
                .collect();
            let tracks_by_file = self.state.db.list_media_tracks_for_files(&file_ids).await?;
            (files_by_item, tracks_by_file)
        } else {
            (HashMap::new(), HashMap::new())
        };

        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let playable = matches!(item.kind, MediaKind::Movie | MediaKind::Episode);
            if sources && playable {
                let files = files_by_item.get(&item.id).map_or(&[][..], Vec::as_slice);
                let mut tracks = Vec::new();
                for file in files {
                    if let Some(file_tracks) = tracks_by_file.get(&file.id) {
                        tracks.extend(file_tracks.iter().cloned());
                    }
                }
                out.push(
                    self.dto_with_media(item, false, Some((files, &tracks)))
                        .await?,
                );
            } else {
                out.push(self.dto_with_media(item, false, None).await?);
            }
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
    (a.season_number, a.episode_number, &a.sort_title, a.id).cmp(&(
        b.season_number,
        b.episode_number,
        &b.sort_title,
        b.id,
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
        "productionyear" => items.sort_by_key(|a| a.year),
        "premieredate" => items.sort_by_cached_key(super::dto::premiere_date),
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

/// Filters Caramel cannot honour (favorites, people, studios…) yield an empty result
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
    // The root folder of `/Items/Root` is the parent of the libraries: asking for its
    // children is the same as asking without a parent.
    let below_root;
    let q = if q.get("parentid").is_some_and(super::extras::is_root_id) {
        below_root = q.without("parentid");
        &below_root
    } else {
        q
    };
    let mut catalog = Catalog::load(state, user_id).await?;
    if has_unsupported_filter(q) {
        return Ok(paginate(Vec::new(), q));
    }
    let kinds = requested_kinds(q);
    let recursive = q.bool("recursive").unwrap_or(false);
    // Like Jellyfin, `/Items` without a parent lists the top of the tree: the libraries.
    // Jellyfin 10.11.11 ignores type filters and paging there, so does Caramel.
    if !recursive
        && ["ids", "searchterm", "parentid"]
            .iter()
            .all(|k| q.get(k).is_none())
    {
        return views_impl(state).await;
    }

    // Collection-type views first: an id that is a library returns its view.
    let mut items: Vec<MediaItem> = if let Some(ids) = q.get("ids") {
        // One query for the whole list, kept in the order asked.
        let wanted: Vec<Uuid> = ids
            .split(',')
            .filter_map(|raw| Uuid::parse_str(raw.trim()).ok())
            .collect();
        let found = state.db.get_media_items(&wanted).await?;
        wanted
            .iter()
            .filter_map(|id| found.get(id).cloned())
            .collect()
    } else if let Some(term) = q.get("searchterm") {
        let wanted = kinds
            .clone()
            .unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Series, MediaKind::Episode]);
        // Search inside the requested library or item; global search without a parent.
        let (library, scope_item) = match q.get("parentid") {
            Some(raw) => {
                let id = parse_id(raw)?;
                match state.db.get_library(id).await? {
                    Some(library) => (Some(library.id), None),
                    None => match state.db.get_media_item(id).await? {
                        Some(parent) => (Some(parent.library_id), Some(parent.id)),
                        None => return Ok(paginate(Vec::new(), q)),
                    },
                }
            }
            None => (None, None),
        };
        // Every match, so the filters, the sort and the page below see them all and
        // `TotalRecordCount` is exact (the other branches load whole lists too).
        let found = state
            .db
            .search_media_fts_filtered(term, &wanted, library, 0, None)
            .await?;
        match scope_item {
            // Under a series or season: keep only its seasons and episodes.
            Some(root) => {
                let below = catalog.ids_below(root).await?;
                found
                    .into_iter()
                    .filter(|item| below.contains(&item.id))
                    .collect()
            }
            None => found,
        }
    } else if let Some(parent) = q.get("parentid") {
        let parent_id = parse_id(parent)?;
        if state.db.get_library(parent_id).await?.is_some() {
            let wanted = kinds
                .clone()
                .unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Series]);
            catalog.titles(Some(parent_id), &wanted).await?
        } else if state.db.get_media_item(parent_id).await?.is_none() {
            // Jellyfin refuses a parent it does not know (checked on 10.11.11).
            return Err(ApiError::bad_request("unknown ParentId"));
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
        catalog.titles(None, &wanted).await?
    };

    if let Some(kinds) = &kinds {
        items.retain(|i| kinds.contains(&i.kind));
    }

    if let Some(raw_years) = q.get("years") {
        let years: Vec<i32> = raw_years
            .split(',')
            .filter_map(|s| s.trim().parse::<i32>().ok())
            .collect();
        if !years.is_empty() {
            items.retain(|i| i.year.is_some_and(|y| years.contains(&y)));
        }
    }

    catalog.retain_genres(&mut items, q).await?;
    catalog.retain_languages(&mut items, q).await?;

    if let Some(prefix) = q.get("namestartswith").filter(|s| !s.is_empty()) {
        let prefix = prefix.to_lowercase();
        items.retain(|i| {
            i.sort_title.to_lowercase().starts_with(&prefix)
                || i.title.to_lowercase().starts_with(&prefix)
        });
    }

    if let Some(floor) = q.get("namestartswithorgreater").filter(|s| !s.is_empty()) {
        let floor = floor.to_lowercase();
        items.retain(|i| i.sort_title.to_lowercase() >= floor);
    }

    if let Some(raw_exclude) = q.get("excludeitemids") {
        let excluded: std::collections::HashSet<Uuid> = raw_exclude
            .split(',')
            .filter_map(|s| Uuid::parse_str(s.trim()).ok())
            .collect();
        if !excluded.is_empty() {
            items.retain(|i| !excluded.contains(&i.id));
        }
    }

    let filters = q.list("filters");
    let only_played = filters.iter().any(|f| f == "isplayed") || q.bool("isplayed") == Some(true);
    let only_unplayed =
        filters.iter().any(|f| f == "isunplayed") || q.bool("isplayed") == Some(false);
    if only_played && only_unplayed {
        items.clear();
    } else if only_played || only_unplayed {
        catalog.retain_played(&mut items, only_played).await?;
    }
    if filters.iter().any(|f| f == "isresumable") {
        items.retain(|i| {
            catalog
                .progress
                .get(&i.id)
                .is_some_and(|p| !p.completed && p.position_seconds > 0)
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
    let libraries = state.db.list_libraries().await?;
    let counts = state.db.count_top_level_media_by_library().await?;
    let out: Vec<BaseItemDto> = libraries
        .iter()
        .map(|library| {
            let count = counts.get(&library.id).copied().unwrap_or(0);
            build_view(&sid, library, i32::try_from(count).unwrap_or(i32::MAX))
        })
        .collect();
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

/// `GET /Library/VirtualFolders` — the libraries with their folders on disk (admins only).
pub async fn virtual_folders(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
) -> ApiResult<Json<Vec<serde_json::Value>>> {
    if user.role != caramel_core::UserRole::Admin {
        return Err(ApiError::forbidden("administrator access required"));
    }
    let folders = state
        .db
        .list_libraries()
        .await?
        .into_iter()
        .map(|library| {
            let view = build_view("", &library, 0);
            serde_json::json!({
                "Name": library.name,
                "Locations": [library.root_path],
                "CollectionType": view.collection_type,
                "ItemId": view.id,
                "RefreshStatus": "Idle",
            })
        })
        .collect();
    Ok(Json(folders))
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
        let playable = matches!(item.kind, MediaKind::Movie | MediaKind::Episode);
        let loaded = if playable {
            Some(load_media(state, item.id).await?)
        } else {
            None
        };
        let media = loaded.as_ref().map(|(f, t)| (&f[..], &t[..]));
        let mut dto = catalog.dto_with_media(&item, true, media).await?;
        if let Some(path) = dto.path.as_deref().filter(|_| playable) {
            state.prewake.trigger(path);
        }
        if let Some((files, tracks)) = media {
            super::trickplay::fill_details(state, files, tracks, &mut dto).await;
        }
        return Ok(dto);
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

/// One item, or the root folder when the id is the one `/Items/Root` hands out.
async fn item_or_root(state: &AppState, user_id: Uuid, raw_id: &str) -> ApiResult<Response> {
    if super::extras::is_root_id(raw_id) {
        return Ok(Json(super::extras::root_folder_item(state).await?).into_response());
    }
    Ok(Json(item_impl(state, user_id, raw_id).await?).into_response())
}

/// `GET /Items/{id}`
pub async fn item(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Response> {
    item_or_root(&state, user.id, &id).await
}

/// `GET /Users/{userId}/Items/{id}`
pub async fn user_item(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath((_user_id, id)): AxumPath<(String, String)>,
) -> ApiResult<Response> {
    item_or_root(&state, user.id, &id).await
}

async fn resume_impl(
    state: &AppState,
    user_id: Uuid,
    q: &JfQuery,
) -> ApiResult<QueryResult<BaseItemDto>> {
    let mut catalog = Catalog::load(state, user_id).await?;
    let kinds = requested_kinds(q).unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Episode]);
    let mut items = Vec::new();
    let watching = state.db.list_continue_watching(user_id, 100).await?;
    let watching_ids: Vec<Uuid> = watching.iter().map(|p| p.media_item_id).collect();
    let mut watching_items = state.db.get_media_items(&watching_ids).await?;
    for progress in watching {
        if let Some(item) = watching_items.remove(&progress.media_item_id)
            && kinds.contains(&item.kind)
        {
            // Describe the item with the same progress row that selected it.
            catalog.progress.insert(item.id, progress);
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
    let mut items = catalog.titles(library, &kinds).await?;
    if let Some(played) = q.bool("isplayed") {
        catalog.retain_played(&mut items, played).await?;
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
    catalog.ensure_tv().await?;
    let tv = Arc::clone(catalog.tv.as_ref().expect("loaded above"));
    let mut picks = Vec::new();
    for show in tv
        .items
        .values()
        .filter(|i| i.kind == MediaKind::Series && only_series.is_none_or(|s| s == i.id))
    {
        let regular: Vec<Uuid> = tv
            .episode_ids_under(show.id)
            .into_iter()
            .filter(|id| tv.items[id].season_number != Some(0))
            .collect();
        let last_played = regular
            .iter()
            .enumerate()
            .filter_map(|(idx, id)| {
                catalog
                    .progress
                    .get(id)
                    .filter(|p| p.completed)
                    .map(|p| (p.last_watched_at, idx))
            })
            .max();
        let Some((at, idx)) = last_played else {
            // Nothing watched yet: Jellyfin offers the first episode, but only when
            // asked about this very series.
            if only_series.is_some()
                && let Some(first) = regular.iter().find(|id| !catalog.is_played(**id))
            {
                picks.push((
                    tv.items[first].clone(),
                    chrono::DateTime::<chrono::Utc>::MIN_UTC,
                ));
            }
            continue;
        };
        if let Some(next) = regular[idx + 1..]
            .iter()
            .find(|id| !catalog.is_played(**id))
        {
            picks.push((tv.items[next].clone(), at));
        }
    }
    picks.sort_by_key(|(item, at)| (std::cmp::Reverse(*at), item.id));
    let items: Vec<MediaItem> = picks.into_iter().map(|(i, _)| i).collect();
    let page = paginate(items, &q);
    let dtos = catalog.dtos(&page.items, q.wants_media_sources()).await?;
    Ok(Json(QueryResult {
        items: dtos,
        total_record_count: page.total_record_count,
        start_index: page.start_index,
    }))
}

/// Id of an existing item, for `/Shows/{id}/…`: `404` when it is unknown, like Jellyfin.
async fn require_series(state: &AppState, raw_id: &str) -> ApiResult<Uuid> {
    let id = parse_id(raw_id)?;
    if state.db.get_media_item(id).await?.is_none() {
        return Err(ApiError::not_found("series not found"));
    }
    Ok(id)
}

/// `GET /Shows/{id}/Seasons`
pub async fn seasons(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<QueryResult<BaseItemDto>>> {
    let series_id = require_series(&state, &id).await?;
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
    let series_id = require_series(&state, &id).await?;
    let mut catalog = Catalog::load(&state, user.id).await?;
    let mut episodes = match q.get("seasonid") {
        Some(raw) => catalog.episodes_under(parse_id(raw)?).await?,
        None => catalog.episodes_under(series_id).await?,
    };
    if let Some(season) = q.get("season").and_then(|s| s.parse::<i32>().ok()) {
        episodes.retain(|e| e.season_number == Some(season));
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
        // Episodes keep their still in `backdrop_path`: like in Jellyfin, it is their Primary
        // (and Thumb) image, while their backdrop stays the series one (found via the parents).
        "primary" | "thumb" if item.kind == MediaKind::Episode => item
            .poster_path
            .as_deref()
            .or(item.backdrop_path.as_deref()),
        "backdrop" | "art" | "banner" if item.kind == MediaKind::Episode => None,
        "primary" => item.poster_path.as_deref(),
        "backdrop" | "thumb" | "art" | "banner" => item.backdrop_path.as_deref(),
        "logo" => item.logo_path.as_deref(),
        _ => None,
    };
    artwork_filename(raw)
}

async fn image_impl(
    state: &AppState,
    id: &str,
    image_type: &str,
    requested_tag: Option<&str>,
    if_none_match: Option<&str>,
) -> ApiResult<Response> {
    let image_type = image_type.to_ascii_lowercase();
    let mut current = state.db.get_media_item(parse_id(id)?).await?;
    let mut filename = None;
    let mut current_tag = None;
    // Fall back to the season / series art when an item has none of its own.
    while let Some(item) = current {
        if let Some(found) = image_path(&item, &image_type) {
            current_tag = Some(format!(
                "{}-{}",
                crate::metadata::artwork_stem(&found),
                item.updated_at.timestamp_micros()
            ));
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

    // The tag names this exact image, so it doubles as a strong ETag: a client
    // without the tag in its URL can still revalidate instead of downloading again.
    let etag = current_tag.as_deref().map(|tag| format!("\"{tag}\""));
    let versioned = requested_tag.is_some() && requested_tag == current_tag.as_deref();
    let cache_control = HeaderValue::from_static(if versioned {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    });
    if let (Some(etag), Some(inm)) = (etag.as_deref(), if_none_match)
        && inm.split(',').any(|v| {
            let v = v.trim();
            v == "*" || v.trim_start_matches("W/") == etag
        })
    {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        let headers = response.headers_mut();
        if let Ok(v) = HeaderValue::from_str(etag) {
            headers.insert(header::ETAG, v);
        }
        headers.insert(header::CACHE_CONTROL, cache_control);
        return Ok(response);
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
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(crate::metadata::artwork_content_type(&filename)),
    );
    // The artwork file keeps its name when refreshed: only a URL carrying the current
    // tag is tied to this exact image and may be cached for long.
    headers.insert(header::CACHE_CONTROL, cache_control);
    if let Some(v) = etag.as_deref().and_then(|e| HeaderValue::from_str(e).ok()) {
        headers.insert(header::ETAG, v);
    }
    if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
        headers.insert(header::CONTENT_LENGTH, v);
    }
    Ok(response)
}

/// `GET /Items/{id}/Images/{type}` — Primary, Backdrop, Logo (Thumb falls back to Backdrop).
pub async fn image(
    State(state): State<AppState>,
    AxumPath((id, image_type)): AxumPath<(String, String)>,
    Query(params): Params,
    headers: axum::http::HeaderMap,
) -> ApiResult<Response> {
    let q = JfQuery::from_pairs(params);
    let inm = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok());
    image_impl(&state, &id, &image_type, q.get("tag"), inm).await
}

/// `GET /Items/{id}/Images/{type}/{index}` — Caramel keeps a single image per type.
pub async fn image_indexed(
    State(state): State<AppState>,
    AxumPath((id, image_type, index)): AxumPath<(String, String, u32)>,
    Query(params): Params,
    headers: axum::http::HeaderMap,
) -> ApiResult<Response> {
    if index > 0 {
        return Err(ApiError::not_found("image not found"));
    }
    let q = JfQuery::from_pairs(params);
    let inm = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok());
    image_impl(&state, &id, &image_type, q.get("tag"), inm).await
}
