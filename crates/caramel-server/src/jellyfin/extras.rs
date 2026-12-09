//! Jellyfin endpoints for features Caramel does not offer (Live TV, music, genres,
//! theme media, trickplay…) plus a few small ones clients call around browsing and playback.
//!
//! Every shape here was checked against a real Jellyfin server by
//! `tools/jellyfin-compat` (same status, same fields): clients get a valid, empty
//! answer instead of an error.

use std::collections::HashMap;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::{MediaItem, MediaKind, TrackKind};
use chrono::{SecondsFormat, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use super::auth::JellyfinUser;
use super::dto::{TICKS_PER_SECOND, UserItemDataDto, jf_id, jf_kind};
use super::items::{JfQuery, MAX_LIMIT, Params, requested_kinds};
use super::{parse_id, server_id};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// Largest `/Playback/BitrateTest` body, as in Jellyfin.
const MAX_BITRATE_TEST_BYTES: u64 = 100_000_000;

fn empty_query_result() -> Value {
    json!({ "Items": [], "TotalRecordCount": 0, "StartIndex": 0 })
}

/// Empty `QueryResult` for lists Caramel has nothing to put in: genres, studios, people,
/// artists, Live TV, channels, upcoming episodes, media segments, additional parts.
pub async fn empty_result(JellyfinUser(_user): JellyfinUser) -> Json<Value> {
    Json(empty_query_result())
}

/// Empty array, for `/Movies/Recommendations`, `/Items/{id}/Images`, `/Items/{id}/Ancestors`.
pub async fn empty_list(JellyfinUser(_user): JellyfinUser) -> Json<Vec<Value>> {
    Json(Vec::new())
}

/// Like [`empty_result`], but `404` when the item does not exist.
pub async fn empty_result_for_item(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    require_item(&state, &id).await?;
    Ok(Json(empty_query_result()))
}

/// `GET /MediaSegments/{itemId}` — skippable parts (Intro, Outro, Recap, Preview) as Jellyfin
/// 10.10+ clients read them to show their own "Skip" button (CAR-26). Honours
/// `includeSegmentTypes` (repeated or comma-separated).
pub async fn media_segments(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
    axum::extract::RawQuery(raw_query): axum::extract::RawQuery,
) -> ApiResult<Json<Value>> {
    let item_id = parse_id(&id)?;
    let Some(item) = state.db.get_media_item(item_id).await? else {
        require_item(&state, &id).await?;
        return Ok(Json(empty_query_result()));
    };
    let wanted: Vec<String> = raw_query
        .as_deref()
        .unwrap_or("")
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(k, _)| k.eq_ignore_ascii_case("includeSegmentTypes"))
        .flat_map(|(_, v)| {
            v.replace("%2C", ",")
                .replace("%2c", ",")
                .split(',')
                .map(|t| t.trim().to_ascii_lowercase())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
        })
        .collect();
    let segments = crate::skip_segments::segments_for_item(&state, &item).await?;
    let items: Vec<Value> = segments
        .iter()
        .filter(|s| {
            wanted.is_empty()
                || wanted
                    .iter()
                    .any(|w| w.eq_ignore_ascii_case(s.kind.jellyfin_type()))
        })
        .map(|s| {
            let mut hasher = Sha256::new();
            hasher.update(item_id.as_bytes());
            hasher.update(s.kind.as_str().as_bytes());
            let digest = hasher.finalize();
            let mut bytes = [0u8; 16];
            bytes.copy_from_slice(&digest[..16]);
            json!({
                "Id": jf_id(Uuid::from_bytes(bytes)),
                "ItemId": jf_id(item_id),
                "Type": s.kind.jellyfin_type(),
                "StartTicks": s.start_ms as i64 * (TICKS_PER_SECOND / 1000),
                "EndTicks": s.end_ms as i64 * (TICKS_PER_SECOND / 1000),
            })
        })
        .collect();
    let count = items.len();
    Ok(Json(
        json!({ "Items": items, "TotalRecordCount": count, "StartIndex": 0 }),
    ))
}

/// Like [`empty_list`], but `404` when the item does not exist.
pub async fn empty_list_for_item(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Vec<Value>>> {
    require_item(&state, &id).await?;
    Ok(Json(Vec::new()))
}

async fn require_item(state: &AppState, raw_id: &str) -> ApiResult<String> {
    let id = parse_id(raw_id)?;
    if state.db.get_media_item(id).await?.is_none() && state.db.get_library(id).await?.is_none() {
        return Err(ApiError::not_found("item not found"));
    }
    Ok(jf_id(id))
}

fn theme_result(owner: &str) -> Value {
    json!({ "OwnerId": owner, "Items": [], "TotalRecordCount": 0, "StartIndex": 0 })
}

/// `GET /Items/{id}/ThemeSongs` and `/ThemeVideos` — Caramel has no theme media.
pub async fn theme_items(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let owner = require_item(&state, &id).await?;
    Ok(Json(theme_result(&owner)))
}

/// `GET /Items/{id}/ThemeMedia`
pub async fn theme_media(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    let owner = require_item(&state, &id).await?;
    Ok(Json(json!({
        "ThemeVideosResult": theme_result(&owner),
        "ThemeSongsResult": theme_result(&owner),
        "SoundtrackSongsResult": theme_result("00000000000000000000000000000000"),
    })))
}

/// `GET /System/Endpoint`
pub async fn endpoint(JellyfinUser(_user): JellyfinUser) -> Json<Value> {
    Json(json!({ "IsLocal": false, "IsInNetwork": true }))
}

/// `GET /GetUtcTime` — used by clients to measure the clock offset.
pub async fn utc_time() -> Json<Value> {
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Micros, true);
    Json(json!({ "RequestReceptionTime": now, "ResponseTransmissionTime": now }))
}

/// Languages offered to clients for audio and subtitle preferences.
const CULTURES: [(&str, &str, &str, &[&str]); 24] = [
    ("Arabic", "ar", "ara", &["ara"]),
    ("Chinese", "zh", "zho", &["zho", "chi"]),
    ("Czech", "cs", "ces", &["ces", "cze"]),
    ("Danish", "da", "dan", &["dan"]),
    ("Dutch", "nl", "nld", &["nld", "dut"]),
    ("English", "en", "eng", &["eng"]),
    ("Finnish", "fi", "fin", &["fin"]),
    ("French", "fr", "fra", &["fra", "fre"]),
    ("German", "de", "deu", &["deu", "ger"]),
    ("Greek", "el", "ell", &["ell", "gre"]),
    ("Hebrew", "he", "heb", &["heb"]),
    ("Hindi", "hi", "hin", &["hin"]),
    ("Hungarian", "hu", "hun", &["hun"]),
    ("Italian", "it", "ita", &["ita"]),
    ("Japanese", "ja", "jpn", &["jpn"]),
    ("Korean", "ko", "kor", &["kor"]),
    ("Norwegian", "no", "nor", &["nor"]),
    ("Polish", "pl", "pol", &["pol"]),
    ("Portuguese", "pt", "por", &["por"]),
    ("Romanian", "ro", "ron", &["ron", "rum"]),
    ("Russian", "ru", "rus", &["rus"]),
    ("Spanish", "es", "spa", &["spa"]),
    ("Swedish", "sv", "swe", &["swe"]),
    ("Turkish", "tr", "tur", &["tur"]),
];

/// `GET /Localization/Cultures`
pub async fn cultures(JellyfinUser(_user): JellyfinUser) -> Json<Vec<Value>> {
    Json(
        CULTURES
            .iter()
            .map(|(name, two, three, all)| {
                json!({
                    "Name": name,
                    "DisplayName": name,
                    "TwoLetterISOLanguageName": two,
                    "ThreeLetterISOLanguageName": three,
                    "ThreeLetterISOLanguageNames": all,
                })
            })
            .collect(),
    )
}

/// `GET /Localization/Options` — interface languages of the server.
pub async fn localization_options() -> Json<Value> {
    Json(json!([{ "Name": "English", "Value": "en-US" }]))
}

/// Genres of the movies and series of a library (or of all libraries), by name.
async fn library_genres(state: &AppState, q: &JfQuery) -> ApiResult<Vec<String>> {
    let library = match q.get("parentid") {
        Some(raw) if !is_root_id(raw) => Some(parse_id(raw)?),
        _ => None,
    };
    let mut kinds = requested_kinds(q).unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Series]);
    kinds.retain(|k| matches!(k, MediaKind::Movie | MediaKind::Series));
    if kinds.is_empty() {
        return Ok(Vec::new());
    }
    // Counter first, rows after (see `catalog_cache`).
    let version = state.db.change_counters().await?.catalog;
    let titles = super::items::shared_titles(state, version).await?;
    let genres_by_item = super::items::shared_genres(state, version).await?;
    let mut names: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in titles
        .iter()
        .filter(|i| library.is_none_or(|l| i.library_id == l) && kinds.contains(&i.kind))
    {
        for genre in genres_by_item.get(&item.id).into_iter().flatten() {
            if seen.insert(genre.to_lowercase()) {
                names.push(genre.clone());
            }
        }
    }
    names.sort_by_key(|name| name.to_lowercase());
    Ok(names)
}

/// `GET /Genres` — genres of the movies and series of a library (`ParentId`,
/// `IncludeItemTypes`, `SearchTerm`, `StartIndex`, `Limit`), sorted by name.
pub async fn genres(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    Query(params): Params,
) -> ApiResult<Json<Value>> {
    let q = JfQuery::from_pairs(params);
    let mut names = library_genres(&state, &q).await?;
    if let Some(term) = q.get("searchterm").filter(|t| !t.is_empty()) {
        let term = term.to_lowercase();
        names.retain(|name| name.to_lowercase().contains(&term));
    }
    let total = names.len();
    let start = q
        .get("startindex")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(total);
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|l| *l > 0)
        .unwrap_or(total);
    let items: Vec<Value> = names
        .iter()
        .skip(start)
        .take(limit)
        .map(|name| by_name_item(&state, "Genre", name))
        .collect();
    Ok(Json(
        json!({ "Items": items, "TotalRecordCount": total, "StartIndex": start }),
    ))
}

/// `GET /Items/Filters` — values the items of a library can be filtered by. Caramel has
/// no tags or ratings; the genres and the years are real.
pub async fn filters_legacy(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    Query(params): Params,
) -> ApiResult<Json<Value>> {
    let q = JfQuery::from_pairs(params);
    let library = match q.get("parentid") {
        Some(raw) => Some(parse_id(raw)?),
        None => None,
    };
    let kinds = requested_kinds(&q).unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Series]);
    let years = state.db.list_distinct_years(library, &kinds).await?;
    let genres = library_genres(&state, &q).await?;
    Ok(Json(
        json!({ "Genres": genres, "Tags": [], "OfficialRatings": [], "Years": years }),
    ))
}

/// `GET /Items/Filters2`
pub async fn filters(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    Query(params): Params,
) -> ApiResult<Json<Value>> {
    let q = JfQuery::from_pairs(params);
    let genres: Vec<Value> = library_genres(&state, &q)
        .await?
        .iter()
        .map(|name| json!({ "Name": name, "Id": genre_id(name) }))
        .collect();
    let audio = library_languages(&state, &q, TrackKind::Audio).await?;
    let subtitles = library_languages(&state, &q, TrackKind::Subtitle).await?;
    Ok(Json(json!({
        "Genres": genres,
        "Tags": [],
        "AudioLanguages": audio,
        "SubtitleLanguages": subtitles,
    })))
}

/// English name of a language code (`eng`, `fre`, `fr`…), from the cultures Caramel offers.
#[must_use]
pub(crate) fn language_name(code: &str) -> Option<&'static str> {
    let code = code.trim().to_ascii_lowercase();
    CULTURES
        .iter()
        .find(|(_, two, three, all)| code == *two || code == *three || all.contains(&code.as_str()))
        .map(|(name, ..)| *name)
}

/// Name of a language in `Filters2`: as [`language_name`], plus `und` ("Undetermined"),
/// which Jellyfin 12.4 lists for tracks without a language.
fn filter_language_name(code: &str) -> Option<&'static str> {
    if code == "und" {
        return Some("Undetermined");
    }
    language_name(code)
}

/// Audio or subtitle languages of the movies and episodes asked for, as Jellyfin 12
/// lists them in `Filters2`: `{ "Name": "English (eng)", "Value": "eng" }`, the code as
/// stored in the files, lowercased. Without `IncludeItemTypes` the list is empty, as in Jellyfin 12.4.
async fn library_languages(
    state: &AppState,
    q: &JfQuery,
    kind: TrackKind,
) -> ApiResult<Vec<Value>> {
    // Only `IncludeItemTypes` opens the lists: `MediaTypes=Video` alone leaves them empty,
    // as in Jellyfin 12.4 (checked).
    if q.get("includeitemtypes").is_none() {
        return Ok(Vec::new());
    }
    let Some(kinds) = requested_kinds(q) else {
        return Ok(Vec::new());
    };
    let mut playable = Vec::new();
    if kinds.contains(&MediaKind::Movie) {
        playable.push(MediaKind::Movie);
    }
    if kinds.iter().any(|k| {
        matches!(
            k,
            MediaKind::Series | MediaKind::Season | MediaKind::Episode
        )
    }) {
        playable.push(MediaKind::Episode);
    }
    if playable.is_empty() {
        return Ok(Vec::new());
    }
    let parent = match q.get("parentid") {
        Some(raw) if !is_root_id(raw) => Some(parse_id(raw)?),
        _ => None,
    };
    let mut codes = match parent {
        // Under a series or a season: the languages of its episodes (Jellyfin 12.4).
        Some(id) if state.db.get_library(id).await?.is_none() => {
            let mut ids = std::collections::HashSet::new();
            let mut todo = vec![id];
            while let Some(next) = todo.pop() {
                ids.insert(next);
                todo.extend(
                    state
                        .db
                        .list_child_media_items(next)
                        .await?
                        .into_iter()
                        .map(|c| c.id),
                );
            }
            let by_item = state.db.list_item_track_languages(kind.as_str()).await?;
            by_item
                .into_iter()
                .filter(|(item, _)| ids.contains(item))
                .flat_map(|(_, langs)| langs)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect()
        }
        library => {
            state
                .db
                .list_track_languages_of(kind.as_str(), library, &playable)
                .await?
        }
    };
    codes.sort_by_key(|c| (filter_language_name(c).unwrap_or(c).to_owned(), c.clone()));
    Ok(codes
        .into_iter()
        .map(|code| {
            let name = filter_language_name(&code)
                .map_or_else(|| code.clone(), |n| format!("{n} ({code})"));
            json!({ "Name": name, "Value": code })
        })
        .collect())
}

/// `GET /Items/Counts`
pub async fn item_counts(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
) -> ApiResult<Json<Value>> {
    let counts = state.db.count_media_by_kind(None).await?;
    Ok(Json(json!({
        "MovieCount": counts.get(&MediaKind::Movie).copied().unwrap_or(0),
        "SeriesCount": counts.get(&MediaKind::Series).copied().unwrap_or(0),
        "EpisodeCount": counts.get(&MediaKind::Episode).copied().unwrap_or(0),
        "ArtistCount": 0,
        "ProgramCount": 0,
        "TrailerCount": 0,
        "SongCount": 0,
        "AlbumCount": 0,
        "MusicVideoCount": 0,
        "BoxSetCount": 0,
        "BookCount": 0,
        "ItemCount": 0,
    })))
}

/// `GET /Playback/BitrateTest?size=N` — `N` bytes for clients measuring their bandwidth.
pub async fn bitrate_test(
    JellyfinUser(_user): JellyfinUser,
    Query(params): Params,
) -> ApiResult<Response> {
    let q = JfQuery::from_pairs(params);
    let size = match q.get("size") {
        Some(raw) => raw
            .parse::<u64>()
            .ok()
            .filter(|s| (1..=MAX_BITRATE_TEST_BYTES).contains(s))
            .ok_or_else(|| ApiError::bad_request("size must be between 1 and 100000000"))?,
        None => 102_400,
    };
    let body = Body::from_stream(ReaderStream::new(tokio::io::repeat(0).take(size)));
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CONTENT_LENGTH, size.to_string()),
        ],
        body,
    )
        .into_response())
}

/// `204 No Content` for signed-in notifications Caramel has nothing to do with
/// (`/LiveStreams/Close`: Direct Play opens no live stream).
pub async fn no_content(JellyfinUser(_user): JellyfinUser) -> StatusCode {
    StatusCode::NO_CONTENT
}

/// Empty `QueryResult` for a list addressed by a name instead of an id
/// (`/MusicGenres/{name}/InstantMix`): Jellyfin answers it for any name.
pub async fn empty_result_for_name(
    JellyfinUser(_user): JellyfinUser,
    AxumPath(_name): AxumPath<String>,
) -> Json<Value> {
    Json(empty_query_result())
}

/// `GET /Items/{id}/Collections` (Jellyfin 12) — the collections an item belongs to.
/// Caramel's Jellyfin API offers no collection (`BoxSet`) items yet, so the list is empty,
/// as Jellyfin's is for an item in no collection; an unknown item is a 404 (checked on 12.4).
pub async fn item_collections(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
    Query(params): Params,
) -> ApiResult<Json<Value>> {
    require_item(&state, &id).await?;
    let q = JfQuery::from_pairs(params);
    let start = q
        .get("startindex")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    Ok(Json(
        json!({ "Items": [], "TotalRecordCount": 0, "StartIndex": start }),
    ))
}

/// `GET /Items/{id}/CriticReviews` — always empty in Jellyfin too, whatever the id.
pub async fn critic_reviews(
    JellyfinUser(_user): JellyfinUser,
    AxumPath(_id): AxumPath<String>,
) -> Json<Value> {
    Json(empty_query_result())
}

/// `GET /UserViews/GroupingOptions` — the libraries, as name and id pairs.
pub async fn grouping_options(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
) -> ApiResult<Json<Vec<Value>>> {
    let options = state
        .db
        .list_libraries()
        .await?
        .into_iter()
        .map(|library| json!({ "Name": library.name, "Id": jf_id(library.id) }))
        .collect();
    Ok(Json(options))
}

/// `GET /UserItems/{id}/UserData` — the user's progress on one item.
pub async fn user_item_data(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<UserItemDataDto>> {
    let id = parse_id(&id)?;
    if state.db.get_media_item(id).await?.is_none() {
        return Err(ApiError::not_found("item not found"));
    }
    let progress = state.db.get_watch_progress(user.id, id).await?;
    Ok(Json(UserItemDataDto::from_progress(id, progress.as_ref())))
}

/// `POST|DELETE /Users/{user_id}/FavoriteItems/{id}` — favorites are not persisted yet;
/// return current `UserItemData` (`200 OK`) instead of `404` so clients stay clean.
pub async fn user_favorite_item(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath((_user_id, id)): AxumPath<(String, String)>,
) -> ApiResult<Json<UserItemDataDto>> {
    user_item_data(State(state), JellyfinUser(user), AxumPath(id)).await
}

/// `GET /System/Configuration` and `GET /System/Configuration/{key}` — minimal valid JSON object.
pub async fn empty_object(JellyfinUser(_user): JellyfinUser) -> Json<Value> {
    Json(json!({}))
}

/// `GET /LiveTv/Info` — Live TV is not offered: no service, disabled.
pub async fn live_tv_info(JellyfinUser(_user): JellyfinUser) -> Json<Value> {
    Json(json!({ "Services": [], "IsEnabled": false, "EnabledUsers": [] }))
}

/// `GET /LiveTv/GuideInfo` — the (empty) guide window: now to seven days ahead, as in Jellyfin.
pub async fn live_tv_guide_info(JellyfinUser(_user): JellyfinUser) -> Json<Value> {
    let start = Utc::now();
    let end = start + chrono::Duration::days(7);
    Json(json!({
        "StartDate": start.to_rfc3339_opts(SecondsFormat::Micros, true),
        "EndDate": end.to_rfc3339_opts(SecondsFormat::Micros, true),
    }))
}

/// 32 hex digits derived from a kind and a name, for items that exist only by name.
pub(crate) fn name_id(kind: &str, name: &str) -> String {
    let digest = Sha256::new()
        .chain_update(kind.as_bytes())
        .chain_update(b":")
        .chain_update(name.as_bytes())
        .finalize();
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// Id of the by-name item of a genre (`/Genres/{name}`), also used by the `GenreIds` filter.
/// Letter case does not count: the Jellyfin router lowercases the path, so `/Genres/Adventure`
/// arrives as `adventure` and must still give the id shown on the items.
pub(crate) fn genre_id(name: &str) -> String {
    name_id("Genre", &name.to_lowercase())
}

/// An item that exists only by its name (genre, studio, artist, music genre). Jellyfin
/// answers such a call for any name with an item that has no children; so does Caramel.
fn by_name_item(state: &AppState, kind: &str, name: &str) -> Value {
    let id = if kind == "Genre" {
        genre_id(name)
    } else {
        name_id(kind, name)
    };
    let mut item = json!({
        "Name": name,
        "ServerId": server_id(state),
        "Id": id,
        "Etag": name_id("etag", &id),
        "CanDelete": false,
        "CanDownload": false,
        "SortName": name.to_lowercase(),
        "ExternalUrls": [],
        "EnableMediaSourceDisplay": true,
        "ChannelId": null,
        "Taglines": [],
        "Genres": [],
        "PlayAccess": "Full",
        "RemoteTrailers": [],
        "ProviderIds": {},
        "ParentId": null,
        "Type": kind,
        "People": [],
        "Studios": [],
        "GenreItems": [],
        "LocalTrailerCount": 0,
        "Chapters": [],
    });
    let rest = json!({
        "UserData": {
            "PlaybackPositionTicks": 0,
            "PlayCount": 0,
            "IsFavorite": false,
            "Played": false,
            "Key": format!("{kind}-{name}"),
            "ItemId": id,
        },
        "ChildCount": 0,
        "SpecialFeatureCount": 0,
        "DisplayPreferencesId": id,
        "Tags": [],
        "ImageTags": {},
        "BackdropImageTags": [],
        "ImageBlurHashes": {},
        "LocationType": "FileSystem",
        "MediaType": "Unknown",
        "LockedFields": [],
        "TrailerCount": 0,
        "MovieCount": 0,
        "SeriesCount": 0,
        "ProgramCount": 0,
        "EpisodeCount": 0,
        "SongCount": 0,
        "AlbumCount": 0,
        "ArtistCount": 0,
        "MusicVideoCount": 0,
        "LockData": false,
    });
    if let (Some(item), Value::Object(rest)) = (item.as_object_mut(), rest) {
        item.extend(rest);
    }
    item
}

/// `GET /Genres/{name}`
pub async fn genre_by_name(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(name): AxumPath<String>,
) -> Json<Value> {
    Json(by_name_item(&state, "Genre", &name))
}

/// `GET /MusicGenres/{name}`
pub async fn music_genre_by_name(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(name): AxumPath<String>,
) -> Json<Value> {
    Json(by_name_item(&state, "MusicGenre", &name))
}

/// `GET /Studios/{name}`
pub async fn studio_by_name(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(name): AxumPath<String>,
) -> Json<Value> {
    Json(by_name_item(&state, "Studio", &name))
}

/// `GET /Artists/{name}`
pub async fn artist_by_name(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(name): AxumPath<String>,
) -> Json<Value> {
    Json(by_name_item(&state, "MusicArtist", &name))
}

/// Name of the series an episode belongs to (its parent, or its season's parent).
/// `seen` remembers every parent already looked up during the request.
async fn series_title(
    state: &AppState,
    episode: &MediaItem,
    seen: &mut HashMap<Uuid, Option<String>>,
) -> ApiResult<Option<String>> {
    let Some(first) = episode.parent_id else {
        return Ok(None);
    };
    if let Some(known) = seen.get(&first) {
        return Ok(known.clone());
    }
    let mut title = None;
    let mut parent = Some(first);
    for _ in 0..2 {
        let Some(id) = parent else { break };
        let Some(item) = state.db.get_media_item(id).await? else {
            break;
        };
        if item.kind == MediaKind::Series {
            title = Some(item.title);
            break;
        }
        parent = item.parent_id;
    }
    seen.insert(first, title.clone());
    Ok(title)
}

/// `GET /Search/Hints?searchTerm=…` — the search some clients use instead of `/Items`.
pub async fn search_hints(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    Query(pairs): Params,
) -> ApiResult<Json<Value>> {
    let q = JfQuery::from_pairs(pairs);
    let term = q
        .get("searchterm")
        .ok_or_else(|| ApiError::bad_request("The searchTerm field is required."))?;
    let kinds = requested_kinds(&q)
        .unwrap_or_else(|| vec![MediaKind::Movie, MediaKind::Series, MediaKind::Episode]);
    // Exact total, and only the requested page read from the database.
    let total = state
        .db
        .count_media_fts_filtered(term, &kinds, None)
        .await?;
    let start = q
        .get("startindex")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    // Same ceiling as `/Items`, so a one-letter search without `Limit` stays bounded.
    let max = u32::try_from(MAX_LIMIT).unwrap_or(u32::MAX);
    let limit = Some(
        q.get("limit")
            .and_then(|v| v.parse::<u32>().ok())
            .map_or(max, |l| l.min(max)),
    );
    let found = state
        .db
        .search_media_fts_filtered(term, &kinds, None, start, limit)
        .await?;

    let mut series_titles = HashMap::new();
    let mut hints = Vec::new();
    for item in found {
        let id = jf_id(item.id);
        let playable = matches!(item.kind, MediaKind::Movie | MediaKind::Episode);
        let mut fields = serde_json::Map::new();
        fields.insert("ItemId".into(), json!(id));
        fields.insert("Id".into(), json!(id));
        fields.insert("Name".into(), json!(item.title));
        fields.insert("Type".into(), json!(jf_kind(item.kind)));
        fields.insert(
            "MediaType".into(),
            json!(if playable { "Video" } else { "Unknown" }),
        );
        fields.insert("Artists".into(), json!([]));
        fields.insert("ChannelId".into(), Value::Null);
        if let Some(seconds) = item.runtime_seconds.filter(|_| playable) {
            fields.insert("RunTimeTicks".into(), json!(seconds * TICKS_PER_SECOND));
        }
        if !playable {
            fields.insert("IsFolder".into(), json!(true));
        }
        if item.kind == MediaKind::Episode {
            if let Some(number) = item.episode_number {
                fields.insert("IndexNumber".into(), json!(number));
            }
            if let Some(season) = item.season_number {
                fields.insert("ParentIndexNumber".into(), json!(season));
            }
            if let Some(series) = series_title(&state, &item, &mut series_titles).await? {
                fields.insert("Series".into(), json!(series));
            }
        } else if let Some(year) = item.year {
            fields.insert("ProductionYear".into(), json!(year));
        }
        hints.push(Value::Object(fields));
    }
    Ok(Json(
        json!({ "SearchHints": hints, "TotalRecordCount": total }),
    ))
}

/// `GET /Artists/InstantMix?id=…` and `/MusicGenres/InstantMix?id=…` — `400` without
/// an id, `404` for an unknown one, otherwise an empty mix.
///
/// Known limit: the ids of by-name items (`/Artists/{name}`, `/Genres/{name}`…) are
/// not stored, so id-based routes answer `404` for them. Caramel has no music.
pub async fn instant_mix_by_query(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    Query(pairs): Params,
) -> ApiResult<Json<Value>> {
    let q = JfQuery::from_pairs(pairs);
    let id = q
        .get("id")
        .ok_or_else(|| ApiError::bad_request("The id field is required."))?;
    require_item(&state, id).await?;
    Ok(Json(empty_query_result()))
}

/// Id of the folder above the libraries, as `/Items/Root` hands it out.
fn root_id() -> String {
    name_id("UserRootFolder", "Media Folders")
}

/// Whether `raw` is the root folder's id (with or without dashes, any case).
pub(crate) fn is_root_id(raw: &str) -> bool {
    parse_id(raw).is_ok_and(|id| jf_id(id) == root_id())
}

/// The folder above the libraries. Its id is accepted by `/Items/{id}` and as a
/// `ParentId` of `/Items`, where it lists the libraries.
pub(crate) async fn root_folder_item(state: &AppState) -> ApiResult<Value> {
    let libraries = state.db.list_libraries().await?.len();
    let mut root = by_name_item(state, "UserRootFolder", "Media Folders");
    if let Some(fields) = root.as_object_mut() {
        fields.insert("IsFolder".into(), json!(true));
        fields.insert("ChildCount".into(), json!(libraries));
        // Only by-name items carry these counters.
        fields.retain(|key, _| !BY_NAME_COUNTERS.contains(&key.as_str()));
        let id = fields.get("Id").cloned().unwrap_or_default();
        if let Some(data) = fields.get_mut("UserData").and_then(Value::as_object_mut) {
            data.insert("Key".into(), id);
        }
    }
    Ok(root)
}

/// `GET /Items/Root` — the folder above the libraries.
pub async fn root_folder(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
) -> ApiResult<Json<Value>> {
    Ok(Json(root_folder_item(&state).await?))
}

const BY_NAME_COUNTERS: [&str; 9] = [
    "TrailerCount",
    "MovieCount",
    "SeriesCount",
    "ProgramCount",
    "EpisodeCount",
    "SongCount",
    "AlbumCount",
    "ArtistCount",
    "MusicVideoCount",
];
