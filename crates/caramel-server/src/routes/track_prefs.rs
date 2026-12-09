//! `GET/PUT /api/v1/media/{id}/track-prefs` — audio and subtitle languages remembered per
//! series and per account, for the web player (CAR-111). Jellyfin apps get the same through
//! `PlaybackInfo` (see `crate::track_prefs`).

use axum::Json;
use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use caramel_core::MediaKind;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::track_prefs::{self, SubtitleChoice};

/// The tracks an episode should start with, resolved for the file the player gets.
#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackPrefsResponse {
    /// Audio track id in the remembered language, `None` to keep the file's default.
    pub audio_track_id: Option<String>,
    /// Subtitle track id, `"off"` for no subtitles, `None` to keep the file's default.
    pub subtitle_track_id: Option<String>,
}

/// `GET /api/v1/media/{id}/track-prefs` (`id` = an episode).
pub async fn get_track_prefs(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    AxumPath(id): AxumPath<Uuid>,
) -> ApiResult<Json<TrackPrefsResponse>> {
    let item = state
        .db
        .get_media_item(id)
        .await?
        .ok_or_else(|| ApiError::not_found("media item not found"))?;
    let Some(prefs) = track_prefs::prefs_for(&state, user.id, &item).await? else {
        return Ok(Json(TrackPrefsResponse::default()));
    };
    let files = state.db.list_media_files_for_item(item.id).await?;
    let file_ids: Vec<Uuid> = files.iter().map(|f| f.id).collect();
    let tracks: Vec<caramel_core::MediaTrack> = state
        .db
        .list_media_tracks_for_files(&file_ids)
        .await?
        .into_values()
        .flatten()
        .collect();
    let Some(file) = crate::playback::preferred_playback_file(&files, &tracks) else {
        return Ok(Json(TrackPrefsResponse::default()));
    };
    let audio_track_id =
        track_prefs::audio_track(file.id, &tracks, &prefs).map(|t| t.id.to_string());
    let subtitle_track_id = match track_prefs::subtitle_choice(file.id, &tracks, &prefs) {
        SubtitleChoice::Keep => None,
        SubtitleChoice::Off(Some(forced)) => Some(forced.id.to_string()),
        SubtitleChoice::Off(None) => Some("off".to_owned()),
        SubtitleChoice::Track(t) => Some(t.id.to_string()),
    };
    Ok(Json(TrackPrefsResponse {
        audio_track_id,
        subtitle_track_id,
    }))
}

/// What the player just chose. Track ids as the web player knows them: a Night Mode audio
/// track (`<id>:night`) stands for its real track; `"off"` turns subtitles off.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackPrefsRequest {
    pub audio_track_id: Option<String>,
    pub subtitle_track_id: Option<String>,
}

/// `PUT /api/v1/media/{id}/track-prefs` (`id` = an episode). Answers 204; ignored (204 too)
/// for anything but an episode.
pub async fn put_track_prefs(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    AxumPath(id): AxumPath<Uuid>,
    Json(payload): Json<TrackPrefsRequest>,
) -> ApiResult<StatusCode> {
    let item = state
        .db
        .get_media_item(id)
        .await?
        .ok_or_else(|| ApiError::not_found("media item not found"))?;
    if item.kind != MediaKind::Episode {
        return Ok(StatusCode::NO_CONTENT);
    }
    let files = state.db.list_media_files_for_item(item.id).await?;
    let file_ids: Vec<Uuid> = files.iter().map(|f| f.id).collect();
    let tracks: Vec<caramel_core::MediaTrack> = state
        .db
        .list_media_tracks_for_files(&file_ids)
        .await?
        .into_values()
        .flatten()
        .collect();
    // Only tracks of this episode count: an id from elsewhere says nothing.
    let track = |raw: &str| {
        let raw = raw.strip_suffix(":night").unwrap_or(raw);
        Uuid::parse_str(raw)
            .ok()
            .and_then(|id| tracks.iter().find(|t| t.id == id))
    };
    let audio = payload.audio_track_id.as_deref().and_then(track);
    let subtitle = match payload.subtitle_track_id.as_deref() {
        None => None,
        Some("off") => Some(None),
        Some(raw) => track(raw).map(Some),
    };
    track_prefs::remember(&state, user.id, &item, audio, subtitle).await?;
    Ok(StatusCode::NO_CONTENT)
}
