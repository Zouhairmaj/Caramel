//! Local WebP artwork cache using pure-Rust image decoding, resizing, and WebP encoding.
//!
//! Cached files are stored under `<cache_dir>/artwork/<media_id>_poster.webp` and
//! `<cache_dir>/artwork/<media_id>_backdrop.webp` using atomic `.tmp` → rename writes
//! so concurrent HTTP readers never observe partially written images.

use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use caramel_core::{CaramelError, CaramelResult};
use image::ImageFormat;
use image::imageops::FilterType;
use uuid::Uuid;

/// Maximum width in pixels for cached poster WebP files.
pub const POSTER_MAX_WIDTH: u32 = 600;

/// Maximum width in pixels for cached backdrop/fanart WebP files.
pub const BACKDROP_MAX_WIDTH: u32 = 1920;

/// Maximum width in pixels for cached title logo WebP files (transparent RGBA8 preserved).
pub const LOGO_MAX_WIDTH: u32 = 800;

/// Maximum width in pixels for cached episode stills (16:9 cards, sharp on Retina).
pub const STILL_MAX_WIDTH: u32 = 800;

/// Artwork slot managed by [`ArtworkCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtworkKind {
    Poster,
    Backdrop,
    Logo,
    /// Per-episode image (TMDB `still_path` or a local `<episode>-thumb.*`).
    Still,
}

impl ArtworkKind {
    /// Filename suffix used inside `<cache_dir>/artwork/`.
    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Poster => "poster",
            Self::Backdrop => "backdrop",
            Self::Logo => "logo",
            Self::Still => "still",
        }
    }

    /// Maximum pixel width before proportional downscaling.
    #[must_use]
    pub const fn max_width(self) -> u32 {
        match self {
            Self::Poster => POSTER_MAX_WIDTH,
            Self::Backdrop => BACKDROP_MAX_WIDTH,
            Self::Logo => LOGO_MAX_WIDTH,
            Self::Still => STILL_MAX_WIDTH,
        }
    }
}

/// Pure-Rust local WebP artwork cache.
#[derive(Debug, Clone)]
pub struct ArtworkCache {
    artwork_dir: PathBuf,
}

impl ArtworkCache {
    /// Create a new [`ArtworkCache`] storing files under `<cache_dir>/artwork`.
    #[must_use]
    pub fn new(cache_dir: impl AsRef<Path>) -> Self {
        Self {
            artwork_dir: cache_dir.as_ref().join("artwork"),
        }
    }

    /// Directory where cached WebP files are written (`<cache_dir>/artwork`).
    #[must_use]
    pub fn artwork_dir(&self) -> &Path {
        &self.artwork_dir
    }

    /// Deterministic output path for a given media item and artwork kind.
    #[must_use]
    pub fn artwork_path(&self, media_id: Uuid, kind: ArtworkKind) -> PathBuf {
        self.artwork_dir
            .join(format!("{media_id}_{}.webp", kind.suffix()))
    }

    /// Return the cached WebP path if it already exists on disk.
    #[must_use]
    pub fn get_existing(&self, media_id: Uuid, kind: ArtworkKind) -> Option<PathBuf> {
        let path = self.artwork_path(media_id, kind);
        if path.is_file() { Some(path) } else { None }
    }

    /// Read a local image file (JPEG, PNG, GIF, or WebP), resize if needed,
    /// encode to WebP, and atomically store it in the cache.
    pub fn cache_from_file(
        &self,
        media_id: Uuid,
        kind: ArtworkKind,
        source_path: &Path,
    ) -> CaramelResult<PathBuf> {
        let bytes = fs::read(source_path).map_err(|err| {
            CaramelError::Io(std::io::Error::new(
                err.kind(),
                format!(
                    "failed to read local artwork {}: {err}",
                    source_path.display()
                ),
            ))
        })?;
        self.cache_from_bytes(media_id, kind, &bytes)
    }

    /// Decode raw image bytes (JPEG, PNG, GIF, or WebP), downscale proportionally
    /// to [`ArtworkKind::max_width`], encode to pure-Rust WebP, and atomically write
    /// to `<cache_dir>/artwork/<media_id>_<kind>.webp`.
    pub fn cache_from_bytes(
        &self,
        media_id: Uuid,
        kind: ArtworkKind,
        bytes: &[u8],
    ) -> CaramelResult<PathBuf> {
        let webp_bytes = encode_resized_webp(bytes, kind.max_width())?;
        self.write_atomic(media_id, kind, &webp_bytes)
    }

    fn write_atomic(
        &self,
        media_id: Uuid,
        kind: ArtworkKind,
        webp_bytes: &[u8],
    ) -> CaramelResult<PathBuf> {
        fs::create_dir_all(&self.artwork_dir)?;

        let final_path = self.artwork_path(media_id, kind);
        let tmp_path = self.artwork_dir.join(format!(
            "{media_id}_{}.webp.{}.tmp",
            kind.suffix(),
            Uuid::new_v4()
        ));

        let write_result = (|| -> std::io::Result<()> {
            let mut file = File::create(&tmp_path)?;
            file.write_all(webp_bytes)?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(CaramelError::Io(err));
        }

        if let Err(err) = fs::rename(&tmp_path, &final_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(CaramelError::Io(err));
        }

        Ok(final_path)
    }
}

/// Decode an image from memory, proportionally downscale if wider than `max_width`,
/// and encode it as WebP bytes.
pub fn encode_resized_webp(bytes: &[u8], max_width: u32) -> CaramelResult<Vec<u8>> {
    let img = image::load_from_memory(bytes).map_err(|err| {
        CaramelError::Validation(format!("failed to decode artwork image: {err}"))
    })?;

    let resized = if img.width() > max_width {
        img.resize(max_width, u32::MAX, FilterType::Lanczos3)
    } else {
        img
    };

    // Pure-Rust `image-webp` encoder supports RGB8 and RGBA8 color types.
    let encodable = if resized.color().has_alpha() {
        image::DynamicImage::ImageRgba8(resized.to_rgba8())
    } else {
        image::DynamicImage::ImageRgb8(resized.to_rgb8())
    };

    let mut out = Cursor::new(Vec::new());
    encodable
        .write_to(&mut out, ImageFormat::WebP)
        .map_err(|err| CaramelError::Internal(format!("failed to encode WebP artwork: {err}")))?;

    Ok(out.into_inner())
}
