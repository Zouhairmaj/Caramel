//! Updates of the desktop app (CAR-167): find a newer Caramel in the GitHub releases and,
//! on macOS, install it in one click.
//!
//! - The menu bar app checks at launch, then about once a day, and when the person clicks
//!   « Check for Updates… ». The only request is a GET of the public releases list: no
//!   identifier, no usage data. Off when the machine is offline, or with
//!   `CARAMEL_UPDATE_CHECK_DISABLED=1` / a `.update_check_disabled` file in the data folder
//!   (the click still works: the person asked for it).
//! - A beta follows betas and stables, a stable only stables (« channel » of the version
//!   that runs).
//! - macOS: the zip attached to the release is downloaded, checked against its `.sha256`,
//!   unpacked next to the installed `Caramel.app`, checked (bundle id, version, signature),
//!   swapped in, and the new app is opened once this one has quit. A download made by
//!   Caramel itself carries no quarantine flag (only apps that ask for it, like browsers,
//!   set one), so Gatekeeper does not block the ad hoc signed app; a flag found anyway is
//!   removed, as the curl installer does.
//! - Windows: no installer is published yet, the « Update » button opens the release page.
//! - Synology: nothing here, DSM's Package Center handles updates.
//!
//! Choosing a release and reading the checksum file are pure functions, unit-tested on
//! every platform; only the installer runs macOS tools (`ditto`, `codesign`, `xattr`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// Public list of releases, newest first.
pub const RELEASES_API: &str =
    "https://api.github.com/repos/Zouhairmaj/caramel/releases?per_page=30";
/// How often the menu bar app looks for a new version.
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// `CARAMEL_UPDATE_CHECK_DISABLED=1`: no automatic check, whatever the data folder says.
pub const DISABLED_ENV: &str = "CARAMEL_UPDATE_CHECK_DISABLED";
/// File in the data folder that turns the automatic check off.
pub const DISABLED_FILENAME: &str = ".update_check_disabled";
/// End of the name of the Mac zip attached to each release (build-macos.yml).
pub const MAC_ZIP_SUFFIX: &str = "-macos-universal.zip";
/// Bundle identifier of Caramel.app (packaging/macos/Info.plist.in).
pub const BUNDLE_ID: &str = "video.caramel.app";
/// The Mac zip is about 30 MB: anything far bigger is not ours.
const MAX_ZIP_BYTES: u64 = 512 * 1024 * 1024;

/// Errors while checking or installing, in words shown in the menu.
#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("Can’t reach GitHub")]
    Network(#[from] reqwest::Error),
    #[error("GitHub answered {0}")]
    Status(u16),
    #[error("Download damaged, nothing was changed")]
    Checksum,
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
    /// Anything else (Windows, a bare binary): any newer release, shown with a link.
    Notify,
}

/// The Mac zip of a release and its checksum file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub zip_name: String,
    pub zip_url: String,
    pub zip_size: u64,
    pub sha256_url: String,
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

/// The newest release newer than `current` on its channel, or `None`.
///
/// A beta (`0.3.0-beta.4`) is offered betas and stables; a stable only stables. For the
/// Mac app, a release whose zip is not attached yet (still building) is skipped.
#[must_use]
pub fn pick(current: &str, releases: &[Release], target: Target) -> Option<Update> {
    let current = parse_version(current)?;
    let beta_channel = !current.pre.is_empty();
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
            Some((version, r, download))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(version, r, download)| Update {
            version: version.to_string(),
            notes_url: r.html_url.clone(),
            download: if target == Target::MacApp {
                download
            } else {
                None
            },
        })
}

fn mac_download(release: &Release) -> Option<Download> {
    let zip = release
        .assets
        .iter()
        .find(|a| a.name.starts_with("Caramel-") && a.name.ends_with(MAC_ZIP_SUFFIX))?;
    let sha_name = format!("{}.sha256", zip.name);
    let sha = release.assets.iter().find(|a| a.name == sha_name)?;
    Some(Download {
        zip_name: zip.name.clone(),
        zip_url: zip.browser_download_url.clone(),
        zip_size: zip.size,
        sha256_url: sha.browser_download_url.clone(),
    })
}

/// Read a `shasum -a 256` line (`<64 hex>  <file name>`) and return the lowercase hash,
/// when the line names `file_name` (or names nothing).
#[must_use]
pub fn parse_sha256_file(text: &str, file_name: &str) -> Option<String> {
    let line = text.lines().find(|l| !l.trim().is_empty())?;
    let mut parts = line.split_whitespace();
    let hash = parts.next()?.to_ascii_lowercase();
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match parts.next() {
        Some(name) if name.trim_start_matches('*') != file_name => None,
        _ => Some(hash),
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// HTTP client for GitHub: identifies Caramel and its version, nothing else.
pub fn client() -> Result<reqwest::Client, UpdateError> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("Caramel/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .build()?)
}

/// Ask GitHub for the releases and pick the update for this machine.
pub async fn check(
    client: &reqwest::Client,
    target: Target,
) -> Result<Option<Update>, UpdateError> {
    let response = client
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(UpdateError::Status(response.status().as_u16()));
    }
    let releases: Vec<Release> = response.json().await?;
    let found = pick(env!("CARGO_PKG_VERSION"), &releases, target);
    info!(
        current = env!("CARGO_PKG_VERSION"),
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

/// Download the zip into `dir`, checking its SHA-256 on the way. `progress` gets 0–100.
pub async fn download(
    client: &reqwest::Client,
    dl: &Download,
    dir: &Path,
    cancel: &CancellationToken,
    mut progress: impl FnMut(u8),
) -> Result<PathBuf, UpdateError> {
    let sums = client
        .get(&dl.sha256_url)
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
    if !sums.status().is_success() {
        return Err(UpdateError::Status(sums.status().as_u16()));
    }
    let expected =
        parse_sha256_file(&sums.text().await?, &dl.zip_name).ok_or(UpdateError::Checksum)?;

    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join(&dl.zip_name);
    let mut file = tokio::fs::File::create(&path).await?;
    let mut response = client.get(&dl.zip_url).send().await?;
    if !response.status().is_success() {
        return Err(UpdateError::Status(response.status().as_u16()));
    }
    let total = response.content_length().unwrap_or(dl.zip_size).max(1);
    let mut hasher = Sha256::new();
    let mut done: u64 = 0;
    let mut shown = u8::MAX;
    loop {
        let chunk = tokio::select! {
            () = cancel.cancelled() => {
                drop(file);
                let _ = tokio::fs::remove_file(&path).await;
                return Err(UpdateError::Cancelled);
            }
            chunk = response.chunk() => chunk?,
        };
        let Some(chunk) = chunk else { break };
        done += chunk.len() as u64;
        if done > MAX_ZIP_BYTES {
            return Err(UpdateError::Install("Download too big".to_owned()));
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        let pct = ((done.min(total) * 100) / total) as u8;
        if pct != shown {
            shown = pct;
            progress(pct);
        }
    }
    file.flush().await?;
    drop(file);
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
        // Caramel's own download has no quarantine flag; clear one inherited anyway so
        // Gatekeeper does not stop the ad hoc signed app (the curl installer does the same).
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
    progress: impl FnMut(u8),
) -> Result<PathBuf, UpdateError> {
    let dl = update
        .download
        .as_ref()
        .ok_or_else(|| UpdateError::Install("No Mac download in this release".to_owned()))?;
    let zip = download(client, dl, cache_dir, cancel, progress).await?;
    if cancel.is_cancelled() {
        return Err(UpdateError::Cancelled);
    }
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

    fn release(tag: &str, pre: bool, mac: bool) -> Release {
        let mut assets = vec![Asset {
            name: format!("caramel-{}-armv8.spk", tag.trim_start_matches('v')),
            browser_download_url: "https://example.invalid/spk".into(),
            size: 1,
        }];
        if mac {
            let zip = format!("Caramel-{}{MAC_ZIP_SUFFIX}", tag.trim_start_matches('v'));
            assets.push(Asset {
                name: format!("{zip}.sha256"),
                browser_download_url: format!("https://example.invalid/{zip}.sha256"),
                size: 90,
            });
            assets.push(Asset {
                name: zip.clone(),
                browser_download_url: format!("https://example.invalid/{zip}"),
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
        let up = pick("0.3.0-beta.4", &list, Target::MacApp).unwrap();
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
            pick("0.3.0-beta.4", &list, Target::MacApp).unwrap().version,
            "0.3.0"
        );
    }

    #[test]
    fn stable_ignores_betas() {
        let list = [
            release("v0.3.0-beta.5", true, true),
            release("v0.2.0", false, true),
        ];
        assert_eq!(pick("0.2.0", &list, Target::MacApp), None);
        // A pre-release tag counts as a beta even if the release is not marked as one.
        let list = [release("v0.3.0-beta.5", false, true)];
        assert_eq!(pick("0.2.0", &list, Target::Notify), None);
        let list = [release("v0.3.0", false, true)];
        assert_eq!(
            pick("0.2.0", &list, Target::MacApp).unwrap().version,
            "0.3.0"
        );
    }

    #[test]
    fn nothing_when_up_to_date_or_draft() {
        let list = [
            release("v0.3.0-beta.4", true, true),
            release("v0.3.0-beta.3", true, true),
        ];
        assert_eq!(pick("0.3.0-beta.4", &list, Target::MacApp), None);
        let mut draft = release("v0.3.0-beta.5", true, true);
        draft.draft = true;
        assert_eq!(pick("0.3.0-beta.4", &[draft], Target::MacApp), None);
    }

    #[test]
    fn mac_waits_for_the_zip_windows_does_not() {
        // beta.5 published, its Mac zip still building: the Mac keeps what it can install.
        let list = [
            release("v0.3.0-beta.5", true, false),
            release("v0.3.0-beta.4", true, true),
        ];
        assert_eq!(
            pick("0.3.0-beta.3", &list, Target::MacApp).unwrap().version,
            "0.3.0-beta.4"
        );
        assert_eq!(pick("0.3.0-beta.4", &list, Target::MacApp), None);
        let win = pick("0.3.0-beta.4", &list, Target::Notify).unwrap();
        assert_eq!(win.version, "0.3.0-beta.5");
        assert_eq!(win.download, None);
        assert!(win.notes_url.ends_with("/v0.3.0-beta.5"));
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
        assert_eq!(parse_sha256_file(&h, "Caramel.zip"), Some(h.clone()));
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
            "browser_download_url":"https://github.com/x/Caramel-0.3.0-beta.3-macos-universal.zip.sha256"}],
            "body":"notes","author":{"login":"x"}}]"#;
        let list: Vec<Release> = serde_json::from_str(json).unwrap();
        assert!(
            pick("0.3.0-beta.2", &list, Target::MacApp)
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
    fn hex_is_lowercase() {
        assert_eq!(hex(&[0x0a, 0xff]), "0aff");
    }
}
