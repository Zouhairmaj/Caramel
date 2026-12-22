//! Writes fake Blu-ray disc folders for tests (`CAR-179`): `index.bdmv`, `MovieObject.bdmv`,
//! playlists (`.mpls`), clip information (`.clpi`) and stream files, in the layouts
//! `libbluray` reads, so that FFmpeg's `bluray:` input opens them too.
//!
//! Shared by the probe's unit tests, its integration tests and the scanner's tests
//! (`#[path]`), so it is not part of any crate's API.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// One stream of a play item: PID, coding type and language (`""` for none).
pub type Stream<'a> = (u16, u8, &'a str);

/// One play item: clip, start and end (45 kHz ticks) and streams.
pub type Item<'a> = (&'a str, u32, u32, &'a [Stream<'a>]);

/// Ticks per second of the playlist clock.
pub const CLOCK: u32 = 45_000;

fn u16_of(n: usize) -> [u8; 2] {
    u16::try_from(n).expect("test data fits").to_be_bytes()
}

fn u32_of(n: usize) -> [u8; 4] {
    u32::try_from(n).expect("test data fits").to_be_bytes()
}

fn u8_of(n: usize) -> u8 {
    u8::try_from(n).expect("test data fits")
}

fn is_video(coding: u8) -> bool {
    matches!(coding, 0x02 | 0x1B | 0x24 | 0xEA)
}

fn is_subtitle(coding: u8) -> bool {
    matches!(coding, 0x90 | 0x92)
}

/// The attributes of a stream, as in a playlist's STN table and in a clip's program info.
fn attributes(coding: u8, language: &str, clip_info: bool) -> Vec<u8> {
    let mut attr = vec![coding];
    if is_video(coding) {
        attr.push(0x61); // 1080p, 24 Hz
        if clip_info {
            attr.extend_from_slice(&[0; 4]);
        }
    } else if coding == 0x90 {
        attr.extend_from_slice(language.as_bytes());
    } else {
        attr.push(0x31); // 5.1, 48 kHz (audio) or character code (text subtitles)
        attr.extend_from_slice(language.as_bytes());
    }
    attr
}

/// A `.mpls` playlist with one chapter mark per item.
#[must_use]
pub fn playlist(items: &[Item<'_>]) -> Vec<u8> {
    let mut list = Vec::new();
    list.extend_from_slice(&[0, 0]);
    list.extend_from_slice(&u16_of(items.len()));
    list.extend_from_slice(&[0, 0]); // sub-paths
    for (clip, in_time, out_time, streams) in items {
        let mut item = Vec::new();
        item.extend_from_slice(clip.as_bytes());
        item.extend_from_slice(b"M2TS");
        item.extend_from_slice(&[0, 1, 0]); // flags, STC id
        item.extend_from_slice(&in_time.to_be_bytes());
        item.extend_from_slice(&out_time.to_be_bytes());
        item.extend_from_slice(&[0; 12]); // UO mask, random access, still
        let mut ordered: Vec<&Stream<'_>> = streams.iter().collect();
        ordered.sort_by_key(|s| {
            if is_video(s.1) {
                0
            } else if is_subtitle(s.1) {
                2
            } else {
                1
            }
        });
        let count = |f: &dyn Fn(u8) -> bool| u8_of(streams.iter().filter(|s| f(s.1)).count());
        let mut stn = vec![
            0,
            0,
            count(&is_video),
            count(&|c| !is_video(c) && !is_subtitle(c)),
            count(&is_subtitle),
        ];
        stn.extend_from_slice(&[0; 9]);
        for (pid, coding, language) in ordered {
            stn.extend_from_slice(&[9, 1]);
            stn.extend_from_slice(&pid.to_be_bytes());
            stn.extend_from_slice(&[0; 6]);
            let attr = attributes(*coding, language, false);
            stn.push(u8_of(attr.len()));
            stn.extend(attr);
        }
        item.extend_from_slice(&u16_of(stn.len()));
        item.extend(stn);
        list.extend_from_slice(&u16_of(item.len()));
        list.extend(item);
    }
    let mut marks = u16_of(items.len()).to_vec();
    for (n, (_, in_time, _, _)) in items.iter().enumerate() {
        marks.extend_from_slice(&[0, 1]); // entry mark
        marks.extend_from_slice(&u16_of(n));
        marks.extend_from_slice(&in_time.to_be_bytes());
        marks.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0, 0]);
    }
    let mut out = b"MPLS0200".to_vec();
    out.extend_from_slice(&u32_of(40));
    out.extend_from_slice(&u32_of(40 + 4 + list.len()));
    out.extend_from_slice(&[0; 4]);
    out.resize(40, 0);
    out.extend_from_slice(&u32_of(list.len()));
    out.extend(list);
    out.extend_from_slice(&u32_of(marks.len()));
    out.extend(marks);
    out
}

/// A `.clpi` clip information file for a clip that plays from `start` to `end` with `streams`.
#[must_use]
pub fn clip_info(start: u32, end: u32, streams: &[Stream<'_>]) -> Vec<u8> {
    let mut info = vec![0, 0, 1, 1, 0, 0, 0, 0];
    info.extend_from_slice(&1_000_000_u32.to_be_bytes()); // TS recording rate
    info.extend_from_slice(&1_000_u32.to_be_bytes()); // source packets
    info.extend_from_slice(&[0; 128]);
    info.extend_from_slice(&[0, 0]); // TS type info
    let mut sequence = vec![0, 1, 0, 0, 0, 0, 1, 0];
    sequence.extend_from_slice(&0x1001_u16.to_be_bytes()); // PCR PID
    sequence.extend_from_slice(&[0; 4]);
    sequence.extend_from_slice(&start.to_be_bytes()); // presentation start
    sequence.extend_from_slice(&end.to_be_bytes()); // presentation end
    let mut program = vec![0, 1, 0, 0, 0, 0];
    program.extend_from_slice(&0x0100_u16.to_be_bytes()); // PMT PID
    program.extend_from_slice(&[u8_of(streams.len()), 0]);
    for (pid, coding, language) in streams {
        program.extend_from_slice(&pid.to_be_bytes());
        let attr = attributes(*coding, language, true);
        program.push(u8_of(attr.len()));
        program.extend(attr);
    }
    let block = |body: Vec<u8>| {
        let mut b = u32_of(body.len()).to_vec();
        b.extend(body);
        b
    };
    let (info, sequence, program) = (block(info), block(sequence), block(program));
    let (cpi, mark) = (block(Vec::new()), block(Vec::new()));
    let seq_at = 40 + info.len();
    let prog_at = seq_at + sequence.len();
    let cpi_at = prog_at + program.len();
    let mark_at = cpi_at + cpi.len();
    let mut out = b"HDMV0200".to_vec();
    for at in [seq_at, prog_at, cpi_at, mark_at, 0] {
        out.extend_from_slice(&u32_of(at));
    }
    out.extend_from_slice(&[0; 12]);
    for part in [info, sequence, program, cpi, mark] {
        out.extend(part);
    }
    out
}

/// `index.bdmv` with one title, and a `MovieObject.bdmv` with no object.
fn index_and_objects(bdmv: &Path) {
    let object = [0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut indexes = Vec::new();
    indexes.extend_from_slice(&object); // first playback
    indexes.extend_from_slice(&object); // top menu
    indexes.extend_from_slice(&u16_of(1));
    indexes.extend_from_slice(&object);
    let mut index = b"INDX0200".to_vec();
    index.extend_from_slice(&u32_of(40 + 4 + 34));
    index.extend_from_slice(&[0; 4]);
    index.extend_from_slice(&[0; 24]);
    index.extend_from_slice(&u32_of(34));
    index.extend_from_slice(&[0; 34]);
    index.extend_from_slice(&u32_of(indexes.len()));
    index.extend(indexes);
    fs::write(bdmv.join("index.bdmv"), index).expect("write index.bdmv");

    let mut objects = b"MOBJ0200".to_vec();
    objects.extend_from_slice(&[0; 4]);
    objects.extend_from_slice(&[0; 28]);
    objects.extend_from_slice(&u32_of(6));
    objects.extend_from_slice(&[0; 4]);
    objects.extend_from_slice(&[0, 0]);
    fs::write(bdmv.join("MovieObject.bdmv"), objects).expect("write MovieObject.bdmv");
}

/// Writes `<root>/BDMV` with `playlists` (file name, items) and the stream file of every
/// clip they play (`streams` gives the bytes of a clip by name, empty otherwise). Returns
/// the `BDMV` folder.
pub fn write_disc(
    root: &Path,
    playlists: &[(&str, &[Item<'_>])],
    streams: &[(&str, &[u8])],
) -> PathBuf {
    let bdmv = root.join("BDMV");
    for dir in ["PLAYLIST", "CLIPINF", "STREAM"] {
        fs::create_dir_all(bdmv.join(dir)).expect("create disc folder");
    }
    index_and_objects(&bdmv);
    let mut clips: Vec<(&str, u32, u32, &[Stream<'_>])> = Vec::new();
    for (name, items) in playlists {
        fs::write(bdmv.join("PLAYLIST").join(name), playlist(items)).expect("write playlist");
        for (clip, in_time, out_time, clip_streams) in *items {
            match clips.iter_mut().find(|c| c.0 == *clip) {
                Some(c) => (c.1, c.2) = (c.1.min(*in_time), c.2.max(*out_time)),
                None => clips.push((clip, *in_time, *out_time, clip_streams)),
            }
        }
    }
    for (clip, start, end, clip_streams) in clips {
        let info = clip_info(start, end, clip_streams);
        fs::write(bdmv.join("CLIPINF").join(format!("{clip}.clpi")), info).expect("write clpi");
        let data = streams
            .iter()
            .find(|s| s.0 == clip)
            .map_or(&[][..], |s| s.1);
        fs::write(bdmv.join("STREAM").join(format!("{clip}.m2ts")), data).expect("write m2ts");
    }
    bdmv
}

/// Streams of the clips [`split_film`] writes, as FFmpeg numbers them in Blu-ray mode.
pub const SPLIT_STREAMS: &[Stream<'_>] = &[
    (0x1011, 0x1B, ""),
    (0x1100, 0x81, "eng"),
    (0x1101, 0x81, "fra"),
];

/// Clips of the film [`split_film`] writes: name, length in seconds, start of its clock.
pub const SPLIT_CLIPS: [(&str, u32, u32); 3] =
    [("00011", 4, 600), ("00012", 3, 0), ("00013", 5, 4_000)];

/// Writes `<root>/BDMV` with a 12 s film (24 pictures per second, two AC-3 sounds) cut over
/// three stream files whose clocks have nothing in common. Returns the `BDMV` folder.
pub fn split_film(root: &Path) -> PathBuf {
    let staged = root.join("staged");
    fs::create_dir_all(&staged).expect("create staging folder");
    let mut items = Vec::new();
    let mut data = Vec::new();
    let mut from = 0;
    for (clip, seconds, clock) in SPLIT_CLIPS {
        let out = staged.join(format!("{clip}.m2ts"));
        let picture = format!(
            "testsrc2=size=320x240:rate=24:duration=12,trim={from}:{},setpts=PTS-STARTPTS",
            from + seconds
        );
        let sound = format!("sine=frequency=440:sample_rate=48000:duration={seconds}");
        #[rustfmt::skip]
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(["-f", "lavfi", "-i", &picture, "-f", "lavfi", "-i", &sound])
            .args(["-map", "0:v", "-map", "1:a", "-map", "1:a"])
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-bf", "2", "-g", "24"])
            .args(["-c:a", "ac3", "-output_ts_offset", &clock.to_string()])
            .args(["-f", "mpegts", "-mpegts_m2ts_mode", "1"])
            .arg(&out)
            .status()
            .expect("ffmpeg must be installed for tests");
        assert!(status.success());
        let start = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0"])
            .args(["-show_entries", "stream=start_pts", "-of", "csv=p=0"])
            .arg(&out)
            .output()
            .expect("ffprobe must be installed for tests");
        let start: u32 = String::from_utf8_lossy(&start.stdout)
            .split_whitespace()
            .next()
            .and_then(|s| s.trim_matches(',').parse().ok())
            .expect("a first timestamp");
        items.push((clip, start / 2, start / 2 + seconds * CLOCK, SPLIT_STREAMS));
        data.push((clip, fs::read(&out).expect("read clip")));
        from += seconds;
    }
    let streams: Vec<(&str, &[u8])> = data.iter().map(|(c, d)| (*c, d.as_slice())).collect();
    fs::remove_dir_all(&staged).expect("remove staging folder");
    write_disc(root, &[("00800.mpls", &items)], &streams)
}
