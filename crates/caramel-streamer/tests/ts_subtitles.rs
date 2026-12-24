//! Subtitles inside a transport stream (`CAR-379`): Blu-ray PGS and DVB subtitles written by
//! FFmpeg, and teletext pages written here and read by FFmpeg's libzvbi as well.

#[path = "../../caramel-probe/tests/support/bluray_disc.rs"]
mod disc;
#[path = "../../caramel-probe/tests/support/udf_image.rs"]
mod udf_image;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use caramel_streamer::{
    BitmapSubtitleCue, BitmapSubtitleKind, cue_text_without_references, read_bitmap_subtitle_cues,
    read_text_subtitle_cues,
};
use libpgs::pgs::{
    CompositionObject, CompositionState, DisplaySetBuilder, ObjectBitmap, PaletteEntry, PcsData,
    PdsData,
};
use tempfile::tempdir;

const WIDTH: u16 = 48;
const HEIGHT: u16 = 12;
/// When the picture shows and goes, in ms: both sides of a window's edge at 10 s.
const TIMES: [(u64, u64); 3] = [(1_500, 4_000), (9_000, 11_000), (14_000, 15_500)];

fn ffmpeg(args: &[&str]) {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A `.sup` file whose picture holds `colours` opaque greys next to transparent pixels.
fn sup(dir: &Path, colours: u8) -> PathBuf {
    let grey = |i: u8| 40 + (195 / u16::from(colours) * u16::from(i)) as u8;
    let mut entries = vec![PaletteEntry {
        id: 0,
        luminance: 16,
        cr: 128,
        cb: 128,
        alpha: 0,
    }];
    entries.extend((1..=colours).map(|id| PaletteEntry {
        id,
        luminance: grey(id),
        cr: 128,
        cb: 128,
        alpha: 255,
    }));
    let pixels: Vec<u8> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .map(|(x, y)| {
            // Runs of all lengths, with a hole.
            if x < 5 || (20..30).contains(&x) && y > 4 {
                0
            } else {
                1 + ((x / 3 + y) % u16::from(colours)) as u8
            }
        })
        .collect();
    let mut bytes = Vec::new();
    for (start, end) in TIMES {
        let show = DisplaySetBuilder::new(start * 90)
            .pcs(PcsData {
                video_width: 720,
                video_height: 576,
                composition_number: 0,
                composition_state: CompositionState::EpochStart,
                palette_only: false,
                palette_id: 0,
                objects: vec![CompositionObject {
                    object_id: 0,
                    window_id: 0,
                    x: 100,
                    y: 500,
                    crop: None,
                }],
            })
            .palette(PdsData {
                id: 0,
                version: 0,
                entries: entries.clone(),
            })
            .object(ObjectBitmap {
                id: 0,
                version: 0,
                width: WIDTH,
                height: HEIGHT,
                pixels: pixels.clone(),
            })
            .build()
            .unwrap();
        let clear = DisplaySetBuilder::new(end * 90)
            .pcs(PcsData {
                video_width: 720,
                video_height: 576,
                composition_number: 1,
                composition_state: CompositionState::Normal,
                palette_only: false,
                palette_id: 0,
                objects: Vec::new(),
            })
            .build()
            .unwrap();
        for segment in show.segments.iter().chain(&clear.segments) {
            bytes.extend(segment.to_bytes());
        }
    }
    let path = dir.join(format!("{colours}.sup"));
    fs::write(&path, bytes).unwrap();
    path
}

/// The recording: 20 s of picture and the subtitles of `sup`, written by FFmpeg as `codec`.
fn recording(dir: &Path, sup: &Path, codec: &str, name: &str) -> PathBuf {
    let path = dir.join(name);
    let m2ts = if name.ends_with(".m2ts") { "1" } else { "0" };
    ffmpeg(&[
        "-copyts",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x240:rate=25:duration=20",
        // Without it, FFmpeg's DVB subtitles do not go away.
        "-fix_sub_duration",
        "-i",
        sup.to_str().unwrap(),
        "-map",
        "0:v",
        "-map",
        "1:s",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-g",
        "25",
        "-bf",
        "0",
        "-c:s",
        codec,
        "-metadata:s:s:0",
        "language=fra",
        "-mpegts_m2ts_mode",
        m2ts,
        path.to_str().unwrap(),
    ]);
    path
}

/// The opaque pixels of a cue, at their place on the picture.
fn seen(cue: &BitmapSubtitleCue) -> BTreeMap<(u32, u32), u8> {
    let png = BASE64_STANDARD.decode(&cue.png_base64).unwrap();
    let image = image::load_from_memory(&png).unwrap().to_rgba8();
    image
        .enumerate_pixels()
        .filter(|(_, _, p)| p.0[3] > 128)
        .map(|(x, y, p)| ((u32::from(cue.x) + x, u32::from(cue.y) + y), p.0[0]))
        .collect()
}

/// The start of the file is that of its first timestamp: FFmpeg's video starts at 0 here.
fn assert_times(cues: &[BitmapSubtitleCue], expected: &[(u64, u64)]) {
    assert_eq!(cues.len(), expected.len(), "{cues:?}");
    for (cue, (start, end)) in cues.iter().zip(expected) {
        assert!(
            cue.start_ms.abs_diff(*start) <= 45 && cue.end_ms.abs_diff(*end) <= 45,
            "{}-{} instead of {start}-{end}",
            cue.start_ms,
            cue.end_ms
        );
    }
}

#[test]
fn the_pgs_subtitles_of_a_bluray_stream_are_those_of_the_sup_file() {
    let dir = tempdir().unwrap();
    let path = recording(dir.path(), &sup(dir.path(), 60), "copy", "film.m2ts");
    let read = |from, to| {
        let (kind, cues) = read_bitmap_subtitle_cues(&path, 0, from, to)
            .unwrap()
            .expect("a PGS track");
        assert_eq!(kind, BitmapSubtitleKind::Pgs);
        cues
    };
    let cues = read(0, 20_000);
    assert_times(&cues, &TIMES);
    let first = seen(&cues[0]);
    assert_eq!(
        first.len(),
        usize::from(WIDTH - 5) * usize::from(HEIGHT) - 10 * 7
    );
    assert!(first.contains_key(&(105, 500)) && !first.contains_key(&(104, 500)));
    assert_eq!(first, seen(&cues[2]));
    // The cue across 10 s is in both windows, whole.
    assert_times(&read(0, 10_000), &TIMES[..2]);
    assert_times(&read(10_000, 20_000), &TIMES[1..]);

    // Neither text, nor another track.
    assert_eq!(read_text_subtitle_cues(&path, 0, 0, 20_000).unwrap(), None);
    assert_eq!(
        read_bitmap_subtitle_cues(&path, 1, 0, 20_000).unwrap(),
        None
    );
}

/// A Blu-ray film cut in two (`CAR-380`), with subtitles in its second stream file only, in a
/// disc folder then in a disc image (`CAR-106`).
#[test]
fn the_subtitles_of_a_later_clip_are_read_at_their_time_in_the_film() {
    let dir = tempdir().unwrap();
    let first = dir.path().join("first.m2ts");
    #[rustfmt::skip]
    ffmpeg(&[
        "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=10",
        "-c:v", "libx264", "-preset", "ultrafast", "-g", "25", "-bf", "0",
        "-mpegts_m2ts_mode", "1", first.to_str().unwrap(),
    ]);
    let second = recording(dir.path(), &sup(dir.path(), 60), "copy", "second.m2ts");
    let start = |path: &Path| -> u32 {
        let output = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0"])
            .args(["-show_entries", "stream=start_pts", "-of", "csv=p=0"])
            .arg(path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let pts = text.split_whitespace().next().unwrap();
        pts.trim_matches(',').parse::<u32>().unwrap() / 2
    };
    let (a, b) = (start(&first), start(&second));
    let items: [disc::Item<'_>; 2] = [
        ("00001", a, a + 10 * disc::CLOCK, &[(0x1011, 0x1B, "")]),
        (
            "00002",
            b,
            b + 20 * disc::CLOCK,
            &[(0x1011, 0x1B, ""), (0x1200, 0x90, "fra")],
        ),
    ];
    let (first, second) = (fs::read(&first).unwrap(), fs::read(&second).unwrap());
    let root = dir.path().join("disc");
    let bdmv = disc::write_disc(
        &root,
        &[("00800.mpls", &items)],
        &[("00001", &first), ("00002", &second)],
    );
    let iso = dir.path().join("film.iso");
    fs::write(&iso, udf_image::udf(&root, udf_image::BLU_RAY)).unwrap();
    for film in [bdmv.join("PLAYLIST/00800.mpls"), iso] {
        let (_, cues) = read_bitmap_subtitle_cues(&film, 0, 0, 30_000)
            .unwrap()
            .expect("the PGS track of the second clip");
        assert_times(&cues, &TIMES.map(|(from, to)| (from + 10_000, to + 10_000)));
    }
}

#[test]
fn dvb_subtitles_have_the_pixels_of_the_picture_they_were_made_from() {
    let dir = tempdir().unwrap();
    let sup = sup(dir.path(), 2);
    let source = recording(dir.path(), &sup, "copy", "source.m2ts");
    let (_, expected) = read_bitmap_subtitle_cues(&source, 0, 0, 20_000)
        .unwrap()
        .unwrap();
    let path = recording(dir.path(), &sup, "dvbsub", "tv.ts");
    let (kind, cues) = read_bitmap_subtitle_cues(&path, 0, 0, 20_000)
        .unwrap()
        .expect("a DVB track");
    assert_eq!(kind, BitmapSubtitleKind::Dvb);
    assert_times(&cues, &TIMES);
    for (cue, expected) in cues.iter().zip(&expected) {
        assert_eq!((cue.canvas_width, cue.canvas_height), (720, 576));
        assert!(seen(cue).keys().eq(seen(expected).keys()));
    }
}

/// Writes bits, most significant first.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(&mut self, value: usize, count: u32) {
        self.0.extend((0..count).rev().map(|i| value >> i & 1 == 1));
    }

    fn bytes(&self) -> Vec<u8> {
        self.0
            .chunks(8)
            .map(|c| (0..8).fold(0, |b, i| b << 1 | u8::from(c.get(i) == Some(&true))))
            .collect()
    }
}

/// One line of pixels in the longest run codes of EN 300 743 § 7.2.5.2 for this depth.
fn dvb_line(pixels: &[u8], depth: u32) -> Vec<u8> {
    let mut b = Bits::default();
    for run in pixels.chunk_by(|a, b| a == b) {
        let (mut left, colour) = (run.len(), usize::from(run[0]));
        while left > 0 {
            let n = left.min(match depth {
                2 => 284,
                4 => 280,
                _ => 127,
            });
            b.put(
                0,
                if depth == 8 || colour == 0 || n > 3 {
                    depth
                } else {
                    0
                },
            );
            let mut done = n;
            match (depth, n, colour) {
                (8, _, 0) => b.put(n, 8),
                (8, ..) => {
                    b.put(0x80 | n, 8);
                    b.put(colour, 8);
                }
                (2, 29.., _) => {
                    b.put(0b0011, 4);
                    b.put(n - 29, 8);
                    b.put(colour, 2);
                }
                (2, 12..=27, _) => {
                    b.put(0b0010, 4);
                    b.put(n - 12, 4);
                    b.put(colour, 2);
                }
                (2, 4.., _) | (2, 3, 0) => {
                    done = n.min(10);
                    b.put(1, 1);
                    b.put(done - 3, 3);
                    b.put(colour, 2);
                }
                (2, 2, 0) => b.put(0b0001, 4),
                (2, 1, 0) => b.put(0b01, 2),
                (4, 25.., _) => {
                    b.put(0b1111, 4);
                    b.put(n - 25, 8);
                    b.put(colour, 4);
                }
                (4, 9..=24, _) => {
                    b.put(0b1110, 4);
                    b.put(n - 9, 4);
                    b.put(colour, 4);
                }
                (4, 3..=8, 0) => b.put(n - 2, 4),
                (4, 2, 0) => b.put(0b1101, 4),
                (4, 1, 0) => b.put(0b1100, 4),
                (4, 4.., _) => {
                    done = n.min(7);
                    b.put(0b10, 2);
                    b.put(done - 4, 2);
                    b.put(colour, 4);
                }
                // Too short for a run code: pixel by pixel.
                _ => (0..n).for_each(|_| b.put(colour, depth)),
            }
            left -= done;
        }
    }
    // End of the string.
    b.put(
        0,
        if depth == 8 {
            16
        } else if depth == 4 {
            8
        } else {
            6
        },
    );
    let kind = match depth {
        2 => 0x10,
        4 => 0x11,
        _ => 0x12,
    };
    [&[kind][..], &b.bytes(), &[0xF0]].concat()
}

const DVB_SIZE: (usize, usize) = (320, 16);

/// A display set of one region at 200, 400 whose pixels run through every length and colour.
fn dvb_unit(depth: u32) -> Vec<u8> {
    let (width, height) = DVB_SIZE;
    let colours = 1_usize << depth;
    let lines: Vec<Vec<u8>> = (0..height)
        .map(|y| {
            let mut line = Vec::new();
            let mut n = y * 7;
            while line.len() < width {
                let run = 1 + n * n % (3 + 9 * y);
                line.extend(std::iter::repeat_n((n * 5 % colours) as u8, run));
                n += 1;
            }
            // Short of the region's edge: there, FFmpeg only reads its own 8-bit strings, which
            // end with one zero byte instead of two.
            line.truncate(width - 1);
            dvb_line(&line, depth)
        })
        .collect();
    let field = |first: usize| lines.iter().skip(first).step_by(2).flatten().copied();
    let (top, bottom): (Vec<u8>, Vec<u8>) = (field(0).collect(), field(1).collect());
    let be = |v: usize| (v as u16).to_be_bytes();
    let depth_code = depth.ilog2() as u8;
    let mut region = vec![0, 0x08];
    region.extend([be(width), be(height)].concat());
    region.extend([depth_code << 5 | depth_code << 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let mut object = vec![0, 0, 0];
    object.extend([be(top.len()), be(bottom.len())].concat());
    object.extend([top, bottom].concat());
    let page = [&[30, 0x08, 0, 0][..], &be(200), &be(400)].concat();
    let mut out = vec![0x20, 0x00];
    for (kind, body) in [(0x10, page), (0x11, region), (0x13, object), (0x80, vec![])] {
        out.extend([0x0F, kind, 0, 1]);
        out.extend(be(body.len()));
        out.extend(body);
    }
    out.push(0xFF);
    out
}

#[test]
fn dvb_pixels_of_every_depth_decode_like_ffmpeg() {
    let dir = tempdir().unwrap();
    let video = plain_video(dir.path());
    for depth in [2, 4, 8] {
        let path = dir.path().join("dvb.ts");
        // Composition and ancillary page 1.
        let descriptor = [0x59, 8, b'f', b'r', b'a', 0x10, 0, 1, 0, 1];
        let unit = pes(2_000, &dvb_unit(depth));
        add_stream(&video, &path, &descriptor, &[(2_000, unit)]);
        let (_, cues) = read_bitmap_subtitle_cues(&path, 0, 0, 20_000)
            .unwrap()
            .expect("a DVB track");
        assert_eq!(cues.len(), 1);
        let cue = &cues[0];
        assert_eq!((cue.start_ms, cue.end_ms), (2_000, 32_000));
        assert_eq!((cue.x, cue.y), (200, 400));
        let png = BASE64_STANDARD.decode(&cue.png_base64).unwrap();
        let ours = image::load_from_memory(&png).unwrap().to_rgba8();

        // FFmpeg's picture of the subtitle over a grey background, two seconds later.
        let raw = dir.path().join("frame.rgb");
        ffmpeg(&[
            "-copyts",
            "-canvas_size",
            "720x576",
            // The standard's colours, not colours made up when the stream names none.
            "-compute_clut",
            "0",
            "-i",
            path.to_str().unwrap(),
            "-filter_complex",
            "color=c=0x808080:size=720x576:rate=25:duration=6,format=gbrp[b];\
             [b][0:s]overlay=format=gbrp,trim=start=4,format=rgb24",
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            raw.to_str().unwrap(),
        ]);
        let frame = fs::read(&raw).unwrap();
        assert_eq!(frame.len(), 720 * 576 * 3);
        let mut painted = 0;
        for (x, y, pixel) in ours.enumerate_pixels() {
            let at = ((400 + y as usize) * 720 + 200 + x as usize) * 3;
            let alpha = u32::from(pixel.0[3]);
            for c in 0..3 {
                let blended = (u32::from(pixel.0[c]) * alpha + 128 * (255 - alpha)) / 255;
                assert!(
                    blended.abs_diff(u32::from(frame[at + c])) <= 3,
                    "{depth} bits, {x} {y}: {pixel:?} but {:?}",
                    &frame[at..at + 3]
                );
            }
            painted += u32::from(alpha > 0);
        }
        assert!(painted > 1_000, "{painted}");
    }
}

/// A PES of a private stream (DVB subtitles, teletext) that fills whole TS packets.
fn pes(at_ms: u64, data: &[u8]) -> Vec<u8> {
    let pts = at_ms * 90;
    // A header of 45 bytes, as teletext asks, and FFh after the data to end on a packet.
    let header = 45_usize;
    let len = (header + data.len()).next_multiple_of(184);
    let mut out = vec![0, 0, 1, 0xBD];
    out.extend(
        u16::try_from(header - 6 + data.len())
            .unwrap()
            .to_be_bytes(),
    );
    out.extend([0x84, 0x80, u8::try_from(header - 9).unwrap()]);
    out.extend([
        0x21 | (pts >> 29) as u8 & 0x0E,
        (pts >> 22) as u8,
        (pts >> 14) as u8 | 1,
        (pts >> 7) as u8,
        (pts << 1) as u8 | 1,
    ]);
    out.resize(header, 0xFF);
    out.extend(data);
    out.resize(len, 0xFF);
    out
}

/// 20 s of picture whose timestamps start at 0.
fn plain_video(dir: &Path) -> PathBuf {
    let video = dir.join("video.ts");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x240:rate=25:duration=20",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-bf",
        "0",
        "-g",
        "25",
        "-muxdelay",
        "0",
        "-muxpreload",
        "0",
        video.to_str().unwrap(),
    ]);
    video
}

// --- Teletext --------------------------------------------------------------------------

fn hamming_8_4(value: u8) -> u8 {
    // EN 300 706 table 1.
    [
        0x15, 0x02, 0x49, 0x5E, 0x64, 0x73, 0x38, 0x2F, 0xD0, 0xC7, 0x8C, 0x9B, 0xA1, 0xB6, 0xFD,
        0xEA,
    ][usize::from(value)]
}

fn odd(byte: u8) -> u8 {
    if byte.count_ones() % 2 == 1 {
        byte
    } else {
        byte | 0x80
    }
}

/// The data unit of a teletext packet of magazine 8.
fn teletext_unit(row: u8, body: [u8; 40]) -> Vec<u8> {
    let mut out = vec![0x03, 44, 0xE8, 0xE4];
    let address = [hamming_8_4(row << 3 & 8), hamming_8_4(row >> 1)];
    out.extend(address.iter().chain(&body).map(|b| b.reverse_bits()));
    out
}

/// A PES with page 888 and its rows, or without any page; `national` is the alphabet's C12
/// C13 C14.
fn teletext_pes(at_ms: u64, national: u8, page: Option<&[(u8, &[u8])]>) -> Vec<u8> {
    let mut header = [odd(b' '); 40];
    let controls = (national >> 2 & 1) << 1 | (national >> 1 & 1) << 2 | (national & 1) << 3;
    for (byte, field) in header.iter_mut().zip([8, 8, 0, 8, 0, 8, 0, controls]) {
        *byte = hamming_8_4(field);
    }
    let mut units = Vec::new();
    if page.is_some() {
        units.push(teletext_unit(0, header));
    }
    for (row, text) in page.unwrap_or_default() {
        let mut body = [odd(b' '); 40];
        for (byte, c) in body.iter_mut().zip(*text) {
            *byte = odd(*c);
        }
        units.push(teletext_unit(*row, body));
    }
    // The header that ends the page: FFh is no page, only time to fill.
    let mut filler = [odd(b' '); 40];
    for (byte, field) in filler.iter_mut().zip([15, 15, 0, 0, 0, 0, 0, 0]) {
        *byte = hamming_8_4(field);
    }
    units.push(teletext_unit(0, filler));
    // Whole packets of 184 bytes: 4 units, the first one shortened by the header.
    while units.len() % 4 != 3 {
        let mut stuffing = vec![0xFF, 44];
        stuffing.resize(46, 0xFF);
        units.push(stuffing);
    }
    pes(at_ms, &[&[0x10][..], &units.concat()].concat())
}

fn crc32(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte) << 24, |crc, _| {
            crc << 1 ^ if crc >> 31 == 1 { 0x04C1_1DB7 } else { 0 }
        })
    })
}

const ADDED_PID: u16 = 0x0200;

/// Adds a private stream with this descriptor to a recording of FFmpeg that only holds a picture: each PES goes
/// in before the picture of its time.
fn add_stream(video: &Path, out: &Path, descriptor: &[u8], units: &[(u64, Vec<u8>)]) {
    let source = fs::read(video).unwrap();
    let mut written = Vec::new();
    let mut units = units.iter().peekable();
    let mut counter = 0_u8;
    let mut pictures = 0_u64;
    for packet in source.as_chunks::<188>().0 {
        let pid = u16::from_be_bytes([packet[1], packet[2]]) & 0x1FFF;
        let start = packet[1] & 0x40 != 0;
        if pid == 0x1000 {
            // The program map: its CRC goes, our stream and a new CRC come.
            let len = usize::from(u16::from_be_bytes([packet[6], packet[7]]) & 0x0FFF);
            let mut section = packet[5..8 + len - 4].to_vec();
            section.extend([0x06, 0xE0 | (ADDED_PID >> 8) as u8, ADDED_PID as u8]);
            section.extend([0xF0, descriptor.len() as u8]);
            section.extend(descriptor);
            let len = u16::try_from(section.len() - 3 + 4).unwrap();
            section[1..3].copy_from_slice(&(0xB000 | len).to_be_bytes());
            section.extend(crc32(&section).to_be_bytes());
            let mut packet = packet[..5].to_vec();
            packet.extend(section);
            packet.resize(188, 0xFF);
            written.extend(packet);
            continue;
        }
        if pid == 0x0100 && start {
            while let Some((_, pes)) = units.next_if(|(at_ms, _)| *at_ms <= pictures * 40) {
                for (i, part) in pes.chunks(184).enumerate() {
                    assert_eq!(part.len(), 184);
                    let first = if i == 0 { 0x40 } else { 0 };
                    written.extend([0x47, first | (ADDED_PID >> 8) as u8, ADDED_PID as u8]);
                    written.push(0x10 | counter);
                    written.extend(part);
                    counter = (counter + 1) & 0x0F;
                }
            }
            pictures += 1;
        }
        written.extend(packet);
    }
    assert!(units.next().is_none());
    fs::write(out, written).unwrap();
}

/// What FFmpeg's libzvbi reads in this character set region: start in ms and text; `None` when FFmpeg is built without it.
fn libzvbi_cues(path: &Path, region: u8) -> Option<Vec<(u64, String)>> {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-copyts"])
        .args(["-txt_format", "text", "-txt_page", "888"])
        .args(["-txt_default_region", &region.to_string(), "-i"])
        .arg(path)
        .args(["-map", "0:s:0", "-f", "srt", "-"])
        .output()
        .unwrap();
    if !output.status.success() {
        let decoders = Command::new("ffmpeg").arg("-decoders").output().unwrap();
        assert!(
            !String::from_utf8_lossy(&decoders.stdout).contains("libzvbi"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return None;
    }
    // The same letters under other codes: libzvbi has a character of its own for the sign of
    // the Turkish lira, and gives the Icelandic ð for the Croatian đ and ǎ and Í for the
    // Romanian ă and Î, ȩ for the Baltic ę.
    let text = String::from_utf8(output.stdout)
        .unwrap()
        .replace('\u{E800}', "₺")
        .replace('Ð', "Đ")
        .replace('ð', "đ")
        .replace('Ǎ', "Ă")
        .replace('ǎ', "ă")
        .replace('Í', "Î")
        .replace('ȩ', "ę");
    let mut cues: Vec<(u64, String)> = text
        .split("\n\n")
        .filter_map(|block| {
            let mut lines = block.trim().lines().skip(1);
            let time = lines.next()?.split(" --> ").next()?;
            let part = |range| time.get(range).and_then(|t: &str| t.parse::<u64>().ok());
            let (h, m, s, ms) = (part(0..2)?, part(3..5)?, part(6..8)?, part(9..12)?);
            let text: Vec<&str> = lines.map(str::trim).filter(|l| !l.is_empty()).collect();
            Some((((h * 60 + m) * 60 + s) * 1000 + ms, text.join("\n")))
        })
        .filter(|(_, text)| !text.is_empty())
        .collect();
    // A page sent again is a new cue for FFmpeg, the same one for Caramel.
    cues.dedup_by(|again, first| again.1 == first.1);
    Some(cues)
}

#[test]
fn teletext_subtitles_read_like_libzvbi() {
    let dir = tempdir().unwrap();
    let video = plain_video(dir.path());
    // Every character that changes with the country, between two letters.
    let national: &[u8] = b"\x0B\x0Ba#$@[\\]^_`{|}~z\x0A\x0A";
    let mut compared = 0;
    for (region, option, language) in [
        (0, 0, b"eng"),
        (0, 1, b"deu"),
        (0, 2, b"swe"),
        (0, 3, b"ita"),
        (0, 4, b"fra"),
        (0, 5, b"spa"),
        (0, 6, b"ces"),
        (8, 0, b"pol"),
        (16, 6, b"tur"),
        (24, 5, b"hrv"),
        (24, 7, b"ron"),
        (32, 2, b"est"),
        (32, 3, b"lav"),
    ] {
        let first: &[(u8, &[u8])] = &[(20, national), (22, b"\x0B\x0BHi you\x0A\x0A")];
        let second: &[(u8, &[u8])] = &[(22, b"  \x0D\x03\x0B\x0B<Fin> & <i>.\x0A\x0A")];
        // One PES per picture, as on air: libzvbi takes a gap for another channel.
        let units: Vec<(u64, Vec<u8>)> = (0..499)
            .map(|n| n * 40)
            .map(|at| {
                let page = match at {
                    1_000 | 2_000 => Some(first),
                    9_000 => Some(second),
                    3_000 | 12_000 => Some(&[][..]),
                    _ => None,
                };
                (at, teletext_pes(at, option, page))
            })
            .collect();
        let path = dir.path().join("teletext.ts");
        // Page 888 is the subtitle page (type 2).
        let descriptor = [&[0x56, 5][..], language, &[2 << 3, 0x88]].concat();
        add_stream(&video, &path, &descriptor, &units);

        let cues = read_text_subtitle_cues(&path, 0, 0, 20_000)
            .unwrap()
            .expect("a teletext track");
        let times: Vec<_> = cues.iter().map(|c| (c.start_ms, c.end_ms)).collect();
        assert_eq!(times, [(1_000, 3_000), (9_000, 12_000)]);
        assert!(cues[0].text.ends_with("z\nHi you"), "{}", cues[0].text);
        // Teletext has no markup: what looks like a tag is text, escaped for the web player.
        assert_eq!(cues[1].text, "&lt;Fin&gt; &amp; &lt;i&gt;.");
        assert_eq!(
            read_text_subtitle_cues(&path, 0, 5_000, 20_000)
                .unwrap()
                .unwrap(),
            cues[1..]
        );
        assert_eq!(
            read_bitmap_subtitle_cues(&path, 0, 0, 20_000).unwrap(),
            None
        );

        if let Some(expected) = libzvbi_cues(&path, region) {
            let ours: Vec<_> = cues
                .iter()
                .map(|c| (c.start_ms, cue_text_without_references(&c.text)))
                .collect();
            assert_eq!(ours, expected, "{}", String::from_utf8_lossy(language));
            compared += 1;
        }
    }
    if compared == 0 {
        eprintln!("FFmpeg has no libzvbi here: only Caramel's own reading was checked");
    }
}

/// Every character of the alphabets other than Latin. Hebrew is compared without its order:
/// libzvbi gives a row as it shows on screen, Caramel as it is read.
#[test]
fn teletext_in_other_alphabets_reads_like_libzvbi() {
    let dir = tempdir().unwrap();
    let video = plain_video(dir.path());
    let row = |codes: std::ops::RangeInclusive<u8>| -> Vec<u8> {
        b"\x0B\x0B".iter().copied().chain(codes).collect()
    };
    let rows = [row(0x21..=0x3F), row(0x40..=0x5F), row(0x60..=0x7E)];
    let page: Vec<(u8, &[u8])> = (18..).zip(rows.iter().map(Vec::as_slice)).collect();
    for (region, option, language) in [
        (32, 0, "mkd"),
        (32, 4, "rus"),
        (32, 5, "ukr"),
        (48, 7, "ell"),
        (80, 5, "heb"),
    ] {
        let units: Vec<(u64, Vec<u8>)> = (0..100)
            .map(|n| n * 40)
            .map(|at| {
                let page = match at {
                    1_000 => Some(&page[..]),
                    3_000 => Some(&[][..]),
                    _ => None,
                };
                (at, teletext_pes(at, option, page))
            })
            .collect();
        let path = dir.path().join("teletext.ts");
        let descriptor = [&[0x56, 5][..], language.as_bytes(), &[2 << 3, 0x88]].concat();
        add_stream(&video, &path, &descriptor, &units);

        let cues = read_text_subtitle_cues(&path, 0, 0, 20_000)
            .unwrap()
            .expect("a teletext track");
        let ours: Vec<_> = cues
            .iter()
            .map(|c| (c.start_ms, cue_text_without_references(&c.text)))
            .collect();
        assert_eq!(ours.len(), 1, "{language}");
        assert_eq!(ours[0].1.lines().count(), 3, "{language}");
        let Some(mut expected) = libzvbi_cues(&path, region) else {
            eprintln!("FFmpeg has no libzvbi here: {language} was not compared");
            continue;
        };
        for (_, text) in &mut expected {
            // libzvbi writes the Russian й as the Macedonian ѝ, and the Ukrainian ї as a
            // Latin ï.
            *text = text.replace('Ѝ', "Й").replace('ѝ', "й").replace('ï', "ї");
        }
        if language == "heb" {
            let sorted = |cues: &[(u64, String)]| -> Vec<(u64, Vec<char>)> {
                let sort = |text: &String| {
                    let mut chars: Vec<char> = text.chars().collect();
                    chars.sort_unstable();
                    chars
                };
                cues.iter().map(|(at, text)| (*at, sort(text))).collect()
            };
            assert_eq!(sorted(&ours), sorted(&expected));
        } else {
            assert_eq!(ours, expected, "{language}");
        }
    }
}

/// A stream with two languages: each one is a track, with its own page.
#[test]
fn every_language_of_a_teletext_stream_is_a_track() {
    let dir = tempdir().unwrap();
    let video = plain_video(dir.path());
    let page = |page: u8, text: &[u8]| {
        let mut pes = teletext_pes(1_000, 0, Some(&[(20, text)]));
        // Page 888 becomes page 8 and these two digits, after the PES and packet headers.
        let digit = pes
            .windows(8)
            .position(|w| w[..4] == [0x03, 44, 0xE8, 0xE4])
            .unwrap()
            + 6;
        pes[digit] = hamming_8_4(page & 15).reverse_bits();
        pes[digit + 1] = hamming_8_4(page >> 4).reverse_bits();
        pes
    };
    let units = vec![
        (1_000, page(0x88, b"\x0B\x0BHello\x0A\x0A")),
        (1_040, page(0x89, b"\x0B\x0BHallo\x0A\x0A")),
    ];
    let path = dir.path().join("two.ts");
    let descriptor = [&[0x56, 10][..], b"eng\x10\x88", b"nld\x10\x89"].concat();
    add_stream(&video, &path, &descriptor, &units);

    let probed = caramel_probe::probe_file(&path).unwrap();
    let subtitles: Vec<_> = probed
        .tracks
        .iter()
        .filter(|t| t.kind == caramel_core::models::TrackKind::Subtitle)
        .map(|t| (t.stream_index, t.language.as_deref()))
        .collect();
    assert_eq!(subtitles, [(1, Some("eng")), (5_000, Some("nld"))]);
    for (ordinal, text) in ["Hello", "Hallo"].into_iter().enumerate() {
        let cues = read_text_subtitle_cues(&path, ordinal, 0, 20_000)
            .unwrap()
            .unwrap();
        let texts: Vec<_> = cues.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, [text]);
    }
    assert_eq!(read_text_subtitle_cues(&path, 2, 0, 20_000).unwrap(), None);
}
