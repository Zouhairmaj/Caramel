//! How long a scan spends reading one file's headers: `probe_file` on a 10-minute MKV and
//! MP4 (made by ffmpeg once, in a temporary folder). Run with `cargo bench -p caramel-probe`.
//! Results and method: docs/BENCHMARKS.md.

use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;

use criterion::{Criterion, criterion_group, criterion_main};

/// A 10-minute 320×240 H.264 + AAC file, written the way ffmpeg writes it by default.
fn fixture(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24:duration=600",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=600",
        ])
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "48",
            "-c:a",
            "aac",
        ])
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

fn probe(c: &mut Criterion) {
    let dir = tempfile::tempdir().expect("temporary folder");
    let mkv = fixture(dir.path(), "movie.mkv");
    let mp4 = fixture(dir.path(), "movie.mp4");

    let mut group = c.benchmark_group("probe_file (10 min, H.264 + AAC)");
    group.bench_function("mkv", |b| {
        b.iter(|| caramel_probe::probe_file(black_box(&mkv)).expect("probe mkv"));
    });
    group.bench_function("mp4", |b| {
        b.iter(|| caramel_probe::probe_file(black_box(&mp4)).expect("probe mp4"));
    });
    group.finish();
}

criterion_group!(benches, probe);
criterion_main!(benches);
