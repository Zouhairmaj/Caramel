//! Health & system status endpoints (`/api/v1/health`, `/api/v1/status`, `/api/v1/system/status`)
//! and the admin-only log reader (`/api/v1/system/logs`).

use axum::Json;
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use caramel_core::{User, UserRole};
use serde::Deserialize;

use crate::auth::{AuthUser, OptionalAuthUser};
use crate::dto::{AdminAccountDto, HealthResponse, ServerStatusDto, format_uptime};
use crate::error::{ApiError, ApiResult};
use crate::logfile::read_tail;
use crate::state::AppState;

/// Lines returned by `/api/v1/system/logs` when `lines` is absent.
const DEFAULT_LOG_LINES: usize = 500;
/// Most lines one call may ask for.
const MAX_LOG_LINES: usize = 5_000;
/// Most bytes read from the log files for one call.
const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct LogsQuery {
    lines: Option<usize>,
}

/// `GET /api/v1/system/logs?lines=N` — the end of the server's log file, as plain text.
///
/// Admin only. `404` when the server runs without a log file. Nothing leaves the
/// machine by itself: the log is only sent to the signed-in admin who asks for it.
pub async fn logs(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Query(query): Query<LogsQuery>,
) -> ApiResult<Response> {
    if user.role != UserRole::Admin {
        return Err(ApiError::forbidden("administrator access required"));
    }
    let Some(path) = state.log_file.clone() else {
        return Err(ApiError::not_found(
            "this server does not write a log file (CARAMEL_LOG_FILE is not set)",
        ));
    };
    let max_lines = query
        .lines
        .unwrap_or(DEFAULT_LOG_LINES)
        .clamp(1, MAX_LOG_LINES);

    let lines = tokio::task::spawn_blocking(move || read_tail(&path, max_lines, MAX_LOG_BYTES))
        .await
        .map_err(|err| ApiError::internal(format!("log reader task failed: {err}")))?
        .map_err(|err| ApiError::internal(format!("cannot read the log file: {err}")))?;

    let mut body = lines.join("\n");
    if !body.is_empty() {
        body.push('\n');
    }
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response())
}

/// `GET /api/v1/health` — Lightweight liveness check.
pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        zero_telemetry: true,
        direct_play: true,
    })
}

/// Build the full [`ServerStatusDto`] from current database and runtime state.
///
/// `viewer` is the signed-in user asking, if any. The `account` block describes that user
/// only: anonymous callers (the sign-in page, anyone on the Internet) get it empty, so the
/// admin's username is never handed out to strangers.
pub async fn build_server_status(
    state: &AppState,
    viewer: Option<&User>,
) -> ApiResult<ServerStatusDto> {
    let has_user = state.db.has_any_user().await?;
    // Library size is nobody's business before signing in.
    let (library_count, media_count) = if viewer.is_some() {
        (
            state.db.count_libraries().await?,
            state.db.count_media_items().await?,
        )
    } else {
        (0, 0)
    };
    let uptime_seconds = state.uptime_seconds();

    Ok(ServerStatusDto {
        version: env!("CARGO_PKG_VERSION"),
        uptime: format_uptime(uptime_seconds),
        uptime_seconds,
        direct_play: true,
        direct_play_ready: true,
        zero_telemetry: true,
        telemetry_enabled: false,
        ram_usage_mb: current_rss_mb(),
        probe_engine: "caramel-probe (pure Rust)",
        onboarding_required: !has_user,
        onboarding_completed: has_user,
        api_connected: true,
        library_count,
        media_count,
        account: AdminAccountDto::from_user(viewer),
    })
}

/// `GET /api/v1/status` and `GET /api/v1/system/status` — Server overview & onboarding status.
pub async fn status(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
) -> ApiResult<Json<ServerStatusDto>> {
    Ok(Json(build_server_status(&state, viewer.as_ref()).await?))
}

/// Memory Caramel uses right now, in MiB (Settings > Server), 0 when the system does not say.
///
/// Linux: `VmRSS` of `/proc/self/status`, in kB whatever the page size (`statm` counts pages,
/// and the ARM builds may run on 16K or 64K pages). macOS: the physical footprint, as Activity
/// Monitor shows it. Windows: the working set. CAR-365: before, macOS and Windows showed 0.
fn current_rss_mb() -> u64 {
    #[cfg(target_os = "linux")]
    let bytes = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| vm_rss_bytes(&status));
    #[cfg(not(target_os = "linux"))]
    let bytes = caramel_hwcodec::memory::process_memory_bytes();
    bytes.map_or(0, |b| b / (1024 * 1024))
}

/// `VmRSS` of a `/proc/<pid>/status` file, in bytes.
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "Linux only, tested everywhere")
)]
fn vm_rss_bytes(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kb.checked_mul(1024)
}

#[cfg(test)]
mod rss_tests {
    use super::*;

    #[test]
    fn reads_vm_rss_in_kilobytes_whatever_the_page_size() {
        let status = "Name:\tcaramel\nVmPeak:\t  90000 kB\nVmRSS:\t   51200 kB\nThreads:\t9\n";
        assert_eq!(vm_rss_bytes(status), Some(51_200 * 1024));
        assert_eq!(vm_rss_bytes("Name:\tcaramel\n"), None);
    }

    #[test]
    fn this_server_reports_its_memory() {
        if cfg!(any(
            target_os = "linux",
            target_os = "macos",
            target_os = "windows"
        )) {
            assert!(current_rss_mb() > 0);
        }
    }
}
