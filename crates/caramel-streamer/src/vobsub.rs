//! DVD subtitles (VobSub, Matroska `S_VOBSUB`): one subpicture unit (SPU) per block, turned
//! into an RGBA bitmap for the web player's canvas.
//!
//! An SPU holds a 2-bit-per-pixel picture, run-length coded in nibbles with its two video
//! fields stored apart, and a list of display control sequences (start, stop, the four
//! palette entries and their transparency, the picture's place on screen). The 16-colour
//! palette and the picture size come from the track's `CodecPrivate`, a copy of the `.idx`
//! file header (`size: 720x576`, `palette: 000000, ffffff, …`).
//!
//! Everything a file declares is bounded: offsets are checked against the packet, the
//! picture is at most [`MAX_PICTURE_PIXELS`], and the run-length decoder never writes past it.

/// One DVD frame tick of a control sequence delay: 1024 / 90 000 s.
const DELAY_TICK_NUM: u64 = 1024;
const DELAY_TICK_DEN: u64 = 90;

/// Largest picture accepted. DVDs are 720×576 at most; HD rips stay under 1920×1080.
pub const MAX_PICTURE_PIXELS: usize = 1920 * 1080;

/// Most control sequences read from one packet (real ones hold two: start and stop).
const MAX_CONTROL_SEQUENCES: usize = 64;

/// The track-wide settings from the `.idx` header kept in `CodecPrivate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VobSubHeader {
    /// Size of the picture the subtitles are placed on (`size:` line), when given.
    pub size: Option<(u16, u16)>,
    /// The 16 RGB colours the packets pick their four colours from.
    pub palette: [[u8; 3]; 16],
}

impl Default for VobSubHeader {
    fn default() -> Self {
        // A readable fallback when a file has no palette: black, white and greys.
        let mut palette = [[0u8; 3]; 16];
        for (i, entry) in palette.iter_mut().enumerate() {
            let v = u8::try_from(i * 17).unwrap_or(u8::MAX);
            *entry = [v, v, v];
        }
        palette[1] = [255, 255, 255];
        Self {
            size: None,
            palette,
        }
    }
}

/// Reads the `size:` and `palette:` lines of an `.idx` header.
#[must_use]
pub fn parse_idx_header(codec_private: &[u8]) -> VobSubHeader {
    let text = String::from_utf8_lossy(codec_private);
    let mut header = VobSubHeader::default();
    for line in text.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "size" => {
                if let Some((w, h)) = value.trim().split_once('x')
                    && let (Ok(w), Ok(h)) = (w.trim().parse::<u16>(), h.trim().parse::<u16>())
                    && w > 0
                    && h > 0
                {
                    header.size = Some((w, h));
                }
            }
            "palette" => {
                for (slot, hex) in header.palette.iter_mut().zip(value.split(',')) {
                    if let Ok(rgb) = u32::from_str_radix(hex.trim(), 16) {
                        let [_, r, g, b] = rgb.to_be_bytes();
                        *slot = [r, g, b];
                    }
                }
            }
            _ => {}
        }
    }
    header
}

/// One decoded subpicture: an RGBA bitmap and where and when it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubPicture {
    /// Milliseconds after the packet's time when the picture appears.
    pub start_delay_ms: u64,
    /// Milliseconds after the packet's time when it goes away, when the packet says so.
    pub stop_delay_ms: Option<u64>,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    /// `width * height * 4` bytes, row by row.
    pub rgba: Vec<u8>,
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn delay_ms(ticks: u16) -> u64 {
    u64::from(ticks) * DELAY_TICK_NUM / DELAY_TICK_DEN
}

/// The settings gathered from a packet's control sequences.
#[derive(Debug, Default)]
struct Controls {
    start: Option<u64>,
    stop: Option<u64>,
    /// Palette index of pixel values 0..=3.
    colors: [u8; 4],
    /// Opacity of pixel values 0..=3, 0 (clear) to 15 (solid): the most solid ones given,
    /// so a fade in or out shows the picture itself.
    alpha: [u8; 4],
    /// When `alpha` was given, and when the picture was then made clear for good.
    alpha_at: u64,
    cleared: Option<u64>,
    area: Option<Area>,
    fields: Option<(u16, u16)>,
}

impl Controls {
    /// Whether `alpha` is now the opacity the picture is drawn with.
    fn set_alpha(&mut self, alpha: [u8; 4], at: u64) -> bool {
        let opacity = |alpha: [u8; 4]| alpha.iter().map(|&a| u16::from(a)).sum::<u16>();
        let (new, current) = (opacity(alpha), opacity(self.alpha));
        if new == 0 && current > 0 && at > self.alpha_at {
            self.cleared.get_or_insert(at);
            return false;
        }
        if new > 0 {
            self.cleared = None;
        }
        let kept = new >= current || at == self.alpha_at;
        if kept {
            self.alpha = alpha;
            self.alpha_at = at;
        }
        kept
    }

    /// When the picture goes: at the stop command or once it is clear, whichever is first.
    fn end(&self) -> Option<u64> {
        self.stop.into_iter().chain(self.cleared).min()
    }
}

/// Where a subpicture sits on the video, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Area {
    /// Number of pixels a decode of this area allocates.
    #[must_use]
    pub fn pixels(self) -> usize {
        usize::from(self.width) * usize::from(self.height)
    }
}

/// What a packet's control sequences say, read without touching its pixels: enough to
/// decide whether the packet is worth decoding with [`decode_spu_layout`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpuLayout {
    /// Milliseconds after the packet's time when the picture appears.
    pub start_delay_ms: u64,
    /// Milliseconds after the packet's time when it goes away, when the packet says so.
    pub stop_delay_ms: Option<u64>,
    pub area: Area,
    colors: [u8; 4],
    alpha: [u8; 4],
    /// Where the control sequences start (the pixel data ends there).
    control_at: usize,
    /// Byte offsets of the top and bottom fields.
    fields: (usize, usize),
}

fn read_controls(data: &[u8], first: usize) -> Option<Controls> {
    let mut controls = Controls::default();
    let mut at = first;
    for _ in 0..MAX_CONTROL_SEQUENCES {
        let delay = delay_ms(be16(data, at)?);
        let next = usize::from(be16(data, at + 2)?);
        let mut cmd_at = at + 4;
        // The colours of this sequence, and whether the picture is drawn as it says: a disc
        // may reset the colours when it makes the picture clear.
        let mut colors = None;
        let mut drawn = controls.cleared.is_none();
        loop {
            let cmd = *data.get(cmd_at)?;
            cmd_at += 1;
            match cmd {
                0x00 | 0x01 => controls.start = Some(controls.start.unwrap_or(delay)),
                0x02 => controls.stop = Some(delay),
                0x03 => {
                    let b = data.get(cmd_at..cmd_at + 2)?;
                    colors = Some([b[1] & 0x0f, b[1] >> 4, b[0] & 0x0f, b[0] >> 4]);
                    cmd_at += 2;
                }
                0x04 => {
                    let b = data.get(cmd_at..cmd_at + 2)?;
                    drawn =
                        controls.set_alpha([b[1] & 0x0f, b[1] >> 4, b[0] & 0x0f, b[0] >> 4], delay);
                    cmd_at += 2;
                }
                0x05 => {
                    let b = data.get(cmd_at..cmd_at + 6)?;
                    let x1 = (u16::from(b[0]) << 4) | u16::from(b[1] >> 4);
                    let x2 = (u16::from(b[1] & 0x0f) << 8) | u16::from(b[2]);
                    let y1 = (u16::from(b[3]) << 4) | u16::from(b[4] >> 4);
                    let y2 = (u16::from(b[4] & 0x0f) << 8) | u16::from(b[5]);
                    controls.area = (x2 >= x1 && y2 >= y1).then(|| Area {
                        x: x1,
                        y: y1,
                        width: x2 - x1 + 1,
                        height: y2 - y1 + 1,
                    });
                    cmd_at += 6;
                }
                0x06 => {
                    controls.fields = Some((be16(data, cmd_at)?, be16(data, cmd_at + 2)?));
                    cmd_at += 4;
                }
                // Colour changes inside the picture (karaoke-like): skipped, the base colours
                // stay. Its own length comes first.
                0x07 => {
                    let len = usize::from(be16(data, cmd_at)?);
                    cmd_at = cmd_at.checked_add(len)?;
                }
                0xff => break,
                // An unknown command has no known length: stop reading this sequence.
                _ => break,
            }
        }
        if drawn && let Some(colors) = colors {
            controls.colors = colors;
        }
        if next <= at || next >= data.len() {
            break;
        }
        at = next;
    }
    Some(controls)
}

/// Reads 4-bit values from a byte slice.
struct Nibbles<'a> {
    data: &'a [u8],
    /// Position in nibbles.
    pos: usize,
    /// Nibble where this field's data ends.
    end: usize,
}

impl Nibbles<'_> {
    fn next(&mut self) -> Option<u16> {
        if self.pos >= self.end {
            return None;
        }
        let byte = *self.data.get(self.pos / 2)?;
        let value = if self.pos.is_multiple_of(2) {
            byte >> 4
        } else {
            byte & 0x0f
        };
        self.pos += 1;
        Some(u16::from(value))
    }

    fn align_to_byte(&mut self) {
        self.pos = self.pos.div_ceil(2) * 2;
    }

    /// One run: (length, pixel value); length 0 means "to the end of the line".
    fn run(&mut self) -> Option<(usize, u8)> {
        let mut v = self.next()?;
        if v < 0x4 {
            v = (v << 4) | self.next()?;
            if v < 0x10 {
                v = (v << 4) | self.next()?;
                if v < 0x40 {
                    v = (v << 4) | self.next()?;
                }
            }
        }
        Some((usize::from(v >> 2), u8::try_from(v & 0x3).ok()?))
    }
}

/// Decodes the lines of one field (every other line, from `first_line`) into `pixels`.
///
/// Data that ends early leaves the lines after it at pixel value 0, the background: a line
/// of text with its bottom missing is still worth more to the viewer than no line at all.
fn decode_field(
    data: &[u8],
    start: usize,
    end: usize,
    width: usize,
    height: usize,
    first_line: usize,
    pixels: &mut [u8],
) {
    let mut nibbles = Nibbles {
        data,
        pos: start * 2,
        end: end * 2,
    };
    let mut line = first_line;
    while line < height {
        let row = &mut pixels[line * width..(line + 1) * width];
        let mut x = 0;
        while x < width {
            let Some((len, value)) = nibbles.run() else {
                return;
            };
            let len = if len == 0 {
                width - x
            } else {
                len.min(width - x)
            };
            row[x..x + len].fill(value);
            x += len;
        }
        nibbles.align_to_byte();
        line += 2;
    }
}

/// Reads where and when one SPU packet shows, without decoding its pixels.
///
/// Returns `None` for a packet without a picture area, larger than any DVD picture, or
/// whose offsets do not hold together.
#[must_use]
pub fn read_spu_layout(packet: &[u8]) -> Option<SpuLayout> {
    let data = spu_data(packet)?;
    let control_at = usize::from(be16(data, 2)?);
    if control_at < 4 || control_at >= data.len() {
        return None;
    }
    let controls = read_controls(data, control_at)?;
    let area = controls.area?;
    if area.pixels() > MAX_PICTURE_PIXELS {
        return None;
    }
    let (top, bottom) = controls.fields?;
    let (top, bottom) = (usize::from(top), usize::from(bottom));
    if top < 4 || bottom < 4 || top >= control_at || bottom >= control_at {
        return None;
    }
    Some(SpuLayout {
        start_delay_ms: controls.start.unwrap_or(0),
        stop_delay_ms: controls.end(),
        area,
        colors: controls.colors,
        alpha: controls.alpha,
        control_at,
        fields: (top, bottom),
    })
}

/// The bytes the packet's own size field covers.
fn spu_data(packet: &[u8]) -> Option<&[u8]> {
    let size = usize::from(be16(packet, 0)?);
    packet.get(..size.min(packet.len()))
}

/// Decodes the pixels of a packet whose `layout` [`read_spu_layout`] returned, with
/// `header`'s palette. Allocates `layout.area.pixels() * 5` bytes.
///
/// Returns `None` when the picture is fully clear (a clearing packet).
#[must_use]
pub fn decode_spu_layout(
    packet: &[u8],
    layout: &SpuLayout,
    header: &VobSubHeader,
) -> Option<SubPicture> {
    #[cfg(test)]
    DECODES.with(|count| count.set(count.get() + 1));
    let data = spu_data(packet)?;
    let width = usize::from(layout.area.width);
    let height = usize::from(layout.area.height);
    let (top, bottom) = layout.fields;
    let control_at = layout.control_at;

    let mut values = vec![0u8; layout.area.pixels()];
    // Each field runs until the other one starts, or until the control sequences.
    let top_end = if bottom > top { bottom } else { control_at };
    let bottom_end = if top > bottom { top } else { control_at };
    decode_field(data, top, top_end, width, height, 0, &mut values);
    decode_field(data, bottom, bottom_end, width, height, 1, &mut values);

    let mut rgba = Vec::with_capacity(values.len() * 4);
    let mut visible = false;
    for value in values {
        let v = usize::from(value);
        let alpha = layout.alpha[v] * 17;
        visible |= alpha > 0;
        let [r, g, b] = header.palette[usize::from(layout.colors[v])];
        rgba.extend_from_slice(&[r, g, b, alpha]);
    }
    if !visible {
        return None;
    }
    Some(SubPicture {
        start_delay_ms: layout.start_delay_ms,
        stop_delay_ms: layout.stop_delay_ms,
        x: layout.area.x,
        y: layout.area.y,
        width: layout.area.width,
        height: layout.area.height,
        rgba,
    })
}

#[cfg(test)]
thread_local! {
    static DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Pixel decodes run on this thread since [`reset_decode_count`] (tests only).
#[cfg(test)]
pub(crate) fn decode_count() -> usize {
    DECODES.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn reset_decode_count() {
    DECODES.with(|count| count.set(0));
}

/// Decodes one SPU packet into its picture with `header`'s palette:
/// [`read_spu_layout`] then [`decode_spu_layout`].
///
/// Returns `None` for a packet that shows nothing (no picture, a clearing packet) or that
/// does not hold together.
#[must_use]
pub fn decode_spu(packet: &[u8], header: &VobSubHeader) -> Option<SubPicture> {
    let layout = read_spu_layout(packet)?;
    decode_spu_layout(packet, &layout, header)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes nibbles, then pads to a byte.
    #[derive(Default)]
    struct NibbleWriter {
        bytes: Vec<u8>,
        half: bool,
    }

    impl NibbleWriter {
        fn push(&mut self, nibble: u8) {
            if self.half {
                *self.bytes.last_mut().expect("byte") |= nibble & 0x0f;
            } else {
                self.bytes.push(nibble << 4);
            }
            self.half = !self.half;
        }

        /// Writes a run in the shortest DVD form.
        fn run(&mut self, len: u16, value: u8) {
            let v = (len << 2) | u16::from(value);
            let nibbles = if len == 0 {
                4
            } else if len < 4 {
                1
            } else if len < 16 {
                2
            } else if len < 64 {
                3
            } else {
                4
            };
            for i in (0..nibbles).rev() {
                self.push(((v >> (i * 4)) & 0x0f) as u8);
            }
        }

        fn end_line(&mut self) {
            self.half = false;
        }
    }

    /// Builds an SPU of `rows` (each a list of runs), placed at (x, y), shown for `stop` ticks.
    fn spu(x: u16, y: u16, width: u16, rows: &[Vec<(u16, u8)>], stop_ticks: u16) -> Vec<u8> {
        let mut top = NibbleWriter::default();
        let mut bottom = NibbleWriter::default();
        for (i, row) in rows.iter().enumerate() {
            let w = if i % 2 == 0 { &mut top } else { &mut bottom };
            for &(len, value) in row {
                w.run(len, value);
            }
            w.end_line();
        }
        let top_at = 4u16;
        let bottom_at = top_at + top.bytes.len() as u16;
        let control_at = bottom_at + bottom.bytes.len() as u16;
        let x2 = x + width - 1;
        let y2 = y + rows.len() as u16 - 1;
        let mut ctrl = Vec::new();
        // First sequence: start now with colours, alpha, area, fields.
        let second_at = control_at + 4 + 1 + 3 + 3 + 7 + 5 + 1;
        ctrl.extend_from_slice(&0u16.to_be_bytes());
        ctrl.extend_from_slice(&second_at.to_be_bytes());
        ctrl.push(0x01);
        // Pixel 0 → palette 0, 1 → 1, 2 → 2, 3 → 3.
        ctrl.extend_from_slice(&[0x03, 0x32, 0x10]);
        // Pixel 0 clear, the others solid.
        ctrl.extend_from_slice(&[0x04, 0xff, 0xf0]);
        ctrl.push(0x05);
        ctrl.extend_from_slice(&[
            (x >> 4) as u8,
            (((x & 0x0f) << 4) as u8) | (x2 >> 8) as u8,
            x2 as u8,
            (y >> 4) as u8,
            (((y & 0x0f) << 4) as u8) | (y2 >> 8) as u8,
            y2 as u8,
        ]);
        ctrl.push(0x06);
        ctrl.extend_from_slice(&top_at.to_be_bytes());
        ctrl.extend_from_slice(&bottom_at.to_be_bytes());
        ctrl.push(0xff);
        // Second sequence: stop, and points at itself (last one).
        ctrl.extend_from_slice(&stop_ticks.to_be_bytes());
        ctrl.extend_from_slice(&second_at.to_be_bytes());
        ctrl.extend_from_slice(&[0x02, 0xff]);

        let mut out = vec![0, 0];
        out.extend_from_slice(&control_at.to_be_bytes());
        out.extend_from_slice(&top.bytes);
        out.extend_from_slice(&bottom.bytes);
        assert_eq!(out.len(), usize::from(control_at));
        out.extend_from_slice(&ctrl);
        let size = out.len() as u16;
        out[..2].copy_from_slice(&size.to_be_bytes());
        out
    }

    fn header() -> VobSubHeader {
        parse_idx_header(
            b"# VobSub index file, v7\nsize: 720x576\npalette: 000000, ffffff, 808080, ff0000, \
              000000, 000000, 000000, 000000, 000000, 000000, 000000, 000000, 000000, 000000, \
              000000, 000000\n",
        )
    }

    #[test]
    fn the_idx_header_gives_the_picture_size_and_the_palette() {
        let h = header();
        assert_eq!(h.size, Some((720, 576)));
        assert_eq!(h.palette[1], [255, 255, 255]);
        assert_eq!(h.palette[3], [255, 0, 0]);
        assert_eq!(parse_idx_header(b"").size, None);
    }

    #[test]
    fn a_packet_becomes_a_bitmap_with_its_place_colours_and_duration() {
        // 6×4: lines alternate between the two fields; each long run uses a longer code.
        let rows = vec![
            vec![(2, 1), (0, 0)],
            vec![(6, 3)],
            vec![(1, 2), (5, 1)],
            vec![(0, 2)],
        ];
        // 220 ticks ≈ 2.5 s.
        let packet = spu(100, 400, 6, &rows, 220);
        let pic = decode_spu(&packet, &header()).expect("picture");
        assert_eq!((pic.x, pic.y, pic.width, pic.height), (100, 400, 6, 4));
        assert_eq!(pic.start_delay_ms, 0);
        assert_eq!(pic.stop_delay_ms, Some(220 * 1024 / 90));
        let px = |x: usize, y: usize| &pic.rgba[(y * 6 + x) * 4..(y * 6 + x) * 4 + 4];
        assert_eq!(px(0, 0), [255, 255, 255, 255]);
        assert_eq!(px(2, 0), [0, 0, 0, 0], "pixel 0 is clear");
        assert_eq!(px(5, 1), [255, 0, 0, 255]);
        assert_eq!(px(0, 2), [128, 128, 128, 255]);
        assert_eq!(px(3, 2), [255, 255, 255, 255]);
        assert_eq!(px(4, 3), [128, 128, 128, 255], "run to the end of the line");
    }

    #[test]
    fn long_runs_use_the_four_nibble_code() {
        let rows = vec![vec![(100, 1), (0, 0)], vec![(0, 1)]];
        let packet = spu(0, 0, 200, &rows, 10);
        let pic = decode_spu(&packet, &header()).expect("picture");
        let alpha = |x: usize, y: usize| pic.rgba[(y * 200 + x) * 4 + 3];
        assert_eq!(alpha(99, 0), 255);
        assert_eq!(alpha(100, 0), 0);
        assert_eq!(alpha(199, 1), 255);
    }

    #[test]
    fn a_packet_that_shows_nothing_or_lies_about_its_sizes_is_refused() {
        // Only clear pixels.
        let packet = spu(0, 0, 4, &[vec![(0, 0)], vec![(0, 0)]], 10);
        assert_eq!(decode_spu(&packet, &header()), None);

        let good = spu(0, 0, 4, &[vec![(0, 1)], vec![(0, 1)]], 10);
        // Control sequences said to start past the packet.
        let mut bad = good.clone();
        bad[2..4].copy_from_slice(&0xfff0u16.to_be_bytes());
        assert_eq!(decode_spu(&bad, &header()), None);
        // Cut short anywhere: never a panic.
        for len in 0..good.len() {
            let mut cut = good[..len].to_vec();
            if cut.len() >= 2 {
                cut[..2].copy_from_slice(&(len as u16).to_be_bytes());
            }
            let _ = decode_spu(&cut, &header());
        }
    }

    /// `packet` with its last control sequence (the stop) replaced by these ones, each a
    /// delay in ticks and its commands.
    fn with_sequences(mut packet: Vec<u8>, sequences: &[(u16, &[u8])]) -> Vec<u8> {
        packet.truncate(packet.len() - 6);
        for (i, (ticks, commands)) in sequences.iter().enumerate() {
            let at = packet.len();
            let last = i + 1 == sequences.len();
            let next = if last { at } else { at + 5 + commands.len() };
            packet.extend_from_slice(&ticks.to_be_bytes());
            packet.extend_from_slice(&(next as u16).to_be_bytes());
            packet.extend_from_slice(commands);
            packet.push(0xff);
        }
        let size = packet.len() as u16;
        packet[..2].copy_from_slice(&size.to_be_bytes());
        packet
    }

    #[test]
    fn a_picture_made_clear_later_shows_until_then() {
        let ms = |ticks: u64| Some(ticks * 1024 / 90);
        let packet = || spu(0, 0, 4, &[vec![(0, 1)], vec![(0, 1)]], 10);
        let shown = |sequences: &[(u16, &[u8])]| {
            let picture = decode_spu(&with_sequences(packet(), sequences), &header());
            picture.map(|p| (p.stop_delay_ms, p.rgba[3]))
        };
        const CLEAR: &[u8] = &[0x04, 0, 0];
        const HALF: &[u8] = &[0x04, 0x88, 0x80];
        const SOLID: &[u8] = &[0x04, 0xff, 0xf0];
        // Made clear with no stop, before the stop, and after it.
        assert_eq!(shown(&[(100, CLEAR)]), Some((ms(100), 255)));
        assert_eq!(shown(&[(100, CLEAR), (200, &[0x02])]), Some((ms(100), 255)));
        assert_eq!(shown(&[(100, &[0x02]), (200, CLEAR)]), Some((ms(100), 255)));
        // A fade out keeps the solid picture, a fade in ends with it.
        assert_eq!(shown(&[(80, HALF), (100, CLEAR)]), Some((ms(100), 255)));
        assert_eq!(
            shown(&[(0, HALF), (5, SOLID), (100, &[0x02])]),
            Some((ms(100), 255))
        );
        // Clear for a moment only: it shows until its stop.
        assert_eq!(
            shown(&[(50, CLEAR), (60, SOLID), (100, &[0x02])]),
            Some((ms(100), 255))
        );
        // The colours reset together with the transparency are not those of the picture, in
        // either order; a change of colours alone is.
        let colour = |sequences: &[(u16, &[u8])]| {
            let picture = decode_spu(&with_sequences(packet(), sequences), &header());
            picture.map(|p| [p.rgba[0], p.rgba[1], p.rgba[2]])
        };
        let own = colour(&[(100, CLEAR)]);
        assert_eq!(colour(&[(100, &[0x03, 0, 0, 0x04, 0, 0])]), own);
        assert_eq!(colour(&[(100, &[0x04, 0, 0, 0x03, 0, 0])]), own);
        assert_eq!(colour(&[(100, CLEAR), (110, &[0x03, 0, 0])]), own);
        assert_ne!(colour(&[(50, &[0x03, 0, 0]), (100, CLEAR)]), own);
        // Clear from the first moment: a packet that shows nothing.
        assert_eq!(shown(&[(0, CLEAR), (100, &[0x02])]), None);
    }

    #[test]
    fn a_field_that_ends_early_keeps_the_lines_it_has() {
        // Four white lines, then the bottom field (lines 1 and 3) is said to start at its
        // second line: line 1 gets what is left and line 3 has no data.
        let rows = vec![vec![(0, 1)]; 4];
        let mut packet = spu(0, 0, 4, &rows, 10);
        let area = [0x05, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03];
        let at = packet.windows(7).position(|w| w == area).expect("area");
        let bottom = at + 7 + 3;
        assert_eq!(packet[bottom..bottom + 2], [0, 8]);
        packet[bottom + 1] = 10;
        let picture = decode_spu(&packet, &header()).expect("the rest of the picture");
        let alpha: Vec<u8> = (0..4).map(|y| picture.rgba[y * 4 * 4 + 3]).collect();
        assert_eq!(alpha, [255, 255, 255, 0]);
    }

    #[test]
    fn a_picture_larger_than_any_dvd_is_refused() {
        let mut packet = spu(0, 0, 4, &[vec![(0, 1)], vec![(0, 1)]], 10);
        // Rewrite the area to 4096×4096 (x2 = y2 = 0xfff).
        let at = packet
            .windows(1)
            .position(|w| w[0] == 0x05)
            .expect("area command");
        packet[at + 1..at + 7].copy_from_slice(&[0x00, 0x0f, 0xff, 0x00, 0x0f, 0xff]);
        assert_eq!(decode_spu(&packet, &header()), None);
    }
}
