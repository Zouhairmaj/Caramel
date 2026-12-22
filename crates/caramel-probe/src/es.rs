//! What a raw elementary stream says about itself, for containers whose headers do not
//! (MPEG-TS and Blu-ray M2TS, `CAR-104`): picture size and transfer function of a video
//! stream, channel count of an audio stream.
//!
//! Each reader looks at the first bytes of the stream only, and returns `None` when it does
//! not find what it needs: nothing here decodes audio or video.

/// MSB-first bit reader with Exp-Golomb numbers, over bytes without emulation prevention.
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub(crate) fn read(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = *self.data.get(self.pos / 8)?;
            let bit = (byte >> (7 - (self.pos % 8))) & 1;
            v = (v << 1) | u32::from(bit);
            self.pos += 1;
        }
        Some(v)
    }

    pub(crate) fn flag(&mut self) -> Option<bool> {
        self.read(1).map(|b| b == 1)
    }

    pub(crate) fn skip(&mut self, n: usize) -> Option<()> {
        let end = self.pos.checked_add(n)?;
        if end > self.data.len() * 8 {
            return None;
        }
        self.pos = end;
        Some(())
    }

    /// Bits read so far.
    pub(crate) fn position(&self) -> usize {
        self.pos
    }

    /// Goes back to a [`Self::position`].
    pub(crate) fn seek(&mut self, position: usize) {
        self.pos = position;
    }

    /// The next `n` bytes, which may start inside a byte.
    pub(crate) fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        let end = self.pos.checked_add(n.checked_mul(8)?)?;
        if end > self.data.len() * 8 {
            return None;
        }
        let shift = self.pos % 8;
        let from = self.data.get(self.pos / 8..)?;
        self.pos = end;
        if shift == 0 {
            return from.get(..n).map(<[u8]>::to_vec);
        }
        Some(
            from.iter()
                .zip(from.get(1..)?)
                .take(n)
                .map(|(high, low)| high << shift | low >> (8 - shift))
                .collect(),
        )
    }

    /// The next `n` bits from the start of a byte, the last byte filled with zeros.
    pub(crate) fn bits_to_bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        let mut out = self.bytes(n / 8)?;
        let rest = u32::try_from(n % 8).ok()?;
        if rest > 0 {
            out.push(u8::try_from(self.read(rest)? << (8 - rest)).ok()?);
        }
        Some(out)
    }

    /// `ue(v)`.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let rest = self.read(zeros)?;
        (1_u32 << zeros).checked_sub(1)?.checked_add(rest)
    }

    /// `se(v)`, only skipped here.
    fn skip_se(&mut self) -> Option<()> {
        self.ue().map(|_| ())
    }
}

/// Picture facts read from a video sequence header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VideoParams {
    pub width: u32,
    pub height: u32,
    /// `transfer_characteristics` of the VUI (ISO/IEC 23091-2), when the stream gives it.
    pub transfer: Option<u32>,
    /// `chroma_format_idc` (1 is 4:2:0); 1 when the sequence header does not say (H.264
    /// profiles below High, MPEG-2, VC-1).
    pub chroma_format_idc: u32,
    /// Bits per luma and chroma sample; 8 when the sequence header does not say.
    pub bit_depth_luma: u32,
    pub bit_depth_chroma: u32,
}

impl VideoParams {
    /// 8-bit 4:2:0 and nothing else known, for the fields a sequence header leaves out.
    const EIGHT_BIT_420: Self = Self {
        width: 0,
        height: 0,
        transfer: None,
        chroma_format_idc: 1,
        bit_depth_luma: 8,
        bit_depth_chroma: 8,
    };
}

/// Picture facts of the first sequence header in the start of a video stream; `codec` is the
/// probe's codec name (`h264`, `hevc`, `mpeg2video`, `vc1`).
#[must_use]
pub fn video_params(codec: &str, data: &[u8]) -> Option<VideoParams> {
    match codec {
        "h264" => h264_params(data),
        "hevc" => hevc_params(data),
        "mpeg2video" => mpeg2_params(data),
        "vc1" => vc1_params(data),
        _ => None,
    }
}

/// The NAL units of an Annex B byte stream (`00 00 01` start codes), without their start code.
/// Lazy: nothing is stored, and callers stop at the first unit they need.
fn annex_b_nals(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let start_code_after = |from: usize| {
        data.get(from..)
            .and_then(|rest| rest.windows(3).position(|w| w == [0, 0, 1]))
            .map(|at| from + at)
    };
    let mut next = start_code_after(0).map(|at| at + 3);
    std::iter::from_fn(move || {
        let start = next?;
        let code = start_code_after(start);
        next = code.map(|at| at + 3);
        // A 4-byte start code leaves one zero at the end of the previous unit.
        let mut end = code.unwrap_or(data.len());
        while end > start && data[end - 1] == 0 {
            end -= 1;
        }
        Some(&data[start..end])
    })
}

/// The start of a stream up to its last start code: what comes after may still be cut.
pub(crate) fn whole_units(data: &[u8]) -> &[u8] {
    let end = data.windows(3).rposition(|w| w == [0, 0, 1]);
    &data[..end.unwrap_or(0)]
}

/// Removes the `emulation_prevention_three_byte` of every `00 00 03` (H.264 §7.4.1).
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0u8;
    for &byte in data {
        if zeros >= 2 && byte == 0x03 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 {
            zeros.saturating_add(1)
        } else {
            0
        };
        out.push(byte);
    }
    out
}

/// Size and transfer function of the first H.264 SPS of an Annex B stream.
pub(crate) fn h264_params(data: &[u8]) -> Option<VideoParams> {
    annex_b_nals(data)
        .filter(|nal| nal.first().is_some_and(|h| h & 0x1F == 7))
        .find_map(|nal| h264_sps(&unescape(&nal[1..])))
}

/// `profile_idc` values whose SPS carries the chroma format and bit depths (H.264 §7.3.2.1.1).
const H264_HIGH_PROFILES: [u32; 13] =
    [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];

fn h264_skip_scaling_list(b: &mut Bits<'_>, size: usize) -> Option<()> {
    let mut last = 8_i64;
    let mut next = 8_i64;
    for _ in 0..size {
        if next != 0 {
            let code = i64::from(b.ue()?);
            // se(v): 1 → 1, 2 → -1, 3 → 2…
            let delta = if code % 2 == 1 {
                (code + 1) / 2
            } else {
                -(code / 2)
            };
            next = (last + delta + 256) % 256;
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

fn h264_sps(rbsp: &[u8]) -> Option<VideoParams> {
    let mut b = Bits::new(rbsp);
    let profile_idc = b.read(8)?;
    b.skip(16)?; // constraint flags, level_idc
    b.ue()?; // seq_parameter_set_id
    let mut chroma_format_idc = 1;
    let (mut bit_depth_luma, mut bit_depth_chroma) = (8, 8);
    let mut separate_colour_plane = false;
    if H264_HIGH_PROFILES.contains(&profile_idc) {
        chroma_format_idc = b.ue()?;
        if chroma_format_idc == 3 {
            separate_colour_plane = b.flag()?;
        }
        bit_depth_luma = b.ue()?.checked_add(8)?;
        bit_depth_chroma = b.ue()?.checked_add(8)?;
        b.skip(1)?; // qpprime_y_zero_transform_bypass_flag
        if b.flag()? {
            let lists = if chroma_format_idc == 3 { 12 } else { 8 };
            for i in 0..lists {
                if b.flag()? {
                    h264_skip_scaling_list(&mut b, if i < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    b.ue()?; // log2_max_frame_num_minus4
    match b.ue()? {
        0 => {
            b.ue()?; // log2_max_pic_order_cnt_lsb_minus4
        }
        1 => {
            b.skip(1)?; // delta_pic_order_always_zero_flag
            b.skip_se()?;
            b.skip_se()?;
            let cycle = b.ue()?;
            if cycle > 255 {
                return None;
            }
            for _ in 0..cycle {
                b.skip_se()?;
            }
        }
        _ => {}
    }
    b.ue()?; // max_num_ref_frames
    b.skip(1)?; // gaps_in_frame_num_value_allowed_flag
    let width_mbs = b.ue()?.checked_add(1)?;
    let height_units = b.ue()?.checked_add(1)?;
    let frame_mbs_only = b.flag()?;
    if !frame_mbs_only {
        b.skip(1)?; // mb_adaptive_frame_field_flag
    }
    b.skip(1)?; // direct_8x8_inference_flag
    let frame_factor = if frame_mbs_only { 1 } else { 2 };
    let (mut crop_x, mut crop_y) = (0, 0);
    if b.flag()? {
        let left = b.ue()?;
        let right = b.ue()?;
        let top = b.ue()?;
        let bottom = b.ue()?;
        let chroma_array_type = if separate_colour_plane {
            0
        } else {
            chroma_format_idc
        };
        let (unit_x, unit_y) = match chroma_array_type {
            0 => (1, frame_factor),
            1 => (2, 2 * frame_factor),
            2 => (2, frame_factor),
            _ => (1, frame_factor),
        };
        crop_x = left.checked_add(right)?.checked_mul(unit_x)?;
        crop_y = top.checked_add(bottom)?.checked_mul(unit_y)?;
    }
    let width = width_mbs.checked_mul(16)?.checked_sub(crop_x)?;
    let height = height_units
        .checked_mul(16 * frame_factor)?
        .checked_sub(crop_y)?;
    let mut params = VideoParams {
        width,
        height,
        transfer: None,
        chroma_format_idc,
        bit_depth_luma,
        bit_depth_chroma,
    };
    if b.flag() == Some(true) {
        params.transfer = vui_transfer(&mut b);
    }
    Some(params)
}

/// `transfer_characteristics` from the start of a VUI (same layout in H.264 and HEVC).
fn vui_transfer(b: &mut Bits<'_>) -> Option<u32> {
    if b.flag()? && b.read(8)? == 255 {
        b.skip(32)?; // sar_width, sar_height
    }
    if b.flag()? {
        b.skip(1)?; // overscan_appropriate_flag
    }
    if !b.flag()? {
        return None;
    }
    b.skip(4)?; // video_format, video_full_range_flag
    if !b.flag()? {
        return None;
    }
    b.skip(8)?; // colour_primaries
    b.read(8)
}

/// Size and transfer function of the first HEVC SPS of an Annex B stream.
pub(crate) fn hevc_params(data: &[u8]) -> Option<VideoParams> {
    annex_b_nals(data)
        .filter(|nal| nal.len() > 2 && (nal[0] >> 1) & 0x3F == 33)
        .find_map(|nal| hevc_sps(&unescape(&nal[2..])))
}

fn hevc_sps(rbsp: &[u8]) -> Option<VideoParams> {
    let mut b = Bits::new(rbsp);
    b.skip(4)?; // sps_video_parameter_set_id
    let max_sub_layers_minus1 = b.read(3)? as usize;
    b.skip(1)?; // sps_temporal_id_nesting_flag
    // profile_tier_level(1, max_sub_layers_minus1)
    b.skip(88 + 8)?;
    let mut sub_profile = [false; 8];
    let mut sub_level = [false; 8];
    for i in 0..max_sub_layers_minus1 {
        sub_profile[i] = b.flag()?;
        sub_level[i] = b.flag()?;
    }
    if max_sub_layers_minus1 > 0 {
        b.skip(2 * (8 - max_sub_layers_minus1))?;
    }
    for i in 0..max_sub_layers_minus1 {
        if sub_profile[i] {
            b.skip(88)?;
        }
        if sub_level[i] {
            b.skip(8)?;
        }
    }
    b.ue()?; // sps_seq_parameter_set_id
    let chroma_format_idc = b.ue()?;
    if chroma_format_idc == 3 {
        b.skip(1)?; // separate_colour_plane_flag
    }
    let width = b.ue()?;
    let height = b.ue()?;
    let (mut crop_x, mut crop_y) = (0, 0);
    if b.flag()? {
        let (unit_x, unit_y) = match chroma_format_idc {
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        let left = b.ue()?;
        let right = b.ue()?;
        let top = b.ue()?;
        let bottom = b.ue()?;
        crop_x = left.checked_add(right)?.checked_mul(unit_x)?;
        crop_y = top.checked_add(bottom)?.checked_mul(unit_y)?;
    }
    let mut params = VideoParams {
        width: width.checked_sub(crop_x)?,
        height: height.checked_sub(crop_y)?,
        chroma_format_idc,
        ..VideoParams::EIGHT_BIT_420
    };
    // An SPS cut short from here on keeps its size, as before the bit depths were read.
    let mut depth = || b.ue().and_then(|minus8| minus8.checked_add(8));
    let (Some(luma), Some(chroma)) = (depth(), depth()) else {
        return Some(params);
    };
    params.bit_depth_luma = luma;
    params.bit_depth_chroma = chroma;
    params.transfer = hevc_sps_transfer(&mut b, max_sub_layers_minus1);
    Some(params)
}

/// The rest of an HEVC SPS, from `log2_max_pic_order_cnt_lsb_minus4` to the VUI's transfer
/// function.
fn hevc_sps_transfer(b: &mut Bits<'_>, max_sub_layers_minus1: usize) -> Option<u32> {
    let log2_max_poc_lsb = b.ue()?.checked_add(4)?;
    if log2_max_poc_lsb > 16 {
        return None;
    }
    let ordering_all = b.flag()?;
    let first = if ordering_all {
        0
    } else {
        max_sub_layers_minus1
    };
    for _ in first..=max_sub_layers_minus1 {
        b.ue()?;
        b.ue()?;
        b.ue()?;
    }
    for _ in 0..6 {
        b.ue()?; // coding/transform block sizes, hierarchy depths
    }
    if b.flag()? && b.flag()? {
        // scaling_list_data()
        for size_id in 0..4 {
            let step = if size_id == 3 { 3 } else { 1 };
            let mut matrix_id = 0;
            while matrix_id < 6 {
                if b.flag()? {
                    let coefs = 64.min(1 << (4 + (size_id << 1)));
                    if size_id > 1 {
                        b.skip_se()?;
                    }
                    for _ in 0..coefs {
                        b.skip_se()?;
                    }
                } else {
                    b.ue()?;
                }
                matrix_id += step;
            }
        }
    }
    b.skip(2)?; // amp_enabled_flag, sample_adaptive_offset_enabled_flag
    if b.flag()? {
        b.skip(8)?; // pcm bit depths
        b.ue()?;
        b.ue()?;
        b.skip(1)?;
    }
    let sets = b.ue()? as usize;
    if sets > 64 {
        return None;
    }
    let mut delta_pocs = Vec::with_capacity(sets);
    for idx in 0..sets {
        let inter = idx != 0 && b.flag()?;
        if inter {
            b.skip(1)?; // delta_rps_sign
            b.ue()?; // abs_delta_rps_minus1
            let previous = *delta_pocs.get(idx - 1)?;
            let mut count = 0_u32;
            for _ in 0..=previous {
                let used = b.flag()?;
                let use_delta = if used { true } else { b.flag()? };
                if used || use_delta {
                    count += 1;
                }
            }
            delta_pocs.push(count);
        } else {
            let negative = b.ue()?;
            let positive = b.ue()?;
            let total = negative.checked_add(positive)?;
            if total > 32 {
                return None;
            }
            for _ in 0..total {
                b.ue()?;
                b.skip(1)?;
            }
            delta_pocs.push(total);
        }
    }
    if b.flag()? {
        let long_term = b.ue()?;
        if long_term > 32 {
            return None;
        }
        for _ in 0..long_term {
            b.skip(log2_max_poc_lsb as usize + 1)?;
        }
    }
    b.skip(2)?; // temporal_mvp, strong_intra_smoothing
    if !b.flag()? {
        return None;
    }
    vui_transfer(b)
}

/// Picture size of an MPEG-1/2 video sequence header (`00 00 01 B3`).
pub(crate) fn mpeg2_params(data: &[u8]) -> Option<VideoParams> {
    let at = data.windows(4).position(|w| w == [0, 0, 1, 0xB3])? + 4;
    let head = data.get(at..at + 3)?;
    let width = (u32::from(head[0]) << 4) | u32::from(head[1] >> 4);
    let height = (u32::from(head[1] & 0x0F) << 8) | u32::from(head[2]);
    (width > 0 && height > 0).then_some(VideoParams {
        width,
        height,
        transfer: None,
        ..VideoParams::EIGHT_BIT_420
    })
}

/// Picture size of a VC-1 Advanced profile sequence header (`00 00 01 0F`).
pub(crate) fn vc1_params(data: &[u8]) -> Option<VideoParams> {
    let at = data.windows(4).position(|w| w == [0, 0, 1, 0x0F])? + 4;
    let mut b = Bits::new(data.get(at..)?);
    if b.read(2)? != 3 {
        return None; // not the Advanced profile
    }
    b.skip(3 + 2 + 3 + 5 + 1)?; // level, colordiff, frmrtq, bitrtq, postproc
    let width = (b.read(12)? + 1) * 2;
    let height = (b.read(12)? + 1) * 2;
    Some(VideoParams {
        width,
        height,
        transfer: None,
        ..VideoParams::EIGHT_BIT_420
    })
}

/// Channels of the first AAC ADTS frame.
pub(crate) fn adts_channels(data: &[u8]) -> Option<u32> {
    let at = data
        .windows(2)
        .position(|w| w[0] == 0xFF && w[1] & 0xF6 == 0xF0)?;
    let head = data.get(at..at + 4)?;
    let config = (u32::from(head[2] & 0x01) << 2) | u32::from(head[3] >> 6);
    match config {
        0 => None,
        7 => Some(8),
        n => Some(n),
    }
}

/// Main channels by AC-3 `acmod` (ATSC A/52 Table 5.8).
const AC3_CHANNELS: [u32; 8] = [2, 1, 2, 3, 3, 4, 4, 5];

/// Channels of the first AC-3 or E-AC-3 syncframe, and whether it is E-AC-3 (`bsid` > 10).
pub(crate) fn ac3_channels(data: &[u8]) -> Option<(u32, bool)> {
    let at = data.windows(2).position(|w| w == [0x0B, 0x77])?;
    let frame = data.get(at..)?;
    let bsid = u32::from(*frame.get(5)? >> 3);
    let mut b = Bits::new(frame);
    b.skip(16)?;
    if bsid > 10 {
        b.skip(2 + 3 + 11)?; // strmtyp, substreamid, frmsiz
        b.skip(4)?; // fscod, fscod2 or numblkscod
        let acmod = b.read(3)? as usize;
        let lfe = u32::from(b.flag()?);
        return Some((AC3_CHANNELS[acmod] + lfe, true));
    }
    b.skip(16 + 8 + 8)?; // crc1, fscod + frmsizecod, bsid + bsmod
    let acmod = b.read(3)? as usize;
    if acmod & 1 == 1 && acmod != 1 {
        b.skip(2)?; // cmixlev
    }
    if acmod & 4 == 4 {
        b.skip(2)?; // surmixlev
    }
    if acmod == 2 {
        b.skip(2)?; // dsurmod
    }
    let lfe = u32::from(b.flag()?);
    Some((AC3_CHANNELS[acmod] + lfe, false))
}

/// Layer (1, 2 or 3) and channels of the first MPEG audio frame.
pub(crate) fn mpeg_audio(data: &[u8]) -> Option<(u32, u32)> {
    let at = data.windows(2).position(|w| {
        w[0] == 0xFF && w[1] & 0xE0 == 0xE0 && (w[1] >> 1) & 0x03 != 0 && (w[1] >> 3) & 0x03 != 1
    })?;
    let head = data.get(at..at + 4)?;
    let layer = 4 - u32::from((head[1] >> 1) & 0x03);
    let channels = if head[3] >> 6 == 3 { 1 } else { 2 };
    Some((layer, channels))
}

/// Channels by DTS `AMODE` (ETSI TS 102 114 Table 5.4).
const DTS_CHANNELS: [u32; 16] = [1, 2, 2, 2, 2, 3, 3, 4, 4, 5, 6, 6, 6, 7, 8, 8];

/// Channels of the first DTS core frame (the core only: a DTS-HD extension may add more).
pub(crate) fn dts_channels(data: &[u8]) -> Option<u32> {
    let at = data
        .windows(4)
        .position(|w| w == [0x7F, 0xFE, 0x80, 0x01])?;
    let mut b = Bits::new(data.get(at + 4..)?);
    b.skip(1 + 5 + 1 + 7 + 14)?; // ftype, short, cpf, nblks, fsize
    let amode = b.read(6)? as usize;
    b.skip(4 + 5 + 1 + 1 + 1 + 1 + 1 + 3 + 1 + 1)?;
    let lfe = u32::from(b.read(2)? != 0);
    Some(DTS_CHANNELS.get(amode)? + lfe)
}

/// Channels per bit of the 13-bit TrueHD channel assignment (same table as FFmpeg).
const TRUEHD_CHANNELS: [u32; 13] = [2, 1, 1, 2, 2, 2, 2, 1, 1, 2, 2, 1, 1];

/// Channels of the first TrueHD major sync (`F8 72 6F BA`), as FFmpeg counts them.
pub(crate) fn truehd_channels(data: &[u8]) -> Option<u32> {
    let at = data
        .windows(4)
        .position(|w| w == [0xF8, 0x72, 0x6F, 0xBA])?
        + 4;
    let info = data.get(at..at + 4)?;
    let format = u32::from_be_bytes([info[0], info[1], info[2], info[3]]);
    let assign_8ch = format & 0x1FFF;
    let assign_6ch = (format >> 15) & 0x1F;
    let count = |assign: u32| -> u32 {
        TRUEHD_CHANNELS
            .iter()
            .enumerate()
            .filter(|(bit, _)| assign & (1 << bit) != 0)
            .map(|(_, n)| n)
            .sum()
    };
    let channels = if assign_8ch != 0 {
        count(assign_8ch)
    } else {
        count(assign_6ch)
    };
    (channels > 0).then_some(channels)
}

/// Channels by the Blu-ray LPCM `channel_assignment` (same table as FFmpeg's `pcm-bluray`).
const BLURAY_LPCM_CHANNELS: [u32; 12] = [0, 1, 0, 2, 3, 3, 4, 4, 5, 6, 7, 8];

/// Channels of a Blu-ray LPCM frame: its 4-byte header starts the PES payload.
pub(crate) fn bluray_lpcm_channels(data: &[u8]) -> Option<u32> {
    let assignment = usize::from(*data.get(2)? >> 4);
    BLURAY_LPCM_CHANNELS
        .get(assignment)
        .copied()
        .filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_golomb_numbers() {
        // 1 → 0, 010 → 1, 011 → 2, 00100 → 3
        let mut b = Bits::new(&[0b1010_0110, 0b0100_0000]);
        assert_eq!(b.ue(), Some(0));
        assert_eq!(b.ue(), Some(1));
        assert_eq!(b.ue(), Some(2));
        assert_eq!(b.ue(), Some(3));
    }

    #[test]
    fn nal_units_split_on_three_and_four_byte_start_codes() {
        let data = [
            0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 4,
        ];
        let nals: Vec<&[u8]> = annex_b_nals(&data).collect();
        assert_eq!(
            nals,
            vec![&[0x67, 1, 2][..], &[0x68, 3][..], &[0x65, 4][..]]
        );
    }

    #[test]
    fn mpeg2_sequence_header_size() {
        // 720 x 576: 0x2D0, 0x240
        let data = [9, 0, 0, 1, 0xB3, 0x2D, 0x02, 0x40, 0x33];
        let p = mpeg2_params(&data).unwrap();
        assert_eq!((p.width, p.height), (720, 576));
    }

    #[test]
    fn audio_channel_counts() {
        // ADTS, channel configuration 6 (5.1)
        assert_eq!(adts_channels(&[0xFF, 0xF1, 0x51, 0x80, 0, 0, 0]), Some(6));
        // AC-3: acmod 7 (3/2), lfe on → 6
        let ac3 = [0x0B, 0x77, 0, 0, 0x04, 0x40, 0xE1, 0x40];
        assert_eq!(ac3_channels(&ac3), Some((6, false)));
        // MPEG-1 layer II, joint stereo; layer III, mono
        assert_eq!(mpeg_audio(&[0xFF, 0xFD, 0x90, 0x40]), Some((2, 2)));
        assert_eq!(mpeg_audio(&[0xFF, 0xFB, 0x90, 0xC0]), Some((3, 1)));
        // Blu-ray LPCM, assignment 9 (5.1)
        assert_eq!(bluray_lpcm_channels(&[0, 0, 0x91, 0x40]), Some(6));
        assert_eq!(bluray_lpcm_channels(&[0, 0, 0x01, 0x40]), None);
        // TrueHD 7.1: 8-channel assignment L/R, C, LFE, Ls/Rs, Lrs/Rrs → bits 0-3
        let thd = [0xF8, 0x72, 0x6F, 0xBA, 0, 0, 0, 0x0F];
        assert_eq!(truehd_channels(&thd), Some(2 + 1 + 1 + 2));
    }

    /// Writes bits most significant first, for hand-made parameter sets.
    #[derive(Default)]
    struct BitWriter {
        bytes: Vec<u8>,
        used: u32,
    }

    impl BitWriter {
        fn put(&mut self, value: u64, bits: u32) {
            for i in (0..bits).rev() {
                if self.used.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                if (value >> i) & 1 == 1 {
                    let last = self.bytes.len() - 1;
                    self.bytes[last] |= 0x80 >> (self.used % 8);
                }
                self.used += 1;
            }
        }

        fn ue(&mut self, value: u64) {
            let coded = value + 1;
            let len = 64 - coded.leading_zeros();
            self.put(0, len - 1);
            self.put(coded, len);
        }
    }

    /// Baseline H.264 sequence parameter set of 1920 x 1088 with the given crop offsets.
    fn h264_sps_with_crop(left: u64, right: u64, top: u64, bottom: u64) -> Vec<u8> {
        let mut w = BitWriter::default();
        w.put(66, 8); // profile_idc: Baseline
        w.put(0, 16); // constraint flags, level_idc
        w.ue(0); // seq_parameter_set_id
        w.ue(0); // log2_max_frame_num_minus4
        w.ue(2); // pic_order_cnt_type
        w.ue(1); // max_num_ref_frames
        w.put(0, 1); // gaps_in_frame_num_value_allowed_flag
        w.ue(119); // pic_width_in_mbs_minus1
        w.ue(67); // pic_height_in_map_units_minus1
        w.put(1, 1); // frame_mbs_only_flag
        w.put(1, 1); // direct_8x8_inference_flag
        w.put(1, 1); // frame_cropping_flag
        for offset in [left, right, top, bottom] {
            w.ue(offset);
        }
        w.put(0, 1); // vui_parameters_present_flag
        w.put(1, 1); // rbsp_stop_one_bit
        w.bytes
    }

    #[test]
    fn h264_crop_is_applied() {
        let params = h264_sps(&h264_sps_with_crop(0, 0, 0, 4)).unwrap();
        assert_eq!((params.width, params.height), (1920, 1080));
    }

    #[test]
    fn a_huge_crop_offset_gives_nothing_instead_of_overflowing() {
        // 2^31 × 2 (4:2:0 crop unit) does not fit in 32 bits.
        assert_eq!(h264_sps(&h264_sps_with_crop(1 << 31, 0, 0, 0)), None);
        assert_eq!(h264_sps(&h264_sps_with_crop(0, 0, 1 << 31, 0)), None);
    }

    #[test]
    fn garbage_gives_nothing() {
        for data in [&[][..], &[0, 0, 1][..], &[0xFF; 64][..]] {
            assert_eq!(h264_params(data), None);
            assert_eq!(hevc_params(data), None);
            assert_eq!(mpeg2_params(data), None);
            assert_eq!(vc1_params(data), None);
            assert_eq!(dts_channels(data), None);
            assert_eq!(truehd_channels(data), None);
        }
    }
}
