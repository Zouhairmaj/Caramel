//! DVB bitmap subtitles (ETSI EN 300 743), the subtitles of most European TV recordings
//! (`CAR-379`), decoded into timed RGBA PNG cues like Blu-ray PGS.
//!
//! A page is made of regions (a bitmap and a place on the picture), a region of objects
//! (run-length coded pixels), and colours come from tables (CLUTs). All of them stay in memory
//! until the page changes, so a later unit may only send what is new.
//!
//! Not read: objects sent as text, and the compressed pixel blocks and 3D offsets of the
//! latest versions of the standard.

use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;

use crate::subtitles::{BitmapSubtitleCue, encode_rgba_png, ycbcr_to_rgba};

/// Most pixels the regions of a page may hold together (two UHD pictures).
const MAX_PAGE_PIXELS: usize = 2 * 3840 * 2160;
/// Most work one request may do, whatever the stream says to repaint: pixels written, bytes
/// of objects read, and names of regions and objects looked up.
const PIXEL_BUDGET: usize = 512 * 1024 * 1024;
/// Most pixels one request may turn into PNG images.
const PNG_PIXEL_BUDGET: usize = 64 * 1024 * 1024;
/// What a tiny image counts for in that budget: its own cost is not in its pixels.
const MIN_PNG_COST: usize = 1024;
/// A page that gives no time to go is taken down after this long.
const DEFAULT_TIMEOUT_MS: u64 = 4_000;

type Palette = [[u8; 4]; 256];

/// A colour table, in the three depths a region may use.
#[derive(Debug, Clone)]
struct Clut {
    two: Palette,
    four: Palette,
    eight: Palette,
}

#[derive(Debug, Default)]
struct Region {
    width: usize,
    height: usize,
    /// Bits per pixel: 2, 4 or 8.
    depth: u8,
    clut: u8,
    pixels: Vec<u8>,
    /// Objects painted in this region, with their place in it.
    objects: Vec<(u16, usize, usize)>,
}

/// Reads bits, most significant first; `None` past the end.
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl BitReader<'_> {
    fn read(&mut self, count: u32) -> Option<usize> {
        let mut value = 0;
        for _ in 0..count {
            let byte = *self.data.get(self.pos / 8)?;
            value = value << 1 | usize::from(byte >> (7 - self.pos % 8) & 1);
            self.pos += 1;
        }
        Some(value)
    }
}

/// The run that comes next in a pixel string: its length and its colour. `Some(None)` at the
/// end of the string.
fn next_run(b: &mut BitReader<'_>, depth: u8) -> Option<Option<(usize, u8)>> {
    let bits = u32::from(depth);
    let color = b.read(bits)?;
    let (run, color) = if color != 0 {
        (1, color)
    } else {
        match depth {
            2 => {
                if b.read(1)? == 1 {
                    (b.read(3)? + 3, b.read(2)?)
                } else if b.read(1)? == 1 {
                    (1, 0)
                } else {
                    match b.read(2)? {
                        0 => return Some(None),
                        1 => (2, 0),
                        2 => (b.read(4)? + 12, b.read(2)?),
                        _ => (b.read(8)? + 29, b.read(2)?),
                    }
                }
            }
            4 => {
                if b.read(1)? == 0 {
                    match b.read(3)? {
                        0 => return Some(None),
                        run => (run + 2, 0),
                    }
                } else if b.read(1)? == 0 {
                    (b.read(2)? + 4, b.read(4)?)
                } else {
                    match b.read(2)? {
                        0 => (1, 0),
                        1 => (2, 0),
                        2 => (b.read(4)? + 9, b.read(4)?),
                        _ => (b.read(8)? + 25, b.read(4)?),
                    }
                }
            }
            _ => {
                let coloured = b.read(1)? == 1;
                let run = b.read(7)?;
                match (coloured, run) {
                    (false, 0) => return Some(None),
                    (false, run) => (run, 0),
                    (true, run) => (run, b.read(8)?),
                }
            }
        }
    };
    Some(Some((run, u8::try_from(color).ok()?)))
}

/// Decodes the subtitle units of one DVB stream, in file order.
pub(crate) struct Decoder {
    /// Page numbers of this subtitle in the stream; every page when unknown.
    pages: Option<(u16, u16)>,
    window: (u64, u64),
    /// Size of the picture the places refer to, and where the subtitles' window starts in it.
    display: (u16, u16),
    origin: (u16, u16),
    regions: HashMap<u8, Region>,
    cluts: HashMap<u8, Clut>,
    /// The regions shown, with their place on the picture.
    shown: Vec<(u8, u16, u16)>,
    timeout_ms: u64,
    budget: usize,
    png_budget: usize,
    /// On screen since the last unit; their end is not final.
    open: Vec<BitmapSubtitleCue>,
    cues: Vec<BitmapSubtitleCue>,
}

impl Decoder {
    pub(crate) fn new(pages: Option<(u16, u16)>, start_ms: u64, end_ms: u64) -> Self {
        Self {
            pages,
            window: (start_ms, end_ms),
            display: (720, 576),
            origin: (0, 0),
            regions: HashMap::new(),
            cluts: HashMap::new(),
            shown: Vec::new(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            budget: PIXEL_BUDGET,
            png_budget: PNG_PIXEL_BUDGET,
            open: Vec::new(),
            cues: Vec::new(),
        }
    }

    /// The cues that show during the window.
    pub(crate) fn finish(mut self) -> Vec<BitmapSubtitleCue> {
        self.close(u64::MAX, &mut []);
        let (start, end) = self.window;
        self.cues
            .retain(|c| c.end_ms > start && c.start_ms < end && c.end_ms > c.start_ms);
        self.cues.sort_by_key(|c| c.start_ms);
        self.cues
    }

    /// Reads one PES payload shown at `at_ms`.
    pub(crate) fn push(&mut self, at_ms: u64, data: &[u8]) {
        // data_identifier 0x20, then the subtitle stream number, always 0.
        let Some(mut rest) = data.strip_prefix(&[0x20, 0x00]) else {
            return;
        };
        let mut changed = false;
        while let [0x0F, kind, p0, p1, l0, l1, tail @ ..] = rest {
            let page = u16::from_be_bytes([*p0, *p1]);
            let len = usize::from(u16::from_be_bytes([*l0, *l1]));
            let Some((body, next)) = tail.split_at_checked(len) else {
                break;
            };
            rest = next;
            if self
                .pages
                .is_some_and(|(own, shared)| page != own && page != shared)
            {
                continue;
            }
            // A damaged segment is left out; the ones after it still count.
            let read = match kind {
                0x10 => self.page_composition(body),
                0x11 => self.region_composition(body),
                0x12 => self.clut_definition(body),
                0x13 => self.object_data(body),
                0x14 => self.display_definition(body),
                _ => None,
            };
            changed |= read.is_some();
        }
        if changed {
            self.show(at_ms);
        }
    }

    fn page_composition(&mut self, body: &[u8]) -> Option<()> {
        let (&[timeout, flags], regions) = body.split_first_chunk::<2>()?;
        self.timeout_ms = match timeout {
            0 => DEFAULT_TIMEOUT_MS,
            seconds => u64::from(seconds) * 1000,
        };
        // Acquisition point or mode change: everything is sent again.
        if flags >> 2 & 3 != 0 {
            self.regions.clear();
            self.cluts.clear();
        }
        self.shown = regions
            .as_chunks::<6>()
            .0
            .iter()
            .map(|r| {
                (
                    r[0],
                    u16::from_be_bytes([r[2], r[3]]),
                    u16::from_be_bytes([r[4], r[5]]),
                )
            })
            .collect();
        Some(())
    }

    fn region_composition(&mut self, body: &[u8]) -> Option<()> {
        let (h, mut objects) = body.split_first_chunk::<10>()?;
        let id = h[0];
        let fill = h[1] >> 3 & 1 == 1;
        let width = usize::from(u16::from_be_bytes([h[2], h[3]]));
        let height = usize::from(u16::from_be_bytes([h[4], h[5]]));
        let (depth, background) = match h[6] >> 2 & 7 {
            1 => (2, h[9] >> 2 & 3),
            2 => (4, h[9] >> 4),
            3 => (8, h[8]),
            _ => return None,
        };
        self.budget = self.budget.checked_sub(self.regions.len())?;
        let others: usize = self
            .regions
            .iter()
            .filter(|(other, _)| **other != id)
            .map(|(_, r)| r.pixels.len())
            .sum();
        let size = width * height;
        if size == 0 || others + size > MAX_PAGE_PIXELS {
            self.regions.remove(&id);
            return None;
        }
        let region = self.regions.entry(id).or_default();
        let resized = (region.width, region.height, region.depth) != (width, height, depth);
        if fill || resized {
            self.budget = self.budget.checked_sub(size)?;
            region.pixels.clear();
            region.pixels.resize(size, background);
        }
        region.width = width;
        region.height = height;
        region.depth = depth;
        region.clut = h[7];
        region.objects.clear();
        while let [i0, i1, x0, x1, y0, y1, tail @ ..] = objects {
            let place = |high: u8, low: u8| usize::from(high & 0x0F) << 8 | usize::from(low);
            region.objects.push((
                u16::from_be_bytes([*i0, *i1]),
                place(*x0, *x1),
                place(*y0, *y1),
            ));
            // Character objects carry two more bytes: their colours.
            let colours = if matches!(x0 >> 6, 1 | 2) { 2 } else { 0 };
            objects = tail.get(colours..).unwrap_or_default();
        }
        Some(())
    }

    fn clut_definition(&mut self, body: &[u8]) -> Option<()> {
        let (&[id, _version], mut entries) = body.split_first_chunk::<2>()?;
        if !self.cluts.contains_key(&id) {
            self.budget = self.budget.checked_sub(3 * 256)?;
        }
        let clut = self.cluts.entry(id).or_insert_with(Clut::standard);
        while let [entry, flags, tail @ ..] = entries {
            let (y, cr, cb, t, used) = if flags & 1 == 1 {
                let v = tail.get(..4)?;
                (v[0], v[1], v[2], v[3], 4)
            } else {
                let v = tail.get(..2)?;
                (
                    v[0] & 0xFC,
                    (v[0] & 3) << 6 | v[1] >> 6 << 4,
                    v[1] << 2 & 0xF0,
                    v[1] << 6,
                    2,
                )
            };
            entries = &tail[used..];
            // A luminance of 0 stands for full transparency.
            let colour = if y == 0 {
                [0; 4]
            } else {
                ycbcr_to_rgba(y, cb, cr, 255 - t, false)
            };
            for (depth_flag, table) in [
                (0x80, &mut clut.two),
                (0x40, &mut clut.four),
                (0x20, &mut clut.eight),
            ] {
                if flags & depth_flag != 0 {
                    table[usize::from(*entry)] = colour;
                }
            }
        }
        Some(())
    }

    fn object_data(&mut self, body: &[u8]) -> Option<()> {
        let (h, data) = body.split_first_chunk::<7>()?;
        let id = u16::from_be_bytes([h[0], h[1]]);
        if h[2] >> 2 & 3 != 0 {
            return None; // text or compressed pixels
        }
        let keep_ones = h[2] >> 1 & 1 == 1;
        let top_len = usize::from(u16::from_be_bytes([h[3], h[4]]));
        let bottom_len = usize::from(u16::from_be_bytes([h[5], h[6]]));
        let top = data.get(..top_len)?;
        // An empty second field repeats the first one.
        let bottom = match bottom_len {
            0 => top,
            len => data.get(top_len..top_len + len)?,
        };
        // Every object named on the page is compared with this one.
        let named: usize = self.regions.values().map(|r| 1 + r.objects.len()).sum();
        self.budget = self.budget.checked_sub(named)?;
        for region in self.regions.values_mut() {
            for at in 0..region.objects.len() {
                let (object, x, y) = region.objects[at];
                if object == id {
                    for (field, line) in [(top, y), (bottom, y + 1)] {
                        // Reading costs too: a region may name the same object many times.
                        self.budget = self.budget.checked_sub(field.len())?;
                        region.paint(field, x, line, keep_ones, &mut self.budget);
                    }
                }
            }
        }
        Some(())
    }

    fn display_definition(&mut self, body: &[u8]) -> Option<()> {
        let (h, window) = body.split_first_chunk::<5>()?;
        let size = |high: u8, low: u8| u16::from_be_bytes([high, low]).saturating_add(1);
        self.display = (size(h[1], h[2]), size(h[3], h[4]));
        self.origin = if h[0] >> 3 & 1 == 1 {
            let w = window.get(..8)?;
            (
                u16::from_be_bytes([w[0], w[1]]),
                u16::from_be_bytes([w[4], w[5]]),
            )
        } else {
            (0, 0)
        };
        Some(())
    }

    /// Ends what was on screen at `at_ms`, except the pictures `next` shows again, which go on.
    fn close(&mut self, at_ms: u64, next: &mut [BitmapSubtitleCue]) {
        for mut cue in self.open.drain(..) {
            let same = next.iter_mut().find(|n| {
                (n.x, n.y, n.width, n.height) == (cue.x, cue.y, cue.width, cue.height)
                    && n.png_base64 == cue.png_base64
                    && cue.end_ms >= at_ms
                    && cue.start_ms < n.start_ms
            });
            if let Some(same) = same {
                same.start_ms = cue.start_ms;
                continue;
            }
            cue.end_ms = cue.end_ms.min(at_ms);
            self.cues.push(cue);
        }
    }

    /// Puts the page as it is now on screen.
    fn show(&mut self, at_ms: u64) {
        let end_ms = at_ms.saturating_add(self.timeout_ms);
        let mut next = Vec::new();
        let left = self.budget.checked_sub(self.shown.len());
        self.budget = left.unwrap_or(0);
        // Pages outside the window only change what is in memory.
        if left.is_some() && at_ms < self.window.1 && end_ms > self.window.0 {
            for &(id, x, y) in &self.shown {
                let Some(region) = self.regions.get(&id) else {
                    continue;
                };
                let Some(left) = self
                    .png_budget
                    .checked_sub(region.pixels.len().max(MIN_PNG_COST))
                else {
                    break;
                };
                self.png_budget = left;
                let standard;
                let clut = match self.cluts.get(&region.clut) {
                    Some(clut) => clut,
                    None => {
                        standard = Clut::standard();
                        &standard
                    }
                };
                let table = match region.depth {
                    2 => &clut.two,
                    4 => &clut.four,
                    _ => &clut.eight,
                };
                let rgba: Vec<u8> = region
                    .pixels
                    .iter()
                    .flat_map(|p| table[usize::from(*p)])
                    .collect();
                // Nothing to see: an empty region is how some channels clear the picture.
                if rgba.iter().skip(3).step_by(4).all(|alpha| *alpha == 0) {
                    continue;
                }
                let (Ok(width), Ok(height)) =
                    (u16::try_from(region.width), u16::try_from(region.height))
                else {
                    continue;
                };
                let Some(png) = encode_rgba_png(&rgba, u32::from(width), u32::from(height)) else {
                    continue;
                };
                let (x, y) = (
                    x.saturating_add(self.origin.0),
                    y.saturating_add(self.origin.1),
                );
                next.push(BitmapSubtitleCue {
                    start_ms: at_ms,
                    end_ms,
                    canvas_width: self.display.0.max(x.saturating_add(width)),
                    canvas_height: self.display.1.max(y.saturating_add(height)),
                    x,
                    y,
                    width,
                    height,
                    png_base64: BASE64_STANDARD.encode(&png),
                });
            }
        }
        self.close(at_ms, &mut next);
        self.open = next;
    }
}

impl Region {
    /// Paints one field of an object: every other line from `line`.
    fn paint(
        &mut self,
        mut data: &[u8],
        left: usize,
        mut line: usize,
        keep_ones: bool,
        budget: &mut usize,
    ) {
        // How narrower pixels map to the region's own depth, unless the stream changes it.
        let mut two_to_four = [0x0, 0x7, 0x8, 0xF];
        let mut two_to_eight = [0x00, 0x77, 0x88, 0xFF];
        let mut four_to_eight: [u8; 16] =
            std::array::from_fn(|i| u8::try_from(i * 0x11).unwrap_or(0xFF));
        let mut x = left;
        while let [kind, tail @ ..] = data {
            data = tail;
            let depth = match kind {
                0x10 => 2,
                0x11 => 4,
                0x12 => 8,
                0x20 => {
                    let Some((map, tail)) = data.split_first_chunk::<2>() else {
                        return;
                    };
                    two_to_four = [map[0] >> 4, map[0] & 15, map[1] >> 4, map[1] & 15];
                    data = tail;
                    continue;
                }
                0x21 => {
                    let Some((map, tail)) = data.split_first_chunk::<4>() else {
                        return;
                    };
                    two_to_eight = *map;
                    data = tail;
                    continue;
                }
                0x22 => {
                    let Some((map, tail)) = data.split_first_chunk::<16>() else {
                        return;
                    };
                    four_to_eight = *map;
                    data = tail;
                    continue;
                }
                0xF0 => {
                    x = left;
                    line += 2;
                    continue;
                }
                _ => return,
            };
            if depth > self.depth {
                return; // not allowed by the standard
            }
            let mut bits = BitReader { data, pos: 0 };
            loop {
                // FFmpeg ends its 8-bit strings with one zero byte, not two. Read as a run,
                // the end of the line that follows would go past the region.
                if depth == 8
                    && x == self.width
                    && data
                        .get(bits.pos / 8..)
                        .is_some_and(|d| d.starts_with(&[0x00, 0xF0]))
                {
                    bits.pos += 8;
                    break;
                }
                let (run, colour) = match next_run(&mut bits, depth) {
                    Some(Some(run)) => run,
                    Some(None) => break,
                    None => return,
                };
                if line < self.height && x < self.width && !(keep_ones && colour == 1) {
                    let colour = match (depth, self.depth) {
                        (2, 4) => two_to_four[usize::from(colour & 3)],
                        (2, 8) => two_to_eight[usize::from(colour & 3)],
                        (4, 8) => four_to_eight[usize::from(colour & 15)],
                        _ => colour,
                    };
                    let from = line * self.width + x;
                    let to = from + run.min(self.width - x);
                    let Some(left) = budget.checked_sub(to - from) else {
                        return;
                    };
                    *budget = left;
                    self.pixels[from..to].fill(colour);
                }
                x += run;
            }
            data = data.get(bits.pos.div_ceil(8)..).unwrap_or_default();
        }
    }
}

impl Clut {
    /// The colours of a table before the stream changes them (EN 300 743 § 10).
    fn standard() -> Self {
        // One component of an entry: full steps for its bit of each group of three.
        let mix = |i: usize, bit: usize, base: u8, low: u8, high: u8| {
            base + if i >> bit & 1 == 1 { low } else { 0 }
                + if i >> (bit + 4) & 1 == 1 { high } else { 0 }
        };
        let rgb = |i: usize, base, low, high, alpha| {
            [
                mix(i, 0, base, low, high),
                mix(i, 1, base, low, high),
                mix(i, 2, base, low, high),
                alpha,
            ]
        };
        let mut two = [[0; 4]; 256];
        two[1] = [255, 255, 255, 255];
        two[2] = [0, 0, 0, 255];
        two[3] = [127, 127, 127, 255];
        let four = std::array::from_fn(|i| match i {
            0 | 16.. => [0; 4],
            1..8 => rgb(i, 0, 255, 0, 255),
            _ => rgb(i, 0, 127, 0, 255),
        });
        let eight = std::array::from_fn(|i| match (i, i & 0x88) {
            (0, _) => [0; 4],
            (1..8, _) => rgb(i, 0, 255, 0, 63),
            (_, 0x00) => rgb(i, 0, 85, 170, 255),
            (_, 0x08) => rgb(i, 0, 85, 170, 127),
            (_, 0x80) => rgb(i, 127, 43, 85, 255),
            _ => rgb(i, 0, 43, 85, 255),
        });
        Self { two, four, eight }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(kind: u8, page: u16, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0x0F, kind];
        out.extend(page.to_be_bytes());
        out.extend(u16::try_from(body.len()).unwrap().to_be_bytes());
        out.extend(body);
        out
    }

    fn unit(segments: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0x20, 0x00];
        out.extend(segments.concat());
        out.push(0xFF);
        out
    }

    /// Region 1 (8 × 2 pixels, 4 bits, table 0) at 100, 200 with object 7 in its corner.
    fn page(timeout: u8) -> Vec<u8> {
        segment(0x10, 1, &[timeout, 0x04, 1, 0, 0, 100, 0, 200])
    }
    fn region(depth: u8) -> Vec<u8> {
        let header = [1, 0x08, 0, 8, 0, 2, depth << 2, 0, 0, 0];
        segment(0x11, 1, &[&header[..], &[0, 7, 0, 0, 0, 0]].concat())
    }
    fn object(pixels: &[u8]) -> Vec<u8> {
        let len = u8::try_from(pixels.len()).unwrap();
        segment(0x13, 1, &[&[0, 7, 0, 0, len, 0, 0][..], pixels].concat())
    }
    /// White 3 times, then the end of the string, in 4-bit codes.
    const THREE_WHITE: [u8; 4] = [0x11, 0x77, 0x70, 0x00];

    fn pixels(cue: &BitmapSubtitleCue) -> Vec<[u8; 4]> {
        let png = BASE64_STANDARD.decode(&cue.png_base64).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        img.pixels().map(|p| p.0).collect()
    }

    const WHITE: [u8; 4] = [255; 4];
    const CLEAR: [u8; 4] = [0; 4];

    #[test]
    fn a_page_shows_until_the_next_one_or_its_timeout() {
        let shown = unit(&[page(5), region(2), object(&THREE_WHITE)]);
        let empty = unit(&[segment(0x10, 1, &[5, 0x04])]);
        let mut d = Decoder::new(Some((1, 1)), 0, 60_000);
        d.push(1_000, &shown);
        d.push(3_000, &empty);
        d.push(10_000, &shown);
        let cues = d.finish();
        let times: Vec<_> = cues.iter().map(|c| (c.start_ms, c.end_ms)).collect();
        assert_eq!(times, [(1_000, 3_000), (10_000, 15_000)]);
        let cue = &cues[0];
        assert_eq!((cue.x, cue.y, cue.width, cue.height), (100, 200, 8, 2));
        assert_eq!((cue.canvas_width, cue.canvas_height), (720, 576));
        // The second field is empty: the first one is repeated.
        let row = [WHITE, WHITE, WHITE, CLEAR, CLEAR, CLEAR, CLEAR, CLEAR];
        assert_eq!(pixels(cue), [row, row].concat());

        // Another service's page, and a window without this one.
        let mut other = Decoder::new(Some((2, 2)), 0, 60_000);
        other.push(1_000, &shown);
        assert!(other.finish().is_empty());
        let mut later = Decoder::new(None, 20_000, 60_000);
        later.push(1_000, &shown);
        assert!(later.finish().is_empty());
    }

    #[test]
    fn a_page_sent_again_is_one_cue() {
        let shown = unit(&[page(5), region(2), object(&THREE_WHITE)]);
        let mut d = Decoder::new(None, 0, 60_000);
        for at in [1_000, 3_000, 5_000] {
            d.push(at, &shown);
        }
        let cues = d.finish();
        assert_eq!(cues.len(), 1);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (1_000, 10_000));
    }

    #[test]
    fn narrow_pixels_go_through_the_map_of_the_region() {
        // 2-bit string `01 01 00 0 0 00` in a 4-bit region: colour 1 becomes 7 (white).
        let mut d = Decoder::new(None, 0, 60_000);
        d.push(0, &unit(&[page(5), region(2), object(&[0x10, 0x50, 0x00])]));
        let cues = d.finish();
        assert_eq!(pixels(&cues[0])[..3], [WHITE, WHITE, CLEAR]);
    }

    #[test]
    fn colours_come_from_the_stream_and_places_from_its_window() {
        // Entry 7 of the 4-bit table: full range, half transparent grey.
        let clut = segment(0x12, 1, &[0, 0, 7, 0x41, 126, 128, 128, 127]);
        // A 1920 × 1080 picture whose subtitle window starts at 240, 60.
        let size = [0x08, 0x07, 0x7F, 0x04, 0x37];
        let window = [0, 240, 0x06, 0x8F, 0, 60, 0x03, 0xFB];
        let display = segment(0x14, 1, &[&size[..], &window].concat());
        let mut d = Decoder::new(None, 0, 60_000);
        d.push(
            0,
            &unit(&[display, page(5), region(2), clut, object(&THREE_WHITE)]),
        );
        let cue = &d.finish()[0];
        assert_eq!((cue.canvas_width, cue.canvas_height), (1920, 1080));
        assert_eq!((cue.x, cue.y), (340, 260));
        assert_eq!(pixels(cue)[0], [128, 128, 128, 128]);
    }

    #[test]
    fn a_region_that_names_an_object_thousands_of_times_costs_a_bounded_work() {
        // 10 000 places outside the region for one object of 60 000 bytes, again and again.
        let mut body = region(1)[6..16].to_vec();
        for _ in 0..10_000 {
            body.extend([0, 7, 0x0F, 0xFF, 0x0F, 0xFF]);
        }
        let object = [&[0, 7, 0, 0xEA, 0x60, 0, 0][..], &vec![0x20; 60_000]].concat();
        let unit = unit(&[page(5), segment(0x11, 1, &body), segment(0x13, 1, &object)]);
        let mut d = Decoder::new(None, 0, 60_000);
        for at in 0..100 {
            d.push(at, &unit);
        }
        assert!(d.budget < 60_000, "{}", d.budget);
    }

    #[test]
    fn looking_up_names_counts_even_when_nothing_matches() {
        // One region that names 10 000 objects, none of them sent; a page of 10 000 regions,
        // none of them defined.
        let mut body = region(1)[6..16].to_vec();
        body.extend([0, 1, 0, 0, 0, 0].repeat(10_000));
        let mut places = vec![5, 0x04];
        places.extend([9, 0, 0, 0, 0, 0].repeat(10_000));
        let mut d = Decoder::new(None, 0, 60_000);
        d.push(0, &unit(&[page(5), segment(0x11, 1, &body)]));
        let before = d.budget;
        d.push(1, &unit(&vec![object(&[0xF0]); 100]));
        assert!(before - d.budget >= 100 * 10_000);
        let before = d.budget;
        d.push(2, &unit(&[segment(0x10, 1, &places)]));
        assert!(before - d.budget >= 10_000);
        // Nothing left: no more work, and no panic.
        d.budget = 0;
        d.push(3, &unit(&[page(5), region(1), object(&[0xF0])]));
        assert_eq!(d.budget, 0);
        d.finish();
    }

    #[test]
    fn damaged_units_are_left_out_without_a_huge_allocation() {
        let good = unit(&[page(5), region(2), object(&THREE_WHITE)]);
        for cut in 0..good.len() {
            let mut d = Decoder::new(None, 0, 60_000);
            d.push(0, &good[..cut]);
            d.finish();
        }
        // 65535 × 65535 pixels.
        let huge = segment(0x11, 1, &[1, 8, 0xFF, 0xFF, 0xFF, 0xFF, 3 << 2, 0, 0, 0]);
        let mut d = Decoder::new(None, 0, 60_000);
        d.push(0, &unit(&[page(5), huge, object(&THREE_WHITE)]));
        assert!(d.regions.is_empty());
        assert!(d.finish().is_empty());
    }
}
