//! Segments prepared ahead of the player (`CAR-296`): the prefetch keeps only a weak
//! reference to its session, so a session the server drops is freed.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use caramel_streamer::remux::hls::{HlsOptions, HlsSession, serve_hls_segment_session};
use tempfile::tempdir;

/// A 10 s H.264 + AAC Matroska clip with a key frame every second. `false` when this ffmpeg
/// build cannot make it (test skipped).
fn make_clip(path: &Path) -> bool {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=24"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"])
        .args([
            "-t", "10", "-c:v", "libx264", "-g", "24", "-pix_fmt", "yuv420p",
        ])
        .args(["-c:a", "aac", "-b:a", "96k"])
        .arg(path)
        .output()
        .expect("ffmpeg must be installed for tests");
    if !out.status.success() {
        eprintln!(
            "skipping: ffmpeg could not make the clip: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    out.status.success()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_session_is_freed_after_its_prefetch() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("clip.mkv");
    if !make_clip(&src) {
        return;
    }
    let session = Arc::new(
        HlsSession::open_with_options(
            &src,
            HlsOptions {
                target_segment_duration_secs: 2.0,
                ..HlsOptions::default()
            },
        )
        .expect("HlsSession must open the clip"),
    );
    assert!(session.segments().len() >= 3, "enough segments to prefetch");

    // Serving segment 0 starts preparing 1, then 2.
    let response = serve_hls_segment_session(Arc::clone(&session), 0)
        .await
        .expect("segment 0");
    assert_eq!(response.status(), 200);
    // A plain remux: the preparation is noted, with no audio or video conversion time.
    let prep = session
        .recent_preparations()
        .into_iter()
        .find(|p| p.index == 0)
        .expect("segment 0 preparation noted");
    assert!(prep.prep_secs >= 0.0 && prep.media_secs > 0.0, "{prep:?}");
    assert!(
        prep.audio_secs.is_none() && prep.video_secs.is_none(),
        "{prep:?}"
    );
    let weak = Arc::downgrade(&session);
    drop(session);

    tokio::time::timeout(Duration::from_secs(30), async {
        while weak.upgrade().is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the session is freed once its prefetch is done");
}
