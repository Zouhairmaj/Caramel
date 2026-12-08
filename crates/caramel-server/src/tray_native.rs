//! Native menu bar icon + menu (CAR-147), macOS and Windows only.
//!
//! macOS: a click on the candy icon opens a real `NSMenu` built in Swift (crate
//! `caramel-macos-menu`, Kite page « MAC — style macOS 27 »). It receives [`PanelState`]
//! as JSON and sends back [`PanelAction`] JSON.
//!
//! Windows: a click opens a small borderless window above the icon holding a system
//! webview (WebView2) showing `assets/tray/panel.html`; it is created when the panel
//! opens and destroyed when it closes, so nothing stays in memory while idle.
//! The panel talks to Rust with `window.ipc.postMessage(json)` ([`PanelAction`]) and is
//! redrawn with `window.caramel.render(state)` ([`PanelState`]).

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use caramel_db::Database;
use caramel_scanner::scan_library;
#[cfg(target_os = "windows")]
use tao::dpi::{LogicalSize, PhysicalPosition};
#[cfg(target_os = "windows")]
use tao::event::WindowEvent;
use tao::event::{Event, StartCause};
#[cfg(target_os = "windows")]
use tao::event_loop::EventLoopWindowTarget;
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
#[cfg(target_os = "windows")]
use tao::window::{Window, WindowBuilder};
use tracing::{error, info, warn};
#[cfg(target_os = "windows")]
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
#[cfg(target_os = "windows")]
use wry::{WebView, WebViewBuilder};

use crate::tray::{
    TrayError, TrayRuntimeConfig, TrayServer, TrayStatus, copy_to_clipboard, open_in_browser,
    open_path,
};
use crate::tray_panel::{
    MissingFolder, NowPlaying, PanelAction, PanelLibrary, PanelPhase, PanelState, RELEASES_URL,
    TrayIconKind, episode_subtitle, lan_ip, local_url, missing_folders, percent,
};
#[cfg(target_os = "windows")]
use crate::tray_panel::{PANEL_WIDTH, panel_page};

/// How often the panel data (counts, now playing, folders, network) is refreshed.
const REFRESH_EVERY: Duration = Duration::from_secs(5);
/// A progress saved this recently counts as "now playing".
const PLAYING_WINDOW_SECS: i64 = 45;
/// Longest wait for the HTTP server to stop after Quit or Restart before leaving anyway.
/// The server itself gives open connections a few seconds (`SHUTDOWN_GRACE` in `main.rs`).
const STOP_TIMEOUT: Duration = Duration::from_secs(6);
/// Spinning ring frame duration.
const SPIN_FRAME: Duration = Duration::from_millis(110);
/// Gap between the icon and the panel, in logical pixels.
#[cfg(target_os = "windows")]
const PANEL_GAP: f64 = 6.0;
/// Height used until the page reports its own (logical pixels).
#[cfg(target_os = "windows")]
const DEFAULT_PANEL_HEIGHT: f64 = 420.0;

/// Data gathered off the main thread.
#[derive(Debug)]
struct Snapshot {
    media_count: i64,
    users: i64,
    libraries: Vec<PanelLibrary>,
    missing: Vec<MissingFolder>,
    now_playing: Vec<NowPlaying>,
    local_url: Option<String>,
    offline: bool,
}

#[derive(Debug)]
enum UserEvent {
    Tray(TrayIconEvent),
    Panel(PanelAction),
    Refreshed(Box<Snapshot>),
    ScanProgress {
        library: String,
        index: usize,
        total: usize,
    },
    ScanDone,
    ServerStopped,
}

/// What Quit or Restart asked for, done once the HTTP server has stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterStop {
    Quit,
    Restart,
}

#[cfg(target_os = "windows")]
struct Panel {
    window: Window,
    webview: WebView,
    /// Tray icon rectangle (physical pixels) the panel is attached to.
    anchor: tray_icon::Rect,
    shown: bool,
}

/// The macOS menu is native: there is never a panel window.
#[cfg(target_os = "macos")]
enum Panel {}

pub fn run(
    config: TrayRuntimeConfig,
    server: Option<TrayServer>,
    stopped: Option<String>,
    rt: tokio::runtime::Handle,
) -> Result<(), TrayError> {
    let windows = cfg!(target_os = "windows");

    #[cfg(target_os = "macos")]
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    #[cfg(not(target_os = "macos"))]
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        // Pure menu bar accessory app: no Dock icon and no application menu.
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }

    let phase = match &stopped {
        Some(reason) => PanelPhase::Stopped {
            reason: reason.clone(),
        },
        None => PanelPhase::Running,
    };
    let mut state = PanelState::new(phase, crate::autostart::is_enabled());
    state.media_count = config.initial_media_count;
    state.local_url = local_url(config.listen_addr, lan_ip());
    state.port = config.listen_addr.port();
    state.offline = lan_ip().is_none();

    let first_icon = icon_for(state.icon(), windows, 0)?;
    let builder = TrayIconBuilder::new().with_tooltip(state.tooltip());
    // Windows: the candy in colour. macOS: a template icon drawn in the menu bar's colour
    // (`with_icon_templated` only exists on macOS).
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(first_icon);
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(first_icon);
    // Windows, right click: a plain native menu, so there is always something to use even
    // if the drawn panel (left click) cannot be shown.
    #[cfg(target_os = "windows")]
    let builder = {
        let fallback_menu = Menu::new();
        fallback_menu
            .append_items(&[
                &MenuItem::with_id("open_ui", "Open Caramel", true, None),
                &MenuItem::with_id("scan_all", "Scan All Libraries", true, None),
                &MenuItem::with_id("show_logs", "Show Logs", true, None),
                &PredefinedMenuItem::separator(),
                &MenuItem::with_id("quit", "Quit Caramel", true, None),
            ])
            .map_err(|err| TrayError::Init(format!("failed to build the fallback menu: {err}")))?;
        builder
            .with_menu(Box::new(fallback_menu))
            .with_menu_on_left_click(false)
    };
    let tray = builder
        .build()
        .map_err(|err| TrayError::Init(format!("failed to create tray icon: {err}")))?;

    // macOS: the native menu (Swift) opens on the icon, left or right click alike.
    #[cfg(target_os = "macos")]
    {
        let action_proxy = event_loop.create_proxy();
        let attached = caramel_macos_menu::init(&tray, move |raw| {
            if let Some(action) = PanelAction::parse(&raw) {
                let _ = action_proxy.send_event(UserEvent::Panel(action));
            }
        });
        if !attached {
            return Err(TrayError::Init(
                "the menu bar item has no status item".to_owned(),
            ));
        }
        caramel_macos_menu::update(&state.to_json());
    }

    let proxy = event_loop.create_proxy();
    TrayIconEvent::set_event_handler(Some(move |event| {
        let _ = proxy.send_event(UserEvent::Tray(event));
    }));
    #[cfg(target_os = "windows")]
    let menu_proxy = event_loop.create_proxy();
    #[cfg(target_os = "windows")]
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let raw = format!(r#"{{"action":"{}"}}"#, event.id().0);
        if let Some(action) = PanelAction::parse(&raw) {
            info!(item = %event.id().0, "fallback menu item chosen");
            let _ = menu_proxy.send_event(UserEvent::Panel(action));
        }
    })));

    let db = server.as_ref().map(|s| s.db.clone());
    let mut shutdown_tx = None;
    let mut server_thread = None;
    if let Some(server) = server {
        shutdown_tx = Some(server.shutdown_tx);
        server_thread = Some(server.server_thread);
        // Quit the app when the server stops on its own (SIGTERM, fatal error).
        // A plain thread, not a tokio task: the HTTP thread drops the runtime right
        // after signalling, which would cancel a task before it forwards the event.
        let stop_proxy = event_loop.create_proxy();
        let done_rx = server.server_done_rx;
        std::thread::Builder::new()
            .name("caramel-tray-stop".to_owned())
            .spawn(move || {
                let _ = done_rx.blocking_recv();
                let _ = stop_proxy.send_event(UserEvent::ServerStopped);
            })
            .map_err(|err| TrayError::Init(format!("failed to start the stop watcher: {err}")))?;
    }

    if let Some(db) = db.clone() {
        let refresh_proxy = event_loop.create_proxy();
        let listen_addr = config.listen_addr;
        rt.spawn(async move {
            let mut interval = tokio::time::interval(REFRESH_EVERY);
            loop {
                interval.tick().await;
                let snapshot = snapshot(&db, listen_addr).await;
                if refresh_proxy
                    .send_event(UserEvent::Refreshed(Box::new(snapshot)))
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    let web_url = TrayStatus::new(config.listen_addr, 0, false).web_ui_url();
    let proxy = event_loop.create_proxy();
    let mut panel: Option<Panel> = None;
    #[cfg(target_os = "windows")]
    let mut closed_at: Option<Instant> = None;
    let mut spin_frame = 0usize;
    let mut shown_icon = state.icon();
    let mut tray_slot = Some(tray);
    let mut after_stop: Option<AfterStop> = None;

    info!(url = %web_url, "Caramel menu bar app active");
    // CARAMEL_TRAY_OPEN_PANEL=1 opens the panel at launch, without a click: used by the
    // Windows CI job that captures the real panel on a GitHub Windows machine.
    #[cfg(target_os = "windows")]
    let open_at_launch = std::env::var("CARAMEL_TRAY_OPEN_PANEL").ok().as_deref() == Some("1");

    event_loop.run(move |event, _target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            #[cfg(target_os = "windows")]
            Event::NewEvents(StartCause::Init) if open_at_launch => {
                let rect = tray_slot
                    .as_ref()
                    .and_then(tray_icon::TrayIcon::rect)
                    .unwrap_or_default();
                info!(
                    x = rect.position.x,
                    y = rect.position.y,
                    "opening the panel at launch"
                );
                panel = open_panel(_target, &proxy, rect, windows, &state);
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                spin_frame = spin_frame.wrapping_add(1);
            }
            Event::UserEvent(UserEvent::Refreshed(snap)) => {
                state.media_count = snap.media_count;
                state.users = snap.users;
                state.first_run = snap.users == 0;
                state.libraries = snap.libraries;
                state.missing_folders = snap.missing;
                state.now_playing = snap.now_playing;
                state.local_url = snap.local_url;
                state.offline = snap.offline;
                push_state(panel.as_ref(), &state);
            }
            Event::UserEvent(UserEvent::ScanProgress {
                library,
                index,
                total,
            }) => {
                state.phase = PanelPhase::Scanning {
                    library,
                    index,
                    total,
                };
                push_state(panel.as_ref(), &state);
            }
            Event::UserEvent(UserEvent::ScanDone) => {
                if matches!(state.phase, PanelPhase::Scanning { .. }) {
                    state.phase = PanelPhase::Running;
                }
                push_state(panel.as_ref(), &state);
            }
            // Native menus open on mouse down.
            #[cfg(target_os = "macos")]
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click {
                button: MouseButton::Left | MouseButton::Right,
                button_state: MouseButtonState::Down,
                ..
            })) => {
                info!("menu bar icon clicked");
                caramel_macos_menu::show();
            }
            #[cfg(target_os = "windows")]
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click {
                rect,
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            })) => {
                info!(open = panel.is_some(), "menu bar icon clicked");
                // The click that closed the panel (focus lost) must not reopen it.
                let just_closed =
                    closed_at.is_some_and(|t| t.elapsed() < Duration::from_millis(350));
                if panel.is_some() {
                    panel = None;
                    closed_at = Some(Instant::now());
                } else if !just_closed {
                    panel = open_panel(_target, &proxy, rect, windows, &state);
                }
            }
            Event::UserEvent(UserEvent::Tray(_)) => {}
            #[cfg(target_os = "windows")]
            Event::WindowEvent {
                event: WindowEvent::Focused(false),
                ..
            } => {
                if panel.as_ref().is_some_and(|p| p.shown) {
                    panel = None;
                    closed_at = Some(Instant::now());
                }
            }
            Event::UserEvent(UserEvent::Panel(action)) => match action {
                PanelAction::Ready => {
                    info!("menu bar panel page loaded");
                    push_state(panel.as_ref(), &state);
                }
                PanelAction::Resize { height } => {
                    info!(height, "menu bar panel measured");
                    #[cfg(target_os = "windows")]
                    if let Some(p) = panel.as_mut() {
                        place_panel(p, height, windows);
                    }
                }
                PanelAction::Refresh => {
                    if let Some(db) = db.clone() {
                        let refresh_proxy = proxy.clone();
                        let listen_addr = config.listen_addr;
                        rt.spawn(async move {
                            let snapshot = snapshot(&db, listen_addr).await;
                            let _ =
                                refresh_proxy.send_event(UserEvent::Refreshed(Box::new(snapshot)));
                        });
                    }
                }
                PanelAction::Close => panel = None,
                // The web UI only answers while the server runs (the menus grey these
                // entries out too; the Windows right-click menu cannot).
                PanelAction::OpenUi | PanelAction::OpenPath { .. }
                    if !state.phase.serves_web_ui() =>
                {
                    info!("web UI not opened: the server is not running");
                }
                PanelAction::OpenUi => {
                    panel = None;
                    open_url(&web_url);
                }
                PanelAction::OpenPath { path } => {
                    panel = None;
                    open_url(&format!("{web_url}{path}"));
                }
                PanelAction::Copy { text } => {
                    if let Err(err) = copy_to_clipboard(&text) {
                        warn!(error = %err, "failed to copy to the clipboard");
                    }
                }
                PanelAction::ShowLogs => {
                    panel = None;
                    let target_path: PathBuf = config
                        .log_file
                        .clone()
                        .filter(|p| p.exists())
                        .unwrap_or_else(|| config.data_dir.clone());
                    if let Err(err) = open_path(&target_path) {
                        warn!(error = %err, "failed to open the logs");
                    }
                }
                PanelAction::CheckUpdates => {
                    panel = None;
                    open_url(RELEASES_URL);
                }
                PanelAction::ToggleAutostart => {
                    let desired = !state.autostart;
                    match crate::autostart::set_enabled(
                        desired,
                        &config.executable_path,
                        config.config_path.as_deref(),
                        config.port_override,
                    ) {
                        Ok(actual) => state.autostart = actual,
                        Err(err) => warn!(error = %err, "failed to update Launch at Login"),
                    }
                    push_state(panel.as_ref(), &state);
                }
                PanelAction::ScanAll | PanelAction::ScanLibrary { .. } => {
                    if state.phase != PanelPhase::Running {
                        return;
                    }
                    if let Some(db) = db.clone() {
                        let only = match action {
                            PanelAction::ScanLibrary { id } => Some(id),
                            _ => None,
                        };
                        state.phase = PanelPhase::Scanning {
                            library: "libraries".to_owned(),
                            index: 0,
                            total: 0,
                        };
                        push_state(panel.as_ref(), &state);
                        let scan_proxy = proxy.clone();
                        rt.spawn(async move { scan(&db, only, &scan_proxy).await });
                    }
                }
                PanelAction::Restart => {
                    info!("Restart requested from the menu bar");
                    state.phase = PanelPhase::Starting;
                    push_state(panel.as_ref(), &state);
                    // The rest happens on `ServerStopped`: this thread draws the menu and
                    // must not wait for the server (a film being streamed keeps it busy).
                    if request_stop(&mut shutdown_tx, &proxy) {
                        after_stop = Some(AfterStop::Restart);
                    } else {
                        restart_process(&config);
                        let _ = tray_slot.take();
                        std::process::exit(0);
                    }
                }
                PanelAction::Quit => {
                    info!("Quit requested from the menu bar, shutting down Caramel");
                    panel = None;
                    // The icon leaves at once; the process follows on `ServerStopped`.
                    let _ = tray_slot.take();
                    if request_stop(&mut shutdown_tx, &proxy) {
                        after_stop = Some(AfterStop::Quit);
                    } else {
                        std::process::exit(0);
                    }
                }
            },
            Event::UserEvent(UserEvent::ServerStopped) => {
                // Never wait here: after `STOP_TIMEOUT` the thread may still be busy.
                if let Some(handle) = server_thread.take()
                    && handle.is_finished()
                {
                    let _ = handle.join();
                }
                if after_stop == Some(AfterStop::Restart) {
                    restart_process(&config);
                }
                let _ = tray_slot.take();
                info!("HTTP server stopped, quitting the menu bar app");
                // `ControlFlow::Exit` alone can leave a LSUIElement app (and its icon) alive.
                std::process::exit(0);
            }
            _ => {}
        }

        // Menu bar icon follows the state; the loading ring spins.
        let icon = state.icon();
        if let Some(tray) = tray_slot.as_ref()
            && (icon != shown_icon || icon == TrayIconKind::Loading)
        {
            if let Ok(image) = icon_for(icon, windows, spin_frame) {
                #[cfg(not(target_os = "macos"))]
                let _ = tray.set_icon(Some(image));
                #[cfg(target_os = "macos")]
                let _ = tray.set_icon_templated(Some(image));
            }
            let _ = tray.set_tooltip(Some(state.tooltip()));
            shown_icon = icon;
        }
        if icon == TrayIconKind::Loading {
            *control_flow = ControlFlow::WaitUntil(Instant::now() + SPIN_FRAME);
        }
    });
}

fn icon_for(kind: TrayIconKind, windows: bool, frame: usize) -> Result<Icon, TrayError> {
    let image = kind.image(windows, frame);
    Icon::from_rgba(image.rgba.to_vec(), image.width, image.height)
        .map_err(|err| TrayError::Init(format!("invalid tray icon: {err}")))
}

fn open_url(url: &str) {
    if let Err(err) = open_in_browser(url) {
        warn!(%url, error = %err, "failed to open the browser");
    }
}

/// Ask the HTTP server to stop, without waiting for it: `UserEvent::ServerStopped` follows
/// when it has stopped, or after [`STOP_TIMEOUT`] if it has not. Returns `false` when there
/// is no server to stop (never started, or already asked).
fn request_stop(
    shutdown_tx: &mut Option<tokio::sync::oneshot::Sender<()>>,
    proxy: &EventLoopProxy<UserEvent>,
) -> bool {
    let Some(tx) = shutdown_tx.take() else {
        return false;
    };
    let _ = tx.send(());
    let watchdog = proxy.clone();
    let spawned = std::thread::Builder::new()
        .name("caramel-tray-stop-watchdog".to_owned())
        .spawn(move || {
            std::thread::sleep(STOP_TIMEOUT);
            let _ = watchdog.send_event(UserEvent::ServerStopped);
        });
    if let Err(err) = spawned {
        warn!(error = %err, "failed to start the stop watchdog");
    }
    true
}

/// Start Caramel again with the same arguments (the caller then exits).
fn restart_process(config: &TrayRuntimeConfig) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(err) = Command::new(&config.executable_path).args(&args).spawn() {
        error!(error = %err, "failed to restart Caramel");
    }
}

#[cfg(target_os = "macos")]
fn push_state(_panel: Option<&Panel>, state: &PanelState) {
    caramel_macos_menu::update(&state.to_json());
}

#[cfg(target_os = "windows")]
fn push_state(panel: Option<&Panel>, state: &PanelState) {
    if let Some(p) = panel {
        let js = format!(
            "window.caramel && window.caramel.render({});",
            state.to_json()
        );
        if let Err(err) = p.webview.evaluate_script(&js) {
            warn!(error = %err, "failed to update the menu bar panel");
        }
    }
}

/// Create the (hidden) panel window and its webview. It is shown once the page has
/// measured its height (`PanelAction::Resize`).
#[cfg(target_os = "windows")]
fn open_panel(
    target: &EventLoopWindowTarget<UserEvent>,
    proxy: &EventLoopProxy<UserEvent>,
    anchor: tray_icon::Rect,
    windows: bool,
    state: &PanelState,
) -> Option<Panel> {
    info!(
        x = anchor.position.x,
        y = anchor.position.y,
        "opening the menu bar panel"
    );
    let builder = WindowBuilder::new()
        .with_title("Caramel")
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_always_on_top(true)
        .with_visible(false)
        .with_inner_size(LogicalSize::new(PANEL_WIDTH, DEFAULT_PANEL_HEIGHT));
    #[cfg(target_os = "windows")]
    let builder = {
        use tao::platform::windows::WindowBuilderExtWindows;
        builder
            .with_skip_taskbar(true)
            .with_undecorated_shadow(true)
    };
    let window = match builder.build(target) {
        Ok(w) => w,
        Err(err) => {
            error!(error = %err, "failed to create the menu bar panel window");
            return None;
        }
    };
    info!("menu bar panel window created");
    let acrylic = windows_backdrop(&window);

    let ipc_proxy = proxy.clone();
    let html = panel_page(state, windows, acrylic);
    let webview = match WebViewBuilder::new()
        .with_html(html)
        .with_transparent(true)
        .with_ipc_handler(move |request| {
            if let Some(action) = PanelAction::parse(request.body()) {
                let _ = ipc_proxy.send_event(UserEvent::Panel(action));
            }
        })
        .build(&window)
    {
        Ok(w) => w,
        Err(err) => {
            error!(error = %err, "failed to create the menu bar panel webview");
            return None;
        }
    };

    info!("menu bar panel webview created");

    let mut panel = Panel {
        window,
        webview,
        anchor,
        shown: false,
    };
    // Show it at once: a hidden WebKit view may never draw or report its height, which
    // would keep the panel invisible. The page's own measure resizes it right after.
    place_panel(&mut panel, DEFAULT_PANEL_HEIGHT, windows);
    Some(panel)
}

/// Windows 11 look of the panel window: dark title theme (so the system draws the dark
/// Acrylic, border and shadow) and the Acrylic backdrop used by system flyouts. The
/// rounded 8 px corners come from the undecorated shadow. Returns whether Acrylic is on;
/// without it (Windows 10, Windows 11 before 22H2) the page paints a solid background.
#[cfg(target_os = "windows")]
fn windows_backdrop(window: &Window) -> bool {
    window.set_theme(Some(tao::window::Theme::Dark));
    match window_vibrancy::apply_acrylic(window, None) {
        Ok(()) => true,
        Err(err) => {
            info!(error = %err, "no Acrylic backdrop for the menu bar panel, solid background");
            false
        }
    }
}

/// Size the panel to its content and put it under (macOS) or above (Windows) the icon,
/// kept inside the screen.
#[cfg(target_os = "windows")]
fn place_panel(panel: &mut Panel, height: f64, windows: bool) {
    let scale = panel.window.scale_factor();
    let height = height.clamp(80.0, 900.0);
    panel
        .window
        .set_inner_size(LogicalSize::new(PANEL_WIDTH, height));

    let width_px = PANEL_WIDTH * scale;
    let height_px = height * scale;
    let gap = PANEL_GAP * scale;
    let icon = panel.anchor;
    let icon_center = icon.position.x + f64::from(icon.size.width) / 2.0;
    let mut x = icon_center - width_px / 2.0;
    let mut y = if windows {
        icon.position.y - height_px - gap
    } else {
        icon.position.y + f64::from(icon.size.height) + gap
    };
    if let Some(monitor) = panel.window.current_monitor() {
        let origin = monitor.position();
        let size = monitor.size();
        let min_x = f64::from(origin.x) + gap;
        let max_x = f64::from(origin.x) + f64::from(size.width) - width_px - gap;
        x = x.clamp(min_x, max_x.max(min_x));
        let min_y = f64::from(origin.y);
        y = y.max(min_y);
    }
    panel.window.set_outer_position(PhysicalPosition::new(x, y));
    if !panel.shown {
        panel.shown = true;
        panel.window.set_visible(true);
        panel.window.set_focus();
        info!(x, y, height, scale, "menu bar panel shown");
    }
}

async fn snapshot(db: &Database, listen_addr: std::net::SocketAddr) -> Snapshot {
    let media_count = db.count_media_items().await.unwrap_or(0);
    let users = db.count_users().await.unwrap_or(1);
    let libraries = db.list_libraries().await.unwrap_or_default();
    let missing = missing_folders(
        libraries
            .iter()
            .map(|l| (l.name.as_str(), l.root_path.as_str())),
    );
    let since = chrono::Utc::now() - chrono::Duration::seconds(PLAYING_WINDOW_SECS);
    let now_playing = db
        .list_active_playback(since, 5)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|p| NowPlaying {
            subtitle: episode_subtitle(
                p.series_title.as_deref(),
                p.season_number,
                p.episode_number,
            ),
            percent: percent(p.position_seconds, p.duration_seconds),
            user: p.user_name,
            title: p.title,
        })
        .collect();
    let lan = lan_ip();
    Snapshot {
        media_count,
        users,
        libraries: libraries
            .iter()
            .map(|l| PanelLibrary {
                id: l.id.to_string(),
                name: l.name.clone(),
            })
            .collect(),
        missing,
        now_playing,
        local_url: local_url(listen_addr, lan),
        offline: lan.is_none(),
    }
}

async fn scan(db: &Database, only: Option<String>, proxy: &EventLoopProxy<UserEvent>) {
    let libraries = match db.list_libraries().await {
        Ok(libs) => libs,
        Err(err) => {
            error!(error = %err, "failed to list libraries for the menu bar scan");
            let _ = proxy.send_event(UserEvent::ScanDone);
            return;
        }
    };
    let selected: Vec<_> = libraries
        .into_iter()
        .filter(|l| only.as_deref().is_none_or(|id| l.id.to_string() == id))
        .collect();
    let total = selected.len();
    for (i, library) in selected.iter().enumerate() {
        let _ = proxy.send_event(UserEvent::ScanProgress {
            library: library.name.clone(),
            index: i + 1,
            total,
        });
        match scan_library(db, library).await {
            Ok(report) => info!(
                library = %library.name,
                added = report.added,
                updated = report.updated,
                removed = report.removed,
                "menu bar scan complete"
            ),
            Err(err) => error!(library = %library.name, error = %err, "menu bar scan failed"),
        }
    }
    let _ = proxy.send_event(UserEvent::ScanDone);
}
