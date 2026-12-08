//! macOS menu bar & Windows system tray integration (`--tray`).
//!
//! The status model ([`TrayStatus`]), menu action dispatch ([`TrayAction`]), browser launcher,
//! and library scan trigger are platform-independent and always compiled so they can be
//! unit-tested on headless Linux CI and Synology NAS builds without any GUI/GTK dependencies.
//!
//! Native `tray-icon` + `tao` event-loop wiring is gated behind
//! `#[cfg(all(feature = "tray", any(target_os = "macos", target_os = "windows")))]`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use caramel_db::Database;
use caramel_scanner::scan_library;
use thiserror::Error;
use tracing::{error, info, warn};

/// Menu item identifier for the disabled status summary row.
pub const MENU_ID_STATUS: &str = "caramel.status";
/// Menu item identifier for "Open Web UI".
pub const MENU_ID_OPEN_UI: &str = "caramel.open_ui";
/// Menu item identifier for "Scan All Libraries".
pub const MENU_ID_SCAN_ALL: &str = "caramel.scan_all";
/// Menu item identifier for the "Launch at Login" checkbox.
pub const MENU_ID_AUTOSTART: &str = "caramel.autostart";
/// Menu item identifier for "Quit Caramel".
pub const MENU_ID_QUIT: &str = "caramel.quit";

/// Errors returned by the system tray runner.
#[derive(Debug, Error)]
pub enum TrayError {
    /// `--tray` was requested on a build compiled without desktop tray support.
    #[error(
        "--tray mode is only available on macOS and Windows desktop builds compiled with the 'tray' feature"
    )]
    UnsupportedPlatform,

    /// Native tray icon initialization failed.
    #[error("failed to initialize system tray: {0}")]
    Init(String),
}

/// Returns `true` if this binary was compiled with native desktop tray support.
#[must_use]
pub const fn is_tray_supported() -> bool {
    cfg!(all(
        feature = "tray",
        any(target_os = "macos", target_os = "windows")
    ))
}

/// Live status displayed in the menu bar / system tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayStatus {
    /// Actual bound socket address of the HTTP server.
    pub listen_addr: SocketAddr,
    /// Total indexed media items in the database.
    pub media_count: i64,
    /// Whether a library scan is currently running.
    pub scanning: bool,
    /// Whether Launch at Login is currently enabled.
    pub autostart_enabled: bool,
}

impl TrayStatus {
    /// Construct a new [`TrayStatus`].
    #[must_use]
    pub const fn new(listen_addr: SocketAddr, media_count: i64, autostart_enabled: bool) -> Self {
        Self {
            listen_addr,
            media_count,
            scanning: false,
            autostart_enabled,
        }
    }

    /// Host string shown in the status summary (maps wildcard `0.0.0.0`/`::` to `127.0.0.1`).
    #[must_use]
    pub fn display_host(&self) -> String {
        match self.listen_addr.ip() {
            IpAddr::V4(ip) if ip == Ipv4Addr::UNSPECIFIED => "127.0.0.1".to_owned(),
            IpAddr::V6(ip) if ip == Ipv6Addr::UNSPECIFIED => "127.0.0.1".to_owned(),
            ip => ip.to_string(),
        }
    }

    /// Local Web UI URL opened by "Open Web UI" (`http://127.0.0.1:<port>`).
    #[must_use]
    pub fn web_ui_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.listen_addr.port())
    }

    /// Human-readable status summary row shown at the top of the tray menu.
    ///
    /// Example: `Running · 127.0.0.1:8096 · 42 items`
    #[must_use]
    pub fn status_line(&self) -> String {
        let state = if self.scanning {
            "Scanning…"
        } else {
            "Running"
        };
        let unit = if self.media_count == 1 {
            "item"
        } else {
            "items"
        };
        format!(
            "{state} · {}:{} · {} {unit}",
            self.display_host(),
            self.listen_addr.port(),
            self.media_count
        )
    }

    /// Tooltip displayed when hovering over the tray icon.
    #[must_use]
    pub fn tooltip(&self) -> String {
        format!("Caramel Media Server — {}", self.status_line())
    }
}

/// Actions dispatched from the native tray menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// Open `http://127.0.0.1:<port>` in the default browser.
    OpenWebUi,
    /// Trigger an incremental scan across every configured library.
    ScanAllLibraries,
    /// Toggle macOS LaunchAgent (`Launch at Login`).
    ToggleLaunchAtLogin,
    /// Gracefully shut down the HTTP server and exit.
    Quit,
}

impl TrayAction {
    /// Map a native menu item identifier to a [`TrayAction`].
    #[must_use]
    pub fn from_menu_id(id: &str) -> Option<Self> {
        match id {
            MENU_ID_OPEN_UI => Some(Self::OpenWebUi),
            MENU_ID_SCAN_ALL => Some(Self::ScanAllLibraries),
            MENU_ID_AUTOSTART => Some(Self::ToggleLaunchAtLogin),
            MENU_ID_QUIT => Some(Self::Quit),
            _ => None,
        }
    }

    /// Return the stable menu item identifier for this action.
    #[must_use]
    pub const fn menu_id(self) -> &'static str {
        match self {
            Self::OpenWebUi => MENU_ID_OPEN_UI,
            Self::ScanAllLibraries => MENU_ID_SCAN_ALL,
            Self::ToggleLaunchAtLogin => MENU_ID_AUTOSTART,
            Self::Quit => MENU_ID_QUIT,
        }
    }
}

/// Summary of a "Scan All Libraries" run triggered from the tray menu.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ScanAllSummary {
    pub libraries_scanned: usize,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub errors: usize,
    pub total_media_items: i64,
}

/// Run [`caramel_scanner::scan_library`] across all libraries stored in `db`.
pub async fn scan_all_libraries(
    db: &Database,
) -> Result<ScanAllSummary, caramel_core::CaramelError> {
    let libraries = db.list_libraries().await?;
    let mut summary = ScanAllSummary::default();

    for library in &libraries {
        match scan_library(db, library).await {
            Ok(report) => {
                summary.libraries_scanned += 1;
                summary.added += report.added;
                summary.updated += report.updated;
                summary.removed += report.removed;
                info!(
                    library = %library.name,
                    added = report.added,
                    updated = report.updated,
                    removed = report.removed,
                    duration_ms = report.duration_ms,
                    "tray scan complete"
                );
            }
            Err(err) => {
                summary.errors += 1;
                error!(library = %library.name, error = %err, "tray scan failed");
            }
        }
    }

    summary.total_media_items = db.count_media_items().await?;
    Ok(summary)
}

/// Build the OS command used to open a URL in the user's default web browser.
#[must_use]
pub fn open_browser_command(url: &str) -> (&'static str, Vec<String>) {
    if cfg!(target_os = "macos") {
        ("open", vec![url.to_owned()])
    } else if cfg!(target_os = "windows") {
        (
            "cmd",
            vec![
                "/C".to_owned(),
                "start".to_owned(),
                String::new(),
                url.to_owned(),
            ],
        )
    } else {
        ("xdg-open", vec![url.to_owned()])
    }
}

/// Open `url` in the system's default browser without blocking the caller.
pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    let (program, args) = open_browser_command(url);
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

/// Runtime parameters passed to [`run_tray_loop`].
#[derive(Debug, Clone)]
pub struct TrayRuntimeConfig {
    /// Bound HTTP listen address of the running server.
    pub listen_addr: SocketAddr,
    /// Initial indexed media count for the status line.
    pub initial_media_count: i64,
    /// Optional config file path forwarded to the LaunchAgent plist.
    pub config_path: Option<PathBuf>,
    /// Optional explicit `--port` override forwarded to the LaunchAgent plist.
    pub port_override: Option<u16>,
    /// Current executable path used when installing the LaunchAgent plist.
    pub executable_path: PathBuf,
}

/// Run the native OS menu bar / system tray event loop on the main thread.
///
/// On builds without desktop tray support (such as headless Linux / Synology NAS),
/// this immediately returns [`TrayError::UnsupportedPlatform`].
#[cfg(not(all(feature = "tray", any(target_os = "macos", target_os = "windows"))))]
pub fn run_tray_loop(
    _config: TrayRuntimeConfig,
    _db: Database,
    _rt_handle: tokio::runtime::Handle,
    _shutdown_tx: tokio::sync::oneshot::Sender<()>,
    _server_done_rx: tokio::sync::oneshot::Receiver<()>,
    _server_thread: std::thread::JoinHandle<()>,
) -> Result<(), TrayError> {
    warn!("--tray requested on a build without desktop tray support");
    Err(TrayError::UnsupportedPlatform)
}

/// Run the native macOS / Windows menu bar & system tray event loop on the main thread.
#[cfg(all(feature = "tray", any(target_os = "macos", target_os = "windows")))]
pub fn run_tray_loop(
    config: TrayRuntimeConfig,
    db: Database,
    rt_handle: tokio::runtime::Handle,
    shutdown_tx: tokio::sync::oneshot::Sender<()>,
    server_done_rx: tokio::sync::oneshot::Receiver<()>,
    server_thread: std::thread::JoinHandle<()>,
) -> Result<(), TrayError> {
    use std::time::Duration;

    use tao::event::{Event, StartCause};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIconBuilder};

    // macOS: black candy silhouette with the C cut out, drawn as a template image so the
    // menu bar tints it for light and dark mode. Windows: the orange candy in colour.
    #[cfg(target_os = "macos")]
    const TRAY_ICON_RGBA: &[u8] = include_bytes!("../assets/tray_icon_template_70x44.rgba");
    #[cfg(target_os = "macos")]
    const TRAY_ICON_SIZE: (u32, u32) = (70, 44);
    #[cfg(not(target_os = "macos"))]
    const TRAY_ICON_RGBA: &[u8] = include_bytes!("../assets/tray_icon_64x64.rgba");
    #[cfg(not(target_os = "macos"))]
    const TRAY_ICON_SIZE: (u32, u32) = (64, 64);

    #[derive(Debug)]
    enum TrayUserEvent {
        MenuClick(String),
        StatusUpdated { media_count: i64, scanning: bool },
        ServerStopped,
    }

    let icon = Icon::from_rgba(TRAY_ICON_RGBA.to_vec(), TRAY_ICON_SIZE.0, TRAY_ICON_SIZE.1)
        .map_err(|err| TrayError::Init(format!("invalid tray icon RGBA buffer: {err}")))?;

    #[cfg(target_os = "macos")]
    let mut event_loop = EventLoopBuilder::<TrayUserEvent>::with_user_event().build();
    #[cfg(not(target_os = "macos"))]
    let event_loop = EventLoopBuilder::<TrayUserEvent>::with_user_event().build();

    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        // Pure menu-bar accessory app: no Dock icon and no empty application menu.
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }

    let autostart_enabled = crate::autostart::is_enabled();
    let mut status = TrayStatus::new(
        config.listen_addr,
        config.initial_media_count,
        autostart_enabled,
    );

    let status_item = MenuItem::with_id(MENU_ID_STATUS, status.status_line(), false, None);
    let open_ui_item = MenuItem::with_id(MENU_ID_OPEN_UI, "Open Web UI", true, None);
    let scan_all_item = MenuItem::with_id(MENU_ID_SCAN_ALL, "Scan All Libraries", true, None);
    let autostart_item = CheckMenuItem::with_id(
        MENU_ID_AUTOSTART,
        "Launch at Login",
        true,
        status.autostart_enabled,
        None,
    );
    let quit_item = MenuItem::with_id(MENU_ID_QUIT, "Quit Caramel", true, None);

    let menu = Menu::new();
    menu.append_items(&[
        &status_item,
        &PredefinedMenuItem::separator(),
        &open_ui_item,
        &scan_all_item,
        &autostart_item,
        &PredefinedMenuItem::separator(),
        &quit_item,
    ])
    .map_err(|err| TrayError::Init(format!("failed to build tray menu: {err}")))?;

    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(status.tooltip())
        .with_icon(icon)
        .with_icon_as_template(cfg!(target_os = "macos"))
        .build()
        .map_err(|err| TrayError::Init(format!("failed to create tray icon: {err}")))?;

    let menu_proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let _ = menu_proxy.send_event(TrayUserEvent::MenuClick(event.id.0));
    })));

    // Notify the event loop if the server exits externally (e.g. SIGTERM / Ctrl+C).
    // A plain thread, not a tokio task: the HTTP thread drops the runtime right after
    // signalling, which would cancel a task before it could forward the event.
    let stop_proxy = event_loop.create_proxy();
    std::thread::Builder::new()
        .name("caramel-tray-stop".to_owned())
        .spawn(move || {
            let _ = server_done_rx.blocking_recv();
            let _ = stop_proxy.send_event(TrayUserEvent::ServerStopped);
        })
        .map_err(|err| TrayError::Init(format!("failed to start the stop watcher: {err}")))?;

    // Periodically refresh the media count in the menu status line.
    let refresh_proxy = event_loop.create_proxy();
    let refresh_db = db.clone();
    rt_handle.spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(10));
        interval.tick().await; // skip immediate tick
        loop {
            interval.tick().await;
            if let Ok(count) = refresh_db.count_media_items().await
                && refresh_proxy
                    .send_event(TrayUserEvent::StatusUpdated {
                        media_count: count,
                        scanning: false,
                    })
                    .is_err()
            {
                break;
            }
        }
    });

    let scan_proxy = event_loop.create_proxy();
    let mut shutdown_tx = Some(shutdown_tx);
    let mut server_thread = Some(server_thread);
    let mut tray_icon_slot = Some(tray_icon);

    info!(
        url = %status.web_ui_url(),
        "Caramel system tray active"
    );

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::UserEvent(TrayUserEvent::StatusUpdated {
                media_count,
                scanning,
            }) => {
                // Do not clobber an active scan indicator during a periodic tick.
                if scanning || !status.scanning {
                    status.media_count = media_count;
                    status.scanning = scanning;
                } else {
                    status.media_count = media_count;
                }
                status_item.set_text(status.status_line());
                if let Some(icon) = tray_icon_slot.as_ref() {
                    let _ = icon.set_tooltip(Some(status.tooltip()));
                }
            }
            Event::UserEvent(TrayUserEvent::MenuClick(id)) => {
                let Some(action) = TrayAction::from_menu_id(&id) else {
                    return;
                };
                match action {
                    TrayAction::OpenWebUi => {
                        let url = status.web_ui_url();
                        if let Err(err) = open_in_browser(&url) {
                            warn!(%url, error = %err, "failed to open Web UI in browser");
                        }
                    }
                    TrayAction::ScanAllLibraries => {
                        if status.scanning {
                            return;
                        }
                        status.scanning = true;
                        status_item.set_text(status.status_line());
                        if let Some(icon) = tray_icon_slot.as_ref() {
                            let _ = icon.set_tooltip(Some(status.tooltip()));
                        }

                        let db_scan = db.clone();
                        let proxy = scan_proxy.clone();
                        let fallback_count = status.media_count;
                        rt_handle.spawn(async move {
                            let new_count = match scan_all_libraries(&db_scan).await {
                                Ok(summary) => summary.total_media_items,
                                Err(err) => {
                                    error!(error = %err, "failed to scan libraries from tray");
                                    fallback_count
                                }
                            };
                            let _ = proxy.send_event(TrayUserEvent::StatusUpdated {
                                media_count: new_count,
                                scanning: false,
                            });
                        });
                    }
                    TrayAction::ToggleLaunchAtLogin => {
                        let desired = !status.autostart_enabled;
                        match crate::autostart::set_enabled(
                            desired,
                            &config.executable_path,
                            config.config_path.as_deref(),
                            config.port_override,
                        ) {
                            Ok(actual) => {
                                status.autostart_enabled = actual;
                                autostart_item.set_checked(actual);
                                info!(enabled = actual, "updated Launch at Login setting");
                            }
                            Err(err) => {
                                warn!(error = %err, "failed to update Launch at Login");
                                autostart_item.set_checked(status.autostart_enabled);
                            }
                        }
                    }
                    TrayAction::Quit => {
                        info!("Quit requested from system tray, shutting down Caramel");
                        if let Some(tx) = shutdown_tx.take() {
                            let _ = tx.send(());
                        }
                        if let Some(handle) = server_thread.take() {
                            let _ = handle.join();
                        }
                        // Drop tray icon before exiting so the OS removes it immediately.
                        let _ = tray_icon_slot.take();
                        *control_flow = ControlFlow::Exit;
                    }
                }
            }
            Event::UserEvent(TrayUserEvent::ServerStopped) => {
                if let Some(handle) = server_thread.take() {
                    let _ = handle.join();
                }
                let _ = tray_icon_slot.take();
                info!("HTTP server stopped, quitting the menu bar app");
                // In a LSUIElement app bundle, `ControlFlow::Exit` alone left the process
                // (and its menu bar icon) alive after SIGTERM: exit explicitly.
                std::process::exit(0);
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::*;

    #[test]
    fn formats_status_line_and_tooltip() {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8096);
        let mut status = TrayStatus::new(addr, 42, false);

        assert_eq!(status.display_host(), "127.0.0.1");
        assert_eq!(status.web_ui_url(), "http://127.0.0.1:8096");
        assert_eq!(status.status_line(), "Running · 127.0.0.1:8096 · 42 items");
        assert_eq!(
            status.tooltip(),
            "Caramel Media Server — Running · 127.0.0.1:8096 · 42 items"
        );

        status.media_count = 1;
        assert_eq!(status.status_line(), "Running · 127.0.0.1:8096 · 1 item");

        status.scanning = true;
        assert_eq!(status.status_line(), "Scanning… · 127.0.0.1:8096 · 1 item");
    }

    #[test]
    fn preserves_explicit_bind_ip_in_status_line() {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)), 9000);
        let status = TrayStatus::new(addr, 0, true);

        assert_eq!(status.display_host(), "192.168.1.50");
        assert_eq!(status.web_ui_url(), "http://127.0.0.1:9000");
        assert_eq!(
            status.status_line(),
            "Running · 192.168.1.50:9000 · 0 items"
        );
    }

    #[test]
    fn dispatches_known_and_unknown_menu_ids() {
        assert_eq!(
            TrayAction::from_menu_id(MENU_ID_OPEN_UI),
            Some(TrayAction::OpenWebUi)
        );
        assert_eq!(
            TrayAction::from_menu_id(MENU_ID_SCAN_ALL),
            Some(TrayAction::ScanAllLibraries)
        );
        assert_eq!(
            TrayAction::from_menu_id(MENU_ID_AUTOSTART),
            Some(TrayAction::ToggleLaunchAtLogin)
        );
        assert_eq!(
            TrayAction::from_menu_id(MENU_ID_QUIT),
            Some(TrayAction::Quit)
        );
        assert_eq!(TrayAction::from_menu_id(MENU_ID_STATUS), None);
        assert_eq!(TrayAction::from_menu_id("unknown.id"), None);

        for action in [
            TrayAction::OpenWebUi,
            TrayAction::ScanAllLibraries,
            TrayAction::ToggleLaunchAtLogin,
            TrayAction::Quit,
        ] {
            assert_eq!(TrayAction::from_menu_id(action.menu_id()), Some(action));
        }
    }

    #[test]
    fn builds_platform_browser_command() {
        let (program, args) = open_browser_command("http://127.0.0.1:8096");
        if cfg!(target_os = "macos") {
            assert_eq!(program, "open");
            assert_eq!(args, vec!["http://127.0.0.1:8096"]);
        } else if cfg!(target_os = "windows") {
            assert_eq!(program, "cmd");
            assert_eq!(args, vec!["/C", "start", "", "http://127.0.0.1:8096"]);
        } else {
            assert_eq!(program, "xdg-open");
            assert_eq!(args, vec!["http://127.0.0.1:8096"]);
        }
    }

    #[tokio::test]
    async fn scan_all_libraries_runs_on_empty_database() {
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("in-memory db");
        let summary = scan_all_libraries(&db).await.expect("scan all");
        assert_eq!(summary.libraries_scanned, 0);
        assert_eq!(summary.total_media_items, 0);
        assert_eq!(summary.errors, 0);
    }
}
