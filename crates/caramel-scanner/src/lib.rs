//! Parallel library scanner, filesystem watcher, and tolerant filename parser.

use std::path::Path;

use caramel_probe::{ContainerFormat, detect_container_by_ext};

/// Returns true if the given path looks like a supported video file.
pub fn is_supported_video(path: &Path) -> bool {
    detect_container_by_ext(path) != ContainerFormat::Unknown
}
