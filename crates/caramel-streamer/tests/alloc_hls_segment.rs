//! Allocation budget of one HLS piece (CAR-346).
//!
//! Counts, with `dhat`, the heap allocations made while an open [`HlsSession`] builds one
//! 2-second fMP4 piece of a 1080p H.264 + AAC MKV, the work done for every piece a player
//! asks for. The test fails when the count or the peak grows past its budget, so a change
//! that starts copying frames or building temporary buffers is caught before it ships.
//! Measured on 2026-12-14 (Linux x86-64): a piece of 3.37 MB took 749 allocations, 13.6 MB
//! allocated in total (4.0 times the piece) and a peak of 6.8 MB (2.0 times the piece). The
//! byte budgets are ratios of the piece, so another `ffmpeg` that encodes the fixture a bit
//! bigger or smaller does not move them. Lower them when the code gets leaner; raise them
//! only with a reason in the PR.
//!
//! One test per file: `dhat` allows one profiler per process.

use std::path::Path;
use std::process::Command;

use caramel_streamer::{HlsConfig, HlsSession};
use tempfile::tempdir;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Allocations made while building one piece.
const MAX_ALLOCATIONS: u64 = 1_000;
/// Bytes allocated in total while building one piece, in pieces' worth.
const MAX_TOTAL_PIECES: u64 = 5;
/// Most bytes alive at once while building one piece, in pieces' worth.
const MAX_PEAK_PIECES: usize = 3;

fn generate_mkv(out: &Path) {
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1920x1080:rate=24:duration=6",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=6",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "48",
            "-keyint_min",
            "48",
            "-sc_threshold",
            "0",
            "-c:a",
            "aac",
            "-ac",
            "2",
        ])
        .arg(out)
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn one_hls_piece_stays_within_its_allocation_budget() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("film.mkv");
    generate_mkv(&mkv);
    let session = HlsSession::open_with_config(
        &mkv,
        HlsConfig {
            target_segment_duration_secs: 2.0,
            ..HlsConfig::default()
        },
    )
    .unwrap();
    assert!(session.segments().len() >= 3, "fixture needs 3 pieces");
    // The first piece warms the session up; the budget is for a piece in the middle.
    let _warm = session.generate_media_segment(0).unwrap();

    let profiler = dhat::Profiler::builder().testing().build();
    let piece = session.generate_media_segment(1).unwrap();
    let stats = dhat::HeapStats::get();
    drop(profiler);

    eprintln!(
        "[CAR-346] HLS piece of {} B: {} allocations, {} B allocated, peak {} B",
        piece.len(),
        stats.total_blocks,
        stats.total_bytes,
        stats.max_bytes
    );
    assert!(
        stats.total_blocks <= MAX_ALLOCATIONS,
        "{} allocations for one piece, budget {MAX_ALLOCATIONS}",
        stats.total_blocks
    );
    let piece_len = piece.len();
    assert!(
        stats.total_bytes <= MAX_TOTAL_PIECES * piece_len as u64,
        "{} B allocated for a piece of {piece_len} B, budget {MAX_TOTAL_PIECES} times the piece",
        stats.total_bytes
    );
    assert!(
        stats.max_bytes <= MAX_PEAK_PIECES * piece_len,
        "peak of {} B for a piece of {piece_len} B, budget {MAX_PEAK_PIECES} times the piece",
        stats.max_bytes
    );
}
