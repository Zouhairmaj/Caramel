//! Local sidecar artwork discovery next to media files and series directories.
//!
//! Local artwork always takes priority over remote TMDB artwork.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Supported sidecar image file extensions (checked in priority order).
const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp"];

/// Supported sidecar logo file extensions (transparent formats prioritized).
const LOGO_EXTENSIONS: &[&str] = &["png", "webp", "jpg", "jpeg"];

/// Local poster, backdrop, and title logo files discovered next to a media item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalArtwork {
    pub poster: Option<PathBuf>,
    pub backdrop: Option<PathBuf>,
    pub logo: Option<PathBuf>,
}

/// Discover local poster and backdrop/fanart sidecar images for a media file or directory.
///
/// For a movie file `/movies/Dune/Dune (2021).mkv`, checks (case-insensitively):
/// - Poster: `Dune (2021)-poster.{jpg,jpeg,png,webp}`, `poster.*`, `folder.*`, `cover.*`
/// - Backdrop: `Dune (2021)-fanart.*`, `Dune (2021)-backdrop.*`, `fanart.*`, `backdrop.*`
///
/// For a series directory `/shows/Severance`, checks:
/// - Poster: `poster.*`, `folder.*`, `cover.*`
/// - Backdrop: `fanart.*`, `backdrop.*`
#[must_use]
pub fn discover_local_artwork(media_path: &Path) -> LocalArtwork {
    let (dir, stem) = if media_path.is_dir() {
        (media_path, None)
    } else {
        let Some(parent) = media_path.parent() else {
            return LocalArtwork::default();
        };
        let stem = media_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_lowercase);
        (parent, stem)
    };

    let entries = index_directory_files(dir);
    if entries.is_empty() {
        return LocalArtwork::default();
    }

    let mut poster_bases: Vec<String> = Vec::with_capacity(4);
    let mut backdrop_bases: Vec<String> = Vec::with_capacity(4);
    let mut logo_bases: Vec<String> = Vec::with_capacity(4);

    if let Some(stem) = stem {
        poster_bases.push(format!("{stem}-poster"));
        backdrop_bases.push(format!("{stem}-fanart"));
        backdrop_bases.push(format!("{stem}-backdrop"));
        logo_bases.push(format!("{stem}-clearlogo"));
        logo_bases.push(format!("{stem}-logo"));
    }

    poster_bases.extend(["poster".to_owned(), "folder".to_owned(), "cover".to_owned()]);
    backdrop_bases.extend(["fanart".to_owned(), "backdrop".to_owned()]);
    logo_bases.extend(["clearlogo".to_owned(), "logo".to_owned()]);

    LocalArtwork {
        poster: find_first_matching(&entries, &poster_bases, IMAGE_EXTENSIONS),
        backdrop: find_first_matching(&entries, &backdrop_bases, IMAGE_EXTENSIONS),
        logo: find_first_matching(&entries, &logo_bases, LOGO_EXTENSIONS),
    }
}

/// Find a Kodi-style episode thumbnail next to an episode file:
/// `S01E01.mkv` → `S01E01-thumb.{jpg,jpeg,png,webp}` (case-insensitive).
#[must_use]
pub fn discover_episode_thumb(episode_file: &Path) -> Option<PathBuf> {
    let parent = episode_file.parent()?;
    let entries = index_directory_files(parent);
    discover_episode_thumb_in_dir(&entries, episode_file)
}

/// Look up a Kodi-style episode thumbnail (`<stem>-thumb.{jpg,jpeg,png,webp}`) in a
/// pre-indexed directory map created by [`index_directory_files`].
#[must_use]
pub fn discover_episode_thumb_in_dir(
    entries: &HashMap<String, PathBuf>,
    episode_file: &Path,
) -> Option<PathBuf> {
    let stem = episode_file.file_stem()?.to_str()?.to_lowercase();
    find_first_matching(entries, &[format!("{stem}-thumb")], IMAGE_EXTENSIONS)
}

/// Index all regular files in `dir` keyed by their lowercased filename.
///
/// Uses `DirEntry::file_type()` to avoid per-entry `stat()` syscalls on regular files
/// (falling back to `Path::is_file()` only for symlinks).
#[must_use]
pub fn index_directory_files(dir: &Path) -> HashMap<String, PathBuf> {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return HashMap::new();
    };

    let mut map = HashMap::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        let is_file = match entry.file_type() {
            Ok(ft) if ft.is_file() => true,
            Ok(ft) if ft.is_symlink() => path.is_file(),
            Ok(_) => false,
            Err(_) => path.is_file(),
        };
        if !is_file {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            map.insert(name.to_lowercase(), path);
        }
    }
    map
}

fn find_first_matching(
    entries: &HashMap<String, PathBuf>,
    bases: &[String],
    extensions: &[&str],
) -> Option<PathBuf> {
    for base in bases {
        for ext in extensions {
            let candidate = format!("{base}.{ext}");
            if let Some(path) = entries.get(&candidate) {
                return Some(path.clone());
            }
        }
    }
    None
}
