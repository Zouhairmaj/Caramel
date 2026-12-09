//! Times HLS segment generation without video transcoding:
//! `segment_bench <file> [max_segments] [opus|night]` (`opus` converts the audio like a browser
//! asks, `night` adds the night mode).
//! Run it under `strace -c` to count the system calls a segment costs. The last number is a
//! checksum of every byte produced, to check that a change leaves the segments identical.

use std::time::Instant;

use caramel_streamer::remux::hls::{HlsOptions, HlsSession};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .expect("usage: segment_bench <file> [max_segments] [opus|night]");
    let max: usize = args
        .next()
        .map_or(usize::MAX, |n| n.parse().expect("count"));
    let open = Instant::now();
    let audio = args.next();
    let options = HlsOptions {
        audio_to_opus: matches!(audio.as_deref(), Some("opus" | "night")),
        night_mode: audio.as_deref() == Some("night"),
        ..HlsOptions::default()
    };
    let session =
        HlsSession::open_with_options(std::path::Path::new(&path), options).expect("open");
    let open_ms = open.elapsed().as_secs_f64() * 1000.0;
    let start = Instant::now();
    let mut bytes = 0usize;
    let mut count = 0usize;
    // FNV-1a over the init segment and every media segment.
    let mut checksum = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |data: &[u8]| {
        for byte in data {
            checksum = (checksum ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    let hash = std::env::var_os("SEGMENT_BENCH_CHECKSUM").is_some();
    if hash {
        add(&session.generate_init_segment().expect("init"));
    }
    for seg in session.segments().iter().take(max) {
        let segment = session.generate_media_segment(seg.index).expect("segment");
        if hash {
            add(&segment);
        }
        bytes += segment.len();
        count += 1;
    }
    let secs = start.elapsed().as_secs_f64();
    println!(
        "open {open_ms:.1} ms, {count} segments, {:.1} MiB in {secs:.2} s ({:.1} ms each)",
        bytes as f64 / 1_048_576.0,
        secs * 1000.0 / count.max(1) as f64
    );
    if hash {
        println!("checksum {checksum:016x}");
    }
}
