//! On-the-fly HDR10+ → Dolby Vision Profile 8.1 (`CAR-86`).
//!
//! Many Dolby Vision TVs (LG, Sony) ignore HDR10+ and fall back to static HDR10. Both formats
//! describe each picture with brightness statistics; this transform reads the HDR10+
//! (SMPTE ST 2094-40) SEI of every HEVC access unit and appends a Dolby Vision Profile 8.1
//! RPU (`UNSPEC62` NAL) carrying the same statistics as Level 1 metadata. The picture is never
//! decoded nor re-encoded, every existing NAL unit is copied bit for bit, and a player without
//! Dolby Vision still sees valid HDR10 / HDR10+.
//!
//! The mapping is the one of `dovi_tool generate --hdr10plus-json`:
//! - `max_pq` from the 99.98 % brightness percentile of the frame (its `Histogram99` source),
//!   else the largest `maxscl` component;
//! - `avg_pq` from `average_maxrgb`; `min_pq` = 0;
//! - Level 6 (static HDR10 fallback) from the stream's mastering display and content light
//!   level SEI.
//!
//! HDR10+ carries no scene boundaries; its statistics are constant inside a scene, so a
//! change of statistics (or the start of a segment) raises the RPU's scene-refresh flag.

use std::sync::Mutex;

use caramel_core::{CaramelError, CaramelResult, TrackKind};
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::extension_metadata::blocks::{
    ExtMetadataBlock, ExtMetadataBlockLevel1, ExtMetadataBlockLevel6,
};
use dolby_vision::rpu::generate::GenerateConfig;
use dolby_vision::utils::nits_to_pq_12_bit;

use crate::remux::dolby_vision::{
    DEFAULT_NAL_LENGTH_SIZE, HEVC_NAL_UNSPEC62, hevc_nal_unit_type, parse_hvcc_nal_length_size,
    read_nal_length, write_nal_length,
};
use crate::remux::fmp4::{FrameContext, FrameTransform};

/// HEVC prefix SEI NAL unit type.
const HEVC_NAL_PREFIX_SEI: u8 = 39;
/// SEI payload types (ITU-T H.265 Annex D).
const SEI_USER_DATA_T35: u32 = 4;
const SEI_MASTERING_DISPLAY: u32 = 137;
const SEI_CONTENT_LIGHT_LEVEL: u32 = 144;

/// Brightness statistics of one picture, read from its HDR10+ SEI. Luminances are in units
/// of 0.1 cd/m² as in ST 2094-40.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hdr10PlusFrame {
    /// Largest of the three `maxscl` colour components.
    pub max_scl: u32,
    /// `average_maxrgb`.
    pub average_max_rgb: u32,
    /// Last `distribution_maxrgb` percentile (99.98 %), when the histogram is present.
    pub peak_percentile: Option<u32>,
}

impl Hdr10PlusFrame {
    /// Dolby Vision Level 1 metadata (12-bit PQ codes) for this picture.
    #[must_use]
    pub fn level1(&self) -> ExtMetadataBlockLevel1 {
        let max_nits = f64::from(self.peak_percentile.unwrap_or(self.max_scl)) / 10.0;
        let avg_nits = f64::from(self.average_max_rgb) / 10.0;
        ExtMetadataBlockLevel1::from_stats_cm_version(
            0,
            nits_to_pq_12_bit(max_nits.round()),
            nits_to_pq_12_bit(avg_nits.round()),
            dolby_vision::rpu::vdr_dm_data::CmVersion::V40,
        )
    }
}

/// Static HDR10 metadata (ST 2086 + CTA-861.3) used as the Dolby Vision Level 6 fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hdr10StaticMetadata {
    /// Mastering display peak luminance in cd/m².
    pub max_display_luminance: u16,
    /// Mastering display black level in units of 0.0001 cd/m².
    pub min_display_luminance: u16,
    pub max_cll: u16,
    pub max_fall: u16,
}

impl Default for Hdr10StaticMetadata {
    /// A 1000 cd/m² mastering display, the value `dovi_tool` assumes when nothing is known.
    fn default() -> Self {
        Self {
            max_display_luminance: 1000,
            min_display_luminance: 1,
            max_cll: 0,
            max_fall: 0,
        }
    }
}

/// MSB-first bit reader.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn read(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = *self.data.get(self.pos / 8)?;
            v = (v << 1) | u32::from((byte >> (7 - (self.pos % 8))) & 1);
            self.pos += 1;
        }
        Some(v)
    }

    fn skip(&mut self, n: u32) -> Option<()> {
        let end = self.pos.checked_add(n as usize)?;
        (end <= self.data.len() * 8).then(|| self.pos = end)
    }
}

/// Parses the ITU-T T.35 payload of an HDR10+ SEI message (ST 2094-40 application 4).
/// Returns `None` for any other T.35 message or a truncated one.
#[must_use]
pub fn parse_hdr10plus_t35(payload: &[u8]) -> Option<Hdr10PlusFrame> {
    // Country 0xB5, provider 0x003C, provider-oriented code 0x0001, application 4.
    if payload.len() < 7 || payload[..6] != [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04] {
        return None;
    }
    let mut b = Bits {
        data: payload,
        pos: 7 * 8, // after application_version
    };
    let num_windows = b.read(2)?;
    // Extra processing windows (never used by real encoders): 153 bits each.
    for _ in 1..num_windows {
        b.skip(153)?;
    }
    b.skip(27)?; // targeted_system_display_maximum_luminance
    if b.read(1)? == 1 {
        let rows = b.read(5)?;
        let cols = b.read(5)?;
        b.skip(rows * cols * 4)?;
    }

    // Statistics of the first window, which always covers the whole picture.
    let mut max_scl = 0;
    for _ in 0..3 {
        max_scl = max_scl.max(b.read(17)?);
    }
    let average_max_rgb = b.read(17)?;
    let percentiles = b.read(4)?;
    let mut peak_percentile = None;
    for _ in 0..percentiles {
        b.skip(7)?; // percentage
        peak_percentile = Some(b.read(17)?);
    }
    Some(Hdr10PlusFrame {
        max_scl,
        average_max_rgb,
        peak_percentile,
    })
}

/// SEI messages this module reads from one access unit.
#[derive(Debug, Default, Clone, Copy)]
struct AccessUnitSei {
    hdr10plus: Option<Hdr10PlusFrame>,
    mastering: Option<(u16, u16)>,
    light_level: Option<(u16, u16)>,
    has_rpu: bool,
}

/// Walks a length-prefixed HEVC access unit. Returns `None` when the sample is not validly
/// framed (it is then passed through untouched).
fn scan_access_unit(payload: &[u8], nal_length_size: usize) -> Option<AccessUnitSei> {
    let mut found = AccessUnitSei::default();
    let mut pos = 0usize;
    while pos < payload.len() {
        if pos + nal_length_size > payload.len() {
            return None;
        }
        let nal_len = read_nal_length(&payload[pos..], nal_length_size);
        if nal_len < 2 {
            return None;
        }
        let start = pos + nal_length_size;
        let end = start.checked_add(nal_len)?;
        if end > payload.len() {
            return None;
        }
        let nalu = &payload[start..end];
        match hevc_nal_unit_type(nalu) {
            HEVC_NAL_UNSPEC62 => found.has_rpu = true,
            HEVC_NAL_PREFIX_SEI => read_sei_messages(&nalu[2..], &mut found),
            _ => {}
        }
        pos = end;
    }
    Some(found)
}

fn read_sei_messages(nal_payload: &[u8], found: &mut AccessUnitSei) {
    let rbsp = dolby_vision::utils::clear_start_code_emulation_prevention_3_byte(nal_payload);
    let mut pos = 0usize;
    while pos + 2 <= rbsp.len() {
        let (Some(kind), Some(size)) = (
            read_sei_varint(&rbsp, &mut pos),
            read_sei_varint(&rbsp, &mut pos),
        ) else {
            return;
        };
        let Some(body) = rbsp.get(pos..pos + size as usize) else {
            return;
        };
        match kind {
            SEI_USER_DATA_T35 => {
                if let Some(frame) = parse_hdr10plus_t35(body) {
                    found.hdr10plus = Some(frame);
                }
            }
            // 3 primaries + white point (8 × u16), then max and min luminance (u32, in
            // 0.0001 cd/m²).
            SEI_MASTERING_DISPLAY if body.len() >= 24 => {
                let max = u32::from_be_bytes([body[16], body[17], body[18], body[19]]);
                let min = u32::from_be_bytes([body[20], body[21], body[22], body[23]]);
                found.mastering = Some((
                    u16::try_from(max / 10_000).unwrap_or(u16::MAX),
                    u16::try_from(min).unwrap_or(u16::MAX),
                ));
            }
            SEI_CONTENT_LIGHT_LEVEL if body.len() >= 4 => {
                found.light_level = Some((
                    u16::from_be_bytes([body[0], body[1]]),
                    u16::from_be_bytes([body[2], body[3]]),
                ));
            }
            _ => {}
        }
        pos += size as usize;
    }
}

fn read_sei_varint(data: &[u8], pos: &mut usize) -> Option<u32> {
    let mut value = 0u32;
    loop {
        let byte = *data.get(*pos)?;
        *pos += 1;
        value = value.checked_add(u32::from(byte))?;
        if byte != 0xFF {
            return Some(value);
        }
    }
}

/// Reads the HDR10+ statistics of a length-prefixed HEVC access unit, if it has any.
#[must_use]
pub fn access_unit_hdr10plus(payload: &[u8], nal_length_size: usize) -> Option<Hdr10PlusFrame> {
    scan_access_unit(payload, nal_length_size)?.hdr10plus
}

/// Reads the static HDR10 metadata SEI of a length-prefixed HEVC access unit (normally
/// repeated on every keyframe). Missing parts keep their [`Default`] value; `None` when the
/// access unit carries neither message.
#[must_use]
pub fn access_unit_static_metadata(
    payload: &[u8],
    nal_length_size: usize,
) -> Option<Hdr10StaticMetadata> {
    let sei = scan_access_unit(payload, nal_length_size)?;
    if sei.mastering.is_none() && sei.light_level.is_none() {
        return None;
    }
    let mut meta = Hdr10StaticMetadata::default();
    if let Some((max, min)) = sei.mastering {
        if max > 0 {
            meta.max_display_luminance = max;
        }
        meta.min_display_luminance = min;
    }
    if let Some((cll, fall)) = sei.light_level {
        meta.max_cll = cll;
        meta.max_fall = fall;
    }
    Some(meta)
}

/// Builds the `DOVIDecoderConfigurationRecord` (payload of `dvvC`) of the generated stream:
/// profile 8, single layer with RPU, HDR10 cross-compatible (`dv_bl_signal_compatibility_id`
/// 1). The level follows the Dolby Vision level table (pixel rate, then width).
#[must_use]
pub fn dv_profile_81_config_record(width: u16, height: u16, frames_per_second: f64) -> Vec<u8> {
    let level = dolby_vision_level(width, height, frames_per_second);
    let profile = 8u8;
    let mut record = vec![0u8; 24];
    record[0] = 1; // dv_version_major
    record[1] = 0; // dv_version_minor
    record[2] = (profile << 1) | (level >> 5);
    // dv_level low bits, rpu_present_flag = 1, el_present_flag = 0, bl_present_flag = 1.
    record[3] = ((level & 0x1F) << 3) | 0b101;
    record[4] = 1 << 4; // dv_bl_signal_compatibility_id = 1
    record
}

/// Dolby Vision level for a picture size and frame rate ("Dolby Vision Profiles and Levels",
/// table of levels: maximum pixels per second and maximum width).
fn dolby_vision_level(width: u16, height: u16, frames_per_second: f64) -> u8 {
    let pixels_per_second = f64::from(width) * f64::from(height) * frames_per_second.max(1.0);
    // (level, max pixel rate, max width)
    const LEVELS: [(u8, f64, u16); 13] = [
        (1, 22_118_400.0, 1280),
        (2, 27_648_000.0, 1280),
        (3, 49_766_400.0, 1920),
        (4, 62_208_000.0, 2560),
        (5, 124_416_000.0, 3840),
        (6, 199_065_600.0, 3840),
        (7, 248_832_000.0, 3840),
        (8, 398_131_200.0, 3840),
        (9, 497_664_000.0, 3840),
        (10, 995_328_000.0, 3840),
        (11, 995_328_000.0, 7680),
        (12, 1_990_656_000.0, 7680),
        (13, 3_981_312_000.0, 7680),
    ];
    LEVELS
        .iter()
        .find(|(_, rate, max_width)| pixels_per_second <= *rate * 1.001 && width <= *max_width)
        .map_or(13, |(level, _, _)| *level)
}

/// On-the-fly HDR10+ → Dolby Vision Profile 8.1 [`FrameTransform`].
///
/// A scene starts where the HDR10+ statistics change. That needs the previous picture, which
/// only means something inside one segment build: [`FrameTransform::for_segment`] hands each
/// build its own memory. Called directly, without it, every picture is flagged as a scene start.
pub struct Hdr10PlusToDvTransform {
    nal_length_size: usize,
    /// Profile 8.1 RPU with everything but the per-picture Level 1 block filled in.
    template: DoviRpu,
    /// Level 1 used for a picture without HDR10+ SEI: the whole mastering range.
    fallback_level1: ExtMetadataBlockLevel1,
}

/// [`Hdr10PlusToDvTransform`] for the pictures of one segment build, in decode order.
struct SegmentScenes<'a> {
    transform: &'a Hdr10PlusToDvTransform,
    /// HDR10+ statistics of the previous video picture of this build; `None` before the first.
    previous: Mutex<Option<Option<Hdr10PlusFrame>>>,
}

impl SegmentScenes<'_> {
    /// Whether this picture starts a scene: first picture of the build, or statistics that
    /// differ from the previous picture's.
    fn is_scene_cut(&self, frame: Option<Hdr10PlusFrame>) -> bool {
        let mut previous = self
            .previous
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cut = *previous != Some(frame);
        *previous = Some(frame);
        cut
    }
}

impl FrameTransform for SegmentScenes<'_> {
    fn transform_frame(&self, ctx: &FrameContext, payload: Vec<u8>) -> CaramelResult<Vec<u8>> {
        self.transform
            .convert(ctx, payload, |frame| self.is_scene_cut(frame))
    }

    fn transform_codec_config(
        &self,
        track_kind: TrackKind,
        config: Vec<u8>,
    ) -> CaramelResult<Vec<u8>> {
        self.transform.transform_codec_config(track_kind, config)
    }
}

impl std::fmt::Debug for Hdr10PlusToDvTransform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hdr10PlusToDvTransform")
            .field("nal_length_size", &self.nal_length_size)
            .finish_non_exhaustive()
    }
}

impl Hdr10PlusToDvTransform {
    /// Creates the transform for a track described by its `hvcC` and static HDR10 metadata.
    ///
    /// # Errors
    /// Returns [`CaramelError::Validation`] if the Dolby Vision RPU template cannot be built.
    pub fn new(hvcc: &[u8], static_metadata: Hdr10StaticMetadata) -> CaramelResult<Self> {
        let config = GenerateConfig {
            level6: Some(ExtMetadataBlockLevel6 {
                max_display_mastering_luminance: static_metadata.max_display_luminance,
                min_display_mastering_luminance: static_metadata.min_display_luminance,
                max_content_light_level: static_metadata.max_cll,
                max_frame_average_light_level: static_metadata.max_fall,
            }),
            ..GenerateConfig::default()
        };
        let template = DoviRpu::profile81_config(&config).map_err(|err| {
            CaramelError::Validation(format!("failed to build Dolby Vision 8.1 RPU: {err}"))
        })?;
        let fallback = Hdr10PlusFrame {
            max_scl: u32::from(static_metadata.max_display_luminance) * 10,
            average_max_rgb: 0,
            peak_percentile: None,
        };
        Ok(Self {
            nal_length_size: parse_hvcc_nal_length_size(hvcc).unwrap_or(DEFAULT_NAL_LENGTH_SIZE),
            template,
            fallback_level1: fallback.level1(),
        })
    }

    fn rpu_nalu(&self, level1: ExtMetadataBlockLevel1, scene_cut: bool) -> CaramelResult<Vec<u8>> {
        let mut rpu = self.template.clone();
        if let Some(dm) = rpu.vdr_dm_data.as_mut() {
            dm.set_scene_cut(scene_cut);
            dm.replace_metadata_block(ExtMetadataBlock::Level1(level1))
                .map_err(|err| {
                    CaramelError::Validation(format!("failed to set Dolby Vision L1: {err}"))
                })?;
        }
        rpu.write_hevc_unspec62_nalu().map_err(|err| {
            CaramelError::Validation(format!("failed to serialize Dolby Vision 8.1 RPU: {err}"))
        })
    }
}

impl Hdr10PlusToDvTransform {
    /// Appends the Dolby Vision RPU to one video picture; `scene_cut` says, from the picture's
    /// HDR10+ statistics, whether it starts a scene.
    fn convert(
        &self,
        ctx: &FrameContext,
        mut payload: Vec<u8>,
        scene_cut: impl FnOnce(Option<Hdr10PlusFrame>) -> bool,
    ) -> CaramelResult<Vec<u8>> {
        if ctx.track_kind != TrackKind::Video {
            return Ok(payload);
        }
        // Not length-prefixed HEVC, or already Dolby Vision: leave the sample alone.
        let Some(sei) = scan_access_unit(&payload, self.nal_length_size) else {
            return Ok(payload);
        };
        if sei.has_rpu {
            return Ok(payload);
        }

        let level1 = sei
            .hdr10plus
            .map_or_else(|| self.fallback_level1.clone(), |f| f.level1());
        let nalu = self.rpu_nalu(level1, scene_cut(sei.hdr10plus))?;

        // The RPU is the last NAL unit of the access unit; everything before is untouched.
        // Exactly the room needed: the sample stays in memory until its segment is written.
        payload.reserve_exact(self.nal_length_size + nalu.len());
        write_nal_length(&mut payload, nalu.len(), self.nal_length_size)?;
        payload.extend_from_slice(&nalu);
        Ok(payload)
    }
}

impl FrameTransform for Hdr10PlusToDvTransform {
    fn transform_frame(&self, ctx: &FrameContext, payload: Vec<u8>) -> CaramelResult<Vec<u8>> {
        // No previous picture to compare with: a scene start is the safe answer for a player.
        self.convert(ctx, payload, |_| true)
    }

    fn for_segment(&self) -> Option<Box<dyn FrameTransform + '_>> {
        Some(Box::new(SegmentScenes {
            transform: self,
            previous: Mutex::new(None),
        }))
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    /// MSB-first bit writer.
    #[derive(Default)]
    pub struct BitWriter {
        pub bytes: Vec<u8>,
        bits: usize,
    }

    impl BitWriter {
        pub fn put(&mut self, n: u32, v: u32) {
            for i in (0..n).rev() {
                if self.bits.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                if let Some(last) = self.bytes.last_mut() {
                    *last |= (((v >> i) & 1) as u8) << (7 - (self.bits % 8));
                }
                self.bits += 1;
            }
        }
    }

    /// HDR10+ T.35 payload: one window, 9 percentiles (the last one is `peak`), no curve.
    pub fn hdr10plus_t35(max_scl: [u32; 3], average: u32, peak: u32) -> Vec<u8> {
        let mut w = BitWriter::default();
        for byte in [0xB5u32, 0x00, 0x3C, 0x00, 0x01, 0x04, 0x01] {
            w.put(8, byte);
        }
        w.put(2, 1); // num_windows
        w.put(27, 400);
        w.put(1, 0);
        for value in max_scl {
            w.put(17, value);
        }
        w.put(17, average);
        w.put(4, 9);
        for (i, percentage) in [1u32, 5, 10, 25, 50, 75, 90, 95, 99]
            .into_iter()
            .enumerate()
        {
            w.put(7, percentage);
            w.put(17, if i == 8 { peak } else { 10 * (i as u32 + 1) });
        }
        w.put(10, 0); // fraction_bright_pixels
        w.put(1, 0); // mastering_display_actual_peak_luminance_flag
        w.put(1, 0); // tone_mapping_flag
        w.put(1, 0); // color_saturation_mapping_flag
        w.bytes
    }

    /// A prefix SEI NAL unit (without length prefix) holding the given `(type, payload)`
    /// messages, with emulation prevention.
    pub fn sei_nal(messages: &[(u8, Vec<u8>)]) -> Vec<u8> {
        let mut rbsp = Vec::new();
        for (kind, body) in messages {
            rbsp.push(*kind);
            rbsp.push(body.len() as u8);
            rbsp.extend_from_slice(body);
        }
        rbsp.push(0x80);
        let mut nal = vec![39 << 1, 1];
        let mut zeros = 0;
        for byte in rbsp {
            if zeros >= 2 && byte <= 3 {
                nal.push(3);
                zeros = 0;
            }
            nal.push(byte);
            zeros = if byte == 0 { zeros + 1 } else { 0 };
        }
        nal
    }

    /// Mastering display SEI body: BT.2020 primaries, `max` cd/m², `min` × 0.0001 cd/m².
    pub fn mastering_display(max_nits: u32, min: u32) -> Vec<u8> {
        let mut body = vec![0x11; 16];
        body.extend_from_slice(&(max_nits * 10_000).to_be_bytes());
        body.extend_from_slice(&min.to_be_bytes());
        body
    }

    /// Length-prefixed access unit from raw NAL units.
    pub fn access_unit(nals: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for nal in nals {
            out.extend_from_slice(&(nal.len() as u32).to_be_bytes());
            out.extend_from_slice(nal);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    const SLICE: [u8; 8] = [19 << 1, 1, 0xAF, 0x00, 0x00, 0x03, 0x00, 0x42];

    fn ctx(segment_index: u32) -> FrameContext {
        FrameContext {
            track_id: 1,
            track_kind: TrackKind::Video,
            pts_ms: 0,
            is_keyframe: true,
            segment_index,
        }
    }

    fn hvcc() -> Vec<u8> {
        let mut hvcc = vec![0u8; 23];
        hvcc[21] = 0xFF; // 4-byte NAL lengths
        hvcc
    }

    fn frame(max_scl: [u32; 3], average: u32, peak: u32) -> Vec<u8> {
        access_unit(&[
            sei_nal(&[(4, hdr10plus_t35(max_scl, average, peak))]),
            SLICE.to_vec(),
        ])
    }

    /// Splits a length-prefixed access unit into its NAL units.
    fn nals(payload: &[u8]) -> Vec<&[u8]> {
        let mut out = Vec::new();
        let mut pos = 0;
        while pos < payload.len() {
            let len = read_nal_length(&payload[pos..], 4);
            out.push(&payload[pos + 4..pos + 4 + len]);
            pos += 4 + len;
        }
        out
    }

    fn rpu_of(payload: &[u8]) -> DoviRpu {
        let nal = *nals(payload).last().unwrap();
        assert_eq!(hevc_nal_unit_type(nal), HEVC_NAL_UNSPEC62);
        DoviRpu::parse_unspec62_nalu(nal).expect("valid RPU")
    }

    fn level1_of(rpu: &DoviRpu) -> ExtMetadataBlockLevel1 {
        match rpu
            .vdr_dm_data
            .as_ref()
            .unwrap()
            .get_block(1)
            .expect("L1 block")
        {
            ExtMetadataBlock::Level1(l1) => l1.clone(),
            other => panic!("unexpected block {other:?}"),
        }
    }

    #[test]
    fn parses_hdr10plus_statistics() {
        let parsed = parse_hdr10plus_t35(&hdr10plus_t35([5000, 8000, 3000], 1200, 7500)).unwrap();
        assert_eq!(
            parsed,
            Hdr10PlusFrame {
                max_scl: 8000,
                average_max_rgb: 1200,
                peak_percentile: Some(7500),
            }
        );
        // Another T.35 message (Dolby, AFD...) is not HDR10+.
        assert!(parse_hdr10plus_t35(&[0xB5, 0x00, 0x31, 0x47, 0x41, 0x39, 0x34]).is_none());
        // Truncated payloads are rejected, never read out of bounds.
        let full = hdr10plus_t35([1, 2, 3], 4, 5);
        for cut in 0..18 {
            assert!(parse_hdr10plus_t35(&full[..cut]).is_none());
        }
    }

    #[test]
    fn level1_follows_dovi_tool_mapping() {
        // 750 cd/m² peak (99.98 %), 120 cd/m² average, as 12-bit PQ codes.
        let l1 = Hdr10PlusFrame {
            max_scl: 8000,
            average_max_rgb: 1200,
            peak_percentile: Some(7500),
        }
        .level1();
        assert_eq!(l1.min_pq, 0);
        assert_eq!(l1.max_pq, nits_to_pq_12_bit(750.0));
        assert_eq!(l1.avg_pq, nits_to_pq_12_bit(120.0));
        assert_eq!(nits_to_pq_12_bit(1000.0), 3079);

        // Without histogram the largest maxscl component is the peak.
        let l1 = Hdr10PlusFrame {
            max_scl: 10_000,
            average_max_rgb: 1200,
            peak_percentile: None,
        }
        .level1();
        assert_eq!(l1.max_pq, 3079);
    }

    #[test]
    fn appends_a_profile_81_rpu_and_keeps_the_frame_intact() {
        let transform = Hdr10PlusToDvTransform::new(
            &hvcc(),
            Hdr10StaticMetadata {
                max_display_luminance: 4000,
                min_display_luminance: 50,
                max_cll: 1500,
                max_fall: 300,
            },
        )
        .unwrap();
        let source = frame([5000, 8000, 3000], 1200, 7500);
        let out = transform.transform_frame(&ctx(0), source.clone()).unwrap();

        assert_eq!(
            &out[..source.len()],
            &source[..],
            "source NAL units untouched"
        );
        assert_eq!(nals(&out).len(), nals(&source).len() + 1);

        let rpu = rpu_of(&out);
        assert_eq!(rpu.dovi_profile, 8);
        let l1 = level1_of(&rpu);
        assert_eq!(l1.max_pq, nits_to_pq_12_bit(750.0));
        assert_eq!(l1.avg_pq, nits_to_pq_12_bit(120.0));
        match rpu.vdr_dm_data.as_ref().unwrap().get_block(6).unwrap() {
            ExtMetadataBlock::Level6(l6) => {
                assert_eq!(l6.max_display_mastering_luminance, 4000);
                assert_eq!(l6.min_display_mastering_luminance, 50);
                assert_eq!(l6.max_content_light_level, 1500);
                assert_eq!(l6.max_frame_average_light_level, 300);
            }
            other => panic!("unexpected block {other:?}"),
        }
    }

    #[test]
    fn scene_refresh_follows_statistics_changes_and_segment_starts() {
        let transform =
            Hdr10PlusToDvTransform::new(&hvcc(), Hdr10StaticMetadata::default()).unwrap();
        let scene_a = frame([5000, 8000, 3000], 1200, 7500);
        let scene_b = frame([900, 800, 700], 300, 850);
        let refresh = |build: &dyn FrameTransform, segment: u32, f: &Vec<u8>| {
            let out = build.transform_frame(&ctx(segment), f.clone()).unwrap();
            rpu_of(&out).vdr_dm_data.unwrap().scene_refresh_flag
        };
        let first = transform.for_segment().unwrap();
        assert_eq!(refresh(&*first, 0, &scene_a), 1, "first picture");
        assert_eq!(refresh(&*first, 0, &scene_a), 0, "same scene");
        assert_eq!(refresh(&*first, 0, &scene_b), 1, "statistics changed");
        assert_eq!(refresh(&*first, 0, &scene_b), 0);
        let second = transform.for_segment().unwrap();
        assert_eq!(refresh(&*second, 1, &scene_b), 1, "new segment");
    }

    #[test]
    fn segments_prepared_together_keep_their_own_scenes() {
        let transform =
            Hdr10PlusToDvTransform::new(&hvcc(), Hdr10StaticMetadata::default()).unwrap();
        let scene = frame([5000, 8000, 3000], 1200, 7500);
        let refresh = |build: &dyn FrameTransform, segment: u32| {
            let out = build.transform_frame(&ctx(segment), scene.clone()).unwrap();
            rpu_of(&out).vdr_dm_data.unwrap().scene_refresh_flag
        };
        // Two builds whose pictures arrive in turn, then the first segment asked again.
        let (one, two) = (
            transform.for_segment().unwrap(),
            transform.for_segment().unwrap(),
        );
        assert_eq!(refresh(&*one, 0), 1);
        assert_eq!(refresh(&*two, 1), 1);
        assert_eq!(
            refresh(&*one, 0),
            0,
            "the other segment is not a scene change"
        );
        assert_eq!(refresh(&*two, 1), 0);
        let again = transform.for_segment().unwrap();
        assert_eq!(
            refresh(&*again, 0),
            1,
            "a segment asked again starts a scene again"
        );
        assert_eq!(refresh(&*one, 0), 0);
    }

    #[test]
    fn without_a_segment_every_picture_starts_a_scene() {
        let transform =
            Hdr10PlusToDvTransform::new(&hvcc(), Hdr10StaticMetadata::default()).unwrap();
        let scene = frame([5000, 8000, 3000], 1200, 7500);
        for _ in 0..2 {
            let out = transform.transform_frame(&ctx(0), scene.clone()).unwrap();
            assert_eq!(rpu_of(&out).vdr_dm_data.unwrap().scene_refresh_flag, 1);
        }
    }

    #[test]
    fn leaves_other_samples_alone() {
        let transform =
            Hdr10PlusToDvTransform::new(&hvcc(), Hdr10StaticMetadata::default()).unwrap();
        // Audio.
        let mut audio = ctx(0);
        audio.track_kind = TrackKind::Audio;
        let sample = frame([1, 2, 3], 4, 5);
        assert_eq!(
            transform.transform_frame(&audio, sample.clone()).unwrap(),
            sample
        );
        // Already Dolby Vision: never a second RPU.
        let with_rpu = access_unit(&[SLICE.to_vec(), vec![0x7C, 0x01, 0x19, 0x08]]);
        assert_eq!(
            transform
                .transform_frame(&ctx(0), with_rpu.clone())
                .unwrap(),
            with_rpu
        );
        // Not length-prefixed HEVC.
        let garbage = vec![0xFF; 9];
        assert_eq!(
            transform.transform_frame(&ctx(0), garbage.clone()).unwrap(),
            garbage
        );
        // A picture without HDR10+ still gets an RPU, with the mastering range as L1.
        let plain = access_unit(&[SLICE.to_vec()]);
        let out = transform.transform_frame(&ctx(0), plain).unwrap();
        assert_eq!(level1_of(&rpu_of(&out)).max_pq, 3079);
    }

    #[test]
    fn reads_static_metadata_from_a_keyframe() {
        let au = access_unit(&[
            sei_nal(&[
                (137, mastering_display(4000, 50)),
                (144, vec![0x05, 0xDC, 0x01, 0x2C]),
            ]),
            SLICE.to_vec(),
        ]);
        assert_eq!(
            access_unit_static_metadata(&au, 4),
            Some(Hdr10StaticMetadata {
                max_display_luminance: 4000,
                min_display_luminance: 50,
                max_cll: 1500,
                max_fall: 300,
            })
        );
        assert_eq!(
            access_unit_static_metadata(&access_unit(&[SLICE.to_vec()]), 4),
            None
        );
    }

    #[test]
    fn config_record_announces_profile_8_level_and_hdr10_compatibility() {
        let record = dv_profile_81_config_record(3840, 2160, 23.976);
        assert_eq!(record.len(), 24);
        assert_eq!((record[2] >> 1) & 0x7F, 8, "profile");
        assert_eq!(((record[2] & 1) << 5) | (record[3] >> 3), 6, "level 4K24");
        assert_eq!(record[3] & 0x07, 0b101, "RPU + BL, no EL");
        assert_eq!(record[4] >> 4, 1, "HDR10 compatible");
        let level = |w, h, fps| {
            let r = dv_profile_81_config_record(w, h, fps);
            ((r[2] & 1) << 5) | (r[3] >> 3)
        };
        assert_eq!(level(1920, 1080, 24.0), 3);
        assert_eq!(level(1920, 1080, 60.0), 5);
        assert_eq!(level(3840, 2160, 30.0), 7);
        assert_eq!(level(3840, 2160, 60.0), 9);
        assert_eq!(
            crate::remux::fmp4::dolby_vision_hls_signal(&record)
                .unwrap()
                .supplemental_codecs,
            "dvh1.08.06/db1p"
        );
    }
}
