//! The two things Caramel reads or changes inside an H.264 stream a video chip wrote, where
//! the system encoder gives no guarantee: the colour description of the SPS, and whether a
//! slice is a B slice.
//!
//! Media Foundation takes the colour of a stream as a request: a driver may write other tags
//! in the SPS, or none. [`with_color`] writes the tags Caramel asked for into the SPS itself,
//! so the `avcC` record says the same thing on every driver. Everything else in the SPS is
//! copied bit for bit.

use crate::ColorTags;

/// `profile_idc` values whose SPS carries the chroma format and bit depths
/// (ITU-T H.264 § 7.3.2.1.1).
const HIGH_PROFILES: [u8; 13] = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];

/// `video_format` 5: unspecified.
const VIDEO_FORMAT_UNSPECIFIED: u32 = 5;

/// Reads bits, most significant first, from bytes without emulation prevention.
struct BitReader<'a> {
    bytes: &'a [u8],
    /// Position in bits from the start of `bytes`.
    at: usize,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = *self.bytes.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Some(u32::from(bit))
    }

    /// `count` bits (at most 32) as one number.
    fn bits(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            value = (value << 1) | self.bit()?;
        }
        Some(value)
    }

    /// An unsigned Exp-Golomb number (`ue(v)`).
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1_u32 << zeros) - 1 + self.bits(zeros)?)
    }

    /// A signed Exp-Golomb number (`se(v)`).
    fn se(&mut self) -> Option<i64> {
        let code = i64::from(self.ue()?);
        Some(if code % 2 == 0 {
            -(code / 2)
        } else {
            (code + 1) / 2
        })
    }
}

/// Writes bits, most significant first.
#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    /// Bits written so far.
    len: usize,
}

impl BitWriter {
    fn bit(&mut self, bit: u32) {
        if self.len.is_multiple_of(8) {
            self.bytes.push(0);
        }
        if bit != 0
            && let Some(last) = self.bytes.last_mut()
        {
            *last |= 1 << (7 - self.len % 8);
        }
        self.len += 1;
    }

    fn bits(&mut self, value: u32, count: u32) {
        for shift in (0..count).rev() {
            self.bit((value >> shift) & 1);
        }
    }

    /// Copies the bits `from..to` of `bytes`.
    fn copy(&mut self, bytes: &[u8], from: usize, to: usize) -> Option<()> {
        let mut reader = BitReader { bytes, at: from };
        while reader.at < to {
            self.bit(reader.bit()?);
        }
        Some(())
    }
}

/// Removes the emulation prevention bytes (`00 00 03` → `00 00`) of a NAL unit's payload.
fn unescape(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len());
    let mut zeros = 0;
    for &byte in payload {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// Puts the emulation prevention bytes back: no `00 00 00`, `00 00 01`, `00 00 02` or
/// `00 00 03` may appear in a NAL unit.
fn escape(rbsp: &[u8], out: &mut Vec<u8>) {
    let mut zeros = 0;
    for &byte in rbsp {
        if zeros >= 2 && byte <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
}

/// One `scaling_list()` of `size` entries (§ 7.3.2.1.1.1), skipped.
fn skip_scaling_list(reader: &mut BitReader<'_>, size: usize) -> Option<()> {
    let (mut last, mut next) = (8_i64, 8_i64);
    for _ in 0..size {
        if next != 0 {
            next = (last + reader.se()? + 256).rem_euclid(256);
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

/// Where the colour description sits in an SPS, in bits of its unescaped payload.
struct Layout {
    /// `vui_parameters_present_flag`.
    vui_flag: usize,
    /// The VUI, when the SPS has one.
    vui: Option<Vui>,
}

struct Vui {
    /// `video_signal_type_present_flag`.
    signal_flag: usize,
    /// The first bit after the video signal type (`chroma_loc_info_present_flag`).
    after_signal: usize,
    /// `video_format`, when the SPS gave one.
    video_format: Option<u32>,
    /// `video_full_range_flag` and the colour tags, when the SPS gave them.
    full_range: bool,
    color: Option<ColorTags>,
}

/// Reads an SPS payload (without the NAL header byte, unescaped) up to its colour description.
fn layout(rbsp: &[u8]) -> Option<Layout> {
    let mut r = BitReader::new(rbsp);
    let profile = u8::try_from(r.bits(8)?).ok()?;
    r.bits(16)?; // constraint flags, level_idc
    r.ue()?; // seq_parameter_set_id
    if HIGH_PROFILES.contains(&profile) {
        let chroma_format = r.ue()?;
        if chroma_format == 3 {
            r.bit()?; // separate_colour_plane_flag
        }
        r.ue()?; // bit_depth_luma_minus8
        r.ue()?; // bit_depth_chroma_minus8
        r.bit()?; // qpprime_y_zero_transform_bypass_flag
        if r.bit()? == 1 {
            // seq_scaling_matrix_present_flag
            let lists = if chroma_format == 3 { 12 } else { 8 };
            for list in 0..lists {
                if r.bit()? == 1 {
                    skip_scaling_list(&mut r, if list < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    r.ue()?; // log2_max_frame_num_minus4
    match r.ue()? {
        0 => {
            r.ue()?; // log2_max_pic_order_cnt_lsb_minus4
        }
        1 => {
            r.bit()?; // delta_pic_order_always_zero_flag
            r.se()?; // offset_for_non_ref_pic
            r.se()?; // offset_for_top_to_bottom_field
            let cycle = r.ue()?;
            if cycle > 255 {
                return None;
            }
            for _ in 0..cycle {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?; // max_num_ref_frames
    r.bit()?; // gaps_in_frame_num_value_allowed_flag
    r.ue()?; // pic_width_in_mbs_minus1
    r.ue()?; // pic_height_in_map_units_minus1
    if r.bit()? == 0 {
        // frame_mbs_only_flag
        r.bit()?; // mb_adaptive_frame_field_flag
    }
    r.bit()?; // direct_8x8_inference_flag
    if r.bit()? == 1 {
        // frame_cropping_flag
        for _ in 0..4 {
            r.ue()?;
        }
    }
    let vui_flag = r.at;
    if r.bit()? == 0 {
        return Some(Layout {
            vui_flag,
            vui: None,
        });
    }
    if r.bit()? == 1 {
        // aspect_ratio_info_present_flag
        if r.bits(8)? == 255 {
            r.bits(32)?; // sar_width, sar_height
        }
    }
    if r.bit()? == 1 {
        // overscan_info_present_flag
        r.bit()?;
    }
    let signal_flag = r.at;
    let (mut video_format, mut full_range, mut color) = (None, false, None);
    if r.bit()? == 1 {
        video_format = Some(r.bits(3)?);
        full_range = r.bit()? == 1;
        if r.bit()? == 1 {
            // colour_description_present_flag; each tag is 8 bits.
            let mut tag = || r.bits(8).and_then(|v| u8::try_from(v).ok());
            color = Some(ColorTags {
                primaries: tag()?,
                transfer: tag()?,
                matrix: tag()?,
            });
        }
    }
    Some(Layout {
        vui_flag,
        vui: Some(Vui {
            signal_flag,
            after_signal: r.at,
            video_format,
            full_range,
            color,
        }),
    })
}

/// The colour tags an SPS NAL unit carries and its full-range flag; `None` for the tags when
/// it describes no colour. `None` when the SPS cannot be read.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "what the tests read a rewritten SPS back with")
)]
pub(crate) fn color(sps: &[u8]) -> Option<(Option<ColorTags>, bool)> {
    let layout = layout(&unescape(sps.get(1..)?))?;
    Some(
        layout
            .vui
            .map_or((None, false), |vui| (vui.color, vui.full_range)),
    )
}

/// `sps` (a whole NAL unit, header byte included) with its colour description set to `tags`,
/// limited range. Every other field is copied bit for bit; an SPS without a VUI gets one that
/// holds nothing else. `None` when the SPS cannot be read.
pub(crate) fn with_color(sps: &[u8], tags: ColorTags) -> Option<Vec<u8>> {
    let (&header, payload) = sps.split_first()?;
    let rbsp = unescape(payload);
    let layout = layout(&rbsp)?;
    // The data stops at the RBSP stop bit: the last bit set.
    let last = rbsp.iter().rposition(|byte| *byte != 0)?;
    let stop_bit = last * 8 + 7 - rbsp[last].trailing_zeros() as usize;

    let mut out = BitWriter::default();
    out.copy(&rbsp, 0, layout.vui_flag)?;
    out.bit(1); // vui_parameters_present_flag
    match &layout.vui {
        // The aspect ratio and overscan fields, as the encoder wrote them.
        Some(vui) => out.copy(&rbsp, layout.vui_flag + 1, vui.signal_flag)?,
        None => out.bits(0, 2),
    }
    out.bit(1); // video_signal_type_present_flag
    out.bits(
        layout
            .vui
            .as_ref()
            .and_then(|vui| vui.video_format)
            .unwrap_or(VIDEO_FORMAT_UNSPECIFIED),
        3,
    );
    out.bit(0); // video_full_range_flag: the pictures Caramel encodes are limited range
    out.bit(1); // colour_description_present_flag
    out.bits(u32::from(tags.primaries), 8);
    out.bits(u32::from(tags.transfer), 8);
    out.bits(u32::from(tags.matrix), 8);
    match &layout.vui {
        Some(vui) => out.copy(&rbsp, vui.after_signal, stop_bit)?,
        // chroma_loc_info, timing_info, nal_hrd, vcl_hrd, pic_struct, bitstream_restriction:
        // all absent.
        None => out.bits(0, 6),
    }
    out.bit(1); // rbsp_stop_one_bit; the writer pads the byte with zeros

    let mut nal = Vec::with_capacity(out.bytes.len() + 4);
    nal.push(header);
    escape(&out.bytes, &mut nal);
    Some(nal)
}

/// `true` when `nal`, a coded slice (NAL unit type 1 or 5), is a B slice. `None` when its
/// header cannot be read.
pub(crate) fn is_b_slice(nal: &[u8]) -> Option<bool> {
    // The two fields read here fit in the first bytes of the slice header.
    let head = unescape(nal.get(1..nal.len().min(17))?);
    let mut reader = BitReader::new(&head);
    reader.ue()?; // first_mb_in_slice
    // slice_type: 1 and 6 are B slices (table 7-6).
    Some(reader.ue()? % 5 == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BT709: ColorTags = ColorTags {
        primaries: 1,
        transfer: 1,
        matrix: 1,
    };
    const PAL: ColorTags = ColorTags {
        primaries: 5,
        transfer: 6,
        matrix: 5,
    };

    /// SPS written by libx264 (FFmpeg 6.1, 640x360, High profile) without any colour option:
    /// a VUI with timing and bitstream restriction, no video signal type.
    const X264_UNTAGGED: &[u8] = &[
        0x67, 0x64, 0x00, 0x1e, 0xac, 0xd9, 0x40, 0xa0, 0x2f, 0xf9, 0x70, 0x11, 0x00, 0x00, 0x03,
        0x00, 0x01, 0x00, 0x00, 0x03, 0x00, 0x32, 0x0f, 0x16, 0x2d, 0x96,
    ];
    /// The same encode with `-color_primaries bt470bg -color_trc smpte170m -colorspace bt470bg`.
    const X264_PAL: &[u8] = &[
        0x67, 0x64, 0x00, 0x1e, 0xac, 0xd9, 0x40, 0xa0, 0x2f, 0xf9, 0x70, 0x16, 0xa0, 0xa0, 0xc0,
        0xa8, 0x00, 0x00, 0x03, 0x00, 0x08, 0x00, 0x00, 0x03, 0x01, 0x90, 0x78, 0xb1, 0x6c, 0xb0,
    ];
    /// The same encode with BT.709 tags.
    const X264_BT709: &[u8] = &[
        0x67, 0x64, 0x00, 0x1e, 0xac, 0xd9, 0x40, 0xa0, 0x2f, 0xf9, 0x70, 0x16, 0xa0, 0x20, 0x20,
        0x28, 0x00, 0x00, 0x03, 0x00, 0x08, 0x00, 0x00, 0x03, 0x01, 0x90, 0x78, 0xb1, 0x6c, 0xb0,
    ];

    /// A Baseline SPS (profile 66, level 3.0, 640x368 cropped to 640x360) without a VUI.
    fn sps_without_vui() -> Vec<u8> {
        let mut w = BitWriter::default();
        w.bits(66, 8);
        w.bits(0, 8);
        w.bits(30, 8);
        let ue = |w: &mut BitWriter, value: u32| {
            let code = value + 1;
            let len = 32 - code.leading_zeros();
            w.bits(0, len - 1);
            w.bits(code, len);
        };
        ue(&mut w, 0); // seq_parameter_set_id
        ue(&mut w, 0); // log2_max_frame_num_minus4
        ue(&mut w, 2); // pic_order_cnt_type
        ue(&mut w, 1); // max_num_ref_frames
        w.bit(0); // gaps
        ue(&mut w, 39); // 640 / 16 - 1
        ue(&mut w, 22); // 368 / 16 - 1
        w.bit(1); // frame_mbs_only_flag
        w.bit(1); // direct_8x8_inference_flag
        w.bit(1); // frame_cropping_flag
        ue(&mut w, 0);
        ue(&mut w, 0);
        ue(&mut w, 0);
        ue(&mut w, 4); // bottom: 8 luma rows
        w.bit(0); // vui_parameters_present_flag
        w.bit(1); // stop bit
        let mut nal = vec![0x67];
        escape(&w.bytes, &mut nal);
        nal
    }

    #[test]
    fn the_x264_fixtures_say_what_ffmpeg_was_asked() {
        assert_eq!(color(X264_UNTAGGED), Some((None, false)));
        assert_eq!(color(X264_PAL), Some((Some(PAL), false)));
        assert_eq!(color(X264_BT709), Some((Some(BT709), false)));
    }

    /// x264 writes the same SPS whatever the tags, except for the tags: adding them to the
    /// untagged one must give the tagged ones byte for byte. That proves the fields after the
    /// colour description (timing, bitstream restriction) are carried over intact.
    #[test]
    fn tagging_an_untagged_sps_gives_what_x264_writes_with_the_tags() {
        // x264 writes video_format 5 (unspecified), which is what an added description gets.
        assert_eq!(with_color(X264_UNTAGGED, PAL).as_deref(), Some(X264_PAL));
        assert_eq!(
            with_color(X264_UNTAGGED, BT709).as_deref(),
            Some(X264_BT709)
        );
    }

    #[test]
    fn other_tags_are_replaced_and_the_same_tags_change_nothing() {
        assert_eq!(with_color(X264_PAL, BT709).as_deref(), Some(X264_BT709));
        assert_eq!(with_color(X264_BT709, PAL).as_deref(), Some(X264_PAL));
        assert_eq!(with_color(X264_BT709, BT709).as_deref(), Some(X264_BT709));
    }

    #[test]
    fn an_sps_without_a_vui_gets_one_that_only_describes_the_colour() {
        let sps = sps_without_vui();
        assert_eq!(color(&sps), Some((None, false)));
        let tagged = with_color(&sps, PAL).unwrap();
        assert_eq!(color(&tagged), Some((Some(PAL), false)));
        // Everything before the VUI flag is the same: profile, level, size and cropping.
        assert_eq!(tagged[..4], sps[..4]);
        let (before, after) = (unescape(&sps[1..]), unescape(&tagged[1..]));
        let flag = layout(&before).unwrap().vui_flag;
        assert_eq!(layout(&after).unwrap().vui_flag, flag);
        assert_eq!(before[..flag / 8], after[..flag / 8]);
        // Tagging again changes nothing.
        assert_eq!(with_color(&tagged, PAL), Some(tagged));
    }

    /// Tags full of zero bytes need emulation prevention bytes, which must come out again.
    #[test]
    fn zero_tags_survive_the_emulation_prevention() {
        let zeros = ColorTags {
            primaries: 0,
            transfer: 0,
            matrix: 0,
        };
        let tagged = with_color(X264_UNTAGGED, zeros).unwrap();
        assert!(
            !tagged
                .windows(3)
                .any(|w| w[0] == 0 && w[1] == 0 && w[2] < 3),
            "start code inside the SPS: {tagged:02x?}"
        );
        assert_eq!(color(&tagged), Some((Some(zeros), false)));
        assert_eq!(with_color(&tagged, BT709).as_deref(), Some(X264_BT709));
    }

    #[test]
    fn a_truncated_sps_is_refused() {
        for len in 0..X264_UNTAGGED.len().min(12) {
            assert_eq!(with_color(&X264_UNTAGGED[..len], BT709), None, "{len}");
        }
        assert_eq!(with_color(&[0x67, 0, 0, 0, 0], BT709), None);
    }

    #[test]
    fn b_slices_are_told_from_i_and_p_slices() {
        // first_mb_in_slice = 0 ("1"), then slice_type as ue(v).
        let slice = |slice_type: u32| {
            let mut w = BitWriter::default();
            w.bit(1);
            let code = slice_type + 1;
            let len = 32 - code.leading_zeros();
            w.bits(0, len - 1);
            w.bits(code, len);
            w.bits(0xFF, 8);
            let mut nal = vec![0x41];
            nal.extend_from_slice(&w.bytes);
            nal
        };
        for (slice_type, b) in [
            (0, false),
            (1, true),
            (2, false),
            (5, false),
            (6, true),
            (7, false),
        ] {
            assert_eq!(is_b_slice(&slice(slice_type)), Some(b), "type {slice_type}");
        }
        assert_eq!(is_b_slice(&[0x41]), None);
    }
}
