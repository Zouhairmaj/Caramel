//! Metadata settings endpoints (`GET/PUT /api/v1/settings/metadata`).

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};

use crate::auth::AdminUser;
use crate::error::ApiResult;
use crate::metadata::{TmdbKeySource, is_tmdb_configured, save_tmdb_api_key, tmdb_key_source};
use crate::skip_segments::{online_lookup_enabled, set_online_lookup_enabled};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataSettingsResponse {
    pub tmdb_configured: bool,
    /// Where the key in use comes from: `own` (saved in Settings), `environment`, `builtIn`
    /// (the Caramel key built into the binary) or `none`. Never the key itself.
    pub tmdb_key_source: TmdbKeySource,
    /// Ask TheIntroDB for "Skip Intro" / "Skip Credits" times (sends the TMDB id of what is
    /// played). Strictly opt-in (off by default).
    pub online_skip_times: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateMetadataSettingsRequest {
    /// New TMDB key (empty clears it). Absent: the key is left as is.
    #[serde(default, alias = "tmdb_api_key")]
    pub tmdb_api_key: Option<String>,
    /// Turn TheIntroDB lookups on or off. Absent: unchanged.
    #[serde(default, alias = "online_skip_times")]
    pub online_skip_times: Option<bool>,
}

/// `GET /api/v1/settings/metadata` — Return metadata configuration status without leaking raw keys.
pub async fn get_metadata_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> ApiResult<Json<MetadataSettingsResponse>> {
    Ok(Json(MetadataSettingsResponse {
        tmdb_configured: is_tmdb_configured(&state.data_dir),
        tmdb_key_source: tmdb_key_source(&state.data_dir),
        online_skip_times: online_lookup_enabled(&state.data_dir),
    }))
}

/// `PUT /api/v1/settings/metadata` — Persist or clear the user's own TMDB API key in
/// `<data_dir>/.tmdb_api_key` (clearing it falls back to the built-in Caramel key, if any),
/// and turn TheIntroDB "Skip Intro" lookups on or off.
pub async fn update_metadata_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Json(payload): Json<UpdateMetadataSettingsRequest>,
) -> ApiResult<Json<MetadataSettingsResponse>> {
    if let Some(enabled) = payload.online_skip_times {
        set_online_lookup_enabled(&state.data_dir, enabled)?;
    }
    let tmdb_configured = match payload.tmdb_api_key {
        Some(key) => {
            let configured = save_tmdb_api_key(&state.data_dir, &key)?;
            if configured {
                // Titles left without genre (no key until now, or a refused one) are asked again.
                let db = state.db.clone();
                let data_dir = state.data_dir.clone();
                tokio::spawn(async move {
                    crate::metadata::restart_genre_backfill_after_key_change(&db, &data_dir).await;
                });
            }
            configured
        }
        None => is_tmdb_configured(&state.data_dir),
    };
    Ok(Json(MetadataSettingsResponse {
        tmdb_configured,
        tmdb_key_source: tmdb_key_source(&state.data_dir),
        online_skip_times: online_lookup_enabled(&state.data_dir),
    }))
}
