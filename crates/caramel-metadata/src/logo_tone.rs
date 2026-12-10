//! Title logo legibility: spot logos too dark to read over Caramel's dark hero and
//! turn the dark, single-colour ones white.
//!
//! Every UI that shows title logos (web hero, detail page, Jellyfin clients) draws them over
//! a darkened backdrop, so a black logo (e.g. TMDB's only logo for *Caramel*, 2007) is
//! close to invisible. The check runs once, when the logo is cached, never per request.

use image::RgbaImage;

/// A pixel counts as part of the logo when its alpha is at least this.
const OPAQUE_ALPHA: u8 = 128;
/// Below this share of transparent pixels the image is a flat picture (e.g. a JPEG
/// sidecar), not a cut-out logo: it is never treated as dark nor whitened.
const MIN_TRANSPARENT_SHARE: f32 = 0.05;
/// Mean brightness (0..1) under which a logo reads as dark. Measured on the 49 logos of
/// a real library (8/12/2026): the black *Caramel* logo is at 0.00, the darkest readable
/// cut-out logo (*Clayface*, dark red) at 0.54.
const DARK_MEAN_BRIGHTNESS: f32 = 0.40;
/// Brightness (0..1) above which a logo pixel counts as bright.
const BRIGHT: f32 = 0.55;
/// A dark logo with at least this share of bright pixels (white outline, light fill)
/// already stays readable.
const MAX_BRIGHT_SHARE: f32 = 0.10;
/// Per-channel distance (0..255) from the logo's mean colour still counted as "the same colour".
const SAME_COLOUR_DISTANCE: u8 = 40;
/// Share of logo pixels allowed to stray from the mean colour for a "single-colour" logo.
const MAX_STRAY_SHARE: f32 = 0.05;

/// Brightness and colour spread of a title logo's visible pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogoTone {
    /// Mean brightness of the visible pixels, 0 (black) to 1 (white or a pure colour).
    pub mean_brightness: f32,
    /// Share of visible pixels brighter than [`BRIGHT`].
    pub bright_share: f32,
    /// Share of visible pixels whose colour differs clearly from the mean colour.
    pub stray_share: f32,
    /// Share of fully or mostly transparent pixels in the whole image.
    pub transparent_share: f32,
    /// Number of visible pixels measured.
    pub visible_pixels: u64,
}

impl LogoTone {
    /// The logo would be hard to read over a dark background.
    #[must_use]
    pub fn is_dark(&self) -> bool {
        self.visible_pixels > 0
            && self.transparent_share >= MIN_TRANSPARENT_SHARE
            && self.mean_brightness < DARK_MEAN_BRIGHTNESS
            && self.bright_share < MAX_BRIGHT_SHARE
    }

    /// The logo is drawn in one colour, so painting it white loses nothing but the colour.
    #[must_use]
    pub fn is_single_colour(&self) -> bool {
        self.visible_pixels > 0 && self.stray_share <= MAX_STRAY_SHARE
    }

    /// Dark and single-coloured: [`whiten`] makes it readable without damaging it.
    #[must_use]
    pub fn should_whiten(&self) -> bool {
        self.is_dark() && self.is_single_colour()
    }
}

/// Brightness of a pixel as its strongest channel (HSV value), 0..1.
///
/// Not luma: a pure red logo (*The Penguin*, *Daredevil*) has a low luma (~0.2) yet stands
/// out clearly on a dark background, and must keep its colour.
fn brightness(r: u8, g: u8, b: u8) -> f32 {
    f32::from(r.max(g).max(b)) / 255.0
}

/// Measure a logo's visible (mostly opaque) pixels.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "pixel counts stay far below 2^52, f64 is exact here"
)]
pub fn measure(img: &RgbaImage) -> LogoTone {
    let total = u64::from(img.width()) * u64::from(img.height());
    let mut visible = 0u64;
    let mut bright = 0u64;
    let mut brightness_sum = 0f64;
    let mut rgb_sum = [0u64; 3];

    for px in img.pixels() {
        let [r, g, b, a] = px.0;
        if a < OPAQUE_ALPHA {
            continue;
        }
        visible += 1;
        let l = brightness(r, g, b);
        brightness_sum += f64::from(l);
        if l > BRIGHT {
            bright += 1;
        }
        rgb_sum[0] += u64::from(r);
        rgb_sum[1] += u64::from(g);
        rgb_sum[2] += u64::from(b);
    }

    if visible == 0 {
        return LogoTone {
            mean_brightness: 0.0,
            bright_share: 0.0,
            stray_share: 0.0,
            transparent_share: 1.0,
            visible_pixels: 0,
        };
    }

    let mean = rgb_sum.map(|s| u8::try_from(s / visible).unwrap_or(u8::MAX));
    let stray = img
        .pixels()
        .filter(|px| px.0[3] >= OPAQUE_ALPHA)
        .filter(|px| {
            px.0[..3]
                .iter()
                .zip(mean)
                .any(|(&c, m)| c.abs_diff(m) > SAME_COLOUR_DISTANCE)
        })
        .count() as u64;

    LogoTone {
        mean_brightness: (brightness_sum / visible as f64) as f32,
        bright_share: bright as f32 / visible as f32,
        stray_share: stray as f32 / visible as f32,
        transparent_share: (total - visible) as f32 / total.max(1) as f32,
        visible_pixels: visible,
    }
}

/// Paint every pixel white, keeping its alpha: the logo's shape and anti-aliased edges
/// stay intact (same result as CSS `brightness(0) invert(1)`).
pub fn whiten(img: &mut RgbaImage) {
    for px in img.pixels_mut() {
        px.0[0] = 255;
        px.0[1] = 255;
        px.0[2] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// 100×40 logo: a centred 60×20 block of `ink` on a transparent canvas.
    fn logo(ink: [u8; 4]) -> RgbaImage {
        let mut img = RgbaImage::from_pixel(100, 40, Rgba([0, 0, 0, 0]));
        for y in 10..30 {
            for x in 20..80 {
                img.put_pixel(x, y, Rgba(ink));
            }
        }
        img
    }

    #[test]
    fn black_logo_is_dark_and_whitened() {
        let tone = measure(&logo([0, 0, 0, 255]));
        assert!(tone.is_dark(), "{tone:?}");
        assert!(tone.is_single_colour(), "{tone:?}");
        assert!(tone.should_whiten());
    }

    #[test]
    fn dark_navy_single_colour_logo_is_whitened() {
        assert!(measure(&logo([20, 30, 90, 255])).should_whiten());
    }

    #[test]
    fn pure_red_logo_is_not_dark() {
        // Low luma, but bright and readable on a dark hero (The Penguin, Daredevil).
        assert!(!measure(&logo([220, 20, 40, 255])).is_dark());
        assert!(!measure(&logo([130, 20, 20, 255])).is_dark());
    }

    #[test]
    fn white_and_coloured_logos_are_left_alone() {
        assert!(!measure(&logo([255, 255, 255, 255])).is_dark());
        assert!(!measure(&logo([230, 180, 40, 255])).is_dark());
    }

    #[test]
    fn dark_logo_with_a_red_half_is_dark_but_not_whitened() {
        let mut img = logo([10, 10, 10, 255]);
        for y in 10..30 {
            for x in 50..80 {
                img.put_pixel(x, y, Rgba([120, 0, 0, 255]));
            }
        }
        let tone = measure(&img);
        assert!(tone.is_dark(), "{tone:?}");
        assert!(!tone.is_single_colour(), "{tone:?}");
        assert!(!tone.should_whiten());
    }

    #[test]
    fn dark_logo_with_a_white_outline_stays_readable() {
        let mut img = logo([255, 255, 255, 255]);
        for y in 12..28 {
            for x in 22..78 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
        // 1200 visible pixels, 304 of them white (≈25 %).
        assert!(!measure(&img).is_dark());
    }

    #[test]
    fn opaque_picture_without_transparency_is_never_dark() {
        let img = RgbaImage::from_pixel(50, 20, Rgba([5, 5, 5, 255]));
        assert!(!measure(&img).is_dark());
    }

    #[test]
    fn empty_logo_is_not_dark() {
        let img = RgbaImage::from_pixel(10, 10, Rgba([0, 0, 0, 0]));
        assert!(!measure(&img).is_dark());
    }

    #[test]
    fn whiten_keeps_alpha() {
        let mut img = logo([0, 0, 0, 200]);
        img.put_pixel(19, 10, Rgba([30, 30, 30, 90]));
        whiten(&mut img);
        assert_eq!(img.get_pixel(30, 15).0, [255, 255, 255, 200]);
        assert_eq!(img.get_pixel(19, 10).0, [255, 255, 255, 90]);
        assert_eq!(img.get_pixel(0, 0).0[3], 0);
    }
}
