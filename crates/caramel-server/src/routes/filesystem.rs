//! Server-side folder picker (`GET /api/v1/filesystem/directories`).
//!
//! A web browser cannot hand a real disk path to the page, and Caramel often runs on a NAS
//! anyway, so the web app browses the *server's* folders through this endpoint (like
//! Jellyfin's "Select path" dialog) to fill a library path.
//!
//! Security: admin only once an account exists; before that (first-run onboarding, where the
//! admin account is being created) anyone reaching the server may browse, exactly like they
//! may create that first account. Only folder names are listed: files, file contents, sizes
//! and dates are never returned.

use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::{Query, State};
use caramel_core::UserRole;
use serde::{Deserialize, Serialize};

use crate::auth::OptionalAuthUser;
use crate::error::{ApiError, ApiResult};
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
    /// `true` when the listing was cut at [`MAX_ENTRIES`].
    pub truncated: bool,
}

/// `GET /api/v1/filesystem/directories?path=…`
pub async fn list_directories(
    State(state): State<AppState>,
    OptionalAuthUser(user): OptionalAuthUser,
    Query(query): Query<DirectoriesQuery>,
) -> ApiResult<Json<DirectoriesResponse>> {
    if state.db.has_any_user().await? {
        match user {
            None => return Err(ApiError::unauthorized("sign in required")),
            Some(user) if user.role != UserRole::Admin => {
                return Err(ApiError::forbidden("admin access required"));
            }
            Some(_) => {}
        }
    }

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
    if !path.is_absolute() {
        return Err(ApiError::bad_request("path must be absolute"));
    }
    let read = std::fs::read_dir(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::PermissionDenied => {
            ApiError::bad_request("Caramel is not allowed to open this folder")
        }
        // 400, not 404: the web client reads 404 as "API missing".
        _ => ApiError::bad_request("folder not found"),
    })?;

    let mut directories = Vec::new();
    let mut truncated = false;
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_hidden(&name) {
            continue;
        }
        let entry_path = entry.path();
        // `metadata` follows symlinks, so a link to a folder is offered like a folder.
        if !std::fs::metadata(&entry_path).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        if directories.len() == MAX_ENTRIES {
            truncated = true;
            break;
        }
        directories.push(DirectoryEntry {
            name,
            path: entry_path.to_string_lossy().into_owned(),
        });
    }
    directories.sort_by_key(|d| d.name.to_lowercase());

    Ok(DirectoriesResponse {
        path: Some(path.to_string_lossy().into_owned()),
        parent: path.parent().map(|p| p.to_string_lossy().into_owned()),
        directories,
        truncated,
    })
}

/// Dot folders, plus the system folders Synology (`@eaDir`, `@appstore`…, `#recycle`) and
/// Windows (`$RECYCLE.BIN`, `System Volume Information`) put next to the media.
fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
        || name.starts_with('@')
        || name.starts_with('$')
        || name.starts_with('#')
        || name.eq_ignore_ascii_case("System Volume Information")
        || name.eq_ignore_ascii_case("lost+found")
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
    fn lists_only_visible_folders_sorted() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["zeta", "Alpha", ".hidden", "@eaDir", "#recycle"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        std::fs::write(dir.path().join("movie.mkv"), b"x").unwrap();

        let res = list_subfolders(dir.path()).unwrap();
        let names: Vec<_> = res.directories.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Alpha", "zeta"]);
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
