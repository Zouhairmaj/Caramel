//! AV1 and VP9 helpers for the fMP4/HLS remux: RFC 6381 codec strings and the VP9
//! `vpcC` (`VPCodecConfigurationRecord`) built from the stream itself.
//!
//! Both codecs are copied untouched into CMAF (`av01` + `av1C`, `vp09` + `vpcC`), like H.264 and
//! HEVC: no transcoding. Matroska stores the AV1 `av1C` record in `CodecPrivate`, and the frames
//! as low-overhead OBUs without temporal delimiters, exactly the ISOBMFF sample format. VP9 has no
//! mandatory `CodecPrivate`, so its `vpcC` is derived from the first key frame's uncompressed
//! header (profile, bit depth, chroma subsampling, colour space), per the VP9 bitstream spec
//! (section 6.2) and the "VP Codec ISO Media File Format Binding".

/// RFC 6381 / AV1-ISOBMFF codec string (`av01.P.LLT.DD`) from an `av1C` record, e.g.
/// `av01.0.08M.08` for Main profile, level 4.0, Main tier, 8-bit.
#[must_use]
pub fn av1_codec_string(av1c: &[u8]) -> Option<String> {
    let [marker_version, profile_level, flags, ..] = *av1c else {
        return None;
    };
    // marker (1) + version (7) must be 1 / 1.
    if marker_version != 0x81 {
        return None;
    }
    let profile = profile_level >> 5;
    let level = profile_level & 0x1F;
    let tier = if flags & 0x80 != 0 { 'H' } else { 'M' };
    let high_bitdepth = flags & 0x40 != 0;
    let twelve_bit = flags & 0x20 != 0;
    let bit_depth = match (high_bitdepth, twelve_bit) {
        (true, true) => 12,
        (true, false) => 10,
        _ => 8,
    };
    Some(format!("av01.{profile}.{level:02}{tier}.{bit_depth:02}"))
}

/// Whether `av1c` is a usable `AV1CodecConfigurationRecord` (marker/version byte `0x81`).
#[must_use]
pub fn is_valid_av1c(av1c: &[u8]) -> bool {
    av1c.len() >= 4 && av1c[0] == 0x81
}

/// Fields of a VP9 key frame's uncompressed header needed for `vpcC`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vp9StreamInfo {
    pub profile: u8,
    pub bit_depth: u8,
    /// `vpcC` chroma subsampling: 1 = 4:2:0 (co-sited), 2 = 4:2:2, 3 = 4:4:4.
    pub chroma_subsampling: u8,
    pub full_range: bool,
    /// VP9 `color_space` (0 = unknown, 1 = BT.601, 2 = BT.709, … 5 = BT.2020, 7 = sRGB).
    pub color_space: u8,
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl BitReader<'_> {
    fn bit(&mut self) -> Option<u8> {
        let byte = *self.data.get(self.pos / 8)?;
        let bit = (byte >> (7 - (self.pos % 8))) & 1;
        self.pos += 1;
        Some(bit)
    }

    fn bits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | u32::from(self.bit()?);
        }
        Some(v)
    }
}

/// Parses the uncompressed header of a VP9 key frame. `None` for inter frames,
/// `show_existing_frame` frames and anything malformed.
///
/// A superframe (several frames in one block) starts with its first frame, which is the key
/// frame when the block is a key frame, so reading from offset 0 is enough.
#[must_use]
pub fn parse_vp9_keyframe(frame: &[u8]) -> Option<Vp9StreamInfo> {
    let mut r = BitReader {
        data: frame,
        pos: 0,
    };
    if r.bits(2)? != 2 {
        return None; // frame_marker
    }
    let low = r.bit()?;
    let high = r.bit()?;
    let profile = (high << 1) | low;
    if profile == 3 && r.bit()? != 0 {
        return None; // reserved_zero
    }
    if r.bit()? == 1 {
        return None; // show_existing_frame
    }
    if r.bit()? != 0 {
        return None; // frame_type: not a key frame
    }
    let _show_frame = r.bit()?;
    let _error_resilient_mode = r.bit()?;
    if r.bits(24)? != 0x49_83_42 {
        return None; // frame_sync_code
    }
    let bit_depth = if profile >= 2 {
        if r.bit()? == 1 { 12 } else { 10 }
    } else {
        8
    };
    let color_space = u8::try_from(r.bits(3)?).ok()?;
    let (full_range, ss_x, ss_y) = if color_space == 7 {
        // CS_RGB: always full range and 4:4:4 (only allowed in profiles 1 and 3).
        if profile == 1 || profile == 3 {
            let _reserved = r.bit()?;
        }
        (true, 0, 0)
    } else {
        let full_range = r.bit()? == 1;
        if profile == 1 || profile == 3 {
            let ss_x = r.bit()?;
            let ss_y = r.bit()?;
            let _reserved = r.bit()?;
            (full_range, ss_x, ss_y)
        } else {
            (full_range, 1, 1)
        }
    };
    // The `vpcC` binding has no 4:4:0 value (`ss_x = 0, ss_y = 1`, profile 1/3 only, almost
    // never used): it is described as 4:4:4, the closest full-width layout.
    let chroma_subsampling = match (ss_x, ss_y) {
        (1, 1) => 1,
        (1, 0) => 2,
        _ => 3,
    };
    Some(Vp9StreamInfo {
        profile,
        bit_depth,
        chroma_subsampling,
        full_range,
        color_space,
    })
}

/// VP9 level (×10, e.g. 41 = level 4.1) that fits a `width`×`height` picture, from the VP9
/// level table's maximum luma picture sizes. Matroska and VP9 headers do not carry the level.
#[must_use]
pub fn vp9_level_for_size(width: u32, height: u32) -> u8 {
    let luma = u64::from(width) * u64::from(height);
    match luma {
        0..=36_864 => 10,
        36_865..=73_728 => 11,
        73_729..=122_880 => 20,
        122_881..=245_760 => 21,
        245_761..=552_960 => 30,
        552_961..=983_040 => 31,
        983_041..=2_228_224 => 41,
        2_228_225..=8_912_896 => 51,
        _ => 61,
    }
}

/// Builds the body of a `vpcC` full box (version 1, flags 0, 12 bytes): the bytes written
/// inside the `vpcC` box of the `vp09` sample entry.
#[must_use]
pub fn vp9_vpcc(info: &Vp9StreamInfo, width: u32, height: u32) -> Vec<u8> {
    // ISO/IEC 23091-2 colour code points for each VP9 colour space:
    // (colour_primaries, transfer_characteristics, matrix_coefficients). 2 = unspecified.
    let (primaries, transfer, matrix) = match info.color_space {
        1 | 3 => (6, 6, 6), // BT.601 / SMPTE 170M
        2 => (1, 1, 1),     // BT.709
        4 => (7, 7, 7),     // SMPTE 240M
        5 => (9, 2, 9),     // BT.2020 (PQ or HLG is not signalled in the VP9 header)
        7 => (1, 13, 0),    // sRGB
        _ => (2, 2, 2),
    };
    let level = vp9_level_for_size(width, height);
    let packed = (info.bit_depth << 4) | (info.chroma_subsampling << 1) | u8::from(info.full_range);
    vec![
        1,
        0,
        0,
        0, // version 1, flags 0
        info.profile,
        level,
        packed,
        primaries,
        transfer,
        matrix,
        0,
        0, // codecInitializationDataSize
    ]
}

/// RFC 6381 codec string (`vp09.PP.LL.DD`) from a `vpcC` box body built by [`vp9_vpcc`] or read
/// from an MP4 file, e.g. `vp09.00.41.08`.
#[must_use]
pub fn vp9_codec_string(vpcc: &[u8]) -> Option<String> {
    // version (1) + flags (3), then profile, level, bitDepth|chroma|range.
    let [1, _, _, _, profile, level, packed, ..] = *vpcc else {
        return None;
    };
    Some(format!("vp09.{profile:02}.{level:02}.{:02}", packed >> 4))
}

/// Whether `vpcc` is a `vpcC` version 1 box body this module can describe.
#[must_use]
pub fn is_valid_vpcc(vpcc: &[u8]) -> bool {
    vpcc.len() >= 12 && vpcc[0] == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn av1_codec_string_main_8bit_and_10bit() {
        // Main profile, level 8 (4.0), Main tier, 8-bit 4:2:0.
        assert_eq!(
            av1_codec_string(&[0x81, 0x08, 0x0C, 0x00]).as_deref(),
            Some("av01.0.08M.08")
        );
        // Main profile, level 13 (5.1), High tier, 10-bit.
        assert_eq!(
            av1_codec_string(&[0x81, 0x0D, 0xCC, 0x00]).as_deref(),
            Some("av01.0.13H.10")
        );
        // Professional profile (2), level 9, 12-bit (twelve_bit needs high_bitdepth too).
        assert_eq!(
            av1_codec_string(&[0x81, 0x49, 0x60, 0x00]).as_deref(),
            Some("av01.2.09M.12")
        );
        assert_eq!(av1_codec_string(&[0x0A, 0x0B, 0x00, 0x00]), None);
        assert_eq!(av1_codec_string(&[0x81, 0x08]), None);
    }

    /// Builds a VP9 key frame uncompressed header prefix bit by bit.
    fn vp9_header(
        profile: u8,
        ten_or_twelve: Option<u8>,
        color_space: u8,
        extra: &[u8],
    ) -> Vec<u8> {
        let mut bits: Vec<u8> = vec![1, 0, profile & 1, profile >> 1];
        if profile == 3 {
            bits.push(0);
        }
        bits.extend([0, 0, 1, 0]); // show_existing, frame_type=KEY, show_frame, error_res
        for i in (0..24).rev() {
            bits.push(((0x49_83_42u32 >> i) & 1) as u8);
        }
        if let Some(b) = ten_or_twelve {
            bits.push(b);
        }
        for i in (0..3).rev() {
            bits.push((color_space >> i) & 1);
        }
        bits.extend_from_slice(extra);
        let mut out = vec![0u8; bits.len().div_ceil(8) + 2];
        for (i, b) in bits.iter().enumerate() {
            out[i / 8] |= b << (7 - i % 8);
        }
        out
    }

    #[test]
    fn vp9_profile0_bt709_keyframe() {
        let frame = vp9_header(0, None, 2, &[0]);
        let info = parse_vp9_keyframe(&frame).expect("key frame");
        assert_eq!(
            info,
            Vp9StreamInfo {
                profile: 0,
                bit_depth: 8,
                chroma_subsampling: 1,
                full_range: false,
                color_space: 2
            }
        );
        let vpcc = vp9_vpcc(&info, 1920, 1080);
        assert!(is_valid_vpcc(&vpcc));
        assert_eq!(vpcc, vec![1, 0, 0, 0, 0, 41, 0x82, 1, 1, 1, 0, 0]);
        assert_eq!(vp9_codec_string(&vpcc).as_deref(), Some("vp09.00.41.08"));
    }

    #[test]
    fn vp9_profile2_10bit_bt2020() {
        let frame = vp9_header(2, Some(0), 5, &[0]);
        let info = parse_vp9_keyframe(&frame).expect("key frame");
        assert_eq!(info.profile, 2);
        assert_eq!(info.bit_depth, 10);
        let vpcc = vp9_vpcc(&info, 3840, 2160);
        assert_eq!(vp9_codec_string(&vpcc).as_deref(), Some("vp09.02.51.10"));
        assert_eq!(&vpcc[7..10], &[9, 2, 9]);
    }

    #[test]
    fn vp9_profile1_444() {
        // color_range=1, subsampling_x=0, subsampling_y=0, reserved=0.
        let frame = vp9_header(1, None, 2, &[1, 0, 0, 0]);
        let info = parse_vp9_keyframe(&frame).expect("key frame");
        assert_eq!(info.chroma_subsampling, 3);
        assert!(info.full_range);
    }

    #[test]
    fn vp9_rejects_inter_and_garbage() {
        let mut frame = vp9_header(0, None, 2, &[0]);
        frame[0] |= 0b0000_0100; // frame_type = NON_KEY
        assert_eq!(parse_vp9_keyframe(&frame), None);
        assert_eq!(parse_vp9_keyframe(&[0x00, 0x00, 0x00]), None);
        assert_eq!(parse_vp9_keyframe(&[]), None);
    }

    #[test]
    fn vp9_levels() {
        assert_eq!(vp9_level_for_size(1280, 720), 31);
        assert_eq!(vp9_level_for_size(854, 480), 30);
        assert_eq!(vp9_level_for_size(1920, 1080), 41);
        assert_eq!(vp9_level_for_size(3840, 2160), 51);
    }
}
