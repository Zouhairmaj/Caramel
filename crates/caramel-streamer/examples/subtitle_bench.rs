//! Reads every subtitle track of a Matroska file two ways, by windows of two minutes like the
//! web player: by walking every block of the window, and through the file's own cue entries.
//! `subtitle_bench <file> [window_ms]`
//!
//! Prints, per track, what each way cost (bytes and reads asked of the file, time) and exits
//! with an error when the two do not return the very same blocks.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Instant;

use caramel_core::{TrackKind, TrackedReader};
use caramel_streamer::remux::MkvIndex;

/// Counts what is asked of the file underneath the read buffer.
struct Counting {
    file: File,
    bytes: u64,
    reads: u64,
}

impl Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        self.bytes += n as u64;
        self.reads += 1;
        Ok(n)
    }
}

impl Seek for Counting {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.file.seek(pos)
    }
}

struct Cost {
    blocks: Vec<(u64, Option<u64>, Vec<u8>)>,
    bytes: u64,
    reads: u64,
    ms: f64,
}

fn read_track(path: &Path, index: &MkvIndex, track: u64, window_ms: u64) -> Cost {
    let capacity = if index.jumps_to_subtitle_blocks(track) {
        8 * 1024
    } else {
        256 * 1024
    };
    let counting = Counting {
        file: File::open(path).expect("open"),
        bytes: 0,
        reads: 0,
    };
    let mut reader = TrackedReader::with_capacity(capacity, counting);
    let start = Instant::now();
    let mut blocks = Vec::new();
    let mut from = 0;
    while from < index.duration_ms.max(1) {
        blocks.extend(
            index
                .read_sparse_blocks(&mut reader, track, from, from + window_ms)
                .expect("subtitle blocks"),
        );
        from += window_ms;
    }
    Cost {
        blocks,
        bytes: reader.get_ref().bytes,
        reads: reader.get_ref().reads,
        ms: start.elapsed().as_secs_f64() * 1000.0,
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .expect("usage: subtitle_bench <file> [window_ms]");
    let path = Path::new(&path);
    let window_ms: u64 = args
        .next()
        .map_or(120_000, |n| n.parse().expect("window_ms"));

    let open = Instant::now();
    let plain = MkvIndex::open(path).expect("index");
    let plain_ms = open.elapsed().as_secs_f64() * 1000.0;
    let open = Instant::now();
    let with_cues = MkvIndex::open_with_subtitle_cues(path).expect("index");
    let with_cues_ms = open.elapsed().as_secs_f64() * 1000.0;
    println!(
        "index: {plain_ms:.1} ms, with the {} subtitle cue entries: {with_cues_ms:.1} ms",
        with_cues.subtitle_cues.len()
    );

    let mut same = true;
    for track in plain
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
    {
        let walked = read_track(path, &plain, track.track_number, window_ms);
        let jumped = read_track(path, &with_cues, track.track_number, window_ms);
        let identical = walked.blocks == jumped.blocks;
        same &= identical;
        println!(
            "track {} ({}): {} blocks, walk {} bytes / {} reads / {:.1} ms, cues {} bytes / {} reads / {:.1} ms, jumps: {}, {}",
            track.track_number,
            track.codec_id.trim_end_matches('\0'),
            walked.blocks.len(),
            walked.bytes,
            walked.reads,
            walked.ms,
            jumped.bytes,
            jumped.reads,
            jumped.ms,
            with_cues.jumps_to_subtitle_blocks(track.track_number),
            if identical { "identical" } else { "DIFFERENT" },
        );
    }
    if !same {
        std::process::exit(1);
    }
}
