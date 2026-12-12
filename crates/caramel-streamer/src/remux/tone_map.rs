//! HDR → SDR tone mapping for the fallback video transcode (`CAR-172`).
//!
//! An HDR film (HDR10, HDR10+, the HDR10 base of Dolby Vision 7 and 8.1, or HLG) that goes
//! through the fallback conversion comes out as 8-bit BT.709 SDR video. Each picture goes
//! through these steps, on the already scaled planes (so on few pixels):
//!
//! 1. BT.2020 non-constant-luminance Y'CbCr → non-linear R'G'B'.
//! 2. ST 2084 PQ EOTF (or the HLG inverse OETF and its OOTF for a 1000 cd/m² display) → light,
//!    where 1.0 is the HDR reference white of 203 cd/m² (ITU-R BT.2408).
//! 3. ITU-R BT.2390 EETF on the largest of R, G and B, done in the PQ domain: shadows and
//!    mid-tones are left as they are, highlights up to the film's peak (`MaxCLL`, else the
//!    mastering display peak, else 1000 cd/m²) roll off smoothly into SDR white. Scaling the
//!    three channels by one ratio keeps every hue.
//! 4. BT.2020 → BT.709 primaries; a colour outside BT.709 is desaturated toward its own
//!    luminance rather than clipped channel by channel (which would shift its hue).
//! 5. BT.1886 inverse EOTF (gamma 2.4), then BT.709 limited-range Y'CbCr, 4:2:0.
//!
//! The thumbnails (`trickplay.rs`) use a Hable curve with an exposure lift tuned for 320-pixel
//! previews; a film needs the reference curve instead, so that what stays inside SDR range is
//! shown exactly as graded.
//!
//! Every transfer function is read from a table built once per film, so a picture costs a few
//! multiplications per pixel.

use craft_video::frame::ColorTags;

/// HDR reference white (ITU-R BT.2408), shown as SDR white.
const REFERENCE_WHITE_NITS: f64 = 203.0;
/// Peak assumed when the film says nothing (the usual HDR10 mastering display).
const DEFAULT_PEAK_NITS: f64 = 1000.0;
/// Nominal peak of the HLG reference display (ITU-R BT.2100).
const HLG_DISPLAY_PEAK_NITS: f64 = 1000.0;
/// Largest light level the tables cover, relative to reference white (PQ tops out at 10 000).
const MAX_LIGHT: f32 = (10_000.0 / REFERENCE_WHITE_NITS) as f32;

/// Entries of the table indexed by a non-linear signal in `[0, 1]`.
const SIGNAL_STEPS: usize = 16_384;
/// Entries of the tables indexed by the square root of a light level.
const LIGHT_STEPS: usize = 8_192;

/// Excess over SDR white that [`fit_gamut`] clips instead of desaturating (under 2 codes).
const GAMUT_CLIP_MARGIN: f32 = 1.02;

// ITU-T H.273 code points.
const TRANSFER_PQ: u8 = 16;
const TRANSFER_HLG: u8 = 18;

/// The HDR transfer function of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdrTransfer {
    /// SMPTE ST 2084 (HDR10, HDR10+, Dolby Vision with an HDR10 base).
    Pq,
    /// ARIB STD-B67 hybrid log-gamma (broadcast HDR, Dolby Vision 8.4).
    Hlg,
}

impl HdrTransfer {
    /// The HDR transfer a picture's colour tags announce, if any.
    #[must_use]
    pub fn from_tags(tags: ColorTags) -> Option<Self> {
        match tags.transfer {
            TRANSFER_PQ => Some(Self::Pq),
            TRANSFER_HLG => Some(Self::Hlg),
            _ => None,
        }
    }
}

/// Picks the film's peak light level, in cd/m², from its static HDR10 metadata: `MaxCLL` (the
/// brightest pixel of the film) when given, never above the mastering display's peak, else
/// that peak, else 1000. Values outside 100..=10 000 are treated as missing.
#[must_use]
pub fn content_peak_nits(max_cll: u16, mastering_peak: u16) -> f64 {
    let valid = |v: u16| (100..=10_000).contains(&v).then_some(f64::from(v));
    match (valid(max_cll), valid(mastering_peak)) {
        (Some(cll), Some(master)) => cll.min(master),
        (Some(cll), None) => cll,
        (None, Some(master)) => master,
        (None, None) => DEFAULT_PEAK_NITS,
    }
}

/// SMPTE ST 2084 inverse EOTF: light in cd/m² → PQ signal in `[0, 1]`.
fn pq_encode(nits: f64) -> f64 {
    const M1: f64 = 2610.0 / 16384.0;
    const M2: f64 = 2523.0 / 4096.0 * 128.0;
    const C1: f64 = 3424.0 / 4096.0;
    const C2: f64 = 2413.0 / 4096.0 * 32.0;
    const C3: f64 = 2392.0 / 4096.0 * 32.0;
    let y = (nits / 10_000.0).clamp(0.0, 1.0).powf(M1);
    ((C1 + C2 * y) / (1.0 + C3 * y)).powf(M2)
}

/// SMPTE ST 2084 EOTF: PQ signal in `[0, 1]` → light in cd/m².
fn pq_decode(signal: f64) -> f64 {
    const M1: f64 = 2610.0 / 16384.0;
    const M2: f64 = 2523.0 / 4096.0 * 128.0;
    const C1: f64 = 3424.0 / 4096.0;
    const C2: f64 = 2413.0 / 4096.0 * 32.0;
    const C3: f64 = 2392.0 / 4096.0 * 32.0;
    let p = signal.clamp(0.0, 1.0).powf(1.0 / M2);
    let y = ((p - C1).max(0.0) / (C2 - C3 * p)).powf(1.0 / M1);
    y * 10_000.0
}

/// ARIB STD-B67 inverse OETF: HLG signal in `[0, 1]` → scene light in `[0, 1]`.
fn hlg_decode(signal: f64) -> f64 {
    const A: f64 = 0.178_832_77;
    const B: f64 = 0.284_668_92;
    const C: f64 = 0.559_910_73;
    let e = signal.clamp(0.0, 1.0);
    if e <= 0.5 {
        e * e / 3.0
    } else {
        (((e - C) / A).exp() + B) / 12.0
    }
}

/// ITU-R BT.2390 EETF: maps a light level (cd/m²) of a film peaking at `source_peak` onto a
/// display peaking at `target_peak`, working in the PQ domain. Identity when the film already
/// fits.
fn bt2390_eetf(nits: f64, source_peak: f64, target_peak: f64) -> f64 {
    if source_peak <= target_peak {
        return nits.min(target_peak);
    }
    let source_pq = pq_encode(source_peak);
    let e1 = (pq_encode(nits) / source_pq).min(1.0);
    let max_lum = pq_encode(target_peak) / source_pq;
    let knee = 1.5 * max_lum - 0.5;
    let e2 = if e1 < knee {
        e1
    } else {
        let t = (e1 - knee) / (1.0 - knee);
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * knee
            + (t3 - 2.0 * t2 + t) * (1.0 - knee)
            + (-2.0 * t3 + 3.0 * t2) * max_lum
    };
    pq_decode(e2 * source_pq)
}

/// A table of `f(x)` for `x` in `[0, max]`, indexed by `sqrt(x / max)`: fine steps near black,
/// where the eye and the gamma curve need them.
#[derive(Debug, Clone)]
struct SqrtTable {
    scale: f32,
    values: Vec<f32>,
}

impl SqrtTable {
    fn new(max: f32, f: impl Fn(f64) -> f64) -> Self {
        let last = (LIGHT_STEPS - 1) as f64;
        let values = (0..LIGHT_STEPS)
            .map(|i| {
                let s = i as f64 / last;
                f(s * s * f64::from(max)) as f32
            })
            .collect();
        Self {
            scale: last as f32 / max.sqrt(),
            values,
        }
    }

    #[inline]
    fn get(&self, x: f32) -> f32 {
        let i = (x.max(0.0).sqrt() * self.scale + 0.5) as usize;
        self.values[i.min(LIGHT_STEPS - 1)]
    }
}

/// Converts HDR pictures to SDR. Built once per film; cheap to share between segments.
#[derive(Clone)]
pub struct ToneMapper {
    transfer: HdrTransfer,
    peak_nits: f64,
    /// Non-linear signal → light (1.0 = reference white). For HLG: scene light in `[0, 1]`.
    eotf: Vec<f32>,
    /// HLG only: scene luminance → OOTF gain (light relative to reference white).
    hlg_gain: Option<SqrtTable>,
    /// Largest channel → the ratio that tone-maps it.
    tone_ratio: SqrtTable,
    /// Linear BT.709 light in `[0, 1]` → BT.1886 signal in `[0, 1]`.
    gamma: SqrtTable,
}

impl std::fmt::Debug for ToneMapper {
    // The tables hold tens of thousands of numbers: only what they were built from is shown.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToneMapper")
            .field("transfer", &self.transfer)
            .field("peak_nits", &self.peak_nits)
            .finish_non_exhaustive()
    }
}

impl ToneMapper {
    /// A tone mapper for a film using `transfer` whose brightest pixel is `peak_nits`
    /// (see [`content_peak_nits`]; HLG ignores it and uses its 1000 cd/m² reference display).
    #[must_use]
    pub fn new(transfer: HdrTransfer, peak_nits: f64) -> Self {
        let last = (SIGNAL_STEPS - 1) as f64;
        let eotf = (0..SIGNAL_STEPS)
            .map(|i| {
                let s = i as f64 / last;
                match transfer {
                    HdrTransfer::Pq => (pq_decode(s) / REFERENCE_WHITE_NITS) as f32,
                    HdrTransfer::Hlg => hlg_decode(s) as f32,
                }
            })
            .collect();
        let peak_nits = match transfer {
            HdrTransfer::Pq => peak_nits.clamp(REFERENCE_WHITE_NITS, 10_000.0),
            HdrTransfer::Hlg => HLG_DISPLAY_PEAK_NITS,
        };
        // BT.2100 HLG OOTF for a 1000 cd/m² display: Fd = Lw · Ys^(γ−1) · Es, γ = 1.2.
        let hlg_gain = (transfer == HdrTransfer::Hlg).then(|| {
            SqrtTable::new(1.0, |ys| {
                HLG_DISPLAY_PEAK_NITS / REFERENCE_WHITE_NITS * ys.max(1e-12).powf(0.2)
            })
        });
        let tone_ratio = SqrtTable::new(MAX_LIGHT, |light| {
            if light <= 1e-9 {
                return 1.0;
            }
            let nits = light * REFERENCE_WHITE_NITS;
            bt2390_eetf(nits, peak_nits, REFERENCE_WHITE_NITS) / nits
        });
        let gamma = SqrtTable::new(1.0, |l| l.powf(1.0 / 2.4));
        Self {
            transfer,
            peak_nits,
            eotf,
            hlg_gain,
            tone_ratio,
            gamma,
        }
    }

    /// The transfer function this mapper reads.
    #[must_use]
    pub fn transfer(&self) -> HdrTransfer {
        self.transfer
    }

    /// The peak light level mapped to SDR white, in cd/m².
    #[must_use]
    pub fn peak_nits(&self) -> f64 {
        self.peak_nits
    }

    #[inline]
    fn signal_to_light(&self, signal: f32) -> f32 {
        let i = (signal.clamp(0.0, 1.0) * (SIGNAL_STEPS - 1) as f32 + 0.5) as usize;
        self.eotf[i.min(SIGNAL_STEPS - 1)]
    }

    /// Maps one pixel: non-linear BT.2020 R'G'B' in → linear BT.709 RGB in `[0, 1]` out.
    #[inline]
    fn map_rgb(&self, r: f32, g: f32, b: f32) -> [f32; 3] {
        let (mut r, mut g, mut b) = (
            self.signal_to_light(r),
            self.signal_to_light(g),
            self.signal_to_light(b),
        );
        if let Some(gain) = &self.hlg_gain {
            let ys = 0.2627 * r + 0.6780 * g + 0.0593 * b;
            let k = gain.get(ys);
            (r, g, b) = (r * k, g * k, b * k);
        }
        let peak = r.max(g).max(b);
        if peak > 0.0 {
            let k = self.tone_ratio.get(peak);
            (r, g, b) = (r * k, g * k, b * k);
        }
        // BT.2020 → BT.709 primaries (ITU-R BT.2087), linear light.
        let rgb = [
            1.660_491 * r - 0.587_641 * g - 0.072_850 * b,
            -0.124_551 * r + 1.1329 * g - 0.008_349 * b,
            -0.018_151 * r - 0.100_579 * g + 1.118_73 * b,
        ];
        fit_gamut(rgb)
    }

    /// Converts one picture. `y`, `u` and `v` are HDR Y'CbCr samples of `bit_depth` bits
    /// (`u` and `v` at half the size of `y` both ways, `width` and `height` even), limited
    /// range unless `full_range`. Returns 8-bit BT.709 limited-range planes of the same sizes.
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "three planes and their format; a struct would only rename them"
    )]
    pub fn convert_420(
        &self,
        y: &[u16],
        u: &[u16],
        v: &[u16],
        width: usize,
        height: usize,
        bit_depth: u8,
        full_range: bool,
    ) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let (cw, ch) = (width / 2, height / 2);
        let mut out_y = vec![16u8; width * height];
        let mut out_u = vec![128u8; cw * ch];
        let mut out_v = vec![128u8; cw * ch];
        if y.len() < width * height || u.len() < cw * ch || v.len() < cw * ch {
            return (out_y, out_u, out_v);
        }
        let shift = i32::from(bit_depth.clamp(8, 16)) - 8;
        let unit = (1u32 << shift) as f32;
        let (y_off, y_scale, c_scale) = if full_range {
            let max = ((1u32 << (shift + 8)) - 1) as f32;
            (0.0, 1.0 / max, 1.0 / max)
        } else {
            (16.0 * unit, 1.0 / (219.0 * unit), 1.0 / (224.0 * unit))
        };
        let c_mid = 128.0 * unit;

        for cy in 0..ch {
            for cx in 0..cw {
                let ci = cy * cw + cx;
                let cb = (f32::from(u[ci]) - c_mid) * c_scale;
                let cr = (f32::from(v[ci]) - c_mid) * c_scale;
                // BT.2020 NCL: Kr = 0.2627, Kb = 0.0593.
                let (dr, dg, db) = (1.4746 * cr, -0.164_553 * cb - 0.571_353 * cr, 1.8814 * cb);
                let (mut sum_cb, mut sum_cr) = (0.0f32, 0.0f32);
                for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let i = (cy * 2 + dy) * width + cx * 2 + dx;
                    let luma = (f32::from(y[i]) - y_off) * y_scale;
                    let [r, g, b] = self.map_rgb(luma + dr, luma + dg, luma + db);
                    let (r, g, b) = (self.gamma.get(r), self.gamma.get(g), self.gamma.get(b));
                    // BT.709: Kr = 0.2126, Kb = 0.0722.
                    let out = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    sum_cb += (b - out) / 1.8556;
                    sum_cr += (r - out) / 1.5748;
                    out_y[i] = to_code(16.0 + 219.0 * out);
                }
                out_u[ci] = to_code(128.0 + 224.0 * sum_cb / 4.0);
                out_v[ci] = to_code(128.0 + 224.0 * sum_cr / 4.0);
            }
        }
        (out_y, out_u, out_v)
    }
}

/// Brings a linear BT.709 colour inside `[0, 1]`. Negative parts (a BT.2020 colour beyond
/// BT.709, or the rounding of a pure primary) are dropped; a colour too bright for SDR moves
/// toward its own luminance, so that it keeps its hue instead of turning yellow or white.
/// A slight excess (a saturated BT.709 colour that went through BT.2020 and back) is clipped:
/// desaturating it would lift its zero channel, which the gamma curve makes very visible.
#[inline]
fn fit_gamut(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| c.max(0.0));
    let hi = r.max(g).max(b);
    if hi <= GAMUT_CLIP_MARGIN {
        return [r, g, b].map(|c| c.min(1.0));
    }
    let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).min(1.0);
    let t = (1.0 - luma) / (hi - luma).max(1e-6);
    [r, g, b].map(|c| (luma + (c - luma) * t).clamp(0.0, 1.0))
}

#[inline]
fn to_code(v: f32) -> u8 {
    (v + 0.5).clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10-bit limited-range code of a PQ signal.
    fn pq_code(nits: f64) -> u16 {
        (64.0 + 876.0 * pq_encode(nits)).round() as u16
    }

    /// One flat 2×2 picture of grey at `nits`; returns its 8-bit Y, Cb, Cr.
    fn grey(mapper: &ToneMapper, code: u16) -> (u8, u8, u8) {
        let (y, u, v) = mapper.convert_420(&[code; 4], &[512], &[512], 2, 2, 10, false);
        (y[0], u[0], v[0])
    }

    fn sdr_code(light: f64) -> u8 {
        (16.0 + 219.0 * light.powf(1.0 / 2.4)).round() as u8
    }

    #[test]
    fn pq_round_trips() {
        for nits in [0.01, 1.0, 100.0, 203.0, 1000.0, 4000.0] {
            let back = pq_decode(pq_encode(nits));
            assert!((back - nits).abs() / nits < 1e-9, "{nits} → {back}");
        }
        assert!((pq_encode(10_000.0) - 1.0).abs() < 1e-12);
        // Reference value: 100 cd/m² is PQ 0.5081 (ITU-R BT.2100 tables).
        assert!((pq_encode(100.0) - 0.508_078).abs() < 1e-5);
    }

    #[test]
    fn hlg_reference_white_is_at_three_quarters() {
        // BT.2408: HLG reference white is a 75 % signal, scene light 0.2647.
        assert!((hlg_decode(0.75) - 0.264_7).abs() < 1e-3);
        assert!((hlg_decode(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_peak_comes_from_max_cll_then_the_mastering_display() {
        assert_eq!(content_peak_nits(0, 0), 1000.0);
        assert_eq!(content_peak_nits(0, 4000), 4000.0);
        assert_eq!(content_peak_nits(1500, 4000), 1500.0);
        // MaxCLL above the mastering display is a tagging mistake.
        assert_eq!(content_peak_nits(9000, 1000), 1000.0);
        // Out-of-range values are ignored.
        assert_eq!(content_peak_nits(5, 0), 1000.0);
        assert_eq!(content_peak_nits(0, 60_000), 1000.0);
    }

    #[test]
    fn bt2390_keeps_shadows_and_rolls_highlights_into_white() {
        let eetf = |n| bt2390_eetf(n, 1000.0, 203.0);
        // Below the knee: untouched.
        for n in [0.0, 1.0, 10.0, 50.0] {
            assert!((eetf(n) - n).abs() < 1e-6, "{n} → {}", eetf(n));
        }
        // The film's peak becomes SDR white, and the curve only climbs.
        assert!((eetf(1000.0) - 203.0).abs() < 1e-6);
        let mut prev = 0.0;
        for n in (0..=1000).map(f64::from) {
            let m = eetf(n);
            assert!(m >= prev - 1e-9, "not monotonic at {n}");
            assert!(m <= 203.0 + 1e-6);
            prev = m;
        }
        // A film that already fits is left alone.
        assert!((bt2390_eetf(150.0, 203.0, 203.0) - 150.0).abs() < 1e-9);
    }

    #[test]
    fn pq_greys_map_to_the_sdr_greys_they_stand_for() {
        let mapper = ToneMapper::new(HdrTransfer::Pq, 1000.0);
        // Black stays black, a 1000 cd/m² peak becomes white.
        assert_eq!(grey(&mapper, 64), (16, 128, 128));
        let (y, u, v) = grey(&mapper, pq_code(1000.0));
        assert!(y >= 234, "peak → {y}");
        assert_eq!((u, v), (128, 128));
        // Shadows and mid-tones (below the knee) are exactly their SDR value.
        for nits in [2.0, 10.0, 40.0] {
            let (y, u, v) = grey(&mapper, pq_code(nits));
            let want = sdr_code(nits / 203.0);
            assert!(y.abs_diff(want) <= 1, "{nits} cd/m²: {y}, want {want}");
            assert_eq!((u, v), (128, 128), "a grey stays grey");
        }
        // Reference white is a little under SDR white: the highlights above it need room.
        let (white, _, _) = grey(&mapper, pq_code(203.0));
        assert!((200..235).contains(&white), "reference white → {white}");
    }

    #[test]
    fn a_film_that_fits_in_sdr_comes_back_unchanged() {
        // Peak at reference white: nothing to compress, white is white.
        let mapper = ToneMapper::new(HdrTransfer::Pq, 203.0);
        let (y, _, _) = grey(&mapper, pq_code(203.0));
        assert!(y >= 234, "{y}");
    }

    #[test]
    fn hlg_reference_white_is_sdr_white_ish() {
        let mapper = ToneMapper::new(HdrTransfer::Hlg, 0.0);
        // 75 % HLG, 10-bit limited range.
        let code = (64.0 + 876.0 * 0.75f64).round() as u16;
        let (y, u, v) = grey(&mapper, code);
        assert!((200..=235).contains(&y), "HLG reference white → {y}");
        assert_eq!((u, v), (128, 128));
        assert_eq!(grey(&mapper, 64).0, 16);
    }

    #[test]
    fn saturated_colours_keep_their_hue() {
        let mapper = ToneMapper::new(HdrTransfer::Pq, 1000.0);
        // Pure BT.2020 red at 600 cd/m²: R' = PQ(600), G' = B' = 0.
        let r = pq_encode(600.0) as f32;
        let ycc = |r: f32, g: f32, b: f32| {
            let y = 0.2627 * r + 0.6780 * g + 0.0593 * b;
            let cb = (b - y) / 1.8814;
            let cr = (r - y) / 1.4746;
            (
                (64.0 + 876.0 * y).round() as u16,
                (512.0 + 896.0 * cb).round() as u16,
                (512.0 + 896.0 * cr).round() as u16,
            )
        };
        let (y, u, v) = ycc(r, 0.0, 0.0);
        let (oy, ou, ov) = mapper.convert_420(&[y; 4], &[u], &[v], 2, 2, 10, false);
        // Still clearly red (Cr high, Cb low); a red that bright keeps its brightness, so it
        // comes out lighter than BT.709's own red (Y 81) rather than dark.
        assert!(ov[0] > 170, "Cr {}", ov[0]);
        assert!(ou[0] < 125, "Cb {}", ou[0]);
        assert!((81..200).contains(&oy[0]), "Y {}", oy[0]);
    }

    #[test]
    fn out_of_gamut_colours_move_toward_their_luminance() {
        let [r, g, b] = fit_gamut([1.4, 0.2, -0.1]);
        for c in [r, g, b] {
            assert!((0.0..=1.0).contains(&c));
        }
        assert!(r > g && g > b, "order kept: {r} {g} {b}");
        assert_eq!(fit_gamut([0.5, -0.001, 0.2]), [0.5, 0.0, 0.2]);
        // Pure cyan that came back at 1.01 stays pure cyan.
        assert_eq!(fit_gamut([0.0, 1.01, 1.005]), [0.0, 1.0, 1.0]);
        assert_eq!(fit_gamut([0.5, 0.25, 0.1]), [0.5, 0.25, 0.1]);
    }

    #[test]
    fn the_tag_decides_the_transfer() {
        let tags = |transfer| ColorTags {
            primaries: 9,
            transfer,
            matrix: 9,
            full_range: false,
        };
        assert_eq!(HdrTransfer::from_tags(tags(16)), Some(HdrTransfer::Pq));
        assert_eq!(HdrTransfer::from_tags(tags(18)), Some(HdrTransfer::Hlg));
        assert_eq!(HdrTransfer::from_tags(tags(1)), None);
        assert_eq!(HdrTransfer::from_tags(ColorTags::UNSPECIFIED), None);
    }
}
