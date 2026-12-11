//! Local WebP artwork cache using pure-Rust image decoding, resizing, and WebP encoding.
//!
//! Cached files are stored under `<cache_dir>/artwork/<media_id>_poster.webp` and
//! `<cache_dir>/artwork/<media_id>_backdrop.webp` using atomic `.tmp` → rename writes
//! so concurrent HTTP readers never observe partially written images.

use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use caramel_core::{CaramelError, CaramelResult};
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, ImageFormat, RgbImage, RgbaImage};
use uuid::Uuid;

/// Largest local artwork file read into memory. Posters and fanart from scrapers are a few
/// megabytes at most; a file named `poster.jpg` in a library folder can be anything.
pub const MAX_ARTWORK_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Largest side of an image Caramel decodes (a 16K frame fits).
const MAX_ARTWORK_SIDE: u32 = 16_384;

/// Most memory one image may ask for while decoding. A few kilobytes of PNG or WebP can
/// declare gigabytes of pixels; the header is checked against this before any is decoded.
const MAX_ARTWORK_DECODE_BYTES: u64 = 512 * 1024 * 1024;

/// Reads a file that must not be larger than `max_bytes`, without first reading more.
pub fn read_file_capped(path: &Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("larger than the {max_bytes} bytes allowed"),
        ));
    }
    Ok(bytes)
}

/// Decodes an image whose declared size stays within the artwork limits.
fn decode_image_within_limits(bytes: &[u8]) -> image::ImageResult<DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_ARTWORK_SIDE);
    limits.max_image_height = Some(MAX_ARTWORK_SIDE);
    limits.max_alloc = Some(MAX_ARTWORK_DECODE_BYTES);
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits);
    reader.decode()
}

use crate::logo_tone::{self, LogoTone};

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
            // `_v2`: logos are now made readable on dark backgrounds (see `logo_tone`);
            // a new name also bypasses browsers' year-long `immutable` cache of old files.
            Self::Logo => "logo_v2",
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
        let bytes = read_file_capped(source_path, MAX_ARTWORK_FILE_BYTES).map_err(|err| {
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

    /// Cache a decoded title logo, painted white first when it is dark and single-coloured
    /// (see [`crate::logo_tone`]), then downscaled and written as WebP.
    pub fn cache_logo(&self, media_id: Uuid, logo: PreparedLogo) -> CaramelResult<PathBuf> {
        let webp_bytes = encode_image_webp(logo.into_readable(), ArtworkKind::Logo.max_width())?;
        self.write_atomic(media_id, ArtworkKind::Logo, &webp_bytes)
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

/// A decoded title logo and, when it has transparency, how light it is.
#[derive(Debug, Clone)]
pub struct PreparedLogo {
    image: DynamicImage,
    /// `None` for logos without an alpha channel (flat pictures are never recoloured).
    pub tone: Option<LogoTone>,
}

impl PreparedLogo {
    /// Decode logo bytes (PNG, WebP, JPEG…) and measure their tone.
    pub fn decode(bytes: &[u8]) -> CaramelResult<Self> {
        let img = decode_image_within_limits(bytes).map_err(|err| {
            CaramelError::Validation(format!("failed to decode logo image: {err}"))
        })?;
        Ok(Self::from_image(img))
    }

    /// Measure an already decoded logo.
    #[must_use]
    pub fn from_image(img: DynamicImage) -> Self {
        if img.color().has_alpha() {
            let rgba = img.to_rgba8();
            let tone = logo_tone::measure(&rgba);
            Self {
                image: DynamicImage::ImageRgba8(rgba),
                tone: Some(tone),
            }
        } else {
            Self {
                image: img,
                tone: None,
            }
        }
    }

    /// The logo would be hard to read over a dark background.
    #[must_use]
    pub fn is_dark(&self) -> bool {
        self.tone.is_some_and(|t| t.is_dark())
    }

    /// The image to cache: whitened when dark and single-coloured, unchanged otherwise.
    #[must_use]
    pub fn into_readable(self) -> DynamicImage {
        match (self.tone, self.image) {
            (Some(tone), DynamicImage::ImageRgba8(mut rgba)) if tone.should_whiten() => {
                logo_tone::whiten(&mut rgba);
                DynamicImage::ImageRgba8(rgba)
            }
            (_, image) => image,
        }
    }
}

/// Decode an image from memory, proportionally downscale if wider than `max_width`
/// using SIMD-accelerated [`fast_image_resize`] (`CatmullRom`), and encode it as WebP bytes.
pub fn encode_resized_webp(bytes: &[u8], max_width: u32) -> CaramelResult<Vec<u8>> {
    let img = decode_image_within_limits(bytes).map_err(|err| {
        CaramelError::Validation(format!("failed to decode artwork image: {err}"))
    })?;
    encode_image_webp(img, max_width)
}

/// Downscale a decoded image to `max_width` if wider, and encode it as WebP bytes.
pub fn encode_image_webp(img: DynamicImage, max_width: u32) -> CaramelResult<Vec<u8>> {
    // Pure-Rust `image-webp` encoder supports RGB8 and RGBA8 color types; normalize first
    // so both SIMD resizing (`U8x3`/`U8x4`) and WebP encoding operate on a uniform layout.
    let has_alpha = img.color().has_alpha();
    let src = if has_alpha {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    };

    let encodable = if max_width > 0 && src.width() > max_width {
        resize_simd(&src, max_width, has_alpha)?
    } else {
        src
    };

    let mut out = Cursor::new(Vec::new());
    encodable
        .write_to(&mut out, ImageFormat::WebP)
        .map_err(|err| CaramelError::Internal(format!("failed to encode WebP artwork: {err}")))?;

    Ok(out.into_inner())
}

fn resize_simd(src: &DynamicImage, max_width: u32, has_alpha: bool) -> CaramelResult<DynamicImage> {
    let src_w = src.width();
    let src_h = src.height();
    let dst_width = max_width;
    let scaled_h =
        (u64::from(src_h) * u64::from(dst_width) + u64::from(src_w) / 2) / u64::from(src_w);
    let dst_height = u32::try_from(scaled_h.max(1)).unwrap_or(u32::MAX);

    let pixel_type = if has_alpha {
        PixelType::U8x4
    } else {
        PixelType::U8x3
    };

    let mut dst_image = Image::new(dst_width, dst_height, pixel_type);
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::CatmullRom));

    let mut resizer = Resizer::new();
    resizer
        .resize(src, &mut dst_image, Some(&options))
        .map_err(|err| CaramelError::Internal(format!("failed to resize artwork image: {err}")))?;

    let raw = dst_image.into_vec();
    if has_alpha {
        let rgba = RgbaImage::from_raw(dst_width, dst_height, raw).ok_or_else(|| {
            CaramelError::Internal("resized RGBA8 artwork buffer length mismatch".to_string())
        })?;
        Ok(DynamicImage::ImageRgba8(rgba))
    } else {
        let rgb = RgbImage::from_raw(dst_width, dst_height, raw).ok_or_else(|| {
            CaramelError::Internal("resized RGB8 artwork buffer length mismatch".to_string())
        })?;
        Ok(DynamicImage::ImageRgb8(rgb))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma, Rgb, Rgba};

    fn encode_png(img: &DynamicImage) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, ImageFormat::Png)
            .expect("encode png");
        buf.into_inner()
    }

    #[test]
    fn an_image_larger_than_the_limit_is_refused_before_it_is_decoded() {
        let widest = DynamicImage::ImageLuma8(GrayImage::new(MAX_ARTWORK_SIDE, 1));
        assert!(encode_resized_webp(&encode_png(&widest), POSTER_MAX_WIDTH).is_ok());

        let too_wide = encode_png(&DynamicImage::ImageLuma8(GrayImage::new(
            MAX_ARTWORK_SIDE + 1,
            1,
        )));
        assert!(encode_resized_webp(&too_wide, POSTER_MAX_WIDTH).is_err());
        assert!(PreparedLogo::decode(&too_wide).is_err());
    }

    #[test]
    fn a_file_over_the_cap_is_refused_and_one_at_the_cap_is_read() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("poster.jpg");
        fs::write(&path, [7u8; 10]).expect("write");
        assert_eq!(read_file_capped(&path, 10).expect("at the cap"), [7u8; 10]);
        let err = read_file_capped(&path, 9).expect_err("over the cap");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    fn assert_valid_webp_magic(bytes: &[u8]) {
        assert!(bytes.len() >= 12, "WebP output too short");
        assert_eq!(&bytes[0..4], b"RIFF", "WebP must start with RIFF");
        assert_eq!(&bytes[8..12], b"WEBP", "WebP must contain WEBP signature");
    }

    #[test]
    fn preserves_aspect_ratio_when_downscaling() {
        let poster = DynamicImage::ImageRgb8(RgbImage::from_pixel(1200, 1800, Rgb([40, 80, 160])));
        let webp =
            encode_resized_webp(&encode_png(&poster), POSTER_MAX_WIDTH).expect("resize poster");
        assert_valid_webp_magic(&webp);

        let decoded = image::load_from_memory(&webp).expect("decode poster webp");
        assert_eq!(decoded.width(), 600);
        assert_eq!(decoded.height(), 900);

        // Non-integer ratio: 1000x333 -> 500x167 (rounded from 166.5).
        let banner = DynamicImage::ImageRgb8(RgbImage::from_pixel(1000, 333, Rgb([10, 20, 30])));
        let banner_webp = encode_resized_webp(&encode_png(&banner), 500).expect("resize banner");
        assert_valid_webp_magic(&banner_webp);
        let decoded_banner = image::load_from_memory(&banner_webp).expect("decode banner webp");
        assert_eq!(decoded_banner.width(), 500);
        assert_eq!(decoded_banner.height(), 167);
    }

    #[test]
    fn preserves_alpha_channel_for_transparent_title_logos() {
        // 1600x400 RGBA logo: left half transparent, right half opaque white.
        let mut logo = RgbaImage::from_pixel(1600, 400, Rgba([0, 0, 0, 0]));
        for y in 100..300 {
            for x in 900..1500 {
                logo.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }

        let webp =
            encode_resized_webp(&encode_png(&DynamicImage::ImageRgba8(logo)), LOGO_MAX_WIDTH)
                .expect("resize transparent logo");
        assert_valid_webp_magic(&webp);

        let decoded = image::load_from_memory(&webp).expect("decode logo webp");
        assert_eq!(decoded.width(), LOGO_MAX_WIDTH);
        assert_eq!(decoded.height(), 200);
        assert!(
            decoded.color().has_alpha(),
            "decoded logo WebP must retain alpha channel"
        );

        let rgba = decoded.to_rgba8();
        // Far-left background pixel must remain fully transparent.
        assert_eq!(rgba.get_pixel(20, 100)[3], 0);
        // Interior of opaque white block must remain opaque white.
        let fg = rgba.get_pixel(600, 100);
        assert_eq!(fg[3], 255);
        assert!(fg[0] > 240 && fg[1] > 240 && fg[2] > 240);
    }

    #[test]
    fn does_not_upscale_small_or_exact_images() {
        let small = DynamicImage::ImageRgb8(RgbImage::from_pixel(320, 480, Rgb([200, 100, 50])));
        let webp =
            encode_resized_webp(&encode_png(&small), POSTER_MAX_WIDTH).expect("encode small image");
        assert_valid_webp_magic(&webp);

        let decoded = image::load_from_memory(&webp).expect("decode small webp");
        assert_eq!(decoded.width(), 320);
        assert_eq!(decoded.height(), 480);

        let exact = DynamicImage::ImageRgb8(RgbImage::from_pixel(600, 900, Rgb([10, 200, 90])));
        let exact_webp = encode_resized_webp(&encode_png(&exact), POSTER_MAX_WIDTH)
            .expect("encode exact-width image");
        assert_valid_webp_magic(&exact_webp);
        let decoded_exact = image::load_from_memory(&exact_webp).expect("decode exact webp");
        assert_eq!(decoded_exact.width(), 600);
        assert_eq!(decoded_exact.height(), 900);
    }

    #[test]
    fn handles_grayscale_input_and_outputs_valid_webp() {
        let gray = DynamicImage::ImageLuma8(GrayImage::from_pixel(1200, 600, Luma([128])));
        let webp = encode_resized_webp(&encode_png(&gray), 600).expect("resize grayscale image");
        assert_valid_webp_magic(&webp);

        let decoded = image::load_from_memory(&webp).expect("decode grayscale webp");
        assert_eq!(decoded.width(), 600);
        assert_eq!(decoded.height(), 300);
    }
}
