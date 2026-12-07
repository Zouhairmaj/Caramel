//! Jellyfin playback: `PlaybackInfo`, Direct Play streams and progress reporting.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use caramel_core::{MediaItem, MediaKind, WatchProgress};
use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::auth::{JellyfinUser, extract_jellyfin_token, percent_decode};
use super::dto::{MediaSourceDto, TICKS_PER_SECOND, UserItemDataDto, jf_id, order_files};
use super::items::load_media;
use super::parse_id;
use crate::auth::{issue_stream_ticket, resolve_session_user, verify_stream_ticket};
use crate::error::{ApiError, ApiResult};
use crate::routes::stream::stream_impl;
use crate::state::AppState;

/// Like Jellyfin, an item is marked played once a report is past 90 % of its duration.
const PLAYED_PERCENT: i64 = 90;

/// Like Jellyfin's default (`MinResumePct`), a position under 5 % of the duration is
/// not worth resuming: it is stored as 0 and the title stays out of "Continue watching".
const MIN_RESUME_PERCENT: i64 = 5;

/// Value of a query parameter, matched case-insensitively.
fn query_value(uri: &Uri, name: &str) -> Option<String> {
    uri.query()?.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k.eq_ignore_ascii_case(name) && !v.is_empty()).then(|| percent_decode(v))
    })
}

fn body_field<'a>(body: &'a Value, name: &str) -> Option<&'a Value> {
    body.as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
}

/// `GET|POST /Items/{id}/PlaybackInfo` — every version of the item, Direct Play only.
pub async fn playback_info(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
    uri: Uri,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let item_id = parse_id(&id)?;
    let item = state
        .db
        .get_media_item(item_id)
        .await?
        .ok_or_else(|| ApiError::not_found("item not found"))?;
    let (files, tracks) = load_media(&state, item.id).await?;

    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let wanted = query_value(&uri, "MediaSourceId")
        .or_else(|| {
            body_field(&body, "MediaSourceId")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .and_then(|raw| Uuid::parse_str(&raw).ok());

    let stream_ticket = issue_stream_ticket(&state, item.id, &user).await?;

    let sources: Vec<MediaSourceDto> = order_files(&files, &tracks)
        .into_iter()
        .filter(|f| wanted.is_none_or(|w| w == f.id))
        .map(|f| {
            let mut dto = MediaSourceDto::from_file(&item, f, &tracks);
            // Jellyfin Android TV and Wholphin hand `getVideoStreamUrl(tag = source.eTag)` to
            // ExoPlayer without auth headers; signing `ETag` authorizes that item stream safely.
            dto.e_tag.clone_from(&stream_ticket);
            dto
        })
        .collect();
    if sources.is_empty() {
        return Err(ApiError::not_found("no playable file for this item"));
    }

    Ok(Json(json!({
        "MediaSources": sources,
        "PlaySessionId": jf_id(Uuid::new_v4()),
    })))
}

/// Resolve the id handed to the Direct Play streamer: the requested version when it
/// belongs to the item, otherwise the item itself (Caramel then picks its preferred file).
async fn stream_target(state: &AppState, id: &str, uri: &Uri) -> ApiResult<Uuid> {
    let item_id = parse_id(id)?;
    if let Some(source) = query_value(uri, "MediaSourceId").and_then(|r| Uuid::parse_str(&r).ok())
        && let Some(file) = state.db.get_media_file(source).await?
        && (file.media_item_id == item_id || file.id == item_id)
    {
        return Ok(file.id);
    }
    Ok(item_id)
}

async fn video_impl(
    state: &AppState,
    id: &str,
    file: &str,
    uri: &Uri,
    headers: &HeaderMap,
    is_head: bool,
) -> ApiResult<Response> {
    // `stream`, `stream.mkv`, `stream.mp4`… are all the same static file.
    if !file.starts_with("stream") {
        return Err(ApiError::not_found(
            "only static Direct Play streams are available",
        ));
    }
    let target = stream_target(state, id, uri).await?;
    stream_impl(state, target, headers, is_head).await
}

/// Authorize a `/Videos/{id}/stream` request via either a regular Jellyfin session token
/// (headers or `api_key` query param) OR a per-item signed stream ticket passed in `?tag=…`
/// (issued in `PlaybackInfo` as `MediaSource.ETag` for Android TV / Wholphin ExoPlayer).
async fn authorize_video_stream(
    state: &AppState,
    id: &str,
    uri: &Uri,
    headers: &HeaderMap,
) -> ApiResult<()> {
    if let Some(token) = extract_jellyfin_token(headers, uri.query()) {
        resolve_session_user(state, &token).await?;
        return Ok(());
    }

    if let Some(tag) = query_value(uri, "tag") {
        let item_id = parse_id(id)?;
        verify_stream_ticket(state, &tag, item_id).await?;
        return Ok(());
    }

    Err(ApiError::unauthorized("authentication required"))
}

/// `GET /Videos/{id}/stream[.{container}]?Static=true&MediaSourceId=…`
pub async fn video_stream(
    State(state): State<AppState>,
    AxumPath((id, file)): AxumPath<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    authorize_video_stream(&state, &id, &uri, &headers).await?;
    video_impl(&state, &id, &file, &uri, &headers, false).await
}

/// `HEAD /Videos/{id}/stream[.{container}]`
pub async fn video_stream_head(
    State(state): State<AppState>,
    AxumPath((id, file)): AxumPath<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    authorize_video_stream(&state, &id, &uri, &headers).await?;
    video_impl(&state, &id, &file, &uri, &headers, true).await
}

/// `GET /Items/{id}/Download` — the original file.
pub async fn download(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let target = stream_target(&state, &id, &uri).await?;
    stream_impl(&state, target, &headers, false).await
}

/// `HEAD /Items/{id}/Download`
pub async fn download_head(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let target = stream_target(&state, &id, &uri).await?;
    stream_impl(&state, target, &headers, true).await
}

/// Duration of a playable item in seconds (catalog runtime, else file duration).
async fn item_duration(state: &AppState, item: &MediaItem) -> ApiResult<i64> {
    if let Some(runtime) = item.runtime_seconds.filter(|r| *r > 0) {
        return Ok(runtime);
    }
    let files = state.db.list_media_files_for_item(item.id).await?;
    Ok(files
        .iter()
        .find_map(|f| f.duration_seconds)
        .map_or(0, |d| d.round() as i64))
}

/// What a progress report did, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Saved {
    /// Stored: position in seconds (0 once played) and whether the item is now played.
    Position { seconds: i64, played: bool },
    /// The item was already played and the report was near its start: left as is.
    KeptPlayed,
    /// A playback start at 0 did not erase the position stored for the item.
    KeptPosition,
    /// Nothing usable in the report (no item, no position, unknown or unplayable item).
    Ignored,
}

/// Which report a position comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Report {
    Start,
    Progress,
}

async fn save_position(
    state: &AppState,
    user_id: Uuid,
    body: &Value,
    report: Report,
) -> ApiResult<Saved> {
    let Some(item_id) = body_field(body, "ItemId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok())
    else {
        return Ok(Saved::Ignored);
    };
    let Some(ticks) = body_field(body, "PositionTicks").and_then(Value::as_i64) else {
        return Ok(Saved::Ignored);
    };
    let Some(item) = state.db.get_media_item(item_id).await? else {
        return Ok(Saved::Ignored);
    };
    if !matches!(item.kind, MediaKind::Movie | MediaKind::Episode) {
        return Ok(Saved::Ignored);
    }

    // Judge completion against the version being played: versions of one title can
    // have different lengths (theatrical vs extended cut).
    let source = body_field(body, "MediaSourceId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let source_duration = match source {
        Some(id) => state
            .db
            .get_media_file(id)
            .await?
            .filter(|f| f.media_item_id == item.id)
            .and_then(|f| f.duration_seconds)
            .map(|d| d.round() as i64)
            .filter(|d| *d > 0),
        None => None,
    };
    let duration = match source_duration {
        Some(d) => d,
        None => item_duration(state, &item).await?,
    };
    let mut position = (ticks / TICKS_PER_SECOND).max(0);
    let mut completed = false;
    let reported_zero = position == 0;
    if duration > 0 {
        let pct = position.saturating_mul(100) / duration;
        if pct >= PLAYED_PERCENT {
            completed = true;
            position = 0;
        } else if pct < MIN_RESUME_PERCENT {
            position = 0;
        }
    }
    // Keep an item marked played when a short re-watch is stopped near the start.
    if !completed
        && position == 0
        && state
            .db
            .get_watch_progress(user_id, item.id)
            .await?
            .is_some_and(|p| p.completed)
    {
        return Ok(Saved::KeptPlayed);
    }
    // Clients announce a playback at position 0 and only then seek to the resume
    // point: that announcement must not erase where the user was.
    if report == Report::Start && reported_zero && !completed {
        return Ok(Saved::KeptPosition);
    }

    state
        .db
        .upsert_watch_progress(&WatchProgress {
            user_id,
            media_item_id: item.id,
            position_seconds: position,
            duration_seconds: duration,
            completed,
            last_watched_at: Utc::now(),
        })
        .await?;
    Ok(Saved::Position {
        seconds: position,
        played: completed,
    })
}

/// `POST /Sessions/Playing` — a playback starts.
pub async fn playing_started(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    body: Bytes,
) -> ApiResult<StatusCode> {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    save_position(&state, user.id, &body, Report::Start).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /Sessions/Playing/Progress`
pub async fn playing(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    body: Bytes,
) -> ApiResult<StatusCode> {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    save_position(&state, user.id, &body, Report::Progress).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /Sessions/Playing/Stopped` — saves the position and writes what was done with
/// it to the log, so "why is it not in Continue watching" can be answered from the log.
pub async fn playing_stopped(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    body: Bytes,
) -> ApiResult<StatusCode> {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let saved = save_position(&state, user.id, &body, Report::Progress).await?;
    // Only a parsed id reaches the log, never the raw string of the request.
    let item = body_field(&body, "ItemId")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok())
        .map_or_else(|| "invalid".to_owned(), jf_id);
    tracing::info!(%item, user = %jf_id(user.id), result = ?saved, "playback stopped");
    Ok(StatusCode::NO_CONTENT)
}

/// Mark an item (or every episode of a series / season) played or unplayed.
async fn set_played(
    state: &AppState,
    user_id: Uuid,
    raw_id: &str,
    played: bool,
) -> ApiResult<Json<UserItemDataDto>> {
    let id = parse_id(raw_id)?;
    let item = state
        .db
        .get_media_item(id)
        .await?
        .ok_or_else(|| ApiError::not_found("item not found"))?;

    let mut targets = Vec::new();
    match item.kind {
        MediaKind::Movie | MediaKind::Episode => targets.push(item.clone()),
        MediaKind::Season => targets.extend(state.db.list_child_media_items(item.id).await?),
        MediaKind::Series => {
            for season in state.db.list_child_media_items(item.id).await? {
                if season.kind == MediaKind::Episode {
                    targets.push(season);
                } else {
                    targets.extend(state.db.list_child_media_items(season.id).await?);
                }
            }
        }
    }

    let now = Utc::now();
    for target in targets.iter().filter(|t| t.kind != MediaKind::Season) {
        let duration = item_duration(state, target).await?;
        state
            .db
            .upsert_watch_progress(&WatchProgress {
                user_id,
                media_item_id: target.id,
                position_seconds: 0,
                duration_seconds: duration,
                completed: played,
                last_watched_at: now,
            })
            .await?;
    }

    let progress = state.db.get_watch_progress(user_id, item.id).await?;
    let mut data = UserItemDataDto::from_progress(item.id, progress.as_ref());
    data.played = played;
    data.play_count = i32::from(played);
    if matches!(item.kind, MediaKind::Series | MediaKind::Season) {
        let episodes = targets
            .iter()
            .filter(|t| t.kind == MediaKind::Episode)
            .count();
        data.unplayed_item_count = Some(if played {
            0
        } else {
            i32::try_from(episodes).unwrap_or(i32::MAX)
        });
    }
    Ok(Json(data))
}

/// `POST /UserPlayedItems/{id}`
pub async fn mark_played(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<UserItemDataDto>> {
    set_played(&state, user.id, &id, true).await
}

/// `DELETE /UserPlayedItems/{id}`
pub async fn mark_unplayed(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<UserItemDataDto>> {
    set_played(&state, user.id, &id, false).await
}

/// `POST /Users/{userId}/PlayedItems/{id}`
pub async fn user_mark_played(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath((_user_id, id)): AxumPath<(String, String)>,
) -> ApiResult<Json<UserItemDataDto>> {
    set_played(&state, user.id, &id, true).await
}

/// `DELETE /Users/{userId}/PlayedItems/{id}`
pub async fn user_mark_unplayed(
    State(state): State<AppState>,
    JellyfinUser(user): JellyfinUser,
    AxumPath((_user_id, id)): AxumPath<(String, String)>,
) -> ApiResult<Json<UserItemDataDto>> {
    set_played(&state, user.id, &id, false).await
}
