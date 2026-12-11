//! The two hot paths of playback, on a 10-minute 1280×720 H.264 + AAC MKV with an SRT
//! track (made by ffmpeg once, in a temporary folder):
//! - building one HLS segment (remux to fMP4, no re-encoding), cold: a new session each time;
//! - reading the subtitle cues of a 5-minute window.
//!
//! Run with `cargo bench -p caramel-streamer`. Results and method: docs/BENCHMARKS.md.

use std::fmt::Write as _;
use std::hint::black_box;
use std::path::Path;
use std::process::Command;

use criterion::{Criterion, criterion_group, criterion_main};

const SECONDS: u32 = 600;

fn write_srt(path: &Path) {
    let mut srt = String::new();
    for i in 0..SECONDS / 2 {
        let start = i * 2;
        let _ = write!(
            srt,
            "{}\n00:{:02}:{:02},000 --> 00:{:02}:{:02},500\nLine number {}\n\n",
            i + 1,
            start / 60,
            start % 60,
            start / 60,
            start % 60,
            i + 1
        );
    }
    std::fs::write(path, srt).expect("write the SRT file");
}

fn fixture(dir: &Path) -> std::path::PathBuf {
    let srt = dir.join("subs.srt");
    write_srt(&srt);
    let path = dir.join("movie.mkv");
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i"])
        .arg(format!("testsrc2=size=1280x720:rate=24:duration={SECONDS}"))
        .args(["-f", "lavfi", "-i"])
        .arg(format!(
            "sine=frequency=440:sample_rate=48000:duration={SECONDS}"
        ))
        .arg("-i")
        .arg(&srt)
        .args(["-map", "0:v", "-map", "1:a", "-map", "2:s"])
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ])
        .args(["-g", "48", "-keyint_min", "48", "-sc_threshold", "0"])
        .args(["-c:a", "aac", "-ac", "2", "-c:s", "srt"])
        .arg(&path)
        .status()
        .expect("the benchmarks need ffmpeg in PATH to build their test files");
    assert!(
        status.success(),
        "ffmpeg failed to write {}",
        path.display()
    );
    path
}

fn streaming(c: &mut Criterion) {
    let dir = tempfile::tempdir().expect("temporary folder");
    let movie = fixture(dir.path());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let mut group = c.benchmark_group("playback (10 min 720p H.264 MKV)");
    group.sample_size(20);
    group.bench_function("hls segment 30, cold session", |b| {
        b.iter(|| {
            runtime
                .block_on(caramel_streamer::serve_hls_segment(
                    dir.path(),
                    Path::new("movie.mkv"),
                    black_box(30),
                ))
                .expect("segment")
        });
    });
    group.bench_function("srt cues, 5-minute window", |b| {
        b.iter(|| {
            caramel_streamer::subtitles::read_text_subtitle_cues(
                black_box(&movie),
                0,
                120_000,
                420_000,
            )
            .expect("cues")
            .expect("text track")
        });
    });
    group.finish();
}

criterion_group!(benches, streaming);
criterion_main!(benches);
