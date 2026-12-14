//! On-the-fly Dolby Vision → HDR10+ (`CAR-91`).
//!
//! Samsung televisions read HDR10+ but not Dolby Vision. Given a Dolby Vision film whose base
//! layer is HDR10 (profile 7, or profile 8.1), they show the base layer with its static
//! metadata only. Both formats describe every picture with brightness statistics: this
//! transform reads the Dolby Vision Level 1 block (`min_pq`, `max_pq`, `avg_pq`) of each
//! RPU, writes the same statistics as an HDR10+ (SMPTE ST 2094-40) SEI in front of the
//! picture, and removes the Dolby Vision RPU and enhancement layer. The picture is never
//! decoded nor re-encoded; every other NAL unit is copied bit for bit.
//!
//! Mapping, the mirror of `hdr10plus_dv` (`CAR-86`):
//! - `maxscl` (all three components) and the 99.98 % percentile from `max_pq`;
//! - `average_maxrgb` from `avg_pq`;
//! - the 1 % percentile from `min_pq`, the 50 % one from `avg_pq`, and the percentiles in
//!   between interpolated in the PQ domain (Dolby Vision has no histogram);
//! - no target display and no tone-mapping curve ("profile A" HDR10+): the TV builds its
//!   own curve from the statistics.

use caramel_core::{CaramelResult, TrackKind};
use dolby_vision::rpu::extension_metadata::blocks::{ExtMetadataBlock, ExtMetadataBlockLevel1};
use dolby_vision::utils::{add_start_code_emulation_prevention_3_byte, pq_to_nits};

use crate::remux::dolby_vision::{
    DEFAULT_NAL_LENGTH_SIZE, DvSanitizeConfig, DvSanitizeTransform, HEVC_NAL_UNSPEC62,
    hevc_nal_unit_type, parse_hvcc_nal_length_size, parse_rpu_nalu_checked, read_nal_length,
    write_nal_length,
};
use crate::remux::fmp4::{FrameContext, FrameTransform};
use crate::remux::hdr10plus_dv::access_unit_hdr10plus;

/// HEVC prefix SEI NAL unit type.
const HEVC_NAL_PREFIX_SEI: u8 = 39;
/// SEI payload type of ITU-T T.35 user data.
const SEI_USER_DATA_T35: u8 = 4;
/// Percentages of the HDR10+ brightness histogram, as written by HDR10+ encoders; the last
/// one (99) stands for 99.98 %.
const PERCENTAGES: [u32; 9] = [1, 5, 10, 25, 50, 75, 90, 95, 99];
/// Largest value of a 17-bit ST 2094-40 luminance field (0.1 cd/m² units).
const MAX_LUMINANCE_FIELD: u32 = (1 << 17) - 1;

/// Whether a `DOVIDecoderConfigurationRecord` (raw, or framed in a `dvcC` / `dvvC` box)
/// describes a stream whose base layer is HDR10 (PQ): profile 7 (Blu-ray, compatibility 6)
/// or profile 8.1 (compatibility 1). Profile 5 (IPT, no HDR10 picture), 8.2 (SDR) and 8.4
/// (HLG) are refused: HDR10+ only applies to a PQ picture.
#[must_use]
pub fn dv_config_has_hdr10_base(config: &[u8]) -> bool {
    matches!(dv_profile_and_compatibility(config), Some((7, 6) | (8, 1)))
}

/// Whether the base layer described by a `DOVIDecoderConfigurationRecord` shows the right
/// picture without its Dolby Vision data: HDR10, SDR or HLG (a compatibility id other than 0).
/// Profile 5 (compatibility 0, IPT colours) does not: stripping its RPU leaves wrong colours.
#[must_use]
pub fn dv_config_has_displayable_base(config: &[u8]) -> bool {
    dv_config_has_hdr10_base(config)
        || matches!(dv_profile_and_compatibility(config), Some((8, 2 | 4)))
}

/// The profile and base layer compatibility id of a raw or framed configuration record.
pub(crate) fn dv_profile_and_compatibility(config: &[u8]) -> Option<(u8, u8)> {
    let record = match config.get(4..8) {
        Some(b"dvcC" | b"dvvC") => &config[8..],
        _ => config,
    };
    let (Some(&profile_byte), Some(&compat_byte)) = (record.get(2), record.get(4)) else {
        return None;
    };
    Some((profile_byte >> 1, compat_byte >> 4))
}

/// 12-bit PQ code → luminance in 0.1 cd/m², clamped to the 17-bit HDR10+ field.
fn pq12_to_tenth_nits(code: u16) -> u32 {
    let nits = pq_to_nits(f64::from(code.min(4095)) / 4095.0);
    // Saturating float → int conversion, then clamped to the field: never overflows.
    let tenths = (nits * 10.0).round() as u32;
    tenths.min(MAX_LUMINANCE_FIELD)
}

/// HDR10+ statistics synthesized from one Dolby Vision Level 1 block, in 0.1 cd/m².
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hdr10PlusStats {
    pub max_scl: u32,
    pub average_max_rgb: u32,
    /// One value per entry of the 1, 5, 10, 25, 50, 75, 90, 95, 99.98 % histogram.
    pub percentiles: [u32; 9],
}

impl Hdr10PlusStats {
    /// Statistics of a picture described by its Dolby Vision Level 1 block.
    #[must_use]
    pub fn from_level1(l1: &ExtMetadataBlockLevel1) -> Self {
        let max = l1.max_pq.min(4095);
        let avg = l1.avg_pq.min(max);
        let min = l1.min_pq.min(avg);
        let lerp = |from: u16, to: u16, t: f64| -> u16 {
            let value = f64::from(from) + (f64::from(to) - f64::from(from)) * t;
            // Between two 12-bit codes: always fits.
            value.round().clamp(0.0, 4095.0) as u16
        };
        let mut percentiles = [0u32; 9];
        for (slot, percentage) in percentiles.iter_mut().zip(PERCENTAGES) {
            let code = if percentage == 99 {
                max
            } else if percentage <= 50 {
                lerp(min, avg, f64::from(percentage - 1) / 49.0)
            } else {
                lerp(avg, max, f64::from(percentage - 50) / 49.98)
            };
            *slot = pq12_to_tenth_nits(code);
        }
        Self {
            max_scl: pq12_to_tenth_nits(max),
            average_max_rgb: pq12_to_tenth_nits(avg),
            percentiles,
        }
    }

    /// ITU-T T.35 payload of the HDR10+ SEI message (ST 2094-40, application 4, version 1).
    #[must_use]
    pub fn t35_payload(&self) -> Vec<u8> {
        let mut w = BitWriter::default();
        // Country 0xB5 (USA), provider 0x003C (Samsung), provider-oriented code 0x0001,
        // application identifier 4, application version 1.
        for byte in [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04, 0x01] {
            w.put(8, byte);
        }
        w.put(2, 1); // num_windows
        w.put(27, 0); // targeted_system_display_maximum_luminance: not targeted
        w.put(1, 0); // targeted_system_display_actual_peak_luminance_flag
        for _ in 0..3 {
            w.put(17, self.max_scl);
        }
        w.put(17, self.average_max_rgb);
        w.put(4, 9); // num_distribution_maxrgb_percentiles
        for (percentage, value) in PERCENTAGES.into_iter().zip(self.percentiles) {
            w.put(7, percentage);
            w.put(17, value);
        }
        w.put(10, 0); // fraction_bright_pixels
        w.put(1, 0); // mastering_display_actual_peak_luminance_flag
        w.put(1, 0); // tone_mapping_flag
        w.put(1, 0); // color_saturation_mapping_flag
        w.bytes
    }

    /// Prefix SEI NAL unit (without length prefix) carrying [`Self::t35_payload`], in layer 0
    /// with the given `nuh_temporal_id_plus1` (that of the access unit's slices: an SEI takes
    /// the temporal id of its access unit).
    #[must_use]
    pub fn sei_nal(&self, temporal_id_plus1: u8) -> Vec<u8> {
        let payload = self.t35_payload();
        let mut rbsp = vec![SEI_USER_DATA_T35];
        let mut size = payload.len();
        while size >= 255 {
            rbsp.push(0xFF);
            size -= 255;
        }
        rbsp.push(u8::try_from(size).expect("remainder below 255"));
        rbsp.extend_from_slice(&payload);
        rbsp.push(0x80); // rbsp_trailing_bits
        // NAL header: forbidden bit 0, prefix SEI, nuh_layer_id 0, nuh_temporal_id_plus1.
        let mut nal = vec![HEVC_NAL_PREFIX_SEI << 1, temporal_id_plus1.clamp(1, 7)];
        nal.extend_from_slice(&rbsp);
        add_start_code_emulation_prevention_3_byte(&mut nal);
        nal
    }
}

/// MSB-first bit writer.
#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    bits: usize,
}

impl BitWriter {
    fn put(&mut self, n: u32, v: u32) {
        for i in (0..n).rev() {
            if self.bits.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if let Some(last) = self.bytes.last_mut() {
                *last |= u8::from((v >> i) & 1 == 1) << (7 - (self.bits % 8));
            }
            self.bits += 1;
        }
    }
}

/// Level 1 block of a Dolby Vision RPU NAL unit, if it passes the parser guards, parses and
/// has one.
fn rpu_level1(nalu: &[u8]) -> Option<ExtMetadataBlockLevel1> {
    let rpu = parse_rpu_nalu_checked(nalu)?;
    match rpu.vdr_dm_data.as_ref()?.get_block(1)? {
        ExtMetadataBlock::Level1(l1) => Some(l1.clone()),
        _ => None,
    }
}

/// On-the-fly Dolby Vision → HDR10+ [`FrameTransform`].
#[derive(Debug, Clone, Copy)]
pub struct DvToHdr10PlusTransform {
    nal_length_size: usize,
    /// Removes the Dolby Vision NAL units and configuration record (clean HDR10).
    strip: DvSanitizeTransform,
}

impl DvToHdr10PlusTransform {
    /// Creates the transform for a track described by its `hvcC`.
    #[must_use]
    pub fn from_hvcc(hvcc: &[u8]) -> Self {
        Self {
            nal_length_size: parse_hvcc_nal_length_size(hvcc).unwrap_or(DEFAULT_NAL_LENGTH_SIZE),
            strip: DvSanitizeTransform::from_hvcc(hvcc, DvSanitizeConfig::strip_to_hdr10()),
        }
    }

    /// HDR10+ SEI for the access unit, from its Dolby Vision RPU. `None` when the access unit
    /// is not validly framed, has no readable RPU, or already carries HDR10+ (a film mastered
    /// with both keeps its own).
    fn hdr10plus_sei(&self, payload: &[u8]) -> Option<Vec<u8>> {
        let mut level1 = None;
        let mut temporal_id_plus1 = None;
        let mut pos = 0usize;
        while pos < payload.len() {
            let header_end = pos.checked_add(self.nal_length_size)?;
            if header_end > payload.len() {
                return None;
            }
            let nal_len = read_nal_length(&payload[pos..], self.nal_length_size);
            let end = header_end.checked_add(nal_len)?;
            let nalu = payload.get(header_end..end)?;
            if nal_len < 2 {
                // Not a valid HEVC NAL unit: leave the sample to the plain strip.
                return None;
            }
            let nal_type = hevc_nal_unit_type(nalu);
            if nal_type == HEVC_NAL_UNSPEC62 {
                level1 = rpu_level1(nalu);
            } else if nal_type < 32 && temporal_id_plus1.is_none() {
                temporal_id_plus1 = Some(nalu[1] & 0x07);
            }
            pos = end;
        }
        let level1 = level1?;
        if access_unit_hdr10plus(payload, self.nal_length_size).is_some() {
            return None;
        }
        Some(Hdr10PlusStats::from_level1(&level1).sei_nal(temporal_id_plus1.unwrap_or(1)))
    }
}

impl FrameTransform for DvToHdr10PlusTransform {
    fn transform_frame(&self, ctx: &FrameContext, payload: Vec<u8>) -> CaramelResult<Vec<u8>> {
        if ctx.track_kind != TrackKind::Video {
            return Ok(payload);
        }
        let sei = self.hdr10plus_sei(&payload);
        let stripped = self.strip.transform_frame(ctx, payload)?;
        let Some(sei) = sei else {
            return Ok(stripped);
        };

        // A prefix SEI must come before the first slice of the access unit: insert it in
        // front of the first VCL NAL unit (types 0–31), after any VPS / SPS / PPS / SEI.
        // `hdr10plus_sei` checked the framing and the strip only removes whole units, but the
        // bounds are checked again here: a surprise leaves the stripped sample as it is.
        let mut out = Vec::with_capacity(stripped.len() + self.nal_length_size + sei.len());
        let mut inserted = false;
        let mut pos = 0usize;
        while pos < stripped.len() {
            let Some(header_end) = pos
                .checked_add(self.nal_length_size)
                .filter(|&e| e <= stripped.len())
            else {
                return Ok(stripped);
            };
            let nal_len = read_nal_length(&stripped[pos..], self.nal_length_size);
            let Some(nalu) = header_end
                .checked_add(nal_len)
                .and_then(|end| stripped.get(header_end..end))
                .filter(|n| !n.is_empty())
            else {
                return Ok(stripped);
            };
            let end = header_end + nal_len;
            if !inserted && hevc_nal_unit_type(nalu) < 32 {
                write_nal_length(&mut out, sei.len(), self.nal_length_size)?;
                out.extend_from_slice(&sei);
                inserted = true;
            }
            out.extend_from_slice(&stripped[pos..end]);
            pos = end;
        }
        if !inserted {
            write_nal_length(&mut out, sei.len(), self.nal_length_size)?;
            out.extend_from_slice(&sei);
        }
        Ok(out)
    }

    fn transform_codec_config(
        &self,
        track_kind: TrackKind,
        config: Vec<u8>,
    ) -> CaramelResult<Vec<u8>> {
        // The output is HDR10 (+ HDR10+): no Dolby Vision configuration record.
        self.strip.transform_codec_config(track_kind, config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remux::dolby_vision::HEVC_NAL_UNSPEC63;
    use crate::remux::hdr10plus_dv::parse_hdr10plus_t35;
    use crate::remux::hdr10plus_dv::test_support::{access_unit, hdr10plus_t35, sei_nal};
    use dolby_vision::rpu::dovi_rpu::DoviRpu;
    use dolby_vision::rpu::generate::GenerateConfig;
    use dolby_vision::rpu::vdr_dm_data::CmVersion;
    use dolby_vision::utils::nits_to_pq_12_bit;

    const VPS: [u8; 4] = [32 << 1, 1, 0x0C, 0x01];
    const SLICE: [u8; 8] = [19 << 1, 1, 0xAF, 0x00, 0x00, 0x03, 0x00, 0x42];
    const EL: [u8; 4] = [HEVC_NAL_UNSPEC63 << 1, 1, 0xCA, 0xFE];

    fn ctx() -> FrameContext {
        FrameContext {
            track_id: 1,
            track_kind: TrackKind::Video,
            pts_ms: 0,
            is_keyframe: true,
            segment_index: 0,
        }
    }

    fn hvcc() -> Vec<u8> {
        let mut hvcc = vec![0u8; 23];
        hvcc[21] = 0xFF; // 4-byte NAL lengths
        hvcc
    }

    fn level1(max_nits: f64, avg_nits: f64) -> ExtMetadataBlockLevel1 {
        ExtMetadataBlockLevel1::from_stats_cm_version(
            nits_to_pq_12_bit(0.005),
            nits_to_pq_12_bit(max_nits),
            nits_to_pq_12_bit(avg_nits),
            CmVersion::V40,
        )
    }

    /// Profile 8.1 RPU NAL unit with the given Level 1 block.
    fn rpu(l1: ExtMetadataBlockLevel1) -> Vec<u8> {
        let mut rpu = DoviRpu::profile81_config(&GenerateConfig::default()).unwrap();
        rpu.vdr_dm_data
            .as_mut()
            .unwrap()
            .replace_metadata_block(ExtMetadataBlock::Level1(l1))
            .unwrap();
        rpu.write_hevc_unspec62_nalu().unwrap()
    }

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

    /// The HDR10+ T.35 payload of a prefix SEI NAL unit written by this module.
    fn t35_of(sei: &[u8]) -> Vec<u8> {
        let rbsp = dolby_vision::utils::clear_start_code_emulation_prevention_3_byte(&sei[2..]);
        assert_eq!(rbsp[0], SEI_USER_DATA_T35);
        let size = usize::from(rbsp[1]);
        rbsp[2..2 + size].to_vec()
    }

    #[test]
    fn accepts_only_dolby_vision_with_an_hdr10_base_layer() {
        let record = |profile: u8, compat: u8| {
            let mut r = vec![0u8; 24];
            r[0] = 1;
            r[2] = profile << 1;
            r[3] = (6 << 3) | 0b101;
            r[4] = compat << 4;
            r
        };
        assert!(dv_config_has_hdr10_base(&record(8, 1)));
        assert!(dv_config_has_hdr10_base(&record(7, 6)));
        assert!(!dv_config_has_hdr10_base(&record(5, 0)), "profile 5 is IPT");
        assert!(!dv_config_has_hdr10_base(&record(8, 4)), "8.4 is HLG");
        assert!(!dv_config_has_hdr10_base(&record(8, 2)), "8.2 is SDR");
        let mut framed = vec![0, 0, 0, 32];
        framed.extend_from_slice(b"dvvC");
        framed.extend_from_slice(&record(8, 1));
        assert!(dv_config_has_hdr10_base(&framed));
        assert!(!dv_config_has_hdr10_base(&[1, 0]), "truncated record");

        // Stripping Dolby Vision keeps the right picture for every base but profile 5.
        assert!(dv_config_has_displayable_base(&record(8, 1)));
        assert!(dv_config_has_displayable_base(&record(7, 6)));
        assert!(dv_config_has_displayable_base(&record(8, 2)));
        assert!(dv_config_has_displayable_base(&record(8, 4)));
        assert!(
            !dv_config_has_displayable_base(&record(5, 0)),
            "profile 5 is IPT"
        );
        assert!(!dv_config_has_displayable_base(&[1, 0]), "truncated record");
    }

    #[test]
    fn statistics_follow_the_level1_block() {
        let stats = Hdr10PlusStats::from_level1(&level1(1000.0, 120.0));
        // 12-bit PQ codes round to within 1 % of the luminance.
        let near = |tenths: u32, nits: f64| (f64::from(tenths) / 10.0 - nits).abs() <= nits * 0.01;
        assert!(near(stats.max_scl, 1000.0), "{stats:?}");
        assert!(near(stats.average_max_rgb, 120.0), "{stats:?}");
        assert_eq!(stats.percentiles[8], stats.max_scl, "99.98 % = peak");
        assert_eq!(
            stats.percentiles[4], stats.average_max_rgb,
            "50 % = average"
        );
        assert!(stats.percentiles[0] <= 1, "1 % = black level: {stats:?}");
        assert!(
            stats.percentiles.windows(2).all(|w| w[0] <= w[1]),
            "histogram must grow: {stats:?}"
        );

        // Out-of-order or out-of-range codes still give a valid, growing histogram.
        let odd = Hdr10PlusStats::from_level1(&ExtMetadataBlockLevel1 {
            min_pq: 4000,
            max_pq: 5000,
            avg_pq: 4095,
        });
        assert!(odd.percentiles.windows(2).all(|w| w[0] <= w[1]));
        assert!(odd.max_scl <= MAX_LUMINANCE_FIELD);
    }

    #[test]
    fn t35_payload_reads_back_as_hdr10plus() {
        let stats = Hdr10PlusStats::from_level1(&level1(1000.0, 120.0));
        let parsed = parse_hdr10plus_t35(&stats.t35_payload()).expect("valid HDR10+ payload");
        assert_eq!(parsed.max_scl, stats.max_scl);
        assert_eq!(parsed.average_max_rgb, stats.average_max_rgb);
        assert_eq!(parsed.peak_percentile, Some(stats.max_scl));
        // Same layout as the HDR10+ messages real encoders write.
        assert_eq!(
            stats.t35_payload().len(),
            hdr10plus_t35([1, 2, 3], 4, 5).len()
        );
        assert_eq!(t35_of(&stats.sei_nal(1)), stats.t35_payload());
        // The SEI takes the temporal id it is given (that of the access unit).
        assert_eq!(stats.sei_nal(3)[1], 3);
    }

    #[test]
    fn replaces_the_rpu_with_an_hdr10plus_sei_before_the_slice() {
        let transform = DvToHdr10PlusTransform::from_hvcc(&hvcc());
        // A non-reference picture of temporal layer 1 (`TRAIL_N`, temporal_id_plus1 = 2).
        let slice = [0, 2, 0xAF, 0x42];
        let source = access_unit(&[
            VPS.to_vec(),
            slice.to_vec(),
            rpu(level1(1000.0, 120.0)),
            EL.to_vec(),
        ]);
        let out = transform.transform_frame(&ctx(), source).unwrap();
        let out_nals = nals(&out);
        assert_eq!(out_nals.len(), 3, "VPS, SEI, slice: RPU and EL removed");
        assert_eq!(out_nals[0], VPS);
        assert_eq!(hevc_nal_unit_type(out_nals[1]), HEVC_NAL_PREFIX_SEI);
        assert_eq!(out_nals[2], slice, "slice copied bit for bit");
        assert_eq!(out_nals[1][1], 2, "SEI in the slice's temporal layer");
        let frame = parse_hdr10plus_t35(&t35_of(out_nals[1])).unwrap();
        assert!((f64::from(frame.max_scl) / 10.0 - 1000.0).abs() < 10.0);
        assert!((f64::from(frame.average_max_rgb) / 10.0 - 120.0).abs() < 1.2);
    }

    #[test]
    fn keeps_an_existing_hdr10plus_sei_and_strips_frames_without_rpu() {
        let transform = DvToHdr10PlusTransform::from_hvcc(&hvcc());
        // Mastered with both: the film's own HDR10+ stays, no second one.
        let both = access_unit(&[
            sei_nal(&[(4, hdr10plus_t35([5000, 8000, 3000], 1200, 7500))]),
            SLICE.to_vec(),
            rpu(level1(1000.0, 120.0)),
        ]);
        let out = transform.transform_frame(&ctx(), both.clone()).unwrap();
        assert_eq!(nals(&out), nals(&both)[..2].to_vec());

        // No RPU (or an unreadable one): plain HDR10, the picture untouched.
        let plain = access_unit(&[SLICE.to_vec()]);
        assert_eq!(
            transform.transform_frame(&ctx(), plain.clone()).unwrap(),
            plain
        );
        let broken = access_unit(&[SLICE.to_vec(), vec![HEVC_NAL_UNSPEC62 << 1, 1, 0x19]]);
        assert_eq!(transform.transform_frame(&ctx(), broken).unwrap(), plain);
        // A valid RPU padded past the parser guard's 64 KiB bound is not parsed, only dropped.
        let mut huge = rpu(level1(1000.0, 120.0));
        huge.resize(64 * 1024 + 1, 0);
        let oversized = access_unit(&[SLICE.to_vec(), huge]);
        assert_eq!(transform.transform_frame(&ctx(), oversized).unwrap(), plain);

        // Audio and badly framed samples pass through.
        let mut audio = ctx();
        audio.track_kind = TrackKind::Audio;
        let sample = access_unit(&[SLICE.to_vec(), rpu(level1(100.0, 10.0))]);
        assert_eq!(
            transform.transform_frame(&audio, sample.clone()).unwrap(),
            sample
        );
        let garbage = vec![0xFF; 9];
        assert_eq!(
            transform.transform_frame(&ctx(), garbage.clone()).unwrap(),
            garbage
        );
    }

    #[test]
    fn drops_the_dolby_vision_configuration_record() {
        let transform = DvToHdr10PlusTransform::from_hvcc(&hvcc());
        let mut record = vec![0u8; 24];
        record[0] = 1;
        record[2] = 8 << 1;
        record[3] = (6 << 3) | 0b101;
        record[4] = 1 << 4;
        assert!(
            transform
                .transform_codec_config(TrackKind::Video, record)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            transform
                .transform_codec_config(TrackKind::Video, hvcc())
                .unwrap(),
            hvcc()
        );
    }
}
