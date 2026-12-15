//! Menu bar panel (CAR-147): the small borderless window that opens under the Caramel
//! icon on macOS and Windows, drawn from the Kite mock-ups (pages MAC and WINDOWS).
//!
//! Everything here is platform-independent so it can be unit-tested on headless Linux:
//! the state sent to the panel as JSON, the actions it sends back, and which candy icon
//! the menu bar shows. The window itself lives in `tray.rs` behind the `tray` feature.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Panel HTML (inline CSS and JS), loaded in the webview each time the panel opens.
pub const PANEL_HTML: &str = include_str!("../assets/tray/panel.html");

/// Fonts of the Kite mock-ups (SIL OFL 1.1, latin subset from Fontsource), inlined in the
/// page so the panel looks the same on a Mac without them installed.
const FONT_SANS: &[u8] = include_bytes!("../assets/tray/fonts/PlusJakartaSans-latin.woff2");
const FONT_MONO: &[u8] = include_bytes!("../assets/tray/fonts/JetBrainsMono-latin.woff2");

/// `@font-face` rules for the two inlined fonts.
fn font_faces() -> String {
    use base64::Engine;
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    format!(
        "@font-face{{font-family:'Plus Jakarta Sans';font-weight:200 800;src:url(data:font/woff2;base64,{})format('woff2');}}\
         @font-face{{font-family:'JetBrains Mono';font-weight:100 800;src:url(data:font/woff2;base64,{})format('woff2');}}",
        b64(FONT_SANS),
        b64(FONT_MONO)
    )
}

/// Width of the panel in logical pixels (the Kite menu frame): 340 on macOS (page MAC),
/// 360 on Windows (page « WINDOWS — style Windows 11 », width of the system flyouts).
#[cfg(not(target_os = "windows"))]
pub const PANEL_WIDTH: f64 = 340.0;
/// Width of the panel in logical pixels on Windows (Kite page « WINDOWS — style Windows 11 »).
#[cfg(target_os = "windows")]
pub const PANEL_WIDTH: f64 = 360.0;

/// What Caramel is doing, in the order of priority used for the menu bar icon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PanelPhase {
    /// Server booting or restarting.
    Starting,
    /// Server running normally.
    Running,
    /// A library scan is in progress.
    Scanning {
        library: String,
        index: usize,
        total: usize,
    },
    /// Server not running; `reason` says why in plain words.
    Stopped { reason: String },
}

impl PanelPhase {
    /// `true` while the HTTP server answers, so a page of the web UI can be opened.
    #[must_use]
    pub fn serves_web_ui(&self) -> bool {
        matches!(self, Self::Running | Self::Scanning { .. })
    }
}

/// One person watching something right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NowPlaying {
    pub user: String,
    /// Avatar fill of this account, `#RRGGBB` (CAR-206, [`crate::avatar::avatar_color`]).
    pub color: String,
    pub title: String,
    /// "Andor · S1 E4" for an episode, empty for a movie.
    pub subtitle: String,
    /// 0–100.
    pub percent: u8,
}

/// A library shown in the Scan submenu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PanelLibrary {
    pub id: String,
    pub name: String,
}

/// A library whose folder cannot be found (disk unplugged, folder moved).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissingFolder {
    pub library: String,
    pub path: String,
}

/// Everything the panel shows. Serialized to JSON and passed to `window.caramel.render`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PanelState {
    pub phase: PanelPhase,
    /// macOS or Windows wording (⌘ shortcuts, "Start with Windows"…).
    pub platform: &'static str,
    pub version: &'static str,
    pub media_count: i64,
    /// Address to open on this network, e.g. `http://192.168.1.20:8096`.
    pub local_url: Option<String>,
    /// Port Caramel listens on, for the `localhost` address shown when offline.
    pub port: u16,
    /// No network route at all: the Mac/PC is offline.
    pub offline: bool,
    /// No account yet: first launch, show the three setup steps.
    pub first_run: bool,
    pub users: i64,
    pub autostart: bool,
    pub now_playing: Vec<NowPlaying>,
    pub libraries: Vec<PanelLibrary>,
    pub missing_folders: Vec<MissingFolder>,
    /// A newer Caramel (Kite 27.3 « X Is Ready », 27.9 « Updating »).
    pub update: Option<UpdateView>,
    /// Right-hand text of « Check for Updates… » after a check that found nothing
    /// (« Checking… », « Up to Date », « Couldn’t Check »); the version otherwise.
    pub update_note: Option<String>,
}

/// Where an update stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStage {
    /// Found, waiting for a click on « Update ».
    Available,
    /// Checking the signed checksum before the download starts.
    Preparing,
    /// Downloading the zip (`percent`, `done_bytes` of `total_bytes`).
    Downloading,
    /// Zip received, comparing its checksum.
    Verifying,
    /// Unpacking, checking and swapping the app.
    Installing,
    /// New app in place, Caramel stops and opens again.
    Restarting,
    /// The last try failed (`message`); « Update » tries again.
    Failed,
}

/// A newer Caramel, as shown in the menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateView {
    pub stage: UpdateStage,
    /// `0.3.0-beta.5`.
    pub version: String,
    /// Download progress, 0–100, from the bytes really received.
    pub percent: u8,
    /// Bytes of the zip received so far, and its size (0 until the download starts).
    pub done_bytes: u64,
    pub total_bytes: u64,
    /// `true`: « Update » installs it here (Mac app). `false`: it opens the release page.
    pub can_install: bool,
    pub message: Option<String>,
}

impl UpdateView {
    /// A newer version waiting for a click on « Update ».
    #[must_use]
    pub fn available(version: String, can_install: bool) -> Self {
        Self {
            stage: UpdateStage::Available,
            version,
            percent: 0,
            done_bytes: 0,
            total_bytes: 0,
            can_install,
            message: None,
        }
    }

    /// `true` from the click on « Update » until Caramel restarts.
    #[must_use]
    pub fn busy(&self) -> bool {
        !matches!(self.stage, UpdateStage::Available | UpdateStage::Failed)
    }

    /// `true` while « Cancel » can still stop it (nothing touched on disk but the download).
    #[must_use]
    pub fn cancellable(&self) -> bool {
        matches!(
            self.stage,
            UpdateStage::Preparing | UpdateStage::Downloading
        )
    }

    /// Back to the start of a new try (« Update » clicked).
    pub fn start(&mut self) {
        self.stage = UpdateStage::Preparing;
        self.percent = 0;
        self.done_bytes = 0;
        self.total_bytes = 0;
        self.message = None;
    }

    /// Show one step of the install. The bar stays full once the download is done.
    pub fn apply(&mut self, step: crate::updates::InstallStep) {
        use crate::updates::{InstallStep, percent_of};
        match step {
            InstallStep::Preparing => self.stage = UpdateStage::Preparing,
            InstallStep::Downloading { done, total } => {
                self.stage = UpdateStage::Downloading;
                self.done_bytes = done;
                self.total_bytes = total;
                self.percent = percent_of(done, total);
            }
            InstallStep::Verifying => {
                self.stage = UpdateStage::Verifying;
                self.done_bytes = self.total_bytes;
                self.percent = 100;
            }
            InstallStep::Installing => {
                self.stage = UpdateStage::Installing;
                self.percent = 100;
            }
        }
    }
}

impl PanelState {
    /// Initial state before the first refresh.
    #[must_use]
    pub fn new(phase: PanelPhase, autostart: bool) -> Self {
        Self {
            phase,
            platform: if cfg!(target_os = "windows") {
                "windows"
            } else {
                "macos"
            },
            version: env!("CARGO_PKG_VERSION"),
            media_count: 0,
            local_url: None,
            port: 0,
            offline: false,
            first_run: false,
            users: 0,
            autostart,
            now_playing: Vec::new(),
            libraries: Vec::new(),
            missing_folders: Vec::new(),
            update: None,
            update_note: None,
        }
    }

    /// JSON passed to the panel's `render` function.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Candy shown in the menu bar for this state.
    #[must_use]
    pub fn icon(&self) -> TrayIconKind {
        match &self.phase {
            PanelPhase::Starting | PanelPhase::Scanning { .. } => TrayIconKind::Loading,
            PanelPhase::Stopped { .. } => TrayIconKind::Stopped,
            _ if self.update.as_ref().is_some_and(UpdateView::busy) => TrayIconKind::Updating,
            PanelPhase::Running if !self.missing_folders.is_empty() => TrayIconKind::Error,
            PanelPhase::Running if self.offline => TrayIconKind::Offline,
            PanelPhase::Running if !self.now_playing.is_empty() => TrayIconKind::Playing,
            PanelPhase::Running if self.update.is_some() => TrayIconKind::UpdateAvailable,
            PanelPhase::Running => TrayIconKind::Running,
        }
    }

    /// One-line tooltip for the menu bar icon.
    #[must_use]
    pub fn tooltip(&self) -> String {
        match &self.phase {
            PanelPhase::Starting => "Caramel — starting…".to_owned(),
            PanelPhase::Scanning { library, .. } => format!("Caramel — scanning {library}"),
            PanelPhase::Stopped { .. } => "Caramel — stopped".to_owned(),
            PanelPhase::Running if !self.missing_folders.is_empty() => {
                "Caramel — a library folder is missing".to_owned()
            }
            PanelPhase::Running if self.offline => "Caramel — offline".to_owned(),
            PanelPhase::Running => match &self.update {
                Some(u) if u.busy() => format!("Caramel — updating to {}", u.version),
                Some(u) => format!("Caramel — {} is ready", u.version),
                None => format!("Caramel — live · {} items", self.media_count),
            },
        }
    }
}

/// The candy variants drawn in Kite (page MAC, frame 9.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconKind {
    Running,
    Playing,
    /// Spinning ring: scan or start-up.
    Loading,
    Stopped,
    Offline,
    /// Running with a red dot: something needs attention.
    Error,
    /// Running with an orange dot: a newer Caramel is ready.
    UpdateAvailable,
    /// Tilted arrow: an update is downloading or installing.
    Updating,
}

/// Number of frames of the spinning ring.
pub const LOADING_FRAMES: usize = 8;

/// Raw RGBA image for a menu bar icon.
#[derive(Debug, Clone, Copy)]
pub struct IconImage {
    pub rgba: &'static [u8],
    pub width: u32,
    pub height: u32,
    /// macOS template image: tinted by the system for light and dark menu bars.
    pub template: bool,
}

macro_rules! mac_icon {
    ($file:literal) => {
        IconImage {
            rgba: include_bytes!(concat!("../assets/tray/mac-", $file, ".rgba")),
            width: 70,
            height: 44,
            template: true,
        }
    };
}

macro_rules! win_icon {
    ($file:literal) => {
        IconImage {
            rgba: include_bytes!(concat!("../assets/tray/win-", $file, ".rgba")),
            width: 64,
            height: 64,
            template: false,
        }
    };
}

const MAC_LOADING: [IconImage; LOADING_FRAMES] = [
    mac_icon!("loading-0"),
    mac_icon!("loading-1"),
    mac_icon!("loading-2"),
    mac_icon!("loading-3"),
    mac_icon!("loading-4"),
    mac_icon!("loading-5"),
    mac_icon!("loading-6"),
    mac_icon!("loading-7"),
];

const WIN_LOADING: [IconImage; LOADING_FRAMES] = [
    win_icon!("loading-0"),
    win_icon!("loading-1"),
    win_icon!("loading-2"),
    win_icon!("loading-3"),
    win_icon!("loading-4"),
    win_icon!("loading-5"),
    win_icon!("loading-6"),
    win_icon!("loading-7"),
];

impl TrayIconKind {
    /// Every frame of the spinning ring, in order.
    #[must_use]
    pub fn loading_frames(windows: bool) -> [IconImage; LOADING_FRAMES] {
        if windows { WIN_LOADING } else { MAC_LOADING }
    }

    /// Image for this icon; `frame` animates the loading ring.
    #[must_use]
    pub fn image(self, windows: bool, frame: usize) -> IconImage {
        let frame = frame % LOADING_FRAMES;
        if windows {
            match self {
                Self::Running => win_icon!("running"),
                Self::Playing => win_icon!("playing"),
                Self::Loading => WIN_LOADING[frame],
                Self::Stopped => win_icon!("stopped"),
                Self::Offline => win_icon!("offline"),
                Self::Error => win_icon!("running-badge-error"),
                Self::UpdateAvailable => win_icon!("running-badge-update"),
                Self::Updating => win_icon!("updating"),
            }
        } else {
            match self {
                Self::Running => mac_icon!("running"),
                Self::Playing => mac_icon!("playing"),
                Self::Loading => MAC_LOADING[frame],
                Self::Stopped => mac_icon!("stopped"),
                Self::Offline => mac_icon!("offline"),
                Self::Error => mac_icon!("running-badge-error"),
                Self::UpdateAvailable => mac_icon!("running-badge-update"),
                Self::Updating => mac_icon!("updating"),
            }
        }
    }
}

/// Something the person clicked in the panel, posted by its JavaScript as JSON.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PanelAction {
    /// The page has loaded and can receive state updates.
    Ready,
    /// « Retry »: read the libraries, folders and network again now, without waiting for
    /// the next periodic refresh.
    Refresh,
    /// The panel finished drawing and measures `height` logical pixels.
    Resize {
        height: f64,
    },
    OpenUi,
    /// Open a page of the web UI (`/settings`, `/settings/users`, `/onboarding`…).
    OpenPath {
        path: String,
    },
    ScanAll,
    ScanLibrary {
        id: String,
    },
    Copy {
        text: String,
    },
    ShowLogs,
    /// Look for a newer Caramel now.
    CheckUpdates,
    /// « Update » on the update card: install it (Mac app) or open its release page.
    InstallUpdate,
    /// « Cancel Update » while downloading.
    CancelUpdate,
    /// « What's New in … »: the release page of the update.
    UpdateNotes,
    ToggleAutostart,
    Restart,
    Quit,
    Close,
}

impl PanelAction {
    /// Parse a message from the panel; `None` for anything unexpected.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let action: Self = serde_json::from_str(raw).ok()?;
        match &action {
            // Only same-origin paths: the panel must not be able to open arbitrary URLs.
            Self::OpenPath { path } if !path.starts_with('/') || path.starts_with("//") => None,
            Self::Copy { text } if text.len() > 2048 => None,
            _ => Some(action),
        }
    }
}

/// The panel page for one platform, with `state` embedded so the first drawing does not
/// depend on a script sent before the page has finished loading. `acrylic` says the
/// window already has the Windows 11 Acrylic backdrop, so the page leaves its own
/// background transparent and lets it show through.
#[must_use]
pub fn panel_page(state: &PanelState, windows: bool, acrylic: bool) -> String {
    let class = match (windows, acrylic) {
        (true, true) => "windows acrylic",
        (true, false) => "windows",
        (false, _) => "macos",
    };
    // `</` would end the inline script early: JSON allows `<\/` instead.
    let json = state.to_json().replace("</", "<\\/");
    PANEL_HTML.replacen("/*FONTS*/", &font_faces(), 1).replacen(
        "<body>",
        &format!("<body class=\"{class}\"><script>window.__CARAMEL_STATE__ = {json};</script>"),
        1,
    )
}

/// Where the GitHub releases (and so updates) are listed.
pub const RELEASES_URL: &str = "https://github.com/Zouhairmaj/caramel/releases";

/// This machine's address on the local network, found without sending any packet:
/// connecting a UDP socket only asks the OS which interface would route there.
/// `None` when there is no route at all (offline).
#[must_use]
pub fn lan_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // TEST-NET-1 (RFC 5737): never answered, nothing is sent by `connect` on UDP.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let routed = socket.local_addr().ok()?.ip();
    if routed.is_unspecified() || routed.is_loopback() {
        return None;
    }
    if is_lan(routed) {
        return Some(routed);
    }
    // A VPN (Tailscale 100.x…) holds the default route: look for the home network
    // address on the other interfaces.
    let others = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .map(|i| i.ip());
    Some(pick_lan(routed, others))
}

/// Address shown as « On This Network »: the routed one when it is a home network
/// address, else the first home network address among `others`, else the routed one.
#[must_use]
pub fn pick_lan(routed: IpAddr, others: impl IntoIterator<Item = IpAddr>) -> IpAddr {
    if is_lan(routed) {
        return routed;
    }
    others.into_iter().find(|ip| is_lan(*ip)).unwrap_or(routed)
}

/// Private IPv4 ranges used by home and office networks (10/8, 172.16/12, 192.168/16).
/// Tailscale's 100.64/10 is not one of them.
fn is_lan(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.is_private())
}

/// Address to show and copy: the bound IP when it is a real one, else the LAN IP.
#[must_use]
pub fn local_url(listen_addr: SocketAddr, lan: Option<IpAddr>) -> Option<String> {
    let ip = if listen_addr.ip().is_unspecified() {
        lan?
    } else {
        listen_addr.ip()
    };
    Some(match ip {
        IpAddr::V4(v4) => format!("http://{v4}:{}", listen_addr.port()),
        IpAddr::V6(v6) => format!("http://[{v6}]:{}", listen_addr.port()),
    })
}

/// Address shown as « On This Network » (CAR-360): `http://caramel.local` (or the name
/// Caramel took after a conflict) while Caramel announces it, without the port when Caramel
/// also answers on port 80; else the IP address, as [`local_url`] gives it.
#[must_use]
pub fn home_url(listen_addr: SocketAddr, lan: Option<IpAddr>) -> Option<String> {
    let home_ip = if listen_addr.ip().is_unspecified() {
        lan
    } else {
        Some(listen_addr.ip())
    };
    if lan.is_some()
        && let Some(name) = crate::mdns::local_name_for(home_ip)
    {
        return Some(crate::mdns::name_url(
            &name,
            listen_addr.port(),
            crate::port80::is_listening(),
        ));
    }
    local_url(listen_addr, lan)
}

/// Libraries whose root folder does not exist any more.
#[must_use]
pub fn missing_folders<'a, I>(libraries: I) -> Vec<MissingFolder>
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    libraries
        .into_iter()
        .filter(|(_, path)| !Path::new(path).is_dir())
        .map(|(name, path)| MissingFolder {
            library: name.to_owned(),
            path: path.to_owned(),
        })
        .collect()
}

/// "Andor · S1 E4" for an episode, empty for a movie.
#[must_use]
pub fn episode_subtitle(series: Option<&str>, season: Option<i32>, episode: Option<i32>) -> String {
    match (series, season, episode) {
        (Some(series), Some(s), Some(e)) => format!("{series} · S{s} E{e}"),
        (Some(series), _, _) => series.to_owned(),
        _ => String::new(),
    }
}

/// Progress in percent, clamped to 0–100.
#[must_use]
pub fn percent(position: i64, duration: i64) -> u8 {
    if duration <= 0 {
        return 0;
    }
    let pct = (position.max(0) as f64 / duration as f64 * 100.0).round();
    pct.clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> PanelState {
        PanelState::new(PanelPhase::Running, false)
    }

    #[test]
    fn icon_follows_priority() {
        let mut s = running();
        assert_eq!(s.icon(), TrayIconKind::Running);
        s.now_playing.push(NowPlaying {
            user: "Sarah".into(),
            color: "#C44B0E".into(),
            title: "Dune".into(),
            subtitle: String::new(),
            percent: 40,
        });
        assert_eq!(s.icon(), TrayIconKind::Playing);
        s.offline = true;
        assert_eq!(s.icon(), TrayIconKind::Offline);
        s.missing_folders.push(MissingFolder {
            library: "Movies".into(),
            path: "/Volumes/Films".into(),
        });
        assert_eq!(s.icon(), TrayIconKind::Error);
        s.phase = PanelPhase::Scanning {
            library: "Movies".into(),
            index: 1,
            total: 2,
        };
        assert_eq!(s.icon(), TrayIconKind::Loading);
        s.phase = PanelPhase::Stopped {
            reason: "Port 8096 is already used".into(),
        };
        assert_eq!(s.icon(), TrayIconKind::Stopped);
    }

    #[test]
    fn update_icons_and_tooltip() {
        let mut s = running();
        s.update = Some(UpdateView::available("0.3.0-beta.5".into(), true));
        assert_eq!(s.icon(), TrayIconKind::UpdateAvailable);
        assert_eq!(s.tooltip(), "Caramel — 0.3.0-beta.5 is ready");
        let json = s.to_json();
        assert!(json.contains(r#""update":{"stage":"available","version":"0.3.0-beta.5""#));
        s.update.as_mut().unwrap().stage = UpdateStage::Downloading;
        assert_eq!(s.icon(), TrayIconKind::Updating);
        assert_eq!(s.tooltip(), "Caramel — updating to 0.3.0-beta.5");
        assert_eq!(
            PanelAction::parse(r#"{"action":"install_update"}"#),
            Some(PanelAction::InstallUpdate)
        );
        assert_eq!(
            PanelAction::parse(r#"{"action":"cancel_update"}"#),
            Some(PanelAction::CancelUpdate)
        );
    }

    #[test]
    fn update_steps_drive_one_bar() {
        use crate::updates::InstallStep;
        let mut u = UpdateView::available("0.3.0-beta.7".into(), true);
        assert!(!u.busy());
        u.start();
        assert_eq!(u.stage, UpdateStage::Preparing);
        assert!(u.busy() && u.cancellable());
        u.apply(InstallStep::Downloading {
            done: 7_530_157,
            total: 30_120_626,
        });
        assert_eq!((u.stage, u.percent), (UpdateStage::Downloading, 25));
        assert_eq!((u.done_bytes, u.total_bytes), (7_530_157, 30_120_626));
        // A 100 % download is not « installing » yet: the checksum comes first.
        u.apply(InstallStep::Downloading {
            done: 30_120_626,
            total: 30_120_626,
        });
        assert_eq!((u.stage, u.percent), (UpdateStage::Downloading, 100));
        u.apply(InstallStep::Verifying);
        assert_eq!((u.stage, u.percent), (UpdateStage::Verifying, 100));
        assert!(u.busy() && !u.cancellable());
        u.apply(InstallStep::Installing);
        assert_eq!(u.stage, UpdateStage::Installing);
        let json = serde_json::to_string(&u).unwrap();
        assert!(json.contains(r#""stage":"installing""#), "{json}");
        assert!(
            json.contains(r#""done_bytes":30120626,"total_bytes":30120626"#),
            "{json}"
        );
    }

    #[test]
    fn icon_images_have_the_right_size() {
        for kind in [
            TrayIconKind::Running,
            TrayIconKind::Playing,
            TrayIconKind::Loading,
            TrayIconKind::Stopped,
            TrayIconKind::Offline,
            TrayIconKind::Error,
            TrayIconKind::UpdateAvailable,
            TrayIconKind::Updating,
        ] {
            for windows in [false, true] {
                for frame in 0..LOADING_FRAMES {
                    let img = kind.image(windows, frame);
                    assert_eq!(img.rgba.len(), (img.width * img.height * 4) as usize);
                    assert_eq!(img.template, !windows);
                }
            }
        }
    }

    #[test]
    fn panel_page_embeds_state_safely() {
        let mut state = PanelState::new(PanelPhase::Running, false);
        state.libraries.push(PanelLibrary {
            id: "1".to_owned(),
            name: "</script><b>".to_owned(),
        });
        let page = panel_page(&state, false, false);
        assert!(page.contains("<body class=\"macos\"><script>window.__CARAMEL_STATE__ = {"));
        assert!(!page.contains("</script><b>"));
        assert!(panel_page(&state, true, false).contains("<body class=\"windows\">"));
        assert!(panel_page(&state, true, true).contains("<body class=\"windows acrylic\">"));
        assert!(page.contains("font-family:'Plus Jakarta Sans'"));
        assert!(!page.contains("/*FONTS*/"));
    }

    #[test]
    fn parses_panel_actions_and_rejects_unsafe_ones() {
        assert_eq!(
            PanelAction::parse(r#"{"action":"open_ui"}"#),
            Some(PanelAction::OpenUi)
        );
        assert_eq!(
            PanelAction::parse(r#"{"action":"resize","height":412.5}"#),
            Some(PanelAction::Resize { height: 412.5 })
        );
        assert_eq!(
            PanelAction::parse(r#"{"action":"scan_library","id":"abc"}"#),
            Some(PanelAction::ScanLibrary { id: "abc".into() })
        );
        assert_eq!(
            PanelAction::parse(r#"{"action":"open_path","path":"/settings"}"#),
            Some(PanelAction::OpenPath {
                path: "/settings".into()
            })
        );
        assert_eq!(
            PanelAction::parse(r#"{"action":"open_path","path":"https://evil.example"}"#),
            None
        );
        assert_eq!(
            PanelAction::parse(r#"{"action":"open_path","path":"//evil.example"}"#),
            None
        );
        assert_eq!(
            PanelAction::parse(r#"{"action":"ready"}"#),
            Some(PanelAction::Ready)
        );
        assert_eq!(
            PanelAction::parse(r#"{"action":"refresh"}"#),
            Some(PanelAction::Refresh)
        );
        assert_eq!(PanelAction::parse(r#"{"action":"format_disk"}"#), None);
        assert_eq!(PanelAction::parse("not json"), None);
    }

    #[test]
    fn prefers_the_home_network_over_tailscale() {
        let ts: IpAddr = "100.64.0.10".parse().unwrap();
        let home: IpAddr = "192.168.1.20".parse().unwrap();
        let v6: IpAddr = "fd7a:115c:a1e0::1".parse().unwrap();
        assert_eq!(pick_lan(ts, [v6, home]), home);
        assert_eq!(pick_lan(home, [ts]), home);
        assert_eq!(pick_lan(ts, [v6]), ts);
    }

    #[test]
    fn builds_local_url() {
        let any: SocketAddr = "0.0.0.0:8096".parse().unwrap();
        let lan: IpAddr = "192.168.1.70".parse().unwrap();
        assert_eq!(
            local_url(any, Some(lan)).as_deref(),
            Some("http://192.168.1.70:8096")
        );
        assert_eq!(local_url(any, None), None);
        let bound: SocketAddr = "10.0.0.5:9000".parse().unwrap();
        assert_eq!(
            local_url(bound, None).as_deref(),
            Some("http://10.0.0.5:9000")
        );
    }

    #[test]
    fn detects_missing_library_folders() {
        let here = env!("CARGO_MANIFEST_DIR");
        let missing = missing_folders([
            ("Here", here),
            ("Films", "/definitely/not/a/caramel/folder"),
        ]);
        assert_eq!(
            missing,
            vec![MissingFolder {
                library: "Films".into(),
                path: "/definitely/not/a/caramel/folder".into()
            }]
        );
    }

    #[test]
    fn formats_episode_and_percent() {
        assert_eq!(
            episode_subtitle(Some("Andor"), Some(1), Some(4)),
            "Andor · S1 E4"
        );
        assert_eq!(episode_subtitle(None, None, None), "");
        assert_eq!(percent(3000, 9000), 33);
        assert_eq!(percent(10, 0), 0);
        assert_eq!(percent(9999, 9000), 100);
    }

    #[test]
    fn state_serializes_for_the_panel() {
        let mut s = running();
        s.media_count = 1204;
        let json = s.to_json();
        assert!(json.contains(r#""phase":{"kind":"running"}"#));
        assert!(json.contains(r#""media_count":1204"#));
        assert!(PANEL_HTML.contains("window.caramel"));
    }
}
