//! Allocation budget of Direct Play (CAR-346).
//!
//! Counts, with `dhat`, the heap allocations made while a 16 MiB range of a film is sent
//! the Direct Play way, which is how most players read every film. Each block read from the
//! file is one buffer handed to the socket as is: no copy, no gathering of the range. The
//! test fails when Direct Play starts allocating more than that. Measured on 2026-12-14:
//! 152 allocations (64 blocks of 256 KiB plus about 90 for the request), 17.06 MB allocated
//! (the range plus 0.3 MB), a peak of 0.79 MB (4.7 MB on the macOS runner, where the
//! read-ahead window fills up).
//!
//! One test per file: `dhat` allows one profiler per process.

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use caramel_streamer::stream::{DEFAULT_READAHEAD_BYTES, READAHEAD_CHUNK_SIZE};
use caramel_streamer::stream_media_file;
use http_body_util::BodyExt;
use tempfile::tempdir;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const FILE_LEN: usize = 32 << 20;
const RANGE_LEN: u64 = 16 << 20;

/// Blocks read for the range ([`READAHEAD_CHUNK_SIZE`] each).
const BLOCKS: u64 = RANGE_LEN / READAHEAD_CHUNK_SIZE as u64;
/// Allocations made while sending the range: one per block, plus the request's own.
const MAX_ALLOCATIONS: u64 = BLOCKS + 150;
/// Bytes allocated while sending the range: the range once, plus the request's own.
const MAX_TOTAL_BYTES: u64 = RANGE_LEN + (1 << 20);
/// Most bytes alive at once while sending the range: the read-ahead window, full when the
/// disk is faster than the client (macOS runners: 4.7 MB; Linux: 0.8 MB), plus the block in
/// flight on each side and the request's own.
const MAX_PEAK_BYTES: usize = DEFAULT_READAHEAD_BYTES + 2 * READAHEAD_CHUNK_SIZE + (512 << 10);

#[test]
fn a_direct_play_range_stays_within_its_allocation_budget() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("film.mkv");
    let payload: Vec<u8> = (0..FILE_LEN).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &payload).unwrap();
    drop(payload);

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut headers = HeaderMap::new();
    let start = 4u64 << 20;
    headers.insert(
        header::RANGE,
        HeaderValue::from_str(&format!("bytes={start}-{}", start + RANGE_LEN - 1)).unwrap(),
    );

    let (received, stats) = runtime.block_on(async {
        // One request first, so lazily created runtime and file state is not counted.
        let warm = stream_media_file(&path, &headers, false).await;
        let _ = warm.into_body().collect().await.unwrap();

        let profiler = dhat::Profiler::builder().testing().build();
        let response = stream_media_file(&path, &headers, false).await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        let mut body = response.into_body();
        let mut received = 0u64;
        // Read frame by frame, as a socket would, without gathering the body.
        while let Some(frame) = body.frame().await {
            if let Ok(data) = frame.unwrap().into_data() {
                received += data.len() as u64;
            }
        }
        let stats = dhat::HeapStats::get();
        drop(profiler);
        (received, stats)
    });

    eprintln!(
        "[CAR-346] Direct Play range of {received} B: {} allocations, {} B allocated, peak {} B",
        stats.total_blocks, stats.total_bytes, stats.max_bytes
    );
    assert_eq!(received, RANGE_LEN);
    assert!(
        stats.total_blocks <= MAX_ALLOCATIONS,
        "{} allocations for one range, budget {MAX_ALLOCATIONS}",
        stats.total_blocks
    );
    assert!(
        stats.total_bytes <= MAX_TOTAL_BYTES,
        "{} B allocated for one range of {RANGE_LEN} B, budget {MAX_TOTAL_BYTES}: is the range copied?",
        stats.total_bytes
    );
    assert!(
        stats.max_bytes <= MAX_PEAK_BYTES,
        "peak of {} B for one range, budget {MAX_PEAK_BYTES}",
        stats.max_bytes
    );
}
