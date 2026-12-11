//! Server-side folder picker (`GET /api/v1/filesystem/directories`).
//!
//! A web browser cannot hand a real disk path to the page, and Caramel often runs on a NAS
//! anyway, so the web app browses the *server's* folders through this endpoint (like
//! Jellyfin's "Select path" dialog) to fill a library path.
//!
//! Security: admin only once an account exists; before that (first-run onboarding) only a
//! browser on the computer running Caramel may browse (CAR-152). Only folder names are
//! listed: files, file contents, sizes and dates are never returned.

use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use caramel_core::{User, UserRole};
use serde::{Deserialize, Serialize};

use crate::auth::{ClientIp, OptionalAuthUser};
use crate::error::{ApiError, ApiResult};
use crate::routes::native_picker::{is_same_computer, is_same_origin_post};
use crate::state::AppState;

/// Upper bound on the folders returned for one listing (a huge download folder must not
/// produce a multi-megabyte answer).
const MAX_ENTRIES: usize = 2_000;

#[derive(Debug, Deserialize)]
pub struct DirectoriesQuery {
    /// Absolute folder to list. Absent or empty: the starting places (roots).
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryEntry {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoriesResponse {
    /// The folder listed, or `None` for the list of roots.
    pub path: Option<String>,
    /// Folder one level up (`None` at a root or for the roots list).
    pub parent: Option<String>,
    pub directories: Vec<DirectoryEntry>,
    /// `true` when the listing was cut at `MAX_ENTRIES`.
    pub truncated: bool,
}

/// Admin only once an account exists. Before the first account (first-run onboarding) the
/// server listens on every interface with no one to sign in as, so browsing is limited to a
/// browser on the computer running Caramel (see [`is_same_computer`]); a NAS set up from
/// another device types its first path, then browses from Settings once the admin exists.
pub(crate) async fn require_browse_access(
    state: &AppState,
    user: Option<&User>,
    client_ip: Option<IpAddr>,
    headers: &HeaderMap,
) -> ApiResult<()> {
    if state.db.has_any_user().await? {
        match user {
            None => return Err(ApiError::unauthorized("sign in required")),
            Some(user) if user.role != UserRole::Admin => {
                return Err(ApiError::forbidden("admin access required"));
            }
            Some(_) => {}
        }
    } else if !is_same_computer(client_ip, headers) || !origin_absent_or_same(headers) {
        return Err(ApiError::forbidden(
            "Type the folder path for now. You can browse folders in Settings once your account is created.",
        ));
    }
    Ok(())
}

/// No `Origin` (plain navigation, same-origin GET) or exactly this server: another page on a
/// different localhost port must not read the listing through the permissive CORS layer.
fn origin_absent_or_same(headers: &HeaderMap) -> bool {
    !headers.contains_key(axum::http::header::ORIGIN) || is_same_origin_post(headers)
}

/// `GET /api/v1/filesystem/directories?path=…`
pub async fn list_directories(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    Query(query): Query<DirectoriesQuery>,
) -> ApiResult<Json<DirectoriesResponse>> {
    require_browse_access(&state, user.as_ref(), client_ip, &headers).await?;

    let requested = query
        .path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from);

    let response = tokio::task::spawn_blocking(move || match requested {
        None => Ok(DirectoriesResponse {
            path: None,
            parent: None,
            directories: roots(),
            truncated: false,
        }),
        Some(path) => list_subfolders(&path),
    })
    .await
    .map_err(|err| ApiError::internal(format!("folder listing failed: {err}")))??;

    Ok(Json(response))
}

/// Folders of `path`, sorted by name (case-insensitive), hidden and NAS system folders left out.
fn list_subfolders(path: &Path) -> ApiResult<DirectoriesResponse> {
    validate_path(path)?;
    let read = std::fs::read_dir(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::PermissionDenied => {
            ApiError::bad_request("Caramel is not allowed to open this folder")
        }
        // 400, not 404: the web client reads 404 as "API missing".
        _ => ApiError::bad_request("folder not found"),
    })?;

    let mut directories = Vec::new();
    for entry in read.flatten() {
        // The type comes with the directory read on most systems: no extra disk access for
        // the (possibly thousands of) files. Only symlinks are followed, so a link to a
        // folder is offered like a folder.
        let is_dir = match entry.file_type() {
            Ok(t) if t.is_dir() => true,
            Ok(t) if t.is_symlink() => std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()),
            _ => false,
        };
        if !is_dir {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_hidden(&name) {
            continue;
        }
        directories.push(DirectoryEntry {
            path: entry.path().to_string_lossy().into_owned(),
            name,
        });
    }
    directories.sort_by_cached_key(|d| d.name.to_lowercase());
    let truncated = directories.len() > MAX_ENTRIES;
    directories.truncate(MAX_ENTRIES);

    Ok(DirectoriesResponse {
        path: Some(path.to_string_lossy().into_owned()),
        parent: path.parent().map(|p| p.to_string_lossy().into_owned()),
        directories,
        truncated,
    })
}

/// Absolute, no `.`/`..`, no Windows network path.
fn validate_path(path: &Path) -> ApiResult<()> {
    if !path.is_absolute() {
        return Err(ApiError::bad_request("path must be absolute"));
    }
    // `..` would make the Up button and the saved library path confusing: refuse it.
    if path
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(ApiError::bad_request("path must not contain '.' or '..'"));
    }
    // Windows: `\\host\share` is "absolute" and opening it makes the server authenticate to
    // that host over SMB (leaking the service account's NTLM hash). Only local drives.
    if cfg!(windows) && is_windows_network_path(&path.to_string_lossy()) {
        return Err(ApiError::bad_request("network paths are not supported"));
    }
    Ok(())
}

/// A Windows path that leaves the local drives: UNC (`\\host\share`), device and verbatim
/// prefixes (`\\?\`, `\\.\`). Windows takes `/` for `\` in the two leading separators,
/// in any mix (`\/host`, `/\host`), so each of the two is checked on its own.
fn is_windows_network_path(raw: &str) -> bool {
    let mut chars = raw.chars();
    let is_separator = |c: Option<char>| matches!(c, Some('\\' | '/'));
    is_separator(chars.next()) && is_separator(chars.next())
}

/// Stop counting past this many files, or after [`COUNT_TIME_LIMIT`].
const COUNT_LIMIT: usize = 100_000;
const COUNT_TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoCountResponse {
    pub path: String,
    /// Video files a scan of this folder would read (same rules as the scanner).
    pub count: usize,
    /// `true` when counting stopped early (huge folder): `count` is then a minimum.
    pub truncated: bool,
}

/// `GET /api/v1/filesystem/video-count?path=…` — how many video files a folder holds, for
/// the onboarding folder list ("412 video files found"). Same access rule as the picker.
pub async fn count_videos(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    Query(query): Query<DirectoriesQuery>,
) -> ApiResult<Json<VideoCountResponse>> {
    require_browse_access(&state, user.as_ref(), client_ip, &headers).await?;
    let raw = query
        .path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .ok_or_else(|| ApiError::bad_request("path is required"))?
        .to_owned();
    let path = PathBuf::from(&raw);
    validate_path(&path)?;
    if !path.is_dir() {
        return Err(ApiError::bad_request("folder not found"));
    }
    // Public before the first account: at most two counts at a time, so repeated requests
    // cannot tie up the server's threads.
    static COUNTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let permit = COUNTS
        .acquire()
        .await
        .map_err(|_| ApiError::internal("counting unavailable"))?;
    let (count, truncated) = tokio::task::spawn_blocking(move || {
        // Held until the walk ends, even if the request that started it is cancelled.
        let _permit = permit;
        let deadline = std::time::Instant::now() + COUNT_TIME_LIMIT;
        caramel_scanner::count_video_files(&path, COUNT_LIMIT, Some(deadline))
    })
    .await
    .map_err(|err| ApiError::internal(format!("counting failed: {err}")))?;
    Ok(Json(VideoCountResponse {
        path: raw,
        count,
        truncated,
    }))
}

/// Dot folders, plus the system folders Synology (`@eaDir`, `@appstore`…, `#recycle`,
/// `#snapshot`) and Windows (`$RECYCLE.BIN`, `System Volume Information`) put next to the media.
fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
        || name.starts_with('@')
        || [
            "#recycle",
            "#snapshot",
            "$RECYCLE.BIN",
            "System Volume Information",
            "lost+found",
        ]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
}

/// Starting places: drives on Windows; on Unix the Synology volumes (`/volume1`…), the
/// mounted disks (`/Volumes/*` on macOS, `/mnt/*`, `/media/*`, QNAP `/share/*`), the home
/// folder and `/`.
fn roots() -> Vec<DirectoryEntry> {
    let mut out: Vec<DirectoryEntry> = Vec::new();
    let mut push = |name: String, path: PathBuf| {
        let path = path.to_string_lossy().into_owned();
        if !out.iter().any(|e| e.path == path) {
            out.push(DirectoryEntry { name, path });
        }
    };

    if cfg!(windows) {
        for letter in b'A'..=b'Z' {
            let drive = format!("{}:\\", letter as char);
            if Path::new(&drive).is_dir() {
                push(drive.clone(), PathBuf::from(drive));
            }
        }
    } else {
        // Synology DSM: /volume1, /volume2, /volumeUSB1…
        let mut volumes: Vec<PathBuf> = std::fs::read_dir("/")
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("volume"))
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        volumes.sort();
        for v in volumes {
            push(v.to_string_lossy().into_owned(), v);
        }
        for mount_dir in ["/Volumes", "/mnt", "/media", "/share"] {
            let mut children: Vec<PathBuf> = std::fs::read_dir(mount_dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| !is_hidden(&e.file_name().to_string_lossy()))
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            children.sort();
            for c in children {
                push(c.to_string_lossy().into_owned(), c);
            }
        }
    }

    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
    {
        push("Home".to_owned(), home);
    }
    if !cfg!(windows) {
        push("/".to_owned(), PathBuf::from("/"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_network_paths_are_recognised_with_any_mix_of_separators() {
        for raw in [
            r"\\host\share",
            "//host/share",
            r"\/host/share",
            r"/\host\share",
            r"\\?\C:\Users",
            r"\\.\pipe\x",
        ] {
            assert!(is_windows_network_path(raw), "{raw}");
        }
        for raw in [r"C:\Users", "C:/Users", r"\Users", "/Users", "", "D:"] {
            assert!(!is_windows_network_path(raw), "{raw}");
        }
    }

    #[test]
    fn lists_only_visible_folders_sorted() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["zeta", "Alpha", ".hidden", "@eaDir", "#recycle", "#Movies"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        std::fs::write(dir.path().join("movie.mkv"), b"x").unwrap();

        let res = list_subfolders(dir.path()).unwrap();
        let names: Vec<_> = res.directories.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["#Movies", "Alpha", "zeta"]);
        assert_eq!(
            res.parent.as_deref(),
            dir.path().parent().and_then(Path::to_str)
        );
        assert!(!res.truncated);
    }

    #[test]
    fn rejects_relative_and_missing_paths() {
        assert!(list_subfolders(Path::new("relative/dir")).is_err());
        assert!(list_subfolders(Path::new("/definitely/not/here/caramel")).is_err());
        assert!(list_subfolders(Path::new("/tmp/../etc")).is_err());
    }

    #[test]
    fn roots_are_absolute_and_unique() {
        let roots = roots();
        assert!(!roots.is_empty());
        for r in &roots {
            assert!(Path::new(&r.path).is_absolute(), "{r:?}");
        }
        let mut paths: Vec<_> = roots.iter().map(|r| r.path.clone()).collect();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), roots.len());
    }
}
