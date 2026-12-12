//! Parallel library scanner, filesystem watcher, and tolerant filename parser.

pub mod parser;
pub mod scanner;
pub mod sidecar;
pub mod watcher;

use std::path::Path;

use caramel_probe::{ContainerFormat, detect_container_by_ext};

pub use parser::{
    ParsedEpisode, ParsedMedia, ParsedMovie, compute_sort_title, parse_filename, parse_media_path,
};
pub use scanner::{
    ScanProgress, ScanReport, count_video_files, library_scan_lock, running_scans, scan_library,
    scan_library_with_progress,
};
pub use watcher::{DEFAULT_DEBOUNCE, LibraryWatcher};

const EXTRA_VIDEO_EXTENSIONS: &[&str] = &[
    "avi", "ts", "m2ts", "mpg", "mpeg", "wmv", "flv", "ogv", "vob", "3gp", "divx",
];

/// Returns `true` if the given path has a recognized video container extension.
#[must_use]
pub fn is_supported_video(path: &Path) -> bool {
    if detect_container_by_ext(path) != ContainerFormat::Unknown {
        return true;
    }

    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|ext| EXTRA_VIDEO_EXTENSIONS.contains(&ext.as_str()))
}
