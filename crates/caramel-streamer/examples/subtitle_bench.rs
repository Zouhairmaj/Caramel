//! Reads every subtitle track of a Matroska file two ways, by windows of two minutes like the
//! web player: by walking every block of the window, and through the file's own cue entries.
//! `subtitle_bench <file> [window_ms]`
//!
//! Prints, per track, what each way cost (bytes and reads asked of the file, time) and exits
//! with an error when the blocks read through the cue entries are not the very blocks found
//! by one walk of the whole file.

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

/// Reads `track` window by window, with the read buffer the subtitle readers would choose.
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
        let to = from.saturating_add(window_ms);
        blocks.extend(
            index
                .read_sparse_blocks(&mut reader, track, from, to)
                .expect("subtitle blocks"),
        );
        from = to;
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
        .map_or(120_000, |n| n.parse().expect("window_ms"))
        .max(1);

    let open = Instant::now();
    let plain = MkvIndex::open(path).expect("index");
    println!("index: {:.1} ms", open.elapsed().as_secs_f64() * 1000.0);

    let mut same = true;
    for (ordinal, track) in plain
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .enumerate()
    {
        let number = track.track_number;
        let open = Instant::now();
        let with_cues = MkvIndex::open_for_subtitle_track(path, ordinal).expect("index");
        let open_ms = open.elapsed().as_secs_f64() * 1000.0;

        // The reference: one walk of the whole file. A walk by windows can miss a line
        // that starts just before the cluster that holds it, when a window ends in between.
        let whole = plain
            .read_sparse_blocks(
                &mut TrackedReader::with_capacity(256 * 1024, File::open(path).expect("open")),
                number,
                0,
                u64::MAX,
            )
            .expect("subtitle blocks");
        let walked = read_track(path, &plain, number, window_ms);
        let jumped = read_track(path, &with_cues, number, window_ms);
        let identical = jumped.blocks == whole;
        same &= identical;
        println!(
            "track {number} ({}): {} blocks, walk by windows {} blocks / {} bytes / {} reads / {:.1} ms, cues {} entries (index {open_ms:.1} ms) / {} bytes / {} reads / {:.1} ms, jumps: {}, {}",
            track.codec_id.trim_end_matches('\0'),
            whole.len(),
            walked.blocks.len(),
            walked.bytes,
            walked.reads,
            walked.ms,
            with_cues.subtitle_cue_count(),
            jumped.bytes,
            jumped.reads,
            jumped.ms,
            with_cues.jumps_to_subtitle_blocks(number),
            if identical { "identical" } else { "DIFFERENT" },
        );
    }
    if !same {
        std::process::exit(1);
    }
}
