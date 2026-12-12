//! Updates of the desktop app (CAR-167): find a newer Caramel in the GitHub releases and,
//! on macOS, install it in one click.
//!
//! - The menu bar app checks at launch, then every few hours ([`CHECK_EVERY`]), right after
//!   « Receive Beta Updates » changes in Settings, and when the person clicks
//!   « Check for Updates… ». The only request is a GET of the public releases list: no
//!   identifier, no usage data. It goes to `caramel.video` ([`RELEASES_PROXY`]), which
//!   answers with GitHub's list unchanged; the address names the system, processor and
//!   version (already in the `User-Agent`) and, on the first check of each UTC day only,
//!   ends with `?daily=1`, so the project can count how many Caramel apps run each day
//!   (CAR-282). No identifier: the flag is the same for every app. If `caramel.video` can't answer, GitHub is asked directly. Download
//!   and release page addresses are still checked against GitHub's own hosts, so the site
//!   can't send an update from anywhere else. Off when the machine is offline, or with
//!   `CARAMEL_UPDATE_CHECK_DISABLED=1` / a `.update_check_disabled` file in the data folder
//!   (the click still works: the person asked for it).
//! - Channel: « Receive Beta Updates » (Settings > About, CAR-209) offers betas and
//!   stables; off, only stables. Until the person chooses, it follows the version that runs
//!   (a beta stays on betas, a stable on stables). Never a downgrade either way.
//! - macOS: the `.sha256` file of the release must carry a valid Ed25519 signature (`.sig`,
//!   made in CI with a key only the release workflow holds) by the public key built into
//!   this binary ([`UPDATE_PUBLIC_KEY`]). Then the zip is downloaded, checked against that
//!   hash, unpacked next to the installed `Caramel.app`, checked (bundle id, version, code
//!   signature), swapped in, and the new app is opened once this one has quit. The app is
//!   ad hoc signed (no Apple Developer ID yet), so `codesign` alone proves nothing about who
//!   built it: the Ed25519 signature does. Only then is a quarantine flag cleared (a
//!   download made by Caramel itself carries none; only apps that ask for it, like
//!   browsers, set one). A binary built without the public key never installs by itself:
//!   it shows the update and opens the release page, like Windows.
//! - Every URL is checked before use: `https` on GitHub's own hosts only, redirects too.
//! - Windows: every release carries an installer (`Caramel-<version>-windows-x64-setup.exe`,
//!   build-windows.yml, CAR-175). A release is offered once its installer is attached, and
//!   « Update » opens the release page: the app does not install it by itself yet.
//! - Synology: nothing here, DSM's Package Center handles updates.
//!
//! Choosing a release and reading the checksum file are pure functions, unit-tested on
//! every platform; only the installer runs macOS tools (`ditto`, `codesign`, `xattr`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// Release page opened when a release names no usable page of its own.
pub const RELEASES_PAGE: &str = "https://github.com/Zouhairmaj/caramel/releases";
/// Public list of releases, newest first.
pub const RELEASES_API: &str =
    "https://api.github.com/repos/Zouhairmaj/caramel/releases?per_page=30";
/// The same list through Caramel's site (`site/src/updates.ts`), asked first. The path
/// ends with `/<os>/<arch>/<version>`, plus `?daily=1` on the first check of a UTC day.
pub const RELEASES_PROXY: &str = "https://caramel.video/api/updates/v1";
/// The site gets less time than GitHub: if it hangs, GitHub is asked soon enough.
const PROXY_TIMEOUT: Duration = Duration::from_secs(10);
/// UTC day (days since 1970) of the last check the site answered; 0 before the first.
static LAST_DAILY: AtomicU64 = AtomicU64::new(0);
/// How often the menu bar app looks for a new version (CAR-200: a beta published in the
/// morning is offered the same day, not the next one). One small GET, far under GitHub's
/// 60 anonymous requests an hour.
pub const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);
/// File in the data folder holding the person's choice of channel: `beta` or `stable`.
pub const CHANNEL_FILENAME: &str = ".update_channel";
/// `CARAMEL_UPDATE_CHECK_DISABLED=1`: no automatic check, whatever the data folder says.
pub const DISABLED_ENV: &str = "CARAMEL_UPDATE_CHECK_DISABLED";
/// File in the data folder that turns the automatic check off.
pub const DISABLED_FILENAME: &str = ".update_check_disabled";
/// End of the name of the Mac zip attached to each release (build-macos.yml).
pub const MAC_ZIP_SUFFIX: &str = "-macos-universal.zip";
/// Bundle identifier of Caramel.app (packaging/macos/Info.plist.in).
pub const BUNDLE_ID: &str = "video.caramel.app";
/// End of the name of the Windows installer attached to each release (build-windows.yml).
pub const WINDOWS_SETUP_SUFFIX: &str = "-windows-x64-setup.exe";
/// The Mac zip is about 30 MB: anything far bigger is not ours.
const MAX_ZIP_BYTES: u64 = 512 * 1024 * 1024;
/// Ed25519 public key that signs the Mac updates (base64 of the 32 raw bytes), from
/// `packaging/macos/update-signing.pub`. Empty: this build never installs updates itself.
pub const UPDATE_PUBLIC_KEY: &str = include_str!("../../../packaging/macos/update-signing.pub");
/// End of the name of the signature attached next to the `.sha256` file.
pub const SIGNATURE_SUFFIX: &str = ".sha256.sig";
/// The only hosts update files and release pages are fetched from or opened at: the
/// GitHub site, and the storage it redirects release downloads to.
const ALLOWED_HOSTS: [&str; 4] = [
    "github.com",
    "api.github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// Errors while checking or installing, in words shown in the menu.
#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("Can’t reach GitHub")]
    Network(#[from] reqwest::Error),
    #[error("GitHub answered {0}")]
    Status(u16),
    #[error("Download damaged, nothing was changed")]
    Checksum,
    #[error("Download not signed by Caramel, nothing was changed")]
    Signature,
    #[error("Unexpected download address, nothing was changed")]
    Url,
    #[error("Download cancelled")]
    Cancelled,
    #[error("No write access to {0}")]
    NotWritable(String),
    #[error("{0}")]
    Install(String),
    #[error("Disk error: {0}")]
    Io(#[from] std::io::Error),
}

/// `false` when the automatic check is turned off (environment or data folder).
#[must_use]
pub fn automatic_checks_enabled(data_dir: &Path) -> bool {
    let env_off = std::env::var(DISABLED_ENV).is_ok_and(|raw| {
        matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    });
    !env_off && !data_dir.join(DISABLED_FILENAME).exists()
}

/// Set once the menu bar app's updater runs in this process: only then does Settings show
/// « Receive Beta Updates » (a NAS or a plain server updates another way).
static UPDATER_RUNNING: AtomicBool = AtomicBool::new(false);
/// Woken when the channel changes, so the updater checks again at once.
static RECHECK: LazyLock<Notify> = LazyLock::new(Notify::new);

/// The menu bar app calls this when its updater starts.
pub fn mark_updater_running() {
    UPDATER_RUNNING.store(true, Ordering::Relaxed);
}

/// `true` when this process can update itself (desktop app with its menu).
#[must_use]
pub fn updater_running() -> bool {
    UPDATER_RUNNING.load(Ordering::Relaxed)
}

/// Resolves when Settings changed the channel.
pub async fn recheck_requested() {
    RECHECK.notified().await;
}

/// `true` when the version that runs is a beta (the default channel then).
#[must_use]
pub fn installed_is_beta() -> bool {
    parse_version(env!("CARGO_PKG_VERSION")).is_some_and(|v| !v.pre.is_empty())
}

/// The person's choice saved in the data folder, `None` until they make one.
#[must_use]
pub fn saved_beta_choice(data_dir: &Path) -> Option<bool> {
    let raw = std::fs::read_to_string(data_dir.join(CHANNEL_FILENAME)).ok()?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "beta" => Some(true),
        "stable" => Some(false),
        _ => None,
    }
}

/// « Receive Beta Updates »: the saved choice, else the channel of the version that runs.
#[must_use]
pub fn beta_updates_enabled(data_dir: &Path) -> bool {
    saved_beta_choice(data_dir).unwrap_or_else(installed_is_beta)
}

/// Save « Receive Beta Updates » and ask the updater to check again now.
pub fn set_beta_updates(data_dir: &Path, enabled: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let value: &[u8] = if enabled { b"beta\n" } else { b"stable\n" };
    // Written to a temporary file then renamed over the old one: a failed write (full disk)
    // leaves the previous choice intact instead of an empty file read as "no choice".
    let target = data_dir.join(CHANNEL_FILENAME);
    // One name per write: Settings and the menu can save at the same moment.
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = data_dir.join(format!("{CHANNEL_FILENAME}.tmp-{}-{n}", std::process::id()));
    let written = (|| {
        use std::io::Write as _;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(value)?;
        file.sync_all()?;
        std::fs::rename(&tmp, &target)
    })();
    if let Err(err) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    info!(beta = enabled, "update channel changed");
    // `notify_one` keeps a permit if the updater is between checks: it is not lost.
    RECHECK.notify_one();
    Ok(())
}

/// One GitHub release (only the fields used here).
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

/// A file attached to a release.
#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

/// What the app can install by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Caramel.app on macOS: only releases that carry the Mac zip and its checksum.
    MacApp,
    /// The installed Windows app: only releases that carry the Windows installer, shown with
    /// a link.
    WindowsApp,
    /// Anything else (a bare binary): any newer release, shown with a link.
    Notify,
}

/// The Mac zip of a release, its checksum file and the signature of that file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub zip_name: String,
    pub zip_url: String,
    pub zip_size: u64,
    pub sha256_url: String,
    pub signature_url: String,
}

/// `true` for an `https` address on one of `ALLOWED_HOSTS`, without a user, password or
/// other port: the only places updates come from and release notes are opened at.
#[must_use]
pub fn is_allowed_url(raw: &str) -> bool {
    reqwest::Url::parse(raw).is_ok_and(|url| {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && url
                .host_str()
                .is_some_and(|host| ALLOWED_HOSTS.contains(&host))
    })
}

/// A file name that stays a file name once joined to a folder: no folder part, no `..`,
/// only the characters the release names use.
#[must_use]
pub fn is_safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
}

/// The public key built into this binary, or `None` (no key: no automatic install).
#[must_use]
pub fn update_public_key() -> Option<[u8; 32]> {
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(UPDATE_PUBLIC_KEY.trim())
        .ok()?;
    raw.try_into().ok()
}

/// `true` when `signature_file` (base64 of a 64-byte Ed25519 signature, as
/// `examples/sign_update.rs` writes it) signs exactly `message` with `public_key`.
#[must_use]
pub fn signature_is_valid(public_key: &[u8; 32], message: &[u8], signature_file: &str) -> bool {
    use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
    use base64::Engine as _;
    let Ok(signature) = base64::engine::general_purpose::STANDARD.decode(signature_file.trim())
    else {
        return false;
    };
    signature.len() == 64
        && UnparsedPublicKey::new(&ED25519, public_key)
            .verify(message, &signature)
            .is_ok()
}

/// A newer Caramel for this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// `0.3.0-beta.5`, without the `v`.
    pub version: String,
    /// Release page (notes, manual download).
    pub notes_url: String,
    /// Set when the app can install it by itself (Mac app).
    pub download: Option<Download>,
}

fn parse_version(raw: &str) -> Option<Version> {
    Version::parse(raw.trim().trim_start_matches('v')).ok()
}

/// The newest release newer than `current` on the chosen channel, or `None`.
///
/// With `betas`, betas and stables are offered; without, only stables (a beta installed
/// then waits for the next stable). For the Mac app, a release whose zip is not attached
/// yet (still building) is skipped.
#[must_use]
pub fn pick(current: &str, releases: &[Release], target: Target, betas: bool) -> Option<Update> {
    let current = parse_version(current)?;
    let beta_channel = betas;
    releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let version = parse_version(&r.tag_name)?;
            if version <= current {
                return None;
            }
            // Betas are only offered to betas; a tag with a pre-release part counts as one
            // even if the release was not marked as such.
            if !beta_channel && (r.prerelease || !version.pre.is_empty()) {
                return None;
            }
            let download = mac_download(r);
            if target == Target::MacApp && download.is_none() {
                return None;
            }
            if target == Target::WindowsApp && !has_windows_setup(r, &version) {
                return None;
            }
            Some((version, r, download))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(version, r, download)| Update {
            version: version.to_string(),
            notes_url: if is_allowed_url(&r.html_url) {
                r.html_url.clone()
            } else {
                RELEASES_PAGE.to_owned()
            },
            download: if target == Target::MacApp {
                download
            } else {
                None
            },
        })
}

/// `true` when the release carries its own Windows installer (`Caramel-<version>-…`).
fn has_windows_setup(release: &Release, version: &Version) -> bool {
    let name = format!("Caramel-{version}{WINDOWS_SETUP_SUFFIX}");
    release.assets.iter().any(|a| a.name == name)
}

/// The Mac files of a release: the zip, its `.sha256` and the signature of that file, all
/// three on GitHub, under safe names. Missing one (still uploading, or a release made
/// before signing): nothing to install.
///
/// The zip must carry the release's own version in its name (`Caramel-<tag>-macos-…`):
/// that name is in the signed `.sha256`, so an old signed zip re-attached to a newer tag
/// is refused (no downgrade, no beta offered as a stable).
fn mac_download(release: &Release) -> Option<Download> {
    let version = release.tag_name.trim().trim_start_matches('v');
    let zip_name = format!("Caramel-{version}{MAC_ZIP_SUFFIX}");
    if !is_safe_file_name(&zip_name) {
        return None;
    }
    let zip = release.assets.iter().find(|a| a.name == zip_name)?;
    let sha_name = format!("{}.sha256", zip.name);
    let sha = release.assets.iter().find(|a| a.name == sha_name)?;
    let sig_name = format!("{}{SIGNATURE_SUFFIX}", zip.name);
    let sig = release.assets.iter().find(|a| a.name == sig_name)?;
    let urls = [
        &zip.browser_download_url,
        &sha.browser_download_url,
        &sig.browser_download_url,
    ];
    if !urls.iter().all(|u| is_allowed_url(u)) {
        warn!(tag = %release.tag_name, "release files outside GitHub, ignored");
        return None;
    }
    Some(Download {
        zip_name: zip.name.clone(),
        zip_url: zip.browser_download_url.clone(),
        zip_size: zip.size,
        sha256_url: sha.browser_download_url.clone(),
        signature_url: sig.browser_download_url.clone(),
    })
}

/// Read a `shasum -a 256` line (`<64 hex>  <file name>`) and return the lowercase hash,
/// only when the line names `file_name`: the name, which carries the version, is part of
/// what the signature covers.
#[must_use]
pub fn parse_sha256_file(text: &str, file_name: &str) -> Option<String> {
    let line = text.lines().find(|l| !l.trim().is_empty())?;
    let mut parts = line.split_whitespace();
    let hash = parts.next()?.to_ascii_lowercase();
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match parts.next() {
        Some(name) if name.trim_start_matches('*') == file_name => Some(hash),
        _ => None,
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// HTTP client for GitHub: identifies Caramel and its version, nothing else. Follows a
/// redirect only to an allowed address (GitHub sends release files to its storage).
pub fn client() -> Result<reqwest::Client, UpdateError> {
    let redirects = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            attempt.error("too many redirects")
        } else if is_allowed_url(attempt.url().as_str()) {
            attempt.follow()
        } else {
            attempt.error("redirect outside GitHub")
        }
    });
    Ok(reqwest::Client::builder()
        .user_agent(concat!("Caramel/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .redirect(redirects)
        .https_only(true)
        .build()?)
}

/// GET a small text file (checksum, signature) from an allowed address.
async fn fetch_small(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, UpdateError> {
    if !is_allowed_url(url) {
        return Err(UpdateError::Url);
    }
    let response = client
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(UpdateError::Status(response.status().as_u16()));
    }
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > 4096 {
            return Err(UpdateError::Checksum);
        }
    }
    Ok(bytes)
}

/// System named in the address asked on `caramel.video`.
fn os_label(target: Target) -> &'static str {
    match target {
        Target::MacApp => "macos",
        Target::WindowsApp => "windows",
        Target::Notify => std::env::consts::OS,
    }
}

/// Days since 1970 in UTC, 0 if the clock is before 1970.
fn utc_day() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() / 86_400)
}

/// `true` until the site has answered a check today: the next request then says
/// `daily=1`, so each running app is counted once a day (a restart may count it again).
#[must_use]
pub fn first_check_today() -> bool {
    LAST_DAILY.load(Ordering::Relaxed) != utc_day()
}

/// Takes the daily flag for `today` if no check has taken it yet, and returns the day
/// it replaced. A manual check started while an automatic one is waiting for the site
/// then sees the flag already taken, so `daily=1` goes out at most once a day.
fn claim_daily(today: u64) -> Option<u64> {
    LAST_DAILY
        .try_update(Ordering::AcqRel, Ordering::Acquire, |last| {
            (last != today).then_some(today)
        })
        .ok()
}

/// Gives the daily flag back when the site did not answer: the next check says
/// `daily=1` again. Leaves it alone if another check took a newer day meanwhile.
fn release_daily(today: u64, previous: u64) {
    let _ = LAST_DAILY.compare_exchange(today, previous, Ordering::AcqRel, Ordering::Acquire);
}

/// Address of the releases list on `caramel.video` for this app: system, processor and
/// version, nothing else (no identifier, no setting, no library detail).
#[must_use]
pub fn proxy_url(target: Target, version: &str) -> String {
    let clean = |raw: &str| -> String {
        raw.chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
            .take(40)
            .collect()
    };
    format!(
        "{RELEASES_PROXY}/{}/{}/{}",
        os_label(target),
        clean(std::env::consts::ARCH),
        clean(version)
    )
}

/// GET one releases list. The proxy answers 200 itself: any redirect is refused by the
/// client unless it points to GitHub.
async fn fetch_releases(
    client: &reqwest::Client,
    url: &str,
    timeout: Duration,
) -> Result<Vec<Release>, UpdateError> {
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .timeout(timeout)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(UpdateError::Status(response.status().as_u16()));
    }
    Ok(response.json().await?)
}

/// Ask for the releases (`caramel.video`, else GitHub) and pick the update for this
/// machine and channel.
pub async fn check(
    client: &reqwest::Client,
    target: Target,
    betas: bool,
) -> Result<Option<Update>, UpdateError> {
    let mut proxy = proxy_url(target, env!("CARGO_PKG_VERSION"));
    // One reading of the clock for the decision and for what is stored (a check that
    // straddles midnight UTC must not send `daily=1` for one day and store the other).
    let today = utc_day();
    let claimed = claim_daily(today);
    if claimed.is_some() {
        proxy.push_str("?daily=1");
    }
    let releases = match fetch_releases(client, &proxy, PROXY_TIMEOUT).await {
        Ok(releases) => releases,
        Err(err) => {
            if let Some(previous) = claimed {
                release_daily(today, previous);
            }
            warn!(error = %err, "caramel.video did not answer, asking GitHub directly");
            fetch_releases(client, RELEASES_API, Duration::from_secs(30)).await?
        }
    };
    let found = pick(env!("CARGO_PKG_VERSION"), &releases, target, betas);
    info!(
        current = env!("CARGO_PKG_VERSION"),
        betas,
        found = found.as_ref().map(|u| u.version.as_str()),
        "update check done"
    );
    Ok(found)
}

/// `Caramel.app` that holds `executable` (`…/Caramel.app/Contents/MacOS/caramel`).
#[must_use]
pub fn bundle_of(executable: &Path) -> Option<PathBuf> {
    if !crate::macos_app::is_inside_app_bundle(executable) {
        return None;
    }
    executable.ancestors().nth(3).map(Path::to_path_buf)
}

/// One step of an install, as the menu shows it: a single bar that follows the bytes
/// really received, then named steps until Caramel restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallStep {
    /// Fetching and checking the signed `.sha256` before the zip.
    Preparing,
    /// `done` of `total` bytes of the zip received.
    Downloading { done: u64, total: u64 },
    /// Zip received, its SHA-256 compared with the signed one.
    Verifying,
    /// Unpacking, checking the new app and putting it in place.
    Installing,
}

/// Whole percent of `done` over `total`, 0–100 (an empty `total` counts as 1 byte).
#[must_use]
pub fn percent_of(done: u64, total: u64) -> u8 {
    let total = u128::from(total.max(1));
    let done = u128::from(done).min(total);
    u8::try_from(done * 100 / total).unwrap_or(100)
}

/// Download the zip into `dir`, checking its SHA-256 on the way. `progress` gets each
/// step, and the received bytes each time the whole percent changes.
///
/// Before anything is written, the `.sha256` file must be signed by `public_key`: the
/// hash it holds (and the zip name, which carries the version) is then Caramel's own.
pub async fn download(
    client: &reqwest::Client,
    dl: &Download,
    public_key: &[u8; 32],
    dir: &Path,
    cancel: &CancellationToken,
    mut progress: impl FnMut(InstallStep),
) -> Result<PathBuf, UpdateError> {
    if !is_safe_file_name(&dl.zip_name) || !is_allowed_url(&dl.zip_url) {
        return Err(UpdateError::Url);
    }
    progress(InstallStep::Preparing);
    let sums = fetch_small(client, &dl.sha256_url).await?;
    let signature = fetch_small(client, &dl.signature_url).await?;
    if !signature_is_valid(public_key, &sums, &String::from_utf8_lossy(&signature)) {
        warn!(zip = %dl.zip_name, "update signature does not match, not installed");
        return Err(UpdateError::Signature);
    }
    let expected = parse_sha256_file(&String::from_utf8_lossy(&sums), &dl.zip_name)
        .ok_or(UpdateError::Checksum)?;

    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join(&dl.zip_name);
    let mut file = tokio::fs::File::create(&path).await?;
    let mut response = match client.get(&dl.zip_url).send().await {
        Ok(response) => response,
        Err(err) => {
            drop(file);
            let _ = tokio::fs::remove_file(&path).await;
            return Err(err.into());
        }
    };
    if !response.status().is_success() {
        drop(file);
        let _ = tokio::fs::remove_file(&path).await;
        return Err(UpdateError::Status(response.status().as_u16()));
    }
    let total = response.content_length().unwrap_or(dl.zip_size).max(1);
    let mut hasher = Sha256::new();
    let mut done: u64 = 0;
    progress(InstallStep::Downloading { done: 0, total });
    let mut shown = 0;
    loop {
        let chunk = tokio::select! {
            () = cancel.cancelled() => {
                drop(file);
                let _ = tokio::fs::remove_file(&path).await;
                return Err(UpdateError::Cancelled);
            }
            chunk = response.chunk() => chunk,
        };
        // Whatever goes wrong from here on, the partial file goes away.
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(err) => {
                drop(file);
                let _ = tokio::fs::remove_file(&path).await;
                return Err(err.into());
            }
        };
        let Some(chunk) = chunk else { break };
        done += chunk.len() as u64;
        if done > MAX_ZIP_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(&path).await;
            return Err(UpdateError::Install("Download too big".to_owned()));
        }
        hasher.update(&chunk);
        if let Err(err) = file.write_all(&chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&path).await;
            return Err(err.into());
        }
        let pct = percent_of(done, total);
        if pct != shown {
            shown = pct;
            progress(InstallStep::Downloading {
                done: done.min(total),
                total,
            });
        }
    }
    progress(InstallStep::Verifying);
    let flushed = file.flush().await;
    drop(file);
    if let Err(err) = flushed {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(err.into());
    }
    if hex(&hasher.finalize()) != expected {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(UpdateError::Checksum);
    }
    Ok(path)
}

fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<String, UpdateError> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| UpdateError::Install(format!("{program} failed: {e}")))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(UpdateError::Install(format!(
            "{program} failed: {}",
            err.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn plist_value(app: &Path, key: &str) -> Result<String, UpdateError> {
    let plist = app.join("Contents").join("Info.plist");
    run(
        "/usr/bin/plutil",
        &[
            "-extract".as_ref(),
            key.as_ref(),
            "raw".as_ref(),
            "-o".as_ref(),
            "-".as_ref(),
            plist.as_os_str(),
        ],
    )
}

/// `0.3.0-beta.5` → `0.3.0`: what packaging/macos/build-app.sh writes as the short version.
fn short_version(version: &str) -> &str {
    version.split('-').next().unwrap_or(version)
}

/// Unpack `zip` next to `bundle` and check the new app. Returns the folder holding it
/// (`<Applications>/.caramel-update`) and the new `Caramel.app` inside.
pub fn stage(zip: &Path, bundle: &Path, version: &str) -> Result<(PathBuf, PathBuf), UpdateError> {
    let parent = bundle
        .parent()
        .ok_or_else(|| UpdateError::Install("Caramel.app has no folder".to_owned()))?;
    let stage_dir = parent.join(".caramel-update");
    if stage_dir.exists() {
        std::fs::remove_dir_all(&stage_dir)?;
    }
    std::fs::create_dir(&stage_dir)
        .map_err(|_| UpdateError::NotWritable(parent.display().to_string()))?;
    let result = (|| {
        run(
            "/usr/bin/ditto",
            &[
                "-x".as_ref(),
                "-k".as_ref(),
                zip.as_os_str(),
                stage_dir.as_os_str(),
            ],
        )?;
        let app = stage_dir.join("Caramel.app");
        if !app.join("Contents").join("MacOS").join("caramel").is_file() {
            return Err(UpdateError::Install(
                "The download has no Caramel.app".to_owned(),
            ));
        }
        let id = plist_value(&app, "CFBundleIdentifier")?;
        if id != BUNDLE_ID {
            return Err(UpdateError::Install(format!("Unexpected app {id}")));
        }
        let short = plist_value(&app, "CFBundleShortVersionString")?;
        if short != short_version(version) {
            return Err(UpdateError::Install(format!(
                "The download is version {short}, not {version}"
            )));
        }
        run(
            "/usr/bin/codesign",
            &[
                "--verify".as_ref(),
                "--deep".as_ref(),
                "--strict".as_ref(),
                app.as_os_str(),
            ],
        )?;
        // Only reached for a zip whose hash is signed by Caramel's update key (see
        // `download`): the ad hoc code signature checked above proves nothing about who
        // built the app, the Ed25519 signature does. Caramel's own download has no
        // quarantine flag; one inherited anyway is cleared so Gatekeeper does not stop the
        // ad hoc signed app (the curl installer does the same).
        if run(
            "/usr/bin/xattr",
            &[
                "-p".as_ref(),
                "com.apple.quarantine".as_ref(),
                app.as_os_str(),
            ],
        )
        .is_ok()
        {
            warn!("the downloaded app had a quarantine flag, removing it");
            let _ = run(
                "/usr/bin/xattr",
                &[
                    "-dr".as_ref(),
                    "com.apple.quarantine".as_ref(),
                    app.as_os_str(),
                ],
            );
        }
        Ok(app)
    })();
    match result {
        Ok(app) => Ok((stage_dir, app)),
        Err(err) => {
            let _ = std::fs::remove_dir_all(&stage_dir);
            Err(err)
        }
    }
}

/// Put `new_app` in place of `bundle`; the old app goes to `stage_dir/Caramel-old.app`
/// and comes back if the move fails. The running process keeps its files open.
pub fn swap(bundle: &Path, new_app: &Path, stage_dir: &Path) -> Result<(), UpdateError> {
    let old = stage_dir.join("Caramel-old.app");
    std::fs::rename(bundle, &old)
        .map_err(|_| UpdateError::NotWritable(bundle.display().to_string()))?;
    if let Err(err) = std::fs::rename(new_app, bundle) {
        let _ = std::fs::rename(&old, bundle);
        return Err(UpdateError::Install(format!(
            "Could not put the new app in place: {err}"
        )));
    }
    Ok(())
}

/// Start a small shell that waits for this process to end, opens the new app and deletes
/// the old one. Arguments are passed as `$1`… so no path is ever parsed as shell code.
pub fn relaunch_when_quit(bundle: &Path, stage_dir: &Path) -> Result<(), UpdateError> {
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done
/usr/bin/open "$2"
rm -rf "$3""#;
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg("caramel-update")
        .arg(std::process::id().to_string())
        .arg(bundle)
        .arg(stage_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| UpdateError::Install(format!("Could not restart Caramel: {e}")))?;
    Ok(())
}

/// Download, check and put the new Caramel.app in place of `bundle`. The caller then
/// stops the server, calls [`relaunch_when_quit`] and exits.
pub async fn install_mac(
    client: &reqwest::Client,
    update: &Update,
    bundle: &Path,
    cache_dir: &Path,
    cancel: &CancellationToken,
    mut progress: impl FnMut(InstallStep),
) -> Result<PathBuf, UpdateError> {
    let dl = update
        .download
        .as_ref()
        .ok_or_else(|| UpdateError::Install("No Mac download in this release".to_owned()))?;
    // Never install what cannot be checked (a build made without the key).
    let public_key = update_public_key().ok_or(UpdateError::Signature)?;
    let zip = download(client, dl, &public_key, cache_dir, cancel, &mut progress).await?;
    if cancel.is_cancelled() {
        return Err(UpdateError::Cancelled);
    }
    progress(InstallStep::Installing);
    let bundle = bundle.to_path_buf();
    let version = update.version.clone();
    let zip_for_stage = zip.clone();
    let stage_dir = tokio::task::spawn_blocking(move || {
        let (stage_dir, app) = stage(&zip_for_stage, &bundle, &version)?;
        swap(&bundle, &app, &stage_dir)?;
        Ok::<_, UpdateError>(stage_dir)
    })
    .await
    .map_err(|e| UpdateError::Install(e.to_string()))??;
    let _ = tokio::fs::remove_file(&zip).await;
    info!(version = %update.version, "new Caramel.app in place");
    Ok(stage_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_flag_is_taken_once_and_given_back_on_failure() {
        // A day far from today and from other tests' days: tests share LAST_DAILY.
        let day = 1;
        let before = LAST_DAILY.load(Ordering::Acquire);
        if before == day {
            return;
        }
        let previous = claim_daily(day).expect("first claim of the day");
        assert_eq!(previous, before);
        assert_eq!(
            claim_daily(day),
            None,
            "a second check must not send daily=1"
        );
        release_daily(day, previous);
        assert_eq!(LAST_DAILY.load(Ordering::Acquire), before, "given back");
    }

    #[test]
    fn proxy_url_names_system_processor_and_version_only() {
        let url = proxy_url(Target::MacApp, "0.4.0-beta.7");
        assert_eq!(
            url,
            format!(
                "https://caramel.video/api/updates/v1/macos/{}/0.4.0-beta.7",
                std::env::consts::ARCH
            )
        );
        assert!(proxy_url(Target::WindowsApp, "1.0.0").contains("/windows/"));
        // Nothing that could leave the path or add a query survives.
        let odd = proxy_url(Target::Notify, "1.0.0/../x?y=z#w");
        assert!(odd.ends_with("/1.0.0..xyzw"), "{odd}");
        assert!(!odd.contains('?') && !odd.contains('#'));
    }

    /// `pick` on the default channel: the one of the version that runs.
    fn pick_default(current: &str, releases: &[Release], target: Target) -> Option<Update> {
        let betas = !Version::parse(current).unwrap().pre.is_empty();
        pick(current, releases, target, betas)
    }

    fn release(tag: &str, pre: bool, mac: bool) -> Release {
        let mut assets = vec![Asset {
            name: format!("caramel-{}-armv8.spk", tag.trim_start_matches('v')),
            browser_download_url: "https://example.invalid/spk".into(),
            size: 1,
        }];
        if mac {
            let zip = format!("Caramel-{}{MAC_ZIP_SUFFIX}", tag.trim_start_matches('v'));
            let base = format!("https://github.com/Zouhairmaj/caramel/releases/download/{tag}");
            assets.push(Asset {
                name: format!("{zip}.sha256"),
                browser_download_url: format!("{base}/{zip}.sha256"),
                size: 90,
            });
            assets.push(Asset {
                name: format!("{zip}{SIGNATURE_SUFFIX}"),
                browser_download_url: format!("{base}/{zip}{SIGNATURE_SUFFIX}"),
                size: 89,
            });
            assets.push(Asset {
                name: zip.clone(),
                browser_download_url: format!("{base}/{zip}"),
                size: 30_000_000,
            });
        }
        Release {
            tag_name: tag.into(),
            prerelease: pre,
            draft: false,
            html_url: format!("https://github.com/Zouhairmaj/caramel/releases/tag/{tag}"),
            assets,
        }
    }

    #[test]
    fn beta_sees_newer_betas_and_stables() {
        let list = [
            release("v0.3.0-beta.10", true, true),
            release("v0.3.0-beta.9", true, true),
            release("v0.2.0", false, true),
        ];
        let up = pick_default("0.3.0-beta.4", &list, Target::MacApp).unwrap();
        assert_eq!(up.version, "0.3.0-beta.10");
        assert_eq!(
            up.download.unwrap().zip_name,
            "Caramel-0.3.0-beta.10-macos-universal.zip"
        );
        let list = [
            release("v0.3.0", false, true),
            release("v0.3.0-beta.9", true, true),
        ];
        assert_eq!(
            pick_default("0.3.0-beta.4", &list, Target::MacApp)
                .unwrap()
                .version,
            "0.3.0"
        );
    }

    #[test]
    fn receive_beta_updates_switch() {
        let list = [
            release("v0.4.0-beta.2", true, true),
            release("v0.4.0-beta.1", true, true),
            release("v0.3.1", false, true),
        ];
        // A stable that turned betas on sees the newest beta.
        assert_eq!(
            pick("0.3.1", &list, Target::MacApp, true).unwrap().version,
            "0.4.0-beta.2"
        );
        // A beta that turned them off waits for the next stable, never goes back to 0.3.1.
        assert_eq!(pick("0.4.0-beta.1", &list, Target::MacApp, false), None);
        let mut with_stable = list.to_vec();
        with_stable.insert(0, release("v0.4.0", false, true));
        assert_eq!(
            pick("0.4.0-beta.1", &with_stable, Target::MacApp, false)
                .unwrap()
                .version,
            "0.4.0"
        );
    }

    #[test]
    fn channel_choice_is_saved_in_the_data_folder() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(saved_beta_choice(tmp.path()), None);
        assert_eq!(beta_updates_enabled(tmp.path()), installed_is_beta());
        set_beta_updates(tmp.path(), true).unwrap();
        assert_eq!(saved_beta_choice(tmp.path()), Some(true));
        assert!(beta_updates_enabled(tmp.path()));
        set_beta_updates(tmp.path(), false).unwrap();
        assert!(!beta_updates_enabled(tmp.path()));
        // Replaced in one step: no temporary file is left behind.
        let names: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [std::ffi::OsString::from(CHANNEL_FILENAME)]);
        // A write that cannot replace the file reports the error (here the target is a folder).
        let blocked = tmp.path().join("blocked");
        std::fs::create_dir_all(blocked.join(CHANNEL_FILENAME)).unwrap();
        assert!(set_beta_updates(&blocked, true).is_err());
        // Anything else in the file: back to the default.
        std::fs::write(tmp.path().join(CHANNEL_FILENAME), "nightly").unwrap();
        assert_eq!(saved_beta_choice(tmp.path()), None);
    }

    #[test]
    fn stable_ignores_betas() {
        let list = [
            release("v0.3.0-beta.5", true, true),
            release("v0.2.0", false, true),
        ];
        assert_eq!(pick_default("0.2.0", &list, Target::MacApp), None);
        // A pre-release tag counts as a beta even if the release is not marked as one.
        let list = [release("v0.3.0-beta.5", false, true)];
        assert_eq!(pick_default("0.2.0", &list, Target::Notify), None);
        let list = [release("v0.3.0", false, true)];
        assert_eq!(
            pick_default("0.2.0", &list, Target::MacApp)
                .unwrap()
                .version,
            "0.3.0"
        );
    }

    #[test]
    fn nothing_when_up_to_date_or_draft() {
        let list = [
            release("v0.3.0-beta.4", true, true),
            release("v0.3.0-beta.3", true, true),
        ];
        assert_eq!(pick_default("0.3.0-beta.4", &list, Target::MacApp), None);
        let mut draft = release("v0.3.0-beta.5", true, true);
        draft.draft = true;
        assert_eq!(pick_default("0.3.0-beta.4", &[draft], Target::MacApp), None);
    }

    #[test]
    fn mac_waits_for_the_zip_a_bare_binary_does_not() {
        // beta.5 published, its Mac zip still building: the Mac keeps what it can install.
        let list = [
            release("v0.3.0-beta.5", true, false),
            release("v0.3.0-beta.4", true, true),
        ];
        assert_eq!(
            pick_default("0.3.0-beta.3", &list, Target::MacApp)
                .unwrap()
                .version,
            "0.3.0-beta.4"
        );
        assert_eq!(pick_default("0.3.0-beta.4", &list, Target::MacApp), None);
        let win = pick_default("0.3.0-beta.4", &list, Target::Notify).unwrap();
        assert_eq!(win.version, "0.3.0-beta.5");
        assert_eq!(win.download, None);
        assert!(win.notes_url.ends_with("/v0.3.0-beta.5"));
    }

    #[test]
    fn windows_waits_for_its_installer() {
        let with_setup = |tag: &str| {
            let mut r = release(tag, true, false);
            let name = format!(
                "Caramel-{}{WINDOWS_SETUP_SUFFIX}",
                tag.trim_start_matches('v')
            );
            r.assets.push(Asset {
                browser_download_url: format!("https://github.com/x/{name}"),
                name,
                size: 20_000_000,
            });
            r
        };
        // beta.6 published, its installer still building: beta.5 (installer attached) is
        // offered to beta.4, nothing to beta.5.
        let list = [
            release("v0.4.0-beta.6", true, false),
            with_setup("v0.4.0-beta.5"),
        ];
        let up = pick_default("0.4.0-beta.4", &list, Target::WindowsApp).unwrap();
        assert_eq!(up.version, "0.4.0-beta.5");
        assert_eq!(up.download, None);
        assert_eq!(
            pick_default("0.4.0-beta.5", &list, Target::WindowsApp),
            None
        );
        // An installer named for another version (re-attached old file) does not count.
        let mut stale = release("v0.4.0-beta.7", true, false);
        stale.assets = with_setup("v0.4.0-beta.5").assets;
        assert_eq!(
            pick_default("0.4.0-beta.5", &[stale], Target::WindowsApp),
            None
        );
    }

    #[test]
    fn reads_shasum_lines() {
        let h = "a".repeat(64);
        assert_eq!(
            parse_sha256_file(&format!("{h}  Caramel.zip\n"), "Caramel.zip"),
            Some(h.clone())
        );
        assert_eq!(
            parse_sha256_file(&format!("{}  Caramel.zip", h.to_uppercase()), "Caramel.zip"),
            Some(h.clone())
        );
        assert_eq!(
            parse_sha256_file(&format!("{h} *Caramel.zip"), "Caramel.zip"),
            Some(h.clone())
        );
        // The name is required: it carries the version the signature vouches for.
        assert_eq!(parse_sha256_file(&h, "Caramel.zip"), None);
        assert_eq!(
            parse_sha256_file(&format!("{h}  Other.zip"), "Caramel.zip"),
            None
        );
        assert_eq!(parse_sha256_file("nope  Caramel.zip", "Caramel.zip"), None);
        assert_eq!(parse_sha256_file("", "Caramel.zip"), None);
    }

    #[test]
    fn parses_the_real_github_shape() {
        let json = r#"[{"tag_name":"v0.3.0-beta.3","prerelease":true,"draft":false,
            "html_url":"https://github.com/Zouhairmaj/caramel/releases/tag/v0.3.0-beta.3",
            "assets":[{"name":"Caramel-0.3.0-beta.3-macos-universal.zip","size":31000000,
            "browser_download_url":"https://github.com/x/Caramel-0.3.0-beta.3-macos-universal.zip"},
            {"name":"Caramel-0.3.0-beta.3-macos-universal.zip.sha256","size":108,
            "browser_download_url":"https://github.com/x/Caramel-0.3.0-beta.3-macos-universal.zip.sha256"},
            {"name":"Caramel-0.3.0-beta.3-macos-universal.zip.sha256.sig","size":89,
            "browser_download_url":"https://github.com/x/Caramel-0.3.0-beta.3-macos-universal.zip.sha256.sig"}],
            "body":"notes","author":{"login":"x"}}]"#;
        let list: Vec<Release> = serde_json::from_str(json).unwrap();
        assert!(
            pick_default("0.3.0-beta.2", &list, Target::MacApp)
                .unwrap()
                .download
                .is_some()
        );
    }

    #[test]
    fn finds_the_bundle_and_short_version() {
        assert_eq!(
            bundle_of(Path::new(
                "/Applications/Caramel.app/Contents/MacOS/caramel"
            )),
            Some(PathBuf::from("/Applications/Caramel.app"))
        );
        assert_eq!(bundle_of(Path::new("/usr/local/bin/caramel")), None);
        assert_eq!(short_version("0.3.0-beta.5"), "0.3.0");
        assert_eq!(short_version("0.3.0"), "0.3.0");
    }

    #[test]
    fn off_switch_file() {
        let dir = tempfile::tempdir().unwrap();
        if std::env::var(DISABLED_ENV).is_err() {
            assert!(automatic_checks_enabled(dir.path()));
        }
        std::fs::write(dir.path().join(DISABLED_FILENAME), "").unwrap();
        assert!(!automatic_checks_enabled(dir.path()));
    }

    #[test]
    fn only_github_https_addresses() {
        for ok in [
            "https://github.com/Zouhairmaj/caramel/releases/download/v1/Caramel-1-macos-universal.zip",
            "https://objects.githubusercontent.com/github-production-release-asset/1",
            "https://release-assets.githubusercontent.com/github-production-release-asset/1?x=y",
            "https://github.com/Zouhairmaj/caramel/releases/tag/v0.3.0",
        ] {
            assert!(is_allowed_url(ok), "{ok}");
        }
        for bad in [
            "http://github.com/Zouhairmaj/caramel/releases",
            "https://github.com.evil.example/x.zip",
            "https://evil.example/github.com/x.zip",
            "https://user@github.com/x.zip",
            "https://github.com:8443/x.zip",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://raw.githubusercontent.com/x",
            "not a url",
        ] {
            assert!(!is_allowed_url(bad), "{bad}");
        }
    }

    #[test]
    fn unsafe_names_and_addresses_are_never_offered() {
        assert!(is_safe_file_name(
            "Caramel-0.3.0-beta.6-macos-universal.zip"
        ));
        for bad in [
            "",
            "../Caramel-0.3.0-macos-universal.zip",
            "Caramel-/../../x-macos-universal.zip",
            "Caramel-a/b-macos-universal.zip",
            "Caramel-a\\b-macos-universal.zip",
            ".Caramel-macos-universal.zip",
        ] {
            assert!(!is_safe_file_name(bad), "{bad}");
        }
        let mut r = release("v0.3.0-beta.6", true, true);
        r.tag_name = "v0.3.0-beta.6/../..".into();
        assert_eq!(mac_download(&r), None);

        // An older signed zip attached to a newer tag: refused (no downgrade).
        let old = release("v0.3.0-beta.2", true, true);
        let mut r = release("v0.3.0-beta.9", true, false);
        r.assets.extend(old.assets.iter().skip(1).cloned());
        assert_eq!(pick_default("0.3.0-beta.5", &[r], Target::MacApp), None);

        let mut r = release("v0.3.0-beta.6", true, true);
        r.assets[3].browser_download_url = "https://evil.example/Caramel.zip".into();
        assert_eq!(pick_default("0.3.0-beta.5", &[r], Target::MacApp), None);

        let mut r = release("v0.3.0-beta.6", true, true);
        r.html_url = "file:///Applications/Calculator.app".into();
        let up = pick_default("0.3.0-beta.5", &[r], Target::Notify).unwrap();
        assert_eq!(up.notes_url, RELEASES_PAGE);
    }

    #[test]
    fn a_release_without_signature_is_not_installed() {
        let mut r = release("v0.3.0-beta.6", true, true);
        r.assets.retain(|a| !a.name.ends_with(SIGNATURE_SUFFIX));
        assert_eq!(
            pick_default("0.3.0-beta.5", &[r.clone()], Target::MacApp),
            None
        );
        assert!(pick_default("0.3.0-beta.5", &[r], Target::Notify).is_some());
    }

    #[test]
    fn ed25519_signature_of_the_checksum_file() {
        use aws_lc_rs::rand::SystemRandom;
        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
        use base64::Engine as _;
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let public: [u8; 32] = pair.public_key().as_ref().try_into().unwrap();
        let sums = format!("{}  Caramel-0.3.0-macos-universal.zip\n", "a".repeat(64));
        let sig =
            base64::engine::general_purpose::STANDARD.encode(pair.sign(sums.as_bytes()).as_ref());
        assert!(signature_is_valid(
            &public,
            sums.as_bytes(),
            &format!("{sig}\n")
        ));
        // Another hash, another key, a broken file: refused.
        let other = sums.replacen('a', "b", 1);
        assert!(!signature_is_valid(&public, other.as_bytes(), &sig));
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let stranger = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let foreign = base64::engine::general_purpose::STANDARD
            .encode(stranger.sign(sums.as_bytes()).as_ref());
        assert!(!signature_is_valid(&public, sums.as_bytes(), &foreign));
        assert!(!signature_is_valid(&public, sums.as_bytes(), "not base64"));
        assert!(!signature_is_valid(&public, sums.as_bytes(), ""));
    }

    #[test]
    fn the_built_in_key_is_empty_or_valid() {
        // An empty file is allowed (no automatic install); anything else must be a key.
        if !UPDATE_PUBLIC_KEY.trim().is_empty() {
            assert!(update_public_key().is_some(), "bad update-signing.pub");
        }
    }

    #[tokio::test]
    async fn too_big_or_unsigned_downloads_leave_no_file() {
        // A refused address is refused before anything is written.
        let dir = tempfile::tempdir().unwrap();
        let dl = Download {
            zip_name: "../escape.zip".into(),
            zip_url: "https://github.com/x/escape.zip".into(),
            zip_size: 1,
            sha256_url: "https://github.com/x/escape.zip.sha256".into(),
            signature_url: "https://github.com/x/escape.zip.sha256.sig".into(),
        };
        let err = download(
            &client().unwrap(),
            &dl,
            &[0; 32],
            dir.path(),
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(matches!(err, UpdateError::Url));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn percent_follows_the_bytes() {
        assert_eq!(percent_of(0, 30_120_626), 0);
        assert_eq!(percent_of(15_060_313, 30_120_626), 50);
        assert_eq!(percent_of(30_120_626, 30_120_626), 100);
        // More than announced, or nothing announced: never past 100.
        assert_eq!(percent_of(40_000_000, 30_120_626), 100);
        assert_eq!(percent_of(5, 0), 100);
        assert_eq!(percent_of(u64::MAX, u64::MAX), 100);
    }

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(hex(&[0x0a, 0xff]), "0aff");
    }
}
