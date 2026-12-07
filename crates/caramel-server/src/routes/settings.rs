//! Metadata settings endpoints (`GET/PUT /api/v1/settings/metadata`).

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};

use crate::auth::AdminUser;
use crate::error::ApiResult;
use crate::metadata::{is_tmdb_configured, save_tmdb_api_key};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataSettingsResponse {
    pub tmdb_configured: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateMetadataSettingsRequest {
    #[serde(alias = "tmdb_api_key")]
    pub tmdb_api_key: String,
}

/// `GET /api/v1/settings/metadata` — Return metadata configuration status without leaking raw keys.
pub async fn get_metadata_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> ApiResult<Json<MetadataSettingsResponse>> {
    Ok(Json(MetadataSettingsResponse {
        tmdb_configured: is_tmdb_configured(&state.data_dir),
    }))
}

/// `PUT /api/v1/settings/metadata` — Persist or clear the TMDB API key in `<data_dir>/.tmdb_api_key`.
pub async fn update_metadata_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Json(payload): Json<UpdateMetadataSettingsRequest>,
) -> ApiResult<Json<MetadataSettingsResponse>> {
    let tmdb_configured = save_tmdb_api_key(&state.data_dir, &payload.tmdb_api_key)?;
    Ok(Json(MetadataSettingsResponse { tmdb_configured }))
}
