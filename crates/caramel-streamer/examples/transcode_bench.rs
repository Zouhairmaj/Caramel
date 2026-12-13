//! Measures fallback video transcoding speed (CAR-18): `transcode_bench <file> <max_height>`.
//! Prints the frames per second of `generate_media_segment` over every segment.

use std::time::Instant;

use caramel_streamer::remux::hls::{HlsOptions, HlsSession};
use caramel_streamer::remux::video_transcode::VideoTranscodeTarget;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .expect("usage: transcode_bench <file> [max_height]");
    let max_height = args.next().map_or(480, |h| h.parse().expect("height"));
    let open = Instant::now();
    let session = HlsSession::open_with_options(
        std::path::Path::new(&path),
        HlsOptions {
            video_transcode: Some(VideoTranscodeTarget {
                max_height,
                ..VideoTranscodeTarget::default()
            }),
            ..HlsOptions::default()
        },
    )
    .expect("open");
    println!("open: {:.2}s", open.elapsed().as_secs_f64());
    let mut media_secs = 0.0;
    // Optional: write init + every segment to this file, to inspect the result.
    let mut dump = std::env::var("CARAMEL_BENCH_OUT")
        .ok()
        .map(|p| (p, session.generate_init_segment().expect("init")));
    let start = Instant::now();
    for seg in session.segments() {
        let t = Instant::now();
        let bytes = session.generate_media_segment(seg.index).expect("segment");
        let took = t.elapsed().as_secs_f64();
        if let Some((_, buf)) = dump.as_mut() {
            buf.extend_from_slice(&bytes);
        }
        media_secs += seg.duration_secs;
        println!(
            "seg {}: {:.1}s of video in {took:.2}s ({:.1}x real time, {} KiB)",
            seg.index,
            seg.duration_secs,
            seg.duration_secs / took,
            bytes.len() / 1024
        );
    }
    let total = start.elapsed().as_secs_f64();
    if let Some((path, buf)) = dump {
        std::fs::write(path, buf).expect("write output");
    }
    println!(
        "total: {media_secs:.1}s of video in {total:.2}s = {:.2}x real time",
        media_secs / total
    );
}
