//! Settings endpoints: metadata (`GET/PUT /api/v1/settings/metadata`), hardware
//! (`GET/PUT /api/v1/settings/hardware`), memory of the TV app lists
//! (`GET/PUT /api/v1/settings/list-cache`, `POST /api/v1/settings/list-cache/clear`),
//! app updates (`GET/PUT /api/v1/settings/updates`) and the home network addresses
//! (`GET /api/v1/settings/network`).

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};

use crate::auth::AdminUser;
use crate::catalog_cache::{LIST_CACHE_ENV, ListBudget, ListBudgetSource, save_list_budget};
use crate::error::{ApiError, ApiResult};
use crate::hardware::{HardwareInfo, hardware_info, save_video_chip_preference};
use crate::metadata::{
    TmdbKeySource, is_tmdb_configured, metadata_language, save_tmdb_api_key, set_metadata_language,
    set_tmdb_enabled, tmdb_disabled_by_environment, tmdb_enabled, tmdb_key_source,
};
use crate::skip_segments::{online_lookup_enabled, set_online_lookup_enabled};
use crate::state::AppState;
use caramel_streamer::remux::video_transcode::video_chip_set_by_environment;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataSettingsResponse {
    pub tmdb_configured: bool,
    /// Where the key in use comes from: `own` (saved in Settings), `environment`, `builtIn`
    /// (the Caramel key built into the binary) or `none`. Never the key itself.
    pub tmdb_key_source: TmdbKeySource,
    /// `false`: TMDB is turned off, Caramel contacts no metadata service and uses only the
    /// `.nfo` files and pictures next to the films.
    pub tmdb_enabled: bool,
    /// `true`: turned off by `CARAMEL_TMDB_DISABLED`, which Settings cannot change.
    pub tmdb_disabled_by_environment: bool,
    /// Ask TheIntroDB for "Skip Intro" / "Skip Credits" times (sends the TMDB id of what is
    /// played). Strictly opt-in (off by default).
    pub online_skip_times: bool,
    /// Language of titles, overviews, taglines and posters asked from TMDB (`en-US`,
    /// `fr-FR`…), for the whole server.
    pub metadata_language: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateMetadataSettingsRequest {
    /// New TMDB key (empty clears it). Absent: the key is left as is.
    #[serde(default, alias = "tmdb_api_key")]
    pub tmdb_api_key: Option<String>,
    /// Turn TMDB on or off altogether (built-in key included). Absent: unchanged.
    #[serde(default, alias = "tmdb_enabled")]
    pub tmdb_enabled: Option<bool>,
    /// Turn TheIntroDB lookups on or off. Absent: unchanged.
    #[serde(default, alias = "online_skip_times")]
    pub online_skip_times: Option<bool>,
    /// New language of the metadata. Absent: unchanged. Changing it fetches the texts of
    /// the titles already there again, in the background.
    #[serde(default, alias = "metadata_language")]
    pub metadata_language: Option<String>,
}

/// `GET /api/v1/settings/metadata` — Return metadata configuration status without leaking raw keys.
pub async fn get_metadata_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> ApiResult<Json<MetadataSettingsResponse>> {
    Ok(Json(MetadataSettingsResponse {
        tmdb_configured: is_tmdb_configured(&state.data_dir),
        tmdb_key_source: tmdb_key_source(&state.data_dir),
        tmdb_enabled: tmdb_enabled(&state.data_dir),
        tmdb_disabled_by_environment: tmdb_disabled_by_environment(),
        online_skip_times: online_lookup_enabled(&state.data_dir),
        metadata_language: metadata_language(&state.data_dir),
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
    if let Some(raw) = payload.metadata_language.as_deref() {
        let before = metadata_language(&state.data_dir);
        let after = set_metadata_language(&state.data_dir, raw)?;
        if after != before {
            let db = state.db.clone();
            let data_dir = state.data_dir.clone();
            tokio::spawn(async move {
                crate::metadata::translate_all_libraries(&db, &data_dir).await;
            });
        }
    }
    let turned_on = match payload.tmdb_enabled {
        Some(enabled) => {
            let was_enabled = tmdb_enabled(&state.data_dir);
            set_tmdb_enabled(&state.data_dir, enabled)?;
            !was_enabled && tmdb_enabled(&state.data_dir)
        }
        None => false,
    };
    let tmdb_configured = match payload.tmdb_api_key {
        Some(key) => {
            save_tmdb_api_key(&state.data_dir, &key)?;
            // The key is kept even while TMDB is off, but nothing is configured then.
            let configured = is_tmdb_configured(&state.data_dir);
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
        None => {
            let configured = is_tmdb_configured(&state.data_dir);
            if turned_on && configured {
                // Titles scanned while TMDB was off get their genres now.
                let db = state.db.clone();
                let data_dir = state.data_dir.clone();
                tokio::spawn(async move {
                    crate::metadata::restart_genre_backfill_after_key_change(&db, &data_dir).await;
                });
            }
            configured
        }
    };
    Ok(Json(MetadataSettingsResponse {
        tmdb_configured,
        tmdb_key_source: tmdb_key_source(&state.data_dir),
        tmdb_enabled: tmdb_enabled(&state.data_dir),
        tmdb_disabled_by_environment: tmdb_disabled_by_environment(),
        online_skip_times: online_lookup_enabled(&state.data_dir),
        metadata_language: metadata_language(&state.data_dir),
    }))
}

/// Body of `PUT /api/v1/settings/hardware`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateHardwareSettingsRequest {
    /// Turn the video chip on or off for video conversions.
    #[serde(alias = "video_chip_enabled")]
    pub video_chip_enabled: bool,
}

async fn read_hardware(state: &AppState) -> ApiResult<Json<HardwareInfo>> {
    let data_dir = state.data_dir.clone();
    let info = tokio::task::spawn_blocking(move || hardware_info(&data_dir))
        .await
        .map_err(|err| ApiError::internal(format!("hardware check failed: {err}")))?;
    Ok(Json(info))
}

/// `GET /api/v1/settings/hardware` — what Caramel found on this machine (video chip,
/// processor, memory) and whether it uses each. Admin only (CAR-320).
pub async fn get_hardware_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> ApiResult<Json<HardwareInfo>> {
    read_hardware(&state).await
}

/// `PUT /api/v1/settings/hardware` — turn the video chip on or off. Refused while
/// `CARAMEL_TRANSCODE_HW` decides.
pub async fn update_hardware_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Json(payload): Json<UpdateHardwareSettingsRequest>,
) -> ApiResult<Json<HardwareInfo>> {
    if video_chip_set_by_environment() {
        return Err(ApiError::bad_request(
            "CARAMEL_TRANSCODE_HW decides the video chip on this server: change or remove it, then restart Caramel",
        ));
    }
    save_video_chip_preference(&state.data_dir, payload.video_chip_enabled)?;
    read_hardware(&state).await
}

/// Memory of the TV app lists (`CAR-352`): the Jellyfin lists' budget and what they hold.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListCacheSettingsResponse {
    /// `auto`, `chosen` (in Settings) or `environment` (`CARAMEL_LIST_CACHE_MB`, which
    /// Settings cannot change).
    pub source: ListBudgetSource,
    /// The ceiling in force, in bytes. Nothing is reserved.
    pub limit_bytes: usize,
    /// What Auto gives on this machine: 15 MiB per 2 GiB of memory, from 15 to 120 MiB.
    pub auto_bytes: usize,
    /// Bytes the lists hold right now (0 after 5 minutes without a request).
    pub used_bytes: usize,
    /// Memory Auto counts (a container's limit inside Docker), when known.
    pub memory_bytes: Option<u64>,
}

impl From<ListBudget> for ListCacheSettingsResponse {
    fn from(budget: ListBudget) -> Self {
        Self {
            source: budget.source,
            limit_bytes: budget.limit_bytes,
            auto_bytes: budget.auto_bytes,
            used_bytes: budget.used_bytes,
            memory_bytes: budget.memory_bytes,
        }
    }
}

/// Body of `PUT /api/v1/settings/list-cache`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateListCacheRequest {
    /// The ceiling in MiB, 1 to 1024. `null` or absent: back to Auto.
    #[serde(default, alias = "limit_mb")]
    pub limit_mb: Option<u32>,
}

/// `GET /api/v1/settings/list-cache` — the memory of the TV app lists. Admin only.
pub async fn get_list_cache_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> Json<ListCacheSettingsResponse> {
    Json(state.catalog_cache.list_budget().into())
}

/// `PUT /api/v1/settings/list-cache` — choose the ceiling of the TV app lists, or go back to
/// Auto. Applied at once and kept across restarts. Refused while `CARAMEL_LIST_CACHE_MB`
/// decides.
pub async fn update_list_cache_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Json(payload): Json<UpdateListCacheRequest>,
) -> ApiResult<Json<ListCacheSettingsResponse>> {
    if state.catalog_cache.list_budget().source == ListBudgetSource::Environment {
        return Err(ApiError::bad_request(format!(
            "{LIST_CACHE_ENV} decides the memory of the TV app lists on this server: remove it, then restart Caramel"
        )));
    }
    if let Some(mib) = payload.limit_mb
        && !(1..=1024).contains(&mib)
    {
        return Err(ApiError::bad_request(
            "the memory of the TV app lists goes from 1 to 1024 MB",
        ));
    }
    save_list_budget(&state.data_dir, payload.limit_mb)
        .map_err(caramel_core::CaramelError::from)?;
    let bytes = payload
        .limit_mb
        .and_then(|mib| usize::try_from(mib).ok())
        .map(|mib| mib * 1024 * 1024);
    state.catalog_cache.choose_list_budget(bytes);
    Ok(Json(state.catalog_cache.list_budget().into()))
}

/// `POST /api/v1/settings/list-cache/clear` — let go of the TV app lists now. Nothing is
/// lost: each list is read from the database again the next time a TV app asks for it.
pub async fn clear_list_cache(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> Json<ListCacheSettingsResponse> {
    state.catalog_cache.clear_lists();
    Json(state.catalog_cache.list_budget().into())
}

/// « Receive Beta Updates » of the desktop app (CAR-209).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettingsResponse {
    /// `true` when this server is the desktop app, which updates itself. `false` on a NAS or
    /// a plain server: Settings then hides the switch.
    pub available: bool,
    /// Offer betas as well as stables.
    pub receive_beta_updates: bool,
    /// The version that runs is a beta (the default of the switch until it is changed).
    pub installed_is_beta: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateUpdateSettingsRequest {
    #[serde(alias = "receive_beta_updates")]
    pub receive_beta_updates: bool,
}

fn update_settings(state: &AppState) -> UpdateSettingsResponse {
    UpdateSettingsResponse {
        available: crate::updates::updater_running(),
        receive_beta_updates: crate::updates::beta_updates_enabled(&state.data_dir),
        installed_is_beta: crate::updates::installed_is_beta(),
    }
}

/// `GET /api/v1/settings/updates` — the update channel of the desktop app.
pub async fn get_update_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> ApiResult<Json<UpdateSettingsResponse>> {
    Ok(Json(update_settings(&state)))
}

/// `PUT /api/v1/settings/updates` — turn « Receive Beta Updates » on or off; the menu bar
/// app checks again at once.
pub async fn update_update_settings(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Json(payload): Json<UpdateUpdateSettingsRequest>,
) -> ApiResult<Json<UpdateSettingsResponse>> {
    // The save flushes the file to disk: keep it off the async workers.
    let data_dir = state.data_dir.clone();
    let enabled = payload.receive_beta_updates;
    tokio::task::spawn_blocking(move || crate::updates::set_beta_updates(&data_dir, enabled))
        .await
        .map_err(|err| ApiError::internal(format!("saving the update channel failed: {err}")))?
        .map_err(caramel_core::CaramelError::from)?;
    Ok(Json(update_settings(&state)))
}

/// The addresses that open Caramel on the home network (CAR-360), for Settings › About.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAddresses {
    /// `http://caramel.local` (without the port when Caramel also answers on port 80), or
    /// the name it took after a conflict; `None` while Caramel announces no name.
    pub name_url: Option<String>,
    /// `http://<home network IP>:<port>`, for TVs and players that do not resolve `.local`.
    pub ip_url: Option<String>,
    /// Whether Caramel answers on port 80 (as well as, or as, its main port).
    pub port80: bool,
}

/// What Settings shows for a server listening on `listen_addr`.
#[must_use]
pub fn network_addresses(
    listen_addr: std::net::SocketAddr,
    lan: Option<std::net::IpAddr>,
    name: Option<&str>,
    port80: bool,
) -> NetworkAddresses {
    let port = listen_addr.port();
    // A main port of 80 needs no second listener: the address has no port either way.
    let port80 = port80 || port == 80;
    NetworkAddresses {
        name_url: name
            .filter(|_| lan.is_some() || !listen_addr.ip().is_unspecified())
            .map(|name| crate::mdns::name_url(name, port, port80)),
        ip_url: crate::tray_panel::local_url(listen_addr, lan),
        port80,
    }
}

/// `GET /api/v1/settings/network` — the addresses that open Caramel on the home network.
/// Admins only: they name the server's home network IP address.
pub async fn get_network_addresses(AdminUser(_admin): AdminUser) -> Json<NetworkAddresses> {
    let Some(listen_addr) = crate::port80::main_addr() else {
        return Json(NetworkAddresses {
            name_url: None,
            ip_url: None,
            port80: false,
        });
    };
    // Looking at the network interfaces is a few system calls: off the async threads.
    let (lan, name) = tokio::task::spawn_blocking(move || {
        let lan = crate::tray_panel::lan_ip();
        let home_ip = if listen_addr.ip().is_unspecified() {
            lan
        } else {
            Some(listen_addr.ip())
        };
        (lan, crate::mdns::local_name_for(home_ip))
    })
    .await
    .unwrap_or((None, None));
    Json(network_addresses(
        listen_addr,
        lan,
        name.as_deref(),
        crate::port80::is_listening(),
    ))
}

#[cfg(test)]
mod network_tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    const LAN: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 31, 70));

    fn any(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port)
    }

    #[test]
    fn the_name_and_the_ip_with_the_main_port() {
        assert_eq!(
            network_addresses(any(8098), Some(LAN), Some("caramel.local"), false),
            NetworkAddresses {
                name_url: Some("http://caramel.local:8098".to_owned()),
                ip_url: Some("http://192.168.31.70:8098".to_owned()),
                port80: false,
            }
        );
    }

    #[test]
    fn the_name_without_the_port_when_caramel_answers_on_port_80() {
        let addresses = network_addresses(any(8096), Some(LAN), Some("caramel-2.local"), true);
        assert_eq!(
            addresses.name_url.as_deref(),
            Some("http://caramel-2.local")
        );
        // The apps keep the main port.
        assert_eq!(
            addresses.ip_url.as_deref(),
            Some("http://192.168.31.70:8096")
        );
    }

    #[test]
    fn a_main_port_of_80_counts_as_answering_on_port_80() {
        let addresses = network_addresses(any(80), Some(LAN), Some("caramel.local"), false);
        assert_eq!(addresses.name_url.as_deref(), Some("http://caramel.local"));
        assert!(
            addresses.port80,
            "Settings must not ask how to drop a port that is not there"
        );
    }

    #[test]
    fn no_name_while_nothing_is_announced_or_off_the_network() {
        assert_eq!(
            network_addresses(any(8096), Some(LAN), None, false).name_url,
            None
        );
        let offline = network_addresses(any(8096), None, Some("caramel.local"), false);
        assert_eq!((offline.name_url, offline.ip_url), (None, None));
    }
}
