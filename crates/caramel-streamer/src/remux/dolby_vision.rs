//! Pure-Rust on-the-fly Dolby Vision Profile 7 → Profile 8.1 converter (`CAR-12`).
//!
//! Converts Dual-Layer Blu-ray Profile 7 (MEL / FEL) HEVC access units into HDR10
//! cross-compatible Single-Layer Profile 8.1 on the fly during MKV → CMAF fMP4/HLS
//! remuxing — with zero video re-encoding, zero external binaries, and `#![forbid(unsafe_code)]`.
//!
//! # How it works
//! - **Per-frame (`transform_frame`)**: Parses length-prefixed HEVC NAL units (`hvcC` format,
//!   configurable 1 / 2 / 4-byte length prefix).
//!   - Fast path: if no `UNSPEC62` (type `62`, Dolby Vision RPU) or `UNSPEC63` (type `63`,
//!     Dolby Vision Enhancement Layer) NALU is present, returns the input `Vec<u8>` untouched
//!     with zero allocations.
//!   - `UNSPEC63` (EL): dropped (Profile 8.1 is single-layer BL + RPU).
//!   - `UNSPEC62` (RPU): parsed via [`DoviRpu::parse_unspec62_nalu`]. If `dovi_profile == 7`,
//!     converted via [`DoviRpu::convert_with_mode`] (`ConversionMode::To81`) and re-serialized
//!     via [`DoviRpu::write_hevc_unspec62_nalu`]. Non-Profile-7 RPUs (e.g. already Profile 8.1
//!     or Profile 5) are passed through untouched.
//!   - All other HEVC NAL units (VPS, SPS, PPS, SEI, IDR/TRAIL slices, etc.) are copied
//!     bit-for-bit identically.
//! - **Codec configuration (`transform_codec_config`)**: Rewrites Profile 7 `dvcC` / `dvvC`
//!   boxes (or raw `DOVIDecoderConfigurationRecord` payloads) to Profile 8.1:
//!   - `dv_profile`: `7` → `8`
//!   - `rpu_present_flag = 1`, `el_present_flag = 0`, `bl_present_flag = 1`
//!   - `dv_bl_signal_compatibility_id = 1` (HDR10 cross-compatible)
//!   - Preserves `dv_level` and `dv_md_compression`, and updates framed `dvcC` fourcc → `dvvC`.

use caramel_core::{CaramelError, CaramelResult, TrackKind};
use dolby_vision::rpu::ConversionMode;
use dolby_vision::rpu::dovi_rpu::DoviRpu;

use crate::remux::fmp4::{FrameContext, FrameTransform};

/// HEVC NAL unit type `62` (`UNSPEC62`): Dolby Vision Reference Processing Unit (RPU).
pub const HEVC_NAL_UNSPEC62: u8 = 62;

/// HEVC NAL unit type `63` (`UNSPEC63`): Dolby Vision Enhancement Layer (EL).
pub const HEVC_NAL_UNSPEC63: u8 = 63;

/// Default HEVC NAL length prefix size in MKV/MP4 `hvcC` sample payloads (4 bytes).
pub const DEFAULT_NAL_LENGTH_SIZE: usize = 4;

/// Minimum length of a `DOVIDecoderConfigurationRecord` containing all active fields
/// (`version_major`, `version_minor`, `profile`, `level`, `flags`, `bl_signal_compat_id`).
const MIN_DV_CONFIG_RECORD_LEN: usize = 5;

/// Standard length of a `DOVIDecoderConfigurationRecord` (ISO/IEC / Dolby Vision ISOBMFF).
const MAX_DV_CONFIG_RECORD_LEN: usize = 24;

/// On-the-fly Dolby Vision Profile 7 → 8.1 [`FrameTransform`].
///
/// Safe to share across threads (`Send + Sync`) and zero-allocation on non-DV frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DvProfile7To81Transform {
    nal_length_size: usize,
}

impl Default for DvProfile7To81Transform {
    fn default() -> Self {
        Self {
            nal_length_size: DEFAULT_NAL_LENGTH_SIZE,
        }
    }
}

impl DvProfile7To81Transform {
    /// Creates a new transform using the standard 4-byte HEVC NAL length prefix.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new transform with an explicit HEVC NAL length prefix size (`1`, `2`, or `4`).
    ///
    /// # Errors
    /// Returns [`CaramelError::Validation`] if `nal_length_size` is not `1`, `2`, or `4`.
    pub fn with_nal_length_size(nal_length_size: usize) -> CaramelResult<Self> {
        if !matches!(nal_length_size, 1 | 2 | 4) {
            return Err(CaramelError::Validation(format!(
                "invalid HEVC NAL length prefix size {nal_length_size}: expected 1, 2, or 4"
            )));
        }
        Ok(Self { nal_length_size })
    }

    /// Creates a transform configured with the `lengthSizeMinusOne` value parsed from an
    /// `HEVCDecoderConfigurationRecord` (`hvcC`), falling back to 4 bytes if absent or malformed.
    #[must_use]
    pub fn from_hvcc(hvcc: &[u8]) -> Self {
        let nal_length_size = parse_hvcc_nal_length_size(hvcc).unwrap_or(DEFAULT_NAL_LENGTH_SIZE);
        Self { nal_length_size }
    }

    /// Returns the configured HEVC NAL length prefix size in bytes (`1`, `2`, or `4`).
    #[must_use]
    pub const fn nal_length_size(&self) -> usize {
        self.nal_length_size
    }
}

/// Extracts the HEVC NAL unit length prefix size (`1`, `2`, or `4`) from an `hvcC`
/// (`HEVCDecoderConfigurationRecord`) byte slice.
///
/// Per ISO/IEC 14496-15 §8.3.3.1.2, byte 21 bits `[1:0]` encode `lengthSizeMinusOne`
/// (valid values `0` → 1 byte, `1` → 2 bytes, `3` → 4 bytes; `2` is reserved).
#[must_use]
pub fn parse_hvcc_nal_length_size(hvcc: &[u8]) -> Option<usize> {
    if hvcc.len() < 22 {
        return None;
    }
    let size = usize::from((hvcc[21] & 0x03) + 1);
    if matches!(size, 1 | 2 | 4) {
        Some(size)
    } else {
        None
    }
}

/// Rewrites a raw `DOVIDecoderConfigurationRecord` (`dvcC` / `dvvC` payload) from Dolby Vision
/// Profile 7 to Profile 8.1 (HDR10 cross-compatible).
///
/// Returns `Some(rewritten)` if the record was Profile 7 and was rewritten, or `None` if the
/// record is too short or not Profile 7.
#[must_use]
pub fn rewrite_dv_config_p7_to_81(record: &[u8]) -> Option<Vec<u8>> {
    if record.len() < MIN_DV_CONFIG_RECORD_LEN {
        return None;
    }
    let mut out = record.to_vec();
    if rewrite_dv_config_record_in_place(&mut out) {
        Some(out)
    } else {
        None
    }
}

/// Rewrites a `DOVIDecoderConfigurationRecord` slice in place if `dv_profile == 7`.
///
/// Bit layout (Dolby Vision Streams within the ISO Base Media File Format):
/// - byte 0: `dv_version_major` (8 bits)
/// - byte 1: `dv_version_minor` (8 bits)
/// - byte 2: `dv_profile` (7 bits, MSB) | `dv_level[5]` (1 bit, LSB)
/// - byte 3: `dv_level[4:0]` (5 bits) | `rpu_present_flag` (1) | `el_present_flag` (1) | `bl_present_flag` (1)
/// - byte 4: `dv_bl_signal_compatibility_id` (4 bits) | `dv_md_compression` (2 bits) | `reserved` (2 bits)
fn rewrite_dv_config_record_in_place(record: &mut [u8]) -> bool {
    if record.len() < MIN_DV_CONFIG_RECORD_LEN {
        return false;
    }

    let dv_profile = (record[2] >> 1) & 0x7F;
    if dv_profile != 7 {
        return false;
    }

    // dv_profile = 8, preserving dv_level MSB in bit 0.
    record[2] = (8u8 << 1) | (record[2] & 0x01);
    // Preserve dv_level[4:0] in bits 7..3; set rpu_present=1, el_present=0, bl_present=1.
    record[3] = (record[3] & 0xF8) | 0b0000_0101;
    // Set dv_bl_signal_compatibility_id = 1 (HDR10 cross-compatible Profile 8.1), preserving lower 4 bits.
    record[4] = (record[4] & 0x0F) | (1u8 << 4);

    true
}

/// Returns `true` if `buf` looks like a raw (unframed) `DOVIDecoderConfigurationRecord` rather
/// than an `hvcC` / `avcC` record.
fn is_raw_dv_config_record(buf: &[u8]) -> bool {
    (MIN_DV_CONFIG_RECORD_LEN..=MAX_DV_CONFIG_RECORD_LEN).contains(&buf.len())
        && buf[0] == 1
        && buf[1] == 0
        && buf[5..].iter().all(|&b| b == 0)
}

impl FrameTransform for DvProfile7To81Transform {
    fn transform_frame(&self, ctx: &FrameContext, payload: Vec<u8>) -> CaramelResult<Vec<u8>> {
        if ctx.track_kind != TrackKind::Video || payload.len() < self.nal_length_size + 2 {
            return Ok(payload);
        }

        // Fast scan pass: verify valid length-prefixed framing and detect whether any
        // UNSPEC62 (RPU) or UNSPEC63 (EL) NALU is present before allocating.
        let Some(has_dv_nalu) = scan_for_dv_nalus(&payload, self.nal_length_size) else {
            // Not valid length-prefixed HEVC (e.g. non-HEVC track or malformed sample): pass through.
            return Ok(payload);
        };

        if !has_dv_nalu {
            return Ok(payload);
        }

        // Rewrite pass: drop UNSPEC63 (EL), convert Profile 7 UNSPEC62 (RPU) to 8.1,
        // and preserve all other NALUs bit-for-bit.
        let mut out = Vec::with_capacity(payload.len());
        let mut pos = 0usize;

        while pos < payload.len() {
            let nal_len = read_nal_length(&payload[pos..], self.nal_length_size);
            let nal_start = pos + self.nal_length_size;
            let nal_end = nal_start + nal_len;
            let nalu = &payload[nal_start..nal_end];
            let nal_type = hevc_nal_unit_type(nalu);

            match nal_type {
                HEVC_NAL_UNSPEC63 => {
                    // Drop Dolby Vision Enhancement Layer (EL) NALU for single-layer Profile 8.1.
                }
                HEVC_NAL_UNSPEC62 => {
                    let converted = convert_rpu_nalu_if_p7(nalu)?;
                    match converted {
                        Some(new_nalu) => {
                            write_nal_length(&mut out, new_nalu.len(), self.nal_length_size)?;
                            out.extend_from_slice(&new_nalu);
                        }
                        None => {
                            // Non-Profile-7 RPU (e.g. Profile 8.1 or 5): keep untouched.
                            out.extend_from_slice(&payload[pos..nal_end]);
                        }
                    }
                }
                _ => {
                    out.extend_from_slice(&payload[pos..nal_end]);
                }
            }

            pos = nal_end;
        }

        Ok(out)
    }

    fn transform_codec_config(
        &self,
        track_kind: TrackKind,
        mut config: Vec<u8>,
    ) -> CaramelResult<Vec<u8>> {
        if track_kind != TrackKind::Video {
            return Ok(config);
        }

        // Case 1: Framed ISOBMFF `dvcC` or `dvvC` box ([size:4][fourcc:4][record...]).
        if config.len() >= 8 + MIN_DV_CONFIG_RECORD_LEN
            && (&config[4..8] == b"dvcC" || &config[4..8] == b"dvvC")
        {
            if rewrite_dv_config_record_in_place(&mut config[8..]) {
                // Per Dolby Vision ISOBMFF spec, Profile 8+ uses `dvvC`.
                config[4..8].copy_from_slice(b"dvvC");
            }
            return Ok(config);
        }

        // Case 2: Raw `DOVIDecoderConfigurationRecord` (5..=24 bytes, reserved tail zeroed).
        if is_raw_dv_config_record(&config) {
            rewrite_dv_config_record_in_place(&mut config);
        }

        // All other configs (`hvcC`, `avcC`, etc.) pass through untouched.
        Ok(config)
    }
}

/// Scans a length-prefixed HEVC sample without allocating.
///
/// Returns:
/// - `Some(true)` if the sample is validly framed and contains at least one `UNSPEC62` or `UNSPEC63` NALU.
/// - `Some(false)` if the sample is validly framed and contains no DV NALUs.
/// - `None` if the sample does not match length-prefixed HEVC framing.
fn scan_for_dv_nalus(payload: &[u8], nal_length_size: usize) -> Option<bool> {
    let mut pos = 0usize;
    let mut found_dv = false;

    while pos < payload.len() {
        if pos + nal_length_size > payload.len() {
            return None;
        }
        let nal_len = read_nal_length(&payload[pos..], nal_length_size);
        // Every HEVC NALU has at least a 2-byte NAL unit header.
        if nal_len < 2 {
            return None;
        }
        let nal_start = pos + nal_length_size;
        let nal_end = nal_start.checked_add(nal_len)?;
        if nal_end > payload.len() {
            return None;
        }

        let nal_type = hevc_nal_unit_type(&payload[nal_start..nal_end]);
        if nal_type == HEVC_NAL_UNSPEC62 || nal_type == HEVC_NAL_UNSPEC63 {
            found_dv = true;
        }

        pos = nal_end;
    }

    Some(found_dv)
}

#[inline]
pub(crate) fn hevc_nal_unit_type(nalu: &[u8]) -> u8 {
    // HEVC NAL header (ISO/IEC 23008-2 §7.3.1.2): forbidden_zero_bit(1) | nal_unit_type(6) | ...
    (nalu[0] >> 1) & 0x3F
}

#[inline]
pub(crate) fn read_nal_length(buf: &[u8], nal_length_size: usize) -> usize {
    match nal_length_size {
        1 => usize::from(buf[0]),
        2 => usize::from(u16::from_be_bytes([buf[0], buf[1]])),
        4 => u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize,
        _ => 0,
    }
}

pub(crate) fn write_nal_length(
    out: &mut Vec<u8>,
    len: usize,
    nal_length_size: usize,
) -> CaramelResult<()> {
    match nal_length_size {
        1 => {
            let v = u8::try_from(len).map_err(|_| {
                CaramelError::Validation(format!(
                    "converted RPU NALU length {len} exceeds 1-byte NAL length prefix"
                ))
            })?;
            out.push(v);
        }
        2 => {
            let v = u16::try_from(len).map_err(|_| {
                CaramelError::Validation(format!(
                    "converted RPU NALU length {len} exceeds 2-byte NAL length prefix"
                ))
            })?;
            out.extend_from_slice(&v.to_be_bytes());
        }
        4 => {
            let v = u32::try_from(len).map_err(|_| {
                CaramelError::Validation(format!(
                    "converted RPU NALU length {len} exceeds 4-byte NAL length prefix"
                ))
            })?;
            out.extend_from_slice(&v.to_be_bytes());
        }
        other => {
            return Err(CaramelError::Validation(format!(
                "unsupported HEVC NAL length prefix size {other}"
            )));
        }
    }
    Ok(())
}

/// Parses an HEVC `UNSPEC62` NALU and converts it to Profile 8.1 if it is Profile 7.
///
/// Returns `Ok(Some(converted_nalu))` when converted from Profile 7, or `Ok(None)` if the RPU
/// is already another profile (e.g. Profile 8 or Profile 5) and should be kept untouched.
fn convert_rpu_nalu_if_p7(nalu: &[u8]) -> CaramelResult<Option<Vec<u8>>> {
    let mut rpu = DoviRpu::parse_unspec62_nalu(nalu).map_err(|err| {
        CaramelError::Validation(format!("failed to parse Dolby Vision RPU: {err}"))
    })?;

    if rpu.dovi_profile != 7 {
        return Ok(None);
    }

    rpu.convert_with_mode(ConversionMode::To81).map_err(|err| {
        CaramelError::Validation(format!(
            "failed to convert Dolby Vision RPU Profile 7 -> 8.1: {err}"
        ))
    })?;

    let converted = rpu.write_hevc_unspec62_nalu().map_err(|err| {
        CaramelError::Validation(format!(
            "failed to serialize converted Dolby Vision 8.1 RPU: {err}"
        ))
    })?;

    Ok(Some(converted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolby_vision::rpu::generate::GenerateConfig;

    fn make_video_ctx() -> FrameContext {
        FrameContext {
            track_id: 1,
            track_kind: TrackKind::Video,
            pts_ms: 0,
            is_keyframe: true,
            segment_index: 0,
        }
    }

    fn build_p7_rpu_nalu() -> Vec<u8> {
        let mut rpu = DoviRpu::profile81_config(&GenerateConfig::default())
            .expect("profile81_config must build valid RPU");
        rpu.convert_with_mode(ConversionMode::ToMel)
            .expect("ToMel must produce valid Profile 7 MEL RPU");
        assert_eq!(rpu.dovi_profile, 7);
        assert!(rpu.el_type.is_some());
        rpu.write_hevc_unspec62_nalu()
            .expect("write_hevc_unspec62_nalu must succeed")
    }

    fn build_p81_rpu_nalu() -> Vec<u8> {
        let rpu = DoviRpu::profile81_config(&GenerateConfig::default())
            .expect("profile81_config must build valid RPU");
        assert_eq!(rpu.dovi_profile, 8);
        rpu.write_hevc_unspec62_nalu()
            .expect("write_hevc_unspec62_nalu must succeed")
    }

    fn frame_nalus(nalus: &[&[u8]], nal_length_size: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for nalu in nalus {
            write_nal_length(&mut out, nalu.len(), nal_length_size).unwrap();
            out.extend_from_slice(nalu);
        }
        out
    }

    fn split_nalus(payload: &[u8], nal_length_size: usize) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos < payload.len() {
            let len = read_nal_length(&payload[pos..], nal_length_size);
            let start = pos + nal_length_size;
            let end = start + len;
            out.push(payload[start..end].to_vec());
            pos = end;
        }
        out
    }

    #[test]
    fn parses_hvcc_nal_length_size_and_validates_explicit_sizes() {
        let mut hvcc = vec![0u8; 23];
        hvcc[21] = 0xFF; // lengthSizeMinusOne = 3 -> 4 bytes
        assert_eq!(parse_hvcc_nal_length_size(&hvcc), Some(4));
        assert_eq!(
            DvProfile7To81Transform::from_hvcc(&hvcc).nal_length_size(),
            4
        );

        hvcc[21] = 0xFD; // lengthSizeMinusOne = 1 -> 2 bytes
        assert_eq!(parse_hvcc_nal_length_size(&hvcc), Some(2));
        assert_eq!(
            DvProfile7To81Transform::from_hvcc(&hvcc).nal_length_size(),
            2
        );

        hvcc[21] = 0xFC; // lengthSizeMinusOne = 0 -> 1 byte
        assert_eq!(parse_hvcc_nal_length_size(&hvcc), Some(1));

        hvcc[21] = 0xFE; // lengthSizeMinusOne = 2 -> reserved (invalid)
        assert_eq!(parse_hvcc_nal_length_size(&hvcc), None);
        assert_eq!(
            DvProfile7To81Transform::from_hvcc(&hvcc).nal_length_size(),
            4
        );

        assert!(DvProfile7To81Transform::with_nal_length_size(1).is_ok());
        assert!(DvProfile7To81Transform::with_nal_length_size(2).is_ok());
        assert!(DvProfile7To81Transform::with_nal_length_size(4).is_ok());
        assert!(DvProfile7To81Transform::with_nal_length_size(0).is_err());
        assert!(DvProfile7To81Transform::with_nal_length_size(3).is_err());
    }

    #[test]
    fn rewrites_raw_and_boxed_dvcc_p7_to_p81_and_leaves_non_p7_untouched() {
        let transform = DvProfile7To81Transform::new();

        // Profile 7, level 6 (0b00_0110), rpu=1, el=1, bl=1, compat_id=6 (Blu-ray P7)
        let mut raw_p7 = vec![0u8; 24];
        raw_p7[0] = 1; // major
        raw_p7[1] = 0; // minor
        raw_p7[2] = 7 << 1; // profile = 7, level MSB = 0
        raw_p7[3] = (6 << 3) | 0b111; // level = 6, rpu=1, el=1, bl=1
        raw_p7[4] = 6 << 4; // compat_id = 6

        let rewritten = transform
            .transform_codec_config(TrackKind::Video, raw_p7.clone())
            .unwrap();
        assert_eq!((rewritten[2] >> 1) & 0x7F, 8);
        assert_eq!(rewritten[3] >> 3, 6); // level preserved
        assert_eq!(rewritten[3] & 0x07, 0b101); // rpu=1, el=0, bl=1
        assert_eq!(rewritten[4] >> 4, 1); // compat_id=1 (HDR10)

        // Framed `dvcC` box -> rewritten to `dvvC` with Profile 8.1
        let mut boxed_p7 = Vec::with_capacity(8 + raw_p7.len());
        boxed_p7.extend_from_slice(&((8 + raw_p7.len()) as u32).to_be_bytes());
        boxed_p7.extend_from_slice(b"dvcC");
        boxed_p7.extend_from_slice(&raw_p7);

        let rewritten_box = transform
            .transform_codec_config(TrackKind::Video, boxed_p7)
            .unwrap();
        assert_eq!(&rewritten_box[4..8], b"dvvC");
        assert_eq!((rewritten_box[10] >> 1) & 0x7F, 8);
        assert_eq!(rewritten_box[11] & 0x07, 0b101);
        assert_eq!(rewritten_box[12] >> 4, 1);

        // Profile 5 raw record passes through untouched
        let mut raw_p5 = vec![0u8; 24];
        raw_p5[0] = 1;
        raw_p5[1] = 0;
        raw_p5[2] = 5 << 1;
        raw_p5[3] = (6 << 3) | 0b101;
        raw_p5[4] = 0;
        assert_eq!(
            transform
                .transform_codec_config(TrackKind::Video, raw_p5.clone())
                .unwrap(),
            raw_p5
        );

        // hvcC record (even if byte 2 happens to look like 7<<1) passes through untouched
        let mut hvcc = vec![0u8; 23];
        hvcc[0] = 1;
        hvcc[1] = 0x02; // Main 10
        hvcc[2] = 7 << 1;
        hvcc[21] = 0xFF;
        assert_eq!(
            transform
                .transform_codec_config(TrackKind::Video, hvcc.clone())
                .unwrap(),
            hvcc
        );
    }

    #[test]
    fn converts_p7_rpu_drops_el_and_preserves_video_slice_for_2_and_4_byte_lengths() {
        // HEVC IDR_W_RADL slice (NAL type 19 -> (19 << 1) = 0x26)
        let idr_nalu = vec![0x26, 0x01, 0xAF, 0x11, 0x22, 0x33, 0x44, 0x55];
        // HEVC UNSPEC63 Enhancement Layer (NAL type 63 -> (63 << 1) = 0x7E)
        let el_nalu = vec![0x7E, 0x01, 0xDE, 0xAD, 0xBE, 0xEF];
        let p7_rpu = build_p7_rpu_nalu();

        for nal_len_size in [2usize, 4usize] {
            let sample = frame_nalus(&[&idr_nalu, &el_nalu, &p7_rpu], nal_len_size);
            let transform = DvProfile7To81Transform::with_nal_length_size(nal_len_size).unwrap();

            let out = transform
                .transform_frame(&make_video_ctx(), sample)
                .expect("transform_frame must succeed");

            let out_nalus = split_nalus(&out, nal_len_size);
            assert_eq!(out_nalus.len(), 2, "EL NALU must be dropped");
            assert_eq!(out_nalus[0], idr_nalu, "IDR slice must be bit-identical");
            assert_eq!(hevc_nal_unit_type(&out_nalus[1]), HEVC_NAL_UNSPEC62);

            let parsed = DoviRpu::parse_unspec62_nalu(&out_nalus[1])
                .expect("converted RPU must parse cleanly");
            assert_eq!(parsed.dovi_profile, 8);
            assert!(parsed.el_type.is_none());
        }
    }

    #[test]
    fn passes_non_dv_and_p81_and_audio_frames_through_untouched() {
        let transform = DvProfile7To81Transform::new();

        // Plain HEVC sample (no UNSPEC62/63)
        let idr_nalu = vec![0x26, 0x01, 0xAA, 0xBB, 0xCC];
        let plain_sample = frame_nalus(&[&idr_nalu], 4);
        assert_eq!(
            transform
                .transform_frame(&make_video_ctx(), plain_sample.clone())
                .unwrap(),
            plain_sample
        );

        // Already Profile 8.1 RPU: untouched
        let p81_rpu = build_p81_rpu_nalu();
        let p81_sample = frame_nalus(&[&idr_nalu, &p81_rpu], 4);
        assert_eq!(
            transform
                .transform_frame(&make_video_ctx(), p81_sample.clone())
                .unwrap(),
            p81_sample
        );

        // Audio frame: untouched
        let audio_ctx = FrameContext {
            track_id: 2,
            track_kind: TrackKind::Audio,
            pts_ms: 0,
            is_keyframe: true,
            segment_index: 0,
        };
        let audio_payload = vec![0x7C, 0x01, 0x7E, 0x01, 0x00, 0x00];
        assert_eq!(
            transform
                .transform_frame(&audio_ctx, audio_payload.clone())
                .unwrap(),
            audio_payload
        );
    }
}
