//! Health & system status endpoints (`/api/v1/health`, `/api/v1/status`, `/api/v1/system/status`).

use axum::Json;
use axum::extract::State;

use crate::dto::{AdminAccountDto, HealthResponse, ServerStatusDto, format_uptime};
use crate::error::ApiResult;
use crate::state::AppState;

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
pub async fn build_server_status(state: &AppState) -> ApiResult<ServerStatusDto> {
    let has_user = state.db.has_any_user().await?;
    let library_count = state.db.count_libraries().await?;
    let media_count = state.db.count_media_items().await?;
    let admin = state.db.get_primary_admin().await?;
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
        account: AdminAccountDto::from_user(admin.as_ref()),
    })
}

/// `GET /api/v1/status` and `GET /api/v1/system/status` — Server overview & onboarding status.
pub async fn status(State(state): State<AppState>) -> ApiResult<Json<ServerStatusDto>> {
    Ok(Json(build_server_status(&state).await?))
}

/// Best-effort current RSS in MiB (Linux `/proc/self/statm`, 0 on platforms without procfs).
fn current_rss_mb() -> u64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(statm) = std::fs::read_to_string("/proc/self/statm") {
            if let Some(rss_pages_str) = statm.split_whitespace().nth(1) {
                if let Ok(rss_pages) = rss_pages_str.parse::<u64>() {
                    return (rss_pages * 4096) / (1024 * 1024);
                }
            }
        }
    }
    0
}
