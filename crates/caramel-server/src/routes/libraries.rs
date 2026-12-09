//! Media library CRUD and on-demand scanning endpoints (`/api/v1/libraries`).

use std::path::Path;

use axum::Json;
use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use caramel_core::{CaramelError, CaramelResult, Library};
use caramel_scanner::{ScanReport, scan_library};
use serde::Deserialize;
use tracing::warn;
use uuid::Uuid;

use crate::auth::AdminUser;
use crate::dto::{LibraryDto, ScanLibraryResponse, parse_library_kind};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct CreateLibraryRequest {
    pub name: String,
    #[serde(alias = "type")]
    pub kind: String,
    #[serde(alias = "path")]
    pub root_path: String,
}

/// `GET /api/v1/libraries` — List all configured media libraries with item counts.
pub async fn list_libraries(State(state): State<AppState>) -> ApiResult<Json<Vec<LibraryDto>>> {
    let libraries = state.db.list_libraries().await?;
    let counts = state.db.count_top_level_media_by_library().await?;
    let out = libraries
        .iter()
        .map(|lib| {
            let count = counts.get(&lib.id).copied().unwrap_or(0);
            LibraryDto::from_library(lib, count)
        })
        .collect();
    Ok(Json(out))
}

/// `POST /api/v1/libraries` — Create a new media library.
pub async fn create_library(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Json(payload): Json<CreateLibraryRequest>,
) -> ApiResult<(StatusCode, Json<LibraryDto>)> {
    let name = payload.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("library name must not be empty"));
    }

    let root_path = payload.root_path.trim();
    if root_path.is_empty() {
        return Err(ApiError::bad_request("library path must not be empty"));
    }

    let kind = parse_library_kind(&payload.kind).ok_or_else(|| {
        ApiError::bad_request(format!("unsupported library kind '{}'", payload.kind))
    })?;

    let lib = state.db.create_library(name, kind, root_path).await?;

    if let Some(watcher) = &state.watcher
        && Path::new(&lib.root_path).exists()
    {
        let mut guard = watcher.lock().await;
        if let Err(err) = guard.watch_library(lib.id, &lib.root_path) {
            warn!(library_id = %lib.id, error = %err, "failed to watch library");
        }
    }

    Ok((StatusCode::CREATED, Json(LibraryDto::from_library(&lib, 0))))
}

/// `DELETE /api/v1/libraries/{id}` — Delete a library and cascade-remove its items.
pub async fn delete_library(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    AxumPath(id): AxumPath<Uuid>,
) -> ApiResult<StatusCode> {
    let deleted = state.db.delete_library(id).await?;
    if !deleted {
        return Err(ApiError::not_found("library not found"));
    }

    if let Some(watcher) = &state.watcher {
        let mut guard = watcher.lock().await;
        if let Err(err) = guard.unwatch_library(id) {
            warn!(library_id = %id, error = %err, "failed to unwatch deleted library");
        }
    }

    Ok(StatusCode::NO_CONTENT)
}

/// Scan `lib`, then fetch its metadata (TMDB, `.nfo`, artwork), in a task of its own.
///
/// Run inside the request, both steps were dropped as soon as the browser went away (page
/// reloaded, tab closed): the titles after that point kept the file name as their title and no
/// poster, and later scans skipped them as already known. A detached task finishes either way;
/// the caller still gets the report when it is still there to read it.
pub(crate) async fn scan_and_enrich_detached(
    state: &AppState,
    lib: &Library,
) -> CaramelResult<ScanReport> {
    let state = state.clone();
    let lib = lib.clone();
    tokio::spawn(async move {
        let report = scan_library(&state.db, &lib).await?;
        crate::metadata::enrich_library_metadata(&state.db, &lib, &state.data_dir).await;
        Ok(report)
    })
    .await
    .map_err(|err| CaramelError::Internal(format!("library scan task failed: {err}")))?
}

/// `POST /api/v1/libraries/{id}/scan` — Trigger an incremental scan via `caramel-scanner`.
pub async fn scan_library_handler(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    AxumPath(id): AxumPath<Uuid>,
) -> ApiResult<Json<ScanLibraryResponse>> {
    let lib = state
        .db
        .get_library(id)
        .await?
        .ok_or_else(|| ApiError::not_found("library not found"))?;

    tracing::info!(library = %lib.name, "manual scan started");
    let report = match scan_and_enrich_detached(&state, &lib).await {
        Ok(report) => report,
        Err(err) => {
            tracing::error!(library = %lib.name, error = %err, "manual scan failed");
            return Err(err.into());
        }
    };
    tracing::info!(
        library = %lib.name,
        added = report.added,
        updated = report.updated,
        removed = report.removed,
        errors = report.errors.len(),
        duration_ms = report.duration_ms,
        "manual scan complete"
    );
    for err in report.errors.iter().take(20) {
        tracing::warn!(library = %lib.name, error = %err, "scan error");
    }
    let count = state.db.count_library_media_items(lib.id).await?;

    Ok(Json(ScanLibraryResponse {
        library: LibraryDto::from_library(&lib, count),
        report,
    }))
}
