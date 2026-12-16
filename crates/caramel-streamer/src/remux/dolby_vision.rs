//! Pure-Rust on-the-fly Dolby Vision converter & sanitizer (`CAR-12`, `CAR-87`).
//!
//! Converts Dual-Layer Blu-ray Profile 7 (MEL / FEL) HEVC access units into HDR10
//! cross-compatible Single-Layer Profile 8.1 and sanitizes Dolby Vision metadata on the fly
//! during MKV/MP4 → CMAF fMP4/HLS remuxing — with zero video re-encoding, zero external
//! binaries, and `#![forbid(unsafe_code)]`.
//!
//! # Capabilities
//! - **Profile 7 → 8.1 (`DvTransformMode::Profile7To81`)**: Drops `UNSPEC63` (EL), converts
//!   Profile 7 `UNSPEC62` (RPU) via [`DoviRpu::convert_with_mode`] (`ConversionMode::To81`),
//!   and rewrites `dvcC` → `dvvC` Profile 8.1 (`dv_bl_signal_compatibility_id = 1`).
//! - **L5 Active Area crop fix (`DvSanitizeConfig::fix_l5`)**: Zeros out non-zero Level 5
//!   letterbox offsets via [`DoviRpu::crop`] so bad/stale offsets never produce grey or tinted
//!   black bars on TVs. Enabled automatically during P7 → 8.1 conversion.
//! - **CMv4.0 → CMv2.9 downgrade (`DvSanitizeConfig::downgrade_cmv40_to_cmv29`)**: Strips CMv4.0
//!   extension metadata (L8/L9/L11/L254) via [`DoviRpu::remove_cmv40_extension_metadata`] for
//!   older Dolby Vision TVs that choke on CMv4.0 RPUs.
//! - **Clean HDR10 fallback (`DvTransformMode::StripToHdr10`)**: Strips all HEVC Dolby Vision
//!   RPU (`UNSPEC62`) and EL (`UNSPEC63`) NALUs and omits the `dvcC`/`dvvC` box from fMP4 init
//!   segments so HDR10-only clients receive a clean HDR10 HEVC stream with zero green/purple
//!   screen and zero video transcoding.

use caramel_core::{CaramelError, CaramelResult, TrackKind};
use dolby_vision::rpu::ConversionMode;
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::extension_metadata::blocks::ExtMetadataBlock;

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

/// High-level Dolby Vision transformation mode applied to HEVC frames and `dvcC`/`dvvC` boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DvTransformMode {
    /// Convert Profile 7 → 8.1 (drop EL `UNSPEC63`, rewrite P7 RPU to 8.1, rewrite `dvcC` → `dvvC`),
    /// plus any enabled RPU sanitizers (`fix_l5`, `downgrade_cmv40_to_cmv29`).
    #[default]
    Profile7To81,
    /// Keep the Dolby Vision profile and EL untouched; apply only enabled RPU sanitizers
    /// (`fix_l5`, `downgrade_cmv40_to_cmv29`).
    SanitizeOnly,
    /// Strip Dolby Vision completely for a clean HDR10 fallback: drop all `UNSPEC62` (RPU) and
    /// `UNSPEC63` (EL) NALUs and omit the `dvcC`/`dvvC` box from fMP4 init segments.
    StripToHdr10,
}

/// Configuration for [`DvSanitizeTransform`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DvSanitizeConfig {
    /// Primary Dolby Vision transform mode.
    pub mode: DvTransformMode,
    /// Zero out non-zero Level 5 active area crop offsets (`rpu.crop()`) so bad letterbox
    /// offsets never produce grey or tinted black bars on TVs.
    pub fix_l5: bool,
    /// Strip CMv4.0 extension metadata (L8/L9/L11/L254) to produce a CMv2.9-compatible RPU
    /// for older Dolby Vision TVs.
    pub downgrade_cmv40_to_cmv29: bool,
}

impl Default for DvSanitizeConfig {
    fn default() -> Self {
        Self::p7_to_81()
    }
}

impl DvSanitizeConfig {
    /// Profile 7 → 8.1 conversion with automatic L5 active area crop fix.
    #[must_use]
    pub const fn p7_to_81() -> Self {
        Self {
            mode: DvTransformMode::Profile7To81,
            fix_l5: true,
            downgrade_cmv40_to_cmv29: false,
        }
    }

    /// Profile 7 → 8.1 conversion (when P7), L5 active area crop fix, and CMv4.0 → CMv2.9 downgrade.
    #[must_use]
    pub const fn cmv29() -> Self {
        Self {
            mode: DvTransformMode::Profile7To81,
            fix_l5: true,
            downgrade_cmv40_to_cmv29: true,
        }
    }

    /// Clean HDR10 fallback: strip all Dolby Vision RPU/EL NALUs and omit `dvcC`/`dvvC`.
    #[must_use]
    pub const fn strip_to_hdr10() -> Self {
        Self {
            mode: DvTransformMode::StripToHdr10,
            fix_l5: false,
            downgrade_cmv40_to_cmv29: false,
        }
    }

    /// Only zero out non-zero L5 active area offsets without changing Dolby Vision profile.
    #[must_use]
    pub const fn fix_l5_only() -> Self {
        Self {
            mode: DvTransformMode::SanitizeOnly,
            fix_l5: true,
            downgrade_cmv40_to_cmv29: false,
        }
    }
}

/// On-the-fly Dolby Vision converter & sanitizer [`FrameTransform`] (`CAR-12`, `CAR-87`).
///
/// Safe to share across threads (`Send + Sync`) and zero-allocation on non-DV frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DvSanitizeTransform {
    nal_length_size: usize,
    config: DvSanitizeConfig,
}

impl Default for DvSanitizeTransform {
    fn default() -> Self {
        Self {
            nal_length_size: DEFAULT_NAL_LENGTH_SIZE,
            config: DvSanitizeConfig::default(),
        }
    }
}

impl DvSanitizeTransform {
    /// Creates a new sanitizer using the standard 4-byte HEVC NAL length prefix.
    #[must_use]
    pub const fn new(config: DvSanitizeConfig) -> Self {
        Self {
            nal_length_size: DEFAULT_NAL_LENGTH_SIZE,
            config,
        }
    }

    /// Creates a new sanitizer with an explicit HEVC NAL length prefix size (`1`, `2`, or `4`).
    ///
    /// # Errors
    /// Returns [`CaramelError::Validation`] if `nal_length_size` is not `1`, `2`, or `4`.
    pub fn with_nal_length_size(
        nal_length_size: usize,
        config: DvSanitizeConfig,
    ) -> CaramelResult<Self> {
        if !matches!(nal_length_size, 1 | 2 | 4) {
            return Err(CaramelError::Validation(format!(
                "invalid HEVC NAL length prefix size {nal_length_size}: expected 1, 2, or 4"
            )));
        }
        Ok(Self {
            nal_length_size,
            config,
        })
    }

    /// Creates a sanitizer configured with the `lengthSizeMinusOne` value parsed from an
    /// `HEVCDecoderConfigurationRecord` (`hvcC`), falling back to 4 bytes if absent or malformed.
    #[must_use]
    pub fn from_hvcc(hvcc: &[u8], config: DvSanitizeConfig) -> Self {
        let nal_length_size = parse_hvcc_nal_length_size(hvcc).unwrap_or(DEFAULT_NAL_LENGTH_SIZE);
        Self {
            nal_length_size,
            config,
        }
    }

    /// Returns the configured HEVC NAL length prefix size in bytes (`1`, `2`, or `4`).
    #[must_use]
    pub const fn nal_length_size(&self) -> usize {
        self.nal_length_size
    }

    /// Returns the active [`DvSanitizeConfig`].
    #[must_use]
    pub const fn config(&self) -> DvSanitizeConfig {
        self.config
    }
}

/// On-the-fly Dolby Vision Profile 7 → 8.1 [`FrameTransform`] (with automatic L5 crop fix).
///
/// Convenience wrapper around [`DvSanitizeTransform`] using [`DvSanitizeConfig::p7_to_81`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DvProfile7To81Transform {
    inner: DvSanitizeTransform,
}

impl Default for DvProfile7To81Transform {
    fn default() -> Self {
        Self {
            inner: DvSanitizeTransform::new(DvSanitizeConfig::p7_to_81()),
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
        Ok(Self {
            inner: DvSanitizeTransform::with_nal_length_size(
                nal_length_size,
                DvSanitizeConfig::p7_to_81(),
            )?,
        })
    }

    /// Creates a transform configured with the `lengthSizeMinusOne` value parsed from an
    /// `HEVCDecoderConfigurationRecord` (`hvcC`), falling back to 4 bytes if absent or malformed.
    #[must_use]
    pub fn from_hvcc(hvcc: &[u8]) -> Self {
        Self {
            inner: DvSanitizeTransform::from_hvcc(hvcc, DvSanitizeConfig::p7_to_81()),
        }
    }

    /// Returns the configured HEVC NAL length prefix size in bytes (`1`, `2`, or `4`).
    #[must_use]
    pub const fn nal_length_size(&self) -> usize {
        self.inner.nal_length_size()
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

impl FrameTransform for DvSanitizeTransform {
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

        let mut out = Vec::with_capacity(payload.len());
        let mut pos = 0usize;

        while pos < payload.len() {
            let nal_len = read_nal_length(&payload[pos..], self.nal_length_size);
            let nal_start = pos + self.nal_length_size;
            let nal_end = nal_start + nal_len;
            let nalu = &payload[nal_start..nal_end];
            let nal_type = hevc_nal_unit_type(nalu);

            match nal_type {
                HEVC_NAL_UNSPEC63 => match self.config.mode {
                    DvTransformMode::Profile7To81 | DvTransformMode::StripToHdr10 => {
                        // Drop Dolby Vision Enhancement Layer (EL) NALU.
                    }
                    DvTransformMode::SanitizeOnly => {
                        out.extend_from_slice(&payload[pos..nal_end]);
                    }
                },
                HEVC_NAL_UNSPEC62 => match self.config.mode {
                    DvTransformMode::StripToHdr10 => {
                        // Drop Dolby Vision RPU NALU for clean HDR10 fallback.
                    }
                    DvTransformMode::Profile7To81 | DvTransformMode::SanitizeOnly => {
                        match sanitize_rpu_nalu(nalu, self.config)? {
                            Some(new_nalu) => {
                                write_nal_length(&mut out, new_nalu.len(), self.nal_length_size)?;
                                out.extend_from_slice(&new_nalu);
                            }
                            None => {
                                out.extend_from_slice(&payload[pos..nal_end]);
                            }
                        }
                    }
                },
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

        let is_framed_dv = config.len() >= 8 + MIN_DV_CONFIG_RECORD_LEN
            && (&config[4..8] == b"dvcC" || &config[4..8] == b"dvvC");
        let is_raw_dv = !is_framed_dv && is_raw_dv_config_record(&config);

        match self.config.mode {
            DvTransformMode::StripToHdr10 => {
                if is_framed_dv || is_raw_dv {
                    // Returning an empty buffer causes fMP4 `write_stsd_box` to omit `dvcC`/`dvvC`
                    // and HLS `output_dolby_vision_signal` to omit `SUPPLEMENTAL-CODECS`.
                    return Ok(Vec::new());
                }
            }
            DvTransformMode::Profile7To81 => {
                if is_framed_dv {
                    if rewrite_dv_config_record_in_place(&mut config[8..]) {
                        // Per Dolby Vision ISOBMFF spec, Profile 8+ uses `dvvC`.
                        config[4..8].copy_from_slice(b"dvvC");
                    }
                    return Ok(config);
                }
                if is_raw_dv {
                    rewrite_dv_config_record_in_place(&mut config);
                }
            }
            DvTransformMode::SanitizeOnly => {}
        }

        // All other configs (`hvcC`, `avcC`, etc.) pass through untouched.
        Ok(config)
    }
}

impl FrameTransform for DvProfile7To81Transform {
    fn transform_frame(&self, ctx: &FrameContext, payload: Vec<u8>) -> CaramelResult<Vec<u8>> {
        self.inner.transform_frame(ctx, payload)
    }

    fn transform_codec_config(
        &self,
        track_kind: TrackKind,
        config: Vec<u8>,
    ) -> CaramelResult<Vec<u8>> {
        self.inner.transform_codec_config(track_kind, config)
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

fn has_nonzero_l5(rpu: &DoviRpu) -> bool {
    rpu.vdr_dm_data.as_ref().is_some_and(|dm| {
        dm.level_blocks_iter(5).any(|block| {
            matches!(
                block,
                ExtMetadataBlock::Level5(l5) if l5.get_offsets() != (0, 0, 0, 0)
            )
        })
    })
}

fn has_cmv40(rpu: &DoviRpu) -> bool {
    rpu.vdr_dm_data
        .as_ref()
        .is_some_and(|dm| dm.cmv40_metadata.is_some())
}

/// Largest Dolby Vision RPU NALU the sanitizer reads. Real ones stay under 1 KiB; the
/// container readers accept frames of several megabytes.
const MAX_RPU_NALU_BYTES: usize = 64 * 1024;

/// Largest `num_pivots_minus2` of a reshaping curve: a curve has at most 9 pivots (8 pieces).
const MAX_RPU_NUM_PIVOTS_MINUS2: u64 = 7;

/// What [`check_rpu_pivot_counts`] found before the `dolby_vision` crate parses an RPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RpuPivotCheck {
    /// Not an RPU the crate reads a mapping from (wrong start bytes, prefix or type, or
    /// `use_prev_vdr_rpu_flag`): it rejects or handles it without the pivot allocation.
    NoMapping,
    /// The three curves were read and each declares a count the format allows.
    Counts([u64; 3]),
    /// Anything else: a count over the maximum, a field coded on more bits than any real
    /// RPU uses, or data that ends before the counts.
    Refused,
}

/// Why [`RpuBits`] stopped: both are a refusal for the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RpuBitsError {
    EndOfData,
    /// An Exp-Golomb code with more than 32 leading zero bits. No RPU field is that large,
    /// and past such a code this reader and the crate's would no longer agree on positions.
    OversizedCode,
}

/// MSB-first bit reader over an RPU payload, for [`check_rpu_pivot_counts`] only.
struct RpuBits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl RpuBits<'_> {
    fn bit(&mut self) -> Result<bool, RpuBitsError> {
        let byte = *self.data.get(self.pos / 8).ok_or(RpuBitsError::EndOfData)?;
        let bit = (byte >> (7 - self.pos % 8)) & 1 == 1;
        self.pos += 1;
        Ok(bit)
    }

    fn bits(&mut self, count: u32) -> Result<u64, RpuBitsError> {
        let mut value = 0u64;
        for _ in 0..count {
            value = (value << 1) | u64::from(self.bit()?);
        }
        Ok(value)
    }

    fn skip(&mut self, count: u64) -> Result<(), RpuBitsError> {
        let total_bits = (self.data.len() as u64).saturating_mul(8);
        let end = (self.pos as u64)
            .checked_add(count)
            .filter(|end| *end <= total_bits)
            .ok_or(RpuBitsError::EndOfData)?;
        self.pos = usize::try_from(end).map_err(|_| RpuBitsError::EndOfData)?;
        Ok(())
    }

    /// Unsigned Exp-Golomb, at most 32 leading zero bits (values below 2^33).
    fn ue(&mut self) -> Result<u64, RpuBitsError> {
        let mut zeros = 0u32;
        while !self.bit()? {
            zeros += 1;
            if zeros > 32 {
                return Err(RpuBitsError::OversizedCode);
            }
        }
        Ok((1u64 << zeros) - 1 + self.bits(zeros)?)
    }
}

/// Reads `num_pivots_minus2` of the three reshaping curves of an `UNSPEC62` RPU NALU, field
/// by field the way `dolby_vision` 3.4.0 does (`RpuDataHeader::parse`, then the start of
/// `RpuDataMapping::parse`), and refuses everything that is not plainly a well-formed start
/// of RPU: the crate allocates its pivot table from the count it reads there.
fn check_rpu_pivot_counts(nalu: &[u8]) -> RpuPivotCheck {
    let Ok(trimmed) = DoviRpu::validated_trimmed_data(nalu) else {
        return RpuPivotCheck::NoMapping;
    };
    let payload = dolby_vision::utils::clear_start_code_emulation_prevention_3_byte(trimmed);
    let mut r = RpuBits {
        data: &payload,
        pos: 0,
    };
    let bl_bit_depth = match rpu_seek_first_pivot_count(&mut r) {
        Ok(Some(depth)) => depth,
        Ok(None) => return RpuPivotCheck::NoMapping,
        Err(_) => return RpuPivotCheck::Refused,
    };

    let mut counts = [0u64; 3];
    for count in &mut counts {
        let read = r.ue().ok().filter(|c| *c <= MAX_RPU_NUM_PIVOTS_MINUS2);
        let Some(value) = read else {
            return RpuPivotCheck::Refused;
        };
        *count = value;
        if r.skip((value + 2).saturating_mul(bl_bit_depth)).is_err() {
            return RpuPivotCheck::Refused;
        }
    }
    RpuPivotCheck::Counts(counts)
}

/// Moves `r` from the start of an RPU payload (prefix byte included) to the first curve's
/// `num_pivots_minus2`, and returns the base layer bit depth (the width of each pivot).
/// `Ok(None)`: the crate reads no mapping from this payload (see [`RpuPivotCheck::NoMapping`]).
fn rpu_seek_first_pivot_count(r: &mut RpuBits) -> Result<Option<u64>, RpuBitsError> {
    // rpu_nal_prefix, then rpu_data_header(): the crate stops at once on other values.
    if r.bits(8)? != 25 || r.bits(6)? != 2 {
        return Ok(None);
    }
    let rpu_format = r.bits(11)?;
    r.skip(8)?; // vdr_rpu_profile, vdr_rpu_level
    let mut bl_bit_depth = 8u64;
    if r.bit()? {
        // vdr_seq_info_present_flag
        r.skip(1)?; // chroma_resampling_explicit_filter_flag
        if r.bits(2)? == 0 {
            r.ue()?; // coefficient_log2_denom
        }
        r.skip(3)?; // vdr_rpu_normalized_idc, bl_video_full_range_flag
        if rpu_format & 0x700 == 0 {
            bl_bit_depth = r.ue()? + 8;
            r.ue()?; // el_bit_depth_minus8 (and ext_mapping_idc)
            r.ue()?; // vdr_bit_depth_minus8
            r.skip(6)?; // resampling flags, reserved bits, disable_residual_flag
        }
    }
    r.skip(1)?; // vdr_dm_metadata_present_flag
    if r.bit()? {
        // use_prev_vdr_rpu_flag: no mapping in this RPU.
        return Ok(None);
    }
    // rpu_data_mapping(): vdr_rpu_id, mapping_color_space, mapping_chroma_format_idc.
    r.ue()?;
    r.ue()?;
    r.ue()?;
    Ok(Some(bl_bit_depth))
}

/// Parses an HEVC `UNSPEC62` NALU and applies the requested [`DvSanitizeConfig`] transformations
/// (Profile 7 → 8.1 conversion, L5 offset zeroing, CMv4.0 → CMv2.9 downgrade).
///
/// Returns `Ok(Some(rewritten_nalu))` when the RPU was modified, or `Ok(None)` when the RPU
/// already satisfies the config and can be copied bit-for-bit untouched.
fn sanitize_rpu_nalu(nalu: &[u8], config: DvSanitizeConfig) -> CaramelResult<Option<Vec<u8>>> {
    // A real RPU is a few hundred bytes. The parser keeps trailing padding and the writer
    // escapes it byte by byte, so the time to rewrite one grows with the square of its size.
    if nalu.len() > MAX_RPU_NALU_BYTES {
        return Err(CaramelError::Validation(format!(
            "Dolby Vision RPU of {} bytes, at most {MAX_RPU_NALU_BYTES} allowed",
            nalu.len()
        )));
    }

    // Read the pivot counts ourselves before the parser does: a few bytes must not be able to
    // ask it for gigabytes. `vendor/dolby_vision` carries the same bound; this one stays so
    // that a future return to the upstream crate cannot silently drop it.
    if check_rpu_pivot_counts(nalu) == RpuPivotCheck::Refused {
        return Err(CaramelError::Validation(
            "Dolby Vision RPU is malformed or declares more pivots than the format allows"
                .to_owned(),
        ));
    }

    // Last line of defence: the parser and its bit reader still have arithmetic that can
    // panic on damaged data. One bad RPU must end this stream, not take a worker down.
    std::panic::catch_unwind(|| rewrite_checked_rpu_nalu(nalu, config)).unwrap_or_else(|_| {
        Err(CaramelError::Validation(
            "Dolby Vision RPU is malformed: its parser gave up".to_owned(),
        ))
    })
}

/// Parses an `UNSPEC62` RPU NALU behind the same guards as [`sanitize_rpu_nalu`]: size bound,
/// our own pivot-count check before the crate allocates, and `catch_unwind` around the
/// parser. `None` for any RPU that fails one of them, so a caller can fall back to dropping it.
pub(crate) fn parse_rpu_nalu_checked(nalu: &[u8]) -> Option<DoviRpu> {
    if nalu.len() > MAX_RPU_NALU_BYTES || check_rpu_pivot_counts(nalu) == RpuPivotCheck::Refused {
        return None;
    }
    std::panic::catch_unwind(|| DoviRpu::parse_unspec62_nalu(nalu).ok())
        .ok()
        .flatten()
}

/// The parsing and rewriting half of [`sanitize_rpu_nalu`], after its checks.
fn rewrite_checked_rpu_nalu(
    nalu: &[u8],
    config: DvSanitizeConfig,
) -> CaramelResult<Option<Vec<u8>>> {
    let mut rpu = DoviRpu::parse_unspec62_nalu(nalu).map_err(|err| {
        CaramelError::Validation(format!("failed to parse Dolby Vision RPU: {err}"))
    })?;

    let mut changed = false;

    if config.mode == DvTransformMode::Profile7To81 && rpu.dovi_profile == 7 {
        rpu.convert_with_mode(ConversionMode::To81).map_err(|err| {
            CaramelError::Validation(format!(
                "failed to convert Dolby Vision RPU Profile 7 -> 8.1: {err}"
            ))
        })?;
        changed = true;
    }

    if config.fix_l5 && has_nonzero_l5(&rpu) {
        rpu.crop().map_err(|err| {
            CaramelError::Validation(format!(
                "failed to zero Dolby Vision L5 active area offsets: {err}"
            ))
        })?;
        changed = true;
    }

    if config.downgrade_cmv40_to_cmv29 && has_cmv40(&rpu) {
        rpu.remove_cmv40_extension_metadata().map_err(|err| {
            CaramelError::Validation(format!(
                "failed to downgrade Dolby Vision RPU CMv4.0 -> CMv2.9: {err}"
            ))
        })?;
        changed = true;
    }

    if !changed {
        return Ok(None);
    }

    let converted = rpu.write_hevc_unspec62_nalu().map_err(|err| {
        CaramelError::Validation(format!(
            "failed to serialize sanitized Dolby Vision RPU: {err}"
        ))
    })?;

    Ok(Some(converted))
}

/// HEVC NAL unit type `38` (`FD_NUT`): filler data, which every decoder discards.
const HEVC_NAL_FD_NUT: u8 = 38;

/// What [`convert_p7_sample_same_size`] did to one video sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSizeOutcome {
    /// No Dolby Vision NAL unit, or not length-prefixed HEVC: the sample is left as it is.
    NoDolbyVision,
    /// The enhancement layer was dropped and the RPU rewritten to Profile 8.1, at the same size.
    Converted,
    /// The sample carries Dolby Vision data that could not be converted at the same size (a
    /// damaged RPU, two RPUs, a converted RPU larger than the old RPU and layer together, too
    /// little room for a filler NAL unit, no slice): the sample is left as it is. The caller
    /// may then drop its Dolby Vision data with [`strip_dv_sample_same_size`].
    Kept,
}

/// Converts one length-prefixed HEVC sample from Dolby Vision Profile 7 to Profile 8.1 in place,
/// keeping its exact size (`CAR-36`, Direct Play).
///
/// A file served byte for byte (HTTP ranges, seeking) cannot grow or shrink, so the sample keeps
/// its length: the enhancement layer (`UNSPEC63`) is dropped, the RPU (`UNSPEC62`) is rewritten
/// as in the HLS remux ([`DvSanitizeConfig::p7_to_81`]), and the bytes freed are given to one
/// filler data NAL unit (`FD_NUT`, type 38) placed just before the RPU, so the RPU stays the
/// last Dolby Vision unit of the access unit. A filler unit may not come before the first slice
/// of its access unit: when the RPU comes before the slices, the RPU keeps its place and the
/// filler goes last. A Profile 7 sample always carries enhancement layer units, which leaves
/// room for the filler; when it does not, the sample is kept.
#[must_use]
pub fn convert_p7_sample_same_size(sample: &mut [u8], nal_length_size: usize) -> SameSizeOutcome {
    if !matches!(nal_length_size, 1 | 2 | 4) || sample.len() < nal_length_size + 2 {
        return SameSizeOutcome::NoDolbyVision;
    }
    if scan_for_dv_nalus(sample, nal_length_size) != Some(true) {
        return SameSizeOutcome::NoDolbyVision;
    }
    match rebuild_same_size(sample, nal_length_size, true) {
        Some(out) => {
            sample.copy_from_slice(&out);
            SameSizeOutcome::Converted
        }
        None => SameSizeOutcome::Kept,
    }
}

/// Drops every Dolby Vision unit (RPU and enhancement layer) of one length-prefixed HEVC sample
/// in place, at the same size: the freed bytes go to one filler NAL unit after the last unit.
/// What is left is the HDR10 base layer, which a Profile 8.1 stream may carry without an RPU.
///
/// For the samples [`convert_p7_sample_same_size`] keeps: a frame served under a Profile 8.1
/// header must not carry Profile 7 data. Returns `false`, the sample untouched, when it has no
/// Dolby Vision unit, no slice, or too few Dolby Vision bytes for a filler unit.
#[must_use]
pub fn strip_dv_sample_same_size(sample: &mut [u8], nal_length_size: usize) -> bool {
    if !matches!(nal_length_size, 1 | 2 | 4) || sample.len() < nal_length_size + 2 {
        return false;
    }
    if scan_for_dv_nalus(sample, nal_length_size) != Some(true) {
        return false;
    }
    match rebuild_same_size(sample, nal_length_size, false) {
        Some(out) => {
            sample.copy_from_slice(&out);
            true
        }
        None => false,
    }
}

/// The sample rebuilt at its size without the enhancement layer: the RPU converted to Profile
/// 8.1 when `keep_rpu`, else dropped too, and the freed bytes in one filler unit. `None` when
/// that cannot be done. The framing must have been checked by [`scan_for_dv_nalus`].
fn rebuild_same_size(sample: &[u8], nal_length_size: usize, keep_rpu: bool) -> Option<Vec<u8>> {
    // The framing was checked by the scan: every length below stays inside the sample.
    let mut before_rpu = Vec::with_capacity(sample.len());
    let mut after_rpu = Vec::new();
    let mut rpu: Option<&[u8]> = None;
    let mut rpu_before_slices = false;
    let mut temporal_id_plus1: Option<u8> = None;
    let mut pos = 0usize;
    while pos < sample.len() {
        let nal_start = pos + nal_length_size;
        let nal_end = nal_start + read_nal_length(&sample[pos..], nal_length_size);
        let nalu = &sample[nal_start..nal_end];
        let nal_type = hevc_nal_unit_type(nalu);
        // A filler unit takes the temporal id of its access unit: that of its first slice.
        if nal_type < 32 && temporal_id_plus1.is_none() {
            temporal_id_plus1 = Some(nalu[1] & 0x07);
        }
        match nal_type {
            HEVC_NAL_UNSPEC63 => {}
            HEVC_NAL_UNSPEC62 if !keep_rpu => {}
            HEVC_NAL_UNSPEC62 if rpu.is_none() => {
                rpu = Some(nalu);
                rpu_before_slices = temporal_id_plus1.is_none();
            }
            // Two RPUs in one access unit: not a stream this conversion knows.
            HEVC_NAL_UNSPEC62 => return None,
            _ if rpu.is_none() => before_rpu.extend_from_slice(&sample[pos..nal_end]),
            _ => after_rpu.extend_from_slice(&sample[pos..nal_end]),
        }
        pos = nal_end;
    }
    // No slice: a filler unit has no place in this access unit.
    let temporal_id_plus1 = temporal_id_plus1?;

    let new_rpu = match rpu {
        None => None,
        Some(old) => match sanitize_rpu_nalu(old, DvSanitizeConfig::p7_to_81()) {
            Ok(Some(converted)) => Some(converted),
            Ok(None) => Some(old.to_vec()),
            Err(_) => return None,
        },
    };
    let rpu_bytes = new_rpu.as_ref().map_or(0, |r| nal_length_size + r.len());
    let used = before_rpu.len() + after_rpu.len() + rpu_bytes;
    let slack = sample.len().checked_sub(used)?;
    // The smallest filler unit: its length, its 2-byte header and the stop byte.
    if slack != 0 && slack < nal_length_size + 3 {
        return None;
    }

    let mut filler = Vec::with_capacity(slack);
    if slack > 0 {
        let filler_len = slack - nal_length_size;
        write_nal_length(&mut filler, filler_len, nal_length_size).ok()?;
        filler.push(HEVC_NAL_FD_NUT << 1);
        filler.push(if temporal_id_plus1 == 0 {
            1
        } else {
            temporal_id_plus1
        });
        filler.resize(filler.len() + filler_len - 3, 0xFF);
        filler.push(0x80);
    }
    let mut rpu_unit = Vec::new();
    if let Some(rpu) = new_rpu {
        write_nal_length(&mut rpu_unit, rpu.len(), nal_length_size).ok()?;
        rpu_unit.extend_from_slice(&rpu);
    }

    let mut out = before_rpu;
    if rpu_before_slices {
        // The filler may not come before the first slice: the RPU keeps its place, the
        // filler goes last.
        out.extend_from_slice(&rpu_unit);
        out.extend_from_slice(&after_rpu);
        out.extend_from_slice(&filler);
    } else {
        // With no RPU, everything is in `before_rpu` and the filler ends the sample.
        out.extend_from_slice(&filler);
        out.extend_from_slice(&rpu_unit);
        out.extend_from_slice(&after_rpu);
    }
    (out.len() == sample.len()).then_some(out)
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

    #[test]
    fn reads_the_same_pivot_counts_as_the_dolby_vision_crate() {
        for nalu in [build_p7_rpu_nalu(), build_p81_rpu_nalu()] {
            let rpu = DoviRpu::parse_unspec62_nalu(&nalu).unwrap();
            let mapping = rpu.rpu_data_mapping.as_ref().unwrap();
            let expected: Vec<u64> = mapping
                .curves
                .iter()
                .map(|curve| curve.num_pivots_minus2)
                .collect();
            let RpuPivotCheck::Counts(counts) = check_rpu_pivot_counts(&nalu) else {
                panic!(
                    "a valid RPU must be read: {:?}",
                    check_rpu_pivot_counts(&nalu)
                );
            };
            assert_eq!(counts.to_vec(), expected);
        }
        // Not an RPU at all: left to the crate, which rejects it without allocating.
        assert_eq!(check_rpu_pivot_counts(&[0u8; 32]), RpuPivotCheck::NoMapping);
    }

    /// The payload of the valid profile 8.1 RPU (emulation bytes removed) and the bit position
    /// of its first pivot count.
    fn p81_payload_and_first_count_position() -> (Vec<u8>, usize) {
        let valid = build_p81_rpu_nalu();
        let trimmed = DoviRpu::validated_trimmed_data(&valid).unwrap();
        let payload = dolby_vision::utils::clear_start_code_emulation_prevention_3_byte(trimmed);
        let mut r = RpuBits {
            data: &payload,
            pos: 0,
        };
        rpu_seek_first_pivot_count(&mut r).unwrap().unwrap();
        let pos = r.pos;
        (payload, pos)
    }

    /// `payload` with the Exp-Golomb code starting at bit `at` replaced by `code`, as a NALU.
    fn nalu_with_code_replaced(payload: &[u8], at: usize, code: &[bool]) -> Vec<u8> {
        let bit = |i: usize| (payload[i / 8] >> (7 - i % 8)) & 1 == 1;
        // Length of the code being replaced: leading zeros, the one, as many suffix bits.
        let zeros = (at..).take_while(|i| !bit(*i)).count();
        let old_len = 2 * zeros + 1;
        let mut bits: Vec<bool> = (0..at).map(bit).collect();
        bits.extend_from_slice(code);
        bits.extend((at + old_len..payload.len() * 8).map(bit));
        let mut out = vec![0u8; bits.len().div_ceil(8)];
        for (i, _) in bits.iter().enumerate().filter(|(_, set)| **set) {
            out[i / 8] |= 1 << (7 - i % 8);
        }
        dolby_vision::utils::add_start_code_emulation_prevention_3_byte(&mut out);
        let mut nalu = vec![0x7C, 0x01];
        nalu.extend_from_slice(&out);
        nalu
    }

    /// Exp-Golomb code of `value`.
    fn ue_code(value: u128) -> Vec<bool> {
        let v = value + 1;
        let len = 128 - v.leading_zeros() as usize;
        let mut code = vec![false; len - 1];
        code.extend((0..len).rev().map(|i| (v >> i) & 1 == 1));
        code
    }

    fn assert_refused(nalu: &[u8]) {
        assert_eq!(check_rpu_pivot_counts(nalu), RpuPivotCheck::Refused);
        let err = sanitize_rpu_nalu(
            nalu,
            DvSanitizeConfig {
                mode: DvTransformMode::Profile7To81,
                ..DvSanitizeConfig::default()
            },
        )
        .expect_err("the hostile RPU must be refused before the crate parses it");
        assert!(matches!(err, CaramelError::Validation(_)), "{err}");
    }

    #[test]
    fn refuses_an_rpu_whose_pivot_count_asks_for_gigabytes() {
        let (payload, count_at) = p81_payload_and_first_count_position();
        // Just over the maximum, then counts that would make the crate allocate gigabytes.
        for count in [8u128, (1 << 28) - 1, (1 << 31) - 1, (1 << 40) - 1] {
            assert_refused(&nalu_with_code_replaced(
                &payload,
                count_at,
                &ue_code(count),
            ));
        }
    }

    #[test]
    fn refuses_an_rpu_that_hides_its_pivot_count_behind_an_oversized_field() {
        // The crate accepts Exp-Golomb codes of up to 64 leading zeros and only validates the
        // low byte of some fields: a field coded that long, which shifts every position after
        // it, must not get a huge count past the check.
        let (payload, count_at) = p81_payload_and_first_count_position();
        let with_huge_count = {
            let nalu = nalu_with_code_replaced(&payload, count_at, &ue_code((1 << 28) - 1));
            let trimmed = DoviRpu::validated_trimmed_data(&nalu).unwrap();
            dolby_vision::utils::clear_start_code_emulation_prevention_3_byte(trimmed)
        };

        // The `ue` fields before the count, in order: positions found by reading them again.
        let mut r = RpuBits {
            data: &with_huge_count,
            pos: 8 + 6 + 11 + 8,
        };
        assert!(r.bit().unwrap(), "fixture has vdr_seq_info");
        r.skip(1).unwrap();
        assert_eq!(
            r.bits(2).unwrap(),
            0,
            "fixture codes coefficient_log2_denom"
        );
        let mut field_positions = vec![r.pos]; // coefficient_log2_denom
        r.ue().unwrap();
        r.skip(3).unwrap();
        for _ in 0..3 {
            field_positions.push(r.pos); // bl, el, vdr bit depths
            r.ue().unwrap();
        }
        r.skip(6 + 1 + 1).unwrap();
        for _ in 0..3 {
            field_positions.push(r.pos); // vdr_rpu_id, color space, chroma format
            r.ue().unwrap();
        }
        assert_eq!(r.pos, count_at);

        for at in field_positions {
            // 2^33 + 2 + 2^25: 33 leading zeros, low byte 2 (what the crate checks on
            // el_bit_depth_minus8).
            let long_code = ue_code((1 << 33) + 2 + (1 << 25));
            assert_refused(&nalu_with_code_replaced(&with_huge_count, at, &long_code));
        }
    }

    #[test]
    fn refuses_an_rpu_cut_before_its_pivot_counts() {
        let (payload, count_at) = p81_payload_and_first_count_position();
        let mut nalu = vec![0x7C, 0x01];
        nalu.extend_from_slice(&payload[..count_at / 8]);
        // Long enough for the crate's own length check, all zero bits after the cut.
        nalu.resize(nalu.len().max(30), 0);
        assert_eq!(check_rpu_pivot_counts(&nalu), RpuPivotCheck::Refused);
    }

    /// Every field of a valid RPU, one at a time, replaced by a count no file can back with
    /// data: the parser has to answer (accept or refuse) without reserving memory for it.
    /// A parser that trusts one of them ends the whole test process, not just this test.
    #[test]
    fn no_count_read_from_an_rpu_makes_the_parser_reserve_memory_for_it() {
        let valid = build_p81_rpu_nalu();
        let trimmed = DoviRpu::validated_trimmed_data(&valid).unwrap();
        let payload = dolby_vision::utils::clear_start_code_emulation_prevention_3_byte(trimmed);
        for huge in [1u128 << 24, 1 << 40] {
            let code = ue_code(huge);
            for at in 0..payload.len() * 8 - 48 {
                let mut nalu = nalu_with_code_replaced(&payload, at, &code);
                // The tail the parser checks before it reads anything else.
                nalu.extend_from_slice(&[1, 1, 1, 1, 0x80]);
                let _ = DoviRpu::parse_unspec62_nalu(&nalu);
            }
        }
    }

    #[test]
    fn an_rpu_padded_far_past_its_real_size_is_refused() {
        let config = DvSanitizeConfig::default();
        let mut nalu = build_p7_rpu_nalu();
        assert!(sanitize_rpu_nalu(&nalu, config).unwrap().is_some());

        nalu.resize(MAX_RPU_NALU_BYTES, 0);
        assert!(sanitize_rpu_nalu(&nalu, config).unwrap().is_some());
        nalu.push(0);
        assert!(sanitize_rpu_nalu(&nalu, config).is_err());
    }

    #[test]
    fn a_curve_whose_pieces_change_method_is_refused() {
        // Profile 8.4 has an 8-piece luma curve: flip the method of each piece in turn.
        let valid = DoviRpu::profile84_config(&GenerateConfig::default())
            .unwrap()
            .write_hevc_unspec62_nalu()
            .unwrap();
        let body = rpu_body_bits(&valid);
        let mut refused = 0;
        for at in 8..body.len() {
            // `mapping_idc` 0 is the single bit `1`; 1 is the code `010`.
            if !body[at] {
                continue;
            }
            let mut damaged = body[..at].to_vec();
            damaged.extend_from_slice(&[false, true, false]);
            damaged.extend_from_slice(&body[at + 1..]);
            match DoviRpu::parse_unspec62_nalu(&sealed_rpu_nalu(&damaged)) {
                // The writer may refuse it; what it must not do is index past a curve.
                Ok(rpu) => drop(rpu.write_hevc_unspec62_nalu()),
                Err(err) if err.to_string().contains("mapping_idc changes") => refused += 1,
                Err(_) => {}
            }
        }
        assert!(refused > 0, "no mutant reached the mixed-method check");
    }

    /// CRC-32/MPEG-2, the checksum that closes an RPU.
    fn rpu_crc32(data: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for byte in data {
            crc ^= u32::from(*byte) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 == 0 {
                    crc << 1
                } else {
                    (crc << 1) ^ 0x04C1_1DB7
                };
            }
        }
        crc
    }

    /// The bits of a valid RPU before its checksum (prefix byte included).
    fn rpu_body_bits(nalu: &[u8]) -> Vec<bool> {
        let trimmed = DoviRpu::validated_trimmed_data(nalu).unwrap();
        let payload = dolby_vision::utils::clear_start_code_emulation_prevention_3_byte(trimmed);
        let body = &payload[..payload.len() - 5];
        (0..body.len() * 8)
            .map(|i| (body[i / 8] >> (7 - i % 8)) & 1 == 1)
            .collect()
    }

    /// `body` as an RPU NALU with a correct checksum, so that damage is not stopped there.
    fn sealed_rpu_nalu(body: &[bool]) -> Vec<u8> {
        let mut out = vec![0u8; body.len().div_ceil(8)];
        for (i, _) in body.iter().enumerate().filter(|(_, set)| **set) {
            out[i / 8] |= 1 << (7 - i % 8);
        }
        let crc = rpu_crc32(&out[1..]);
        out.extend_from_slice(&crc.to_be_bytes());
        out.push(0x80);
        dolby_vision::utils::add_start_code_emulation_prevention_3_byte(&mut out);
        let mut nalu = vec![0x7C, 0x01];
        nalu.extend_from_slice(&out);
        nalu
    }

    #[test]
    fn a_sealed_copy_of_a_valid_rpu_is_still_valid() {
        for valid in [build_p7_rpu_nalu(), build_p81_rpu_nalu()] {
            assert_eq!(sealed_rpu_nalu(&rpu_body_bits(&valid)), valid);
        }
    }

    /// Every field of a valid RPU, one at a time, replaced by a value far over anything the
    /// format holds, with a correct checksum. Whatever the parser accepts, it must be able
    /// to write back: a value it keeps but cannot write costs memory at the writing step.
    #[test]
    fn whatever_the_parser_accepts_can_be_written_back() {
        for valid in [build_p7_rpu_nalu(), build_p81_rpu_nalu()] {
            let body = rpu_body_bits(&valid);
            for huge in [1u128 << 33, 1 << 40, u128::from(u64::MAX)] {
                let code = ue_code(huge);
                for at in 8..body.len() {
                    let zeros = body[at..].iter().take_while(|set| !**set).count();
                    let old_len = (2 * zeros + 1).min(body.len() - at);
                    let mut damaged = body[..at].to_vec();
                    damaged.extend_from_slice(&code);
                    damaged.extend_from_slice(&body[at + old_len..]);
                    let nalu = sealed_rpu_nalu(&damaged);
                    if let Ok(rpu) = DoviRpu::parse_unspec62_nalu(&nalu) {
                        let written = rpu
                            .write_hevc_unspec62_nalu()
                            .unwrap_or_else(|err| panic!("bit {at}, value {huge}: {err}"));
                        assert!(written.len() < 4096, "bit {at}: {} bytes", written.len());
                    }
                }
            }
        }
    }

    /// Damaged copies of valid RPUs through the whole sanitizer: runs of flipped bits at
    /// every position, then random damage. What cannot be read is refused, never a panic.
    #[test]
    fn a_damaged_rpu_is_refused_without_a_panic() {
        let config = DvSanitizeConfig {
            mode: DvTransformMode::Profile7To81,
            fix_l5: true,
            downgrade_cmv40_to_cmv29: true,
        };
        let flip = |nalu: &mut [u8], bit: usize| nalu[bit / 8] ^= 1 << (7 - bit % 8);
        for valid in [build_p7_rpu_nalu(), build_p81_rpu_nalu()] {
            let bits = valid.len() * 8;
            for width in [1usize, 2, 8] {
                for at in 16..bits - width {
                    let mut nalu = valid.clone();
                    (at..at + width).for_each(|bit| flip(&mut nalu, bit));
                    let _ = sanitize_rpu_nalu(&nalu, config);
                }
            }
            // xorshift64: the same damage on every run.
            let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
            let mut next = || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as usize
            };
            for _ in 0..20_000 {
                let mut nalu = valid.clone();
                for _ in 0..1 + next() % 4 {
                    flip(&mut nalu, 16 + next() % (bits - 16));
                }
                let _ = sanitize_rpu_nalu(&nalu, config);
            }
            // The same again with a correct checksum, to reach the conversion and the writer.
            let body = rpu_body_bits(&valid);
            for _ in 0..20_000 {
                let mut damaged = body.clone();
                for _ in 0..1 + next() % 4 {
                    let bit = 8 + next() % (damaged.len() - 8);
                    damaged[bit] = !damaged[bit];
                }
                if let Ok(Some(written)) = sanitize_rpu_nalu(&sealed_rpu_nalu(&damaged), config) {
                    assert!(written.len() < 4096, "{} bytes", written.len());
                }
            }
        }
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

    #[test]
    fn zeros_nonzero_l5_offsets_on_p7_and_p81_rpus() {
        let idr_nalu = vec![0x26, 0x01, 0xAA, 0xBB, 0xCC];
        let mut rpu = DoviRpu::profile81_config(&GenerateConfig::default()).unwrap();
        rpu.set_active_area_offsets(0, 0, 276, 276).unwrap();
        let bad_l5_p81 = rpu.write_hevc_unspec62_nalu().unwrap();

        let sample = frame_nalus(&[&idr_nalu, &bad_l5_p81], 4);
        let transform = DvSanitizeTransform::new(DvSanitizeConfig::fix_l5_only());
        let out = transform
            .transform_frame(&make_video_ctx(), sample)
            .unwrap();
        let nalus = split_nalus(&out, 4);
        assert_eq!(nalus.len(), 2);
        assert_eq!(nalus[0], idr_nalu);

        let parsed = DoviRpu::parse_unspec62_nalu(&nalus[1]).unwrap();
        let dm = parsed.vdr_dm_data.unwrap();
        let ExtMetadataBlock::Level5(l5) = dm.get_block(5).unwrap() else {
            panic!("expected L5 block");
        };
        assert_eq!(l5.get_offsets(), (0, 0, 0, 0));

        // P7 -> 8.1 conversion also automatically fixes bad L5 offsets.
        let mut p7_rpu = DoviRpu::profile81_config(&GenerateConfig::default()).unwrap();
        p7_rpu.convert_with_mode(ConversionMode::ToMel).unwrap();
        p7_rpu.set_active_area_offsets(10, 10, 140, 140).unwrap();
        let p7_bad_l5 = p7_rpu.write_hevc_unspec62_nalu().unwrap();

        let p7_sample = frame_nalus(&[&idr_nalu, &p7_bad_l5], 4);
        let p7_out = DvProfile7To81Transform::new()
            .transform_frame(&make_video_ctx(), p7_sample)
            .unwrap();
        let p7_nalus = split_nalus(&p7_out, 4);
        let parsed_p7 = DoviRpu::parse_unspec62_nalu(&p7_nalus[1]).unwrap();
        assert_eq!(parsed_p7.dovi_profile, 8);
        let dm_p7 = parsed_p7.vdr_dm_data.unwrap();
        let ExtMetadataBlock::Level5(l5) = dm_p7.get_block(5).unwrap() else {
            panic!("expected L5 block");
        };
        assert_eq!(l5.get_offsets(), (0, 0, 0, 0));
    }

    #[test]
    fn downgrades_cmv40_rpu_to_cmv29() {
        let idr_nalu = vec![0x26, 0x01, 0x11, 0x22, 0x33];
        let mut rpu = DoviRpu::profile81_config(&GenerateConfig::default()).unwrap();
        rpu.add_cmv40_safe_default_metadata().unwrap();
        assert!(rpu.vdr_dm_data.as_ref().unwrap().cmv40_metadata.is_some());
        let cmv40_nalu = rpu.write_hevc_unspec62_nalu().unwrap();

        let sample = frame_nalus(&[&idr_nalu, &cmv40_nalu], 4);
        let transform = DvSanitizeTransform::new(DvSanitizeConfig::cmv29());
        let out = transform
            .transform_frame(&make_video_ctx(), sample)
            .unwrap();
        let nalus = split_nalus(&out, 4);
        assert_eq!(nalus.len(), 2);
        assert_eq!(nalus[0], idr_nalu);

        let parsed = DoviRpu::parse_unspec62_nalu(&nalus[1]).unwrap();
        let dm = parsed.vdr_dm_data.unwrap();
        assert!(dm.cmv29_metadata.is_some(), "CMv2.9 metadata must be kept");
        assert!(
            dm.cmv40_metadata.is_none(),
            "CMv4.0 extension metadata must be stripped"
        );
    }

    #[test]
    fn strips_rpu_el_and_dvcc_for_clean_hdr10_fallback() {
        let idr_nalu = vec![0x26, 0x01, 0xAF, 0x11, 0x22, 0x33];
        let el_nalu = vec![0x7E, 0x01, 0xDE, 0xAD, 0xBE, 0xEF];
        let p7_rpu = build_p7_rpu_nalu();
        let sample = frame_nalus(&[&idr_nalu, &el_nalu, &p7_rpu], 4);

        let transform = DvSanitizeTransform::new(DvSanitizeConfig::strip_to_hdr10());
        let out = transform
            .transform_frame(&make_video_ctx(), sample)
            .unwrap();
        let nalus = split_nalus(&out, 4);
        assert_eq!(nalus.len(), 1, "both EL and RPU must be stripped");
        assert_eq!(nalus[0], idr_nalu, "HDR10 base slice must be bit-identical");

        // Raw dvcC record -> stripped to empty Vec
        let mut raw_dv = vec![0u8; 24];
        raw_dv[0] = 1;
        raw_dv[2] = 8 << 1;
        raw_dv[3] = (6 << 3) | 0b101;
        raw_dv[4] = 1 << 4;
        assert!(
            transform
                .transform_codec_config(TrackKind::Video, raw_dv.clone())
                .unwrap()
                .is_empty()
        );

        // Framed dvvC box -> stripped to empty Vec
        let mut boxed_dv = Vec::with_capacity(8 + raw_dv.len());
        boxed_dv.extend_from_slice(&((8 + raw_dv.len()) as u32).to_be_bytes());
        boxed_dv.extend_from_slice(b"dvvC");
        boxed_dv.extend_from_slice(&raw_dv);
        assert!(
            transform
                .transform_codec_config(TrackKind::Video, boxed_dv)
                .unwrap()
                .is_empty()
        );

        // hvcC -> preserved untouched
        let mut hvcc = vec![0u8; 23];
        hvcc[0] = 1;
        hvcc[1] = 0x02;
        hvcc[21] = 0xFF;
        assert_eq!(
            transform
                .transform_codec_config(TrackKind::Video, hvcc.clone())
                .unwrap(),
            hvcc
        );
    }
}
