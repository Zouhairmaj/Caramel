//! Times HLS segment generation without transcoding: `segment_bench <file> [max_segments]`.
//! Run it under `strace -c` to count the system calls a segment costs.

use std::time::Instant;

use caramel_streamer::remux::hls::HlsSession;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .expect("usage: segment_bench <file> [max_segments]");
    let max: usize = args
        .next()
        .map_or(usize::MAX, |n| n.parse().expect("count"));
    let open = Instant::now();
    let session = HlsSession::open(std::path::Path::new(&path)).expect("open");
    let open_ms = open.elapsed().as_secs_f64() * 1000.0;
    let start = Instant::now();
    let mut bytes = 0usize;
    let mut count = 0usize;
    for seg in session.segments().iter().take(max) {
        bytes += session
            .generate_media_segment(seg.index)
            .expect("segment")
            .len();
        count += 1;
    }
    let secs = start.elapsed().as_secs_f64();
    println!(
        "open {open_ms:.1} ms, {count} segments, {:.1} MiB in {secs:.2} s ({:.1} ms each)",
        bytes as f64 / 1_048_576.0,
        secs * 1000.0 / count.max(1) as f64
    );
}
