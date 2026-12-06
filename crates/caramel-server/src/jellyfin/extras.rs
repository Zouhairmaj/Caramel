//! Jellyfin endpoints for features Caramel does not offer (Live TV, music, genres,
//! theme media, trickplay…) plus a few small ones clients call around browsing and playback.
//!
//! Every shape here was checked against a real Jellyfin server by
//! `tools/jellyfin-compat` (same status, same fields): clients get a valid, empty
//! answer instead of an error.

use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::MediaKind;
use chrono::{SecondsFormat, Utc};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio_util::io::ReaderStream;

use super::auth::JellyfinUser;
use super::items::{JfQuery, Params, requested_kinds};
use super::{dto::jf_id, parse_id};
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

/// `GET /Items/Filters` — values the items of a library can be filtered by. Caramel has
/// no genres, tags or ratings; only the years are real.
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
    let mut years: Vec<i32> = state
        .db
        .list_media_items_of_kinds(library, &kinds)
        .await?
        .iter()
        .filter_map(|item| item.year)
        .collect();
    years.sort_unstable();
    years.dedup();
    Ok(Json(
        json!({ "Genres": [], "Tags": [], "OfficialRatings": [], "Years": years }),
    ))
}

/// `GET /Items/Filters2`
pub async fn filters(JellyfinUser(_user): JellyfinUser) -> Json<Value> {
    Json(json!({ "Genres": [], "Tags": [] }))
}

/// `GET /Items/Counts`
pub async fn item_counts(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
) -> ApiResult<Json<Value>> {
    let mut counts = [0usize; 3];
    for (slot, kind) in [MediaKind::Movie, MediaKind::Series, MediaKind::Episode]
        .into_iter()
        .enumerate()
    {
        counts[slot] = state
            .db
            .list_media_items_of_kinds(None, &[kind])
            .await?
            .len();
    }
    Ok(Json(json!({
        "MovieCount": counts[0],
        "SeriesCount": counts[1],
        "EpisodeCount": counts[2],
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
