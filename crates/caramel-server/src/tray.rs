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
use tracing::{error, info};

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

/// Windows: start a console helper (`cmd`, `clip`, `reg`…) without opening a console
/// window. The installed app has no console of its own (`windows_subsystem`), so without
/// this flag every helper would flash a black window. Does nothing elsewhere.
pub fn no_console(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW` from the Win32 process creation flags.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Open `url` in the system's default browser without blocking the caller.
pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    let (program, args) = open_browser_command(url);
    let mut cmd = Command::new(program);
    no_console(&mut cmd)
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
    /// HTTP listen address (bound address when the server runs, configured one otherwise).
    pub listen_addr: SocketAddr,
    /// Initial indexed media count for the status line.
    pub initial_media_count: i64,
    /// Optional config file path forwarded to the LaunchAgent plist.
    pub config_path: Option<PathBuf>,
    /// Optional explicit `--port` override forwarded to the LaunchAgent plist.
    pub port_override: Option<u16>,
    /// Current executable path used when installing the LaunchAgent plist.
    pub executable_path: PathBuf,
    /// Log file opened by "Show Logs", when logs go to a file.
    pub log_file: Option<PathBuf>,
    /// Data folder, opened by "Show Logs" when there is no log file.
    pub data_dir: PathBuf,
}

/// The HTTP server running next to the menu bar app.
pub struct TrayServer {
    pub db: Database,
    pub shutdown_tx: tokio::sync::oneshot::Sender<()>,
    pub server_done_rx: tokio::sync::oneshot::Receiver<()>,
    pub server_thread: std::thread::JoinHandle<()>,
}

/// Short plain-words reason shown next to the « Stopped » pill when the server could not start.
#[must_use]
pub fn stopped_reason(error: &str, port: u16) -> String {
    let lower = error.to_ascii_lowercase();
    if lower.contains("address already in use")
        || lower.contains("addrinuse")
        || lower.contains("os error 48")
        || lower.contains("os error 98")
        || lower.contains("os error 10048")
    {
        format!("Port {port} in use")
    } else if lower.contains("permission denied") {
        "No access to data folder".to_owned()
    } else {
        "Could not start".to_owned()
    }
}

/// Copy text to the system clipboard (`pbcopy` on macOS, `clip` on Windows).
pub fn copy_to_clipboard(text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let program = if cfg!(target_os = "windows") {
        "clip"
    } else {
        "pbcopy"
    };
    let mut cmd = Command::new(program);
    let mut child = no_console(&mut cmd)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin.write_all(text.as_bytes())?;
    }
    child.wait()?;
    Ok(())
}

/// Open a file or folder with its default app (Console for `.log` on macOS).
pub fn open_path(path: &std::path::Path) -> std::io::Result<()> {
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = Command::new("explorer");
        c.arg(path);
        c
    } else {
        let mut c = Command::new("open");
        c.arg(path);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

/// Run the menu bar / system tray event loop.
///
/// On builds without desktop tray support (such as headless Linux / Synology NAS),
/// this immediately returns [`TrayError::UnsupportedPlatform`].
#[cfg(not(all(feature = "tray", any(target_os = "macos", target_os = "windows"))))]
pub fn run_tray_loop(
    _config: TrayRuntimeConfig,
    _server: Option<TrayServer>,
    _stopped: Option<String>,
    _rt_handle: tokio::runtime::Handle,
) -> Result<(), TrayError> {
    tracing::warn!("--tray requested on a build without desktop tray support");
    Err(TrayError::UnsupportedPlatform)
}

/// Run the native macOS menu bar / Windows notification area icon and its panel
/// (CAR-147) on the main thread. Never returns while the app runs.
#[cfg(all(feature = "tray", any(target_os = "macos", target_os = "windows")))]
pub fn run_tray_loop(
    config: TrayRuntimeConfig,
    server: Option<TrayServer>,
    stopped: Option<String>,
    rt_handle: tokio::runtime::Handle,
) -> Result<(), TrayError> {
    crate::tray_native::run(config, server, stopped, rt_handle)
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
