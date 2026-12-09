//! Native folder dialog (`/api/v1/filesystem/native-picker`, CAR-149).
//!
//! When the browser runs on the same computer as Caramel (Caramel.app on a Mac, Windows),
//! "Browse…" opens the system's own folder dialog (Finder, Explorer) instead of Caramel's
//! in-page folder browser. Elsewhere (phone, other PC, NAS) the web app keeps using
//! `GET /api/v1/filesystem/directories`.
//!
//! The dialog is shown by a short-lived helper process (`osascript` on macOS, PowerShell on
//! Windows, `zenity`/`kdialog` on a Linux desktop) rather than a GUI crate: it needs no
//! main-thread event loop inside the server and adds no dependency.
//!
//! Security, on top of the folder picker's own rule (admin, or first run before any account):
//! the request must really come from this computer. The TCP peer must be loopback, the
//! `Host` (and `Origin`, when sent) must name localhost, and no proxy header may be present,
//! because Tailscale Funnel/Serve or a local reverse proxy also connect from loopback while
//! carrying a remote visitor's request. Otherwise a remote admin could pop dialogs on the
//! server's screen. One dialog at a time.
//!
//! Limit: a plain local forwarder that adds no proxy header and keeps `Host: 127.0.0.1`
//! (bare nginx `proxy_pass`, `ssh -L`, socat) makes remote visitors look local. Caramel
//! does not set one up; whoever adds one should also add `X-Forwarded-For`.

use std::net::IpAddr;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::header::{HOST, ORIGIN};
use serde::Serialize;
use tracing::warn;

use crate::auth::{ClientIp, OptionalAuthUser};
use crate::error::{ApiError, ApiResult};
use crate::routes::filesystem::require_browse_access;
use crate::state::AppState;

/// Longest a dialog may stay open before Caramel closes it.
const DIALOG_TIMEOUT: Duration = Duration::from_secs(5 * 60);

const PROMPT: &str = "Choose a media folder for Caramel";

/// Headers a reverse proxy (Tailscale Funnel/Serve, Caddy, nginx…) adds for a remote visitor.
const PROXY_HEADERS: [&str; 12] = [
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-forwarded-server",
    "x-real-ip",
    "x-client-ip",
    "true-client-ip",
    "cf-connecting-ip",
    "via",
    "tailscale-user-login",
    "tailscale-funnel-request",
];

static DIALOG_OPEN: AtomicBool = AtomicBool::new(false);

struct DialogGuard;

impl Drop for DialogGuard {
    fn drop(&mut self) {
        DIALOG_OPEN.store(false, Ordering::SeqCst);
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePickerAvailability {
    pub available: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePickerResult {
    /// The chosen folder, or `None` when the dialog was cancelled.
    pub path: Option<String>,
}

/// `GET /api/v1/filesystem/native-picker`: can this browser get the native dialog?
pub async fn availability(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
) -> ApiResult<Json<NativePickerAvailability>> {
    require_browse_access(&state, user.as_ref(), client_ip, &headers).await?;
    let available = is_same_computer(client_ip, &headers) && dialog_command().is_some();
    Ok(Json(NativePickerAvailability { available }))
}

/// `POST /api/v1/filesystem/native-picker`: show the dialog and return the chosen folder.
pub async fn open(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
) -> ApiResult<Json<NativePickerResult>> {
    require_browse_access(&state, user.as_ref(), client_ip, &headers).await?;
    if !is_same_computer(client_ip, &headers) || !is_same_origin_post(&headers) {
        return Err(ApiError::forbidden(
            "the system folder dialog is only available on the computer running Caramel",
        ));
    }
    let Some(command) = dialog_command() else {
        return Err(ApiError::bad_request(
            "no system folder dialog on this computer",
        ));
    };
    if DIALOG_OPEN.swap(true, Ordering::SeqCst) {
        return Err(ApiError::conflict("a folder dialog is already open"));
    }
    // Released when the dialog closes; the blocking task owns it, so a browser that gives up
    // waiting (tab closed) does not unlock while the dialog is still on screen.
    let guard = DialogGuard;
    let outcome = tokio::task::spawn_blocking(move || {
        let _guard = guard;
        run_dialog(command)
    })
    .await;

    let path = outcome
        .map_err(|err| ApiError::internal(format!("folder dialog failed: {err}")))?
        .map_err(|err| {
            warn!(error = %err, "native folder dialog failed");
            ApiError::internal("the system folder dialog could not be opened")
        })?;
    Ok(Json(NativePickerResult { path }))
}

/// A reverse proxy (Tailscale Funnel/Serve, Caddy, nginx…) relayed this request.
pub(crate) fn has_proxy_headers(headers: &HeaderMap) -> bool {
    PROXY_HEADERS.iter().any(|h| headers.contains_key(*h))
}

/// The request comes from a browser on this computer, not through a proxy.
pub(crate) fn is_same_computer(client_ip: Option<IpAddr>, headers: &HeaderMap) -> bool {
    // `to_canonical`: a dual-stack listener reports an IPv4 peer as `::ffff:127.0.0.1`.
    if !client_ip.is_some_and(|ip| ip.to_canonical().is_loopback()) {
        return false;
    }
    if has_proxy_headers(headers) {
        return false;
    }
    let host_ok = headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|host| is_local_host(strip_port(host)));
    // Sent by browsers on POST: blocks other websites (CSRF) and DNS-rebinding pages.
    let origin_ok = match headers.get(ORIGIN) {
        None => true,
        Some(origin) => origin
            .to_str()
            .ok()
            .and_then(|o| o.split_once("://").map(|(_, rest)| rest))
            .is_some_and(|authority| is_local_host(strip_port(authority))),
    };
    host_ok && origin_ok
}

/// Browsers always send `Origin` on a POST. Requiring it to be exactly this server
/// (scheme aside, same host AND port) refuses another local page (a dev server on
/// `localhost:3000`, another app) whose requests would otherwise carry the session cookie,
/// as well as non-browser clients and proxies that rewrite `Host`.
pub(crate) fn is_same_origin_post(headers: &HeaderMap) -> bool {
    let host = headers.get(HOST).and_then(|v| v.to_str().ok());
    let origin_authority = headers
        .get(ORIGIN)
        .and_then(|v| v.to_str().ok())
        .and_then(|o| {
            o.split_once("://")
                .map(|(_, rest)| rest.trim_end_matches('/'))
        });
    matches!((host, origin_authority), (Some(h), Some(o)) if h.trim().eq_ignore_ascii_case(o))
}

pub(crate) fn strip_port(authority: &str) -> &str {
    let authority = authority.trim().trim_end_matches('/');
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    authority.rsplit_once(':').map_or(authority, |(h, _)| h)
}

fn is_local_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.to_canonical().is_loopback())
}

/// The helper program and its arguments for this OS, if a desktop dialog can be shown.
fn dialog_command() -> Option<(String, Vec<String>)> {
    if cfg!(target_os = "macos") {
        let script = format!("activate\nPOSIX path of (choose folder with prompt \"{PROMPT}\")");
        return Some(("osascript".into(), vec!["-e".into(), script]));
    }
    if cfg!(windows) {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false; \
             $owner = New-Object System.Windows.Forms.Form -Property @{{TopMost = $true; \
               ShowInTaskbar = $false; Opacity = 0; StartPosition = 'CenterScreen'}}; \
             $owner.Show(); $owner.Activate(); \
             $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
             $d.Description = '{PROMPT}'; \
             if ($d.ShowDialog($owner) -eq 'OK') {{ $d.SelectedPath }}; \
             $owner.Close()"
        );
        return Some((
            "powershell.exe".into(),
            vec![
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-STA".into(),
                "-Command".into(),
                script,
            ],
        ));
    }
    // Linux / BSD desktop: only with a graphical session and a dialog tool installed.
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    if on_path("zenity") {
        return Some((
            "zenity".into(),
            vec![
                "--file-selection".into(),
                "--directory".into(),
                format!("--title={PROMPT}"),
            ],
        ));
    }
    if on_path("kdialog") {
        return Some((
            "kdialog".into(),
            vec![
                "--getexistingdirectory".into(),
                std::env::var("HOME").unwrap_or_else(|_| "/".into()),
                "--title".into(),
                PROMPT.into(),
            ],
        ));
    }
    None
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

/// Run the helper, wait for the user (at most [`DIALOG_TIMEOUT`]) and read the chosen path.
/// Cancelling the dialog makes every helper exit with an error code: that is `Ok(None)`.
fn run_dialog((program, args): (String, Vec<String>)) -> std::io::Result<Option<String>> {
    let mut command = Command::new(&program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashing behind the dialog.
        command.creation_flags(0x0800_0000);
    }
    // If Caramel quits while a dialog is open, the helper outlives it until the user closes
    // the dialog or the OS session ends; nothing else depends on it.
    let mut child = command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + DIALOG_TIMEOUT;
    loop {
        if child.try_wait()?.is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(clean_path(&String::from_utf8_lossy(&output.stdout)))
}

/// Trim the newline and the trailing slash macOS adds (`/Volumes/Media/`), keep roots intact.
fn clean_path(raw: &str) -> Option<String> {
    let path = raw
        .trim_start_matches('\u{feff}')
        .trim_matches(['\r', '\n'])
        .trim();
    if path.is_empty() {
        return None;
    }
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || trimmed.ends_with(':') {
        // "/" or "C:\": the slash is the root itself.
        return Some(path.to_owned());
    }
    Some(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_static(v));
        }
        h
    }

    const LOOPBACK: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));

    #[test]
    fn local_browser_is_accepted() {
        assert!(is_same_computer(
            LOOPBACK,
            &headers(&[("host", "localhost:8096")])
        ));
        // Dual-stack listener: the IPv4 loopback peer arrives IPv4-mapped.
        assert!(is_same_computer(
            "::ffff:127.0.0.1".parse().ok(),
            &headers(&[("host", "localhost:8096")])
        ));
        assert!(is_same_computer(
            LOOPBACK,
            &headers(&[("host", "127.0.0.1:8096")])
        ));
        assert!(is_same_computer(
            Some(IpAddr::V6(Ipv6Addr::LOCALHOST)),
            &headers(&[("host", "[::1]:8096"), ("origin", "http://[::1]:8096")])
        ));
        assert!(is_same_computer(
            LOOPBACK,
            &headers(&[
                ("host", "localhost:8096"),
                ("origin", "http://localhost:8096")
            ])
        ));
    }

    #[test]
    fn remote_or_proxied_requests_are_refused() {
        // Another device on the LAN.
        let lan = Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)));
        assert!(!is_same_computer(
            lan,
            &headers(&[("host", "localhost:8096")])
        ));
        // No connect info at all.
        assert!(!is_same_computer(
            None,
            &headers(&[("host", "localhost:8096")])
        ));
        // Tailscale Funnel / reverse proxy: loopback peer but a public Host or proxy headers.
        assert!(!is_same_computer(
            LOOPBACK,
            &headers(&[("host", "zounas.tail1234.ts.net")])
        ));
        assert!(!is_same_computer(
            LOOPBACK,
            &headers(&[
                ("host", "localhost:8096"),
                ("x-forwarded-for", "203.0.113.9")
            ])
        ));
        assert!(!is_same_computer(
            LOOPBACK,
            &headers(&[
                ("host", "localhost:8096"),
                ("tailscale-user-login", "a@b.c")
            ])
        ));
        // Another website posting to localhost, or DNS rebinding.
        assert!(!is_same_computer(
            LOOPBACK,
            &headers(&[
                ("host", "localhost:8096"),
                ("origin", "https://evil.example")
            ])
        ));
        assert!(!is_same_computer(
            LOOPBACK,
            &headers(&[("host", "localhost.evil.example:8096")])
        ));
        assert!(!is_same_computer(LOOPBACK, &headers(&[])));
    }

    #[test]
    fn post_needs_this_exact_origin() {
        assert!(is_same_origin_post(&headers(&[
            ("host", "127.0.0.1:8096"),
            ("origin", "http://127.0.0.1:8096")
        ])));
        // Another local page (other port), no Origin (non-browser), rewritten Host.
        assert!(!is_same_origin_post(&headers(&[
            ("host", "localhost:8096"),
            ("origin", "http://localhost:3000")
        ])));
        assert!(!is_same_origin_post(&headers(&[(
            "host",
            "localhost:8096"
        )])));
        assert!(!is_same_origin_post(&headers(&[
            ("host", "127.0.0.1:8096"),
            ("origin", "http://localhost:8096")
        ])));
    }

    #[test]
    fn chosen_paths_are_cleaned() {
        assert_eq!(
            clean_path("/Volumes/Media/\n").as_deref(),
            Some("/Volumes/Media")
        );
        assert_eq!(clean_path("/\n").as_deref(), Some("/"));
        assert_eq!(clean_path("C:\\Films\r\n").as_deref(), Some("C:\\Films"));
        assert_eq!(clean_path("C:\\\r\n").as_deref(), Some("C:\\"));
        assert_eq!(
            clean_path("\u{feff}C:\\Films\r\n").as_deref(),
            Some("C:\\Films")
        );
        assert_eq!(clean_path("\n"), None);
    }
}
