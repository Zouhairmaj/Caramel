//! Native pure-Rust binary header parser for MKV / MP4 containers (zero ffprobe).

use std::path::Path;

/// Recognized media container based on magic bytes or extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerFormat {
    Matroska,
    Mp4,
    Unknown,
}

/// Quick container detection by file extension (placeholder until EBML/ISOBMFF binary probe).
pub fn detect_container_by_ext(path: &Path) -> ContainerFormat {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("mkv" | "webm") => ContainerFormat::Matroska,
        Some("mp4" | "m4v" | "mov") => ContainerFormat::Mp4,
        _ => ContainerFormat::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_mkv_and_mp4() {
        assert_eq!(
            detect_container_by_ext(Path::new("Dune.2024.4K.REMUX.mkv")),
            ContainerFormat::Matroska
        );
        assert_eq!(
            detect_container_by_ext(Path::new("Interstellar.mp4")),
            ContainerFormat::Mp4
        );
    }
}
