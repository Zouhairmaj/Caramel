//! Admin-only management of user accounts (friends and family).
//!
//! Each account has its own watch progress, resume points and "watched" marks (the
//! `watch_progress` table is keyed by user), in the web UI and in Jellyfin clients alike.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use caramel_core::{User, UserPreferences, UserRole};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::{AdminUser, AuthUser};
use crate::error::{ApiError, ApiResult};
use crate::routes::auth::validate_new_password;
use crate::state::AppState;

/// Longest accepted username / display name, in characters.
const MAX_NAME_LEN: usize = 64;

#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    #[serde(default, alias = "displayName")]
    pub display_name: Option<String>,
    pub password: String,
    #[serde(default)]
    pub role: Option<UserRole>,
}

#[derive(Debug, Deserialize)]
pub struct ResetPasswordRequest {
    pub password: String,
}

/// The preferences to change; a field left out keeps its value.
#[derive(Debug, Deserialize)]
pub struct UpdateUserPreferencesRequest {
    #[serde(default, alias = "showNightModeTracks")]
    pub show_night_mode_tracks: Option<bool>,
    #[serde(default, alias = "preferDirectPlay")]
    pub prefer_direct_play: Option<bool>,
    #[serde(default, alias = "preferOriginalAudio")]
    pub prefer_original_audio: Option<bool>,
    #[serde(default, alias = "autoSubtitles")]
    pub auto_subtitles: Option<bool>,
}

impl UpdateUserPreferencesRequest {
    /// `current` with the fields this request names.
    fn apply(&self, current: UserPreferences) -> UserPreferences {
        UserPreferences {
            show_night_mode_tracks: self
                .show_night_mode_tracks
                .unwrap_or(current.show_night_mode_tracks),
            prefer_direct_play: self
                .prefer_direct_play
                .unwrap_or(current.prefer_direct_play),
            prefer_original_audio: self
                .prefer_original_audio
                .unwrap_or(current.prefer_original_audio),
            auto_subtitles: self.auto_subtitles.unwrap_or(current.auto_subtitles),
        }
    }
}

/// Usernames are typed on TV remotes and in Infuse: keep them to letters, digits, `.`, `-`, `_`.
fn validate_username(raw: &str) -> ApiResult<String> {
    let username = raw.trim();
    if username.is_empty() {
        return Err(ApiError::bad_request("username must not be empty"));
    }
    if username.chars().count() > MAX_NAME_LEN {
        return Err(ApiError::bad_request(format!(
            "username must be at most {MAX_NAME_LEN} characters"
        )));
    }
    if !username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        // ASCII only: SQLite's `COLLATE NOCASE` folds ASCII case alone, so `Zoé` and `ZOÉ`
        // would otherwise be two different accounts.
        return Err(ApiError::bad_request(
            "username may only contain letters a-z, digits, '.', '-' and '_'",
        ));
    }
    Ok(username.to_owned())
}

/// `GET /api/v1/users` — every account, oldest first.
pub async fn list_users(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> ApiResult<Json<Vec<User>>> {
    Ok(Json(state.db.list_users().await?))
}

/// `POST /api/v1/users` — create an account (member by default).
pub async fn create_user(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Json(payload): Json<CreateUserRequest>,
) -> ApiResult<(StatusCode, Json<User>)> {
    let username = validate_username(&payload.username)?;
    validate_new_password(&payload.password)?;
    let display_name = payload
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&username)
        .to_owned();
    if display_name.chars().count() > MAX_NAME_LEN {
        return Err(ApiError::bad_request(format!(
            "display name must be at most {MAX_NAME_LEN} characters"
        )));
    }
    if state.db.get_user_by_username(&username).await?.is_some() {
        return Err(ApiError::conflict("this username is already taken"));
    }

    let user = state
        .db
        .create_user(
            &username,
            &display_name,
            &payload.password,
            payload.role.unwrap_or(UserRole::Member),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(user)))
}

/// `DELETE /api/v1/users/{id}` — remove an account and its watch history.
///
/// Admins cannot delete themselves here (so the server always keeps the account in use),
/// and the last admin can never be deleted.
pub async fn delete_user(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    if id == admin.id {
        return Err(ApiError::bad_request("you cannot delete your own account"));
    }
    if state.db.delete_user(id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("user not found"))
    }
}

/// `PUT /api/v1/users/{id}/password` — set a new password for someone who forgot theirs.
///
/// All of that user's sessions (web, Infuse…) are signed out.
pub async fn reset_password(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Path(id): Path<Uuid>,
    Json(payload): Json<ResetPasswordRequest>,
) -> ApiResult<StatusCode> {
    validate_new_password(&payload.password)?;
    if state
        .db
        .update_user_password(id, &payload.password)
        .await?
        .is_some()
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("user not found"))
    }
}

/// `PATCH /api/v1/users/me` — update the signed-in user's own playback preferences
/// (Night Mode audio tracks, Settings › Playback and Subtitles & Audio switches).
pub async fn update_me(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Json(payload): Json<UpdateUserPreferencesRequest>,
) -> ApiResult<Json<User>> {
    let updated = state
        .db
        .update_user_preferences(user.id, payload.apply(user.preferences()))
        .await?
        .ok_or_else(|| ApiError::not_found("user not found"))?;
    Ok(Json(updated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_are_validated() {
        assert_eq!(validate_username("  mama ").unwrap(), "mama");
        assert!(validate_username("jean-luc_2.0").is_ok());
        assert!(validate_username("Zoé").is_err());
        assert!(validate_username("").is_err());
        assert!(validate_username("a b").is_err());
        assert!(validate_username("<script>").is_err());
        assert!(validate_username(&"x".repeat(65)).is_err());
    }

    #[test]
    fn a_preferences_request_changes_only_what_it_names() {
        let request: UpdateUserPreferencesRequest =
            serde_json::from_str(r#"{"autoSubtitles": false}"#).unwrap();
        let changed = request.apply(UserPreferences::default());
        assert!(!changed.auto_subtitles);
        assert_eq!(
            UserPreferences {
                auto_subtitles: true,
                ..changed
            },
            UserPreferences::default()
        );
    }
}
