//! Welcome screen poster wall (`GET /api/v1/onboarding/posters`, `CAR-150`).
//!
//! Public, like the rest of the first-run onboarding: the posters are public TMDB artwork,
//! and TMDB is only called while no account exists (see [`crate::showcase`]).

use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::Serialize;

use crate::error::{ApiError, ApiResult};
use crate::showcase::{Showcase, is_valid_poster_file};
use crate::state::AppState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PosterDto {
    pub title: String,
    pub url: String,
    /// One of the titles always shown (placed in the first visible slots).
    pub fixed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PosterWallResponse {
    /// Empty without TMDB key or Internet: the web app then shows Caramel-colour cards.
    pub posters: Vec<PosterDto>,
}

/// `GET /api/v1/onboarding/posters`
pub async fn poster_wall(State(state): State<AppState>) -> ApiResult<Json<PosterWallResponse>> {
    let may_fetch = !state.db.has_any_user().await?;
    let posters = state
        .showcase
        .wall(&state.data_dir, may_fetch)
        .await
        .into_iter()
        .map(|p| PosterDto {
            url: format!("/api/v1/onboarding/posters/{}", p.file),
            title: p.title,
            fixed: p.fixed,
        })
        .collect();
    Ok(Json(PosterWallResponse { posters }))
}

/// `GET /api/v1/onboarding/posters/{file}` — one cached poster (`movie-123.jpg`).
pub async fn poster_image(
    State(state): State<AppState>,
    AxumPath(file): AxumPath<String>,
) -> ApiResult<Response> {
    if !is_valid_poster_file(&file) {
        return Err(ApiError::bad_request("invalid poster name"));
    }
    let bytes = tokio::fs::read(Showcase::dir(&state.data_dir).join(&file))
        .await
        .map_err(|_| ApiError::not_found("poster not found"))?;

    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    // The file name is the TMDB title id: the image behind it may change next week.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400"),
    );
    Ok(response)
}
