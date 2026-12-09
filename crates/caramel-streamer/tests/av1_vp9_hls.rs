//! AV1 and VP9 remux to CMAF/HLS (CAR-18 step 1): the video is copied untouched into
//! `av01` / `vp09` sample entries, and `ffprobe` / `ffmpeg` (test-only) must read and fully
//! decode `init.mp4` + each segment.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_streamer::remux::hls::{HlsConfig, HlsSession};
use tempfile::tempdir;

/// Encodes a short 320x240 clip with Opus-free AAC audio in `container` using `vcodec`.
/// Returns `false` (test skipped) when this ffmpeg build lacks the encoder.
fn make_clip(path: &Path, vcodec: &[&str], pix_fmt: &str) -> bool {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=24"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"])
        .args(["-t", "6"])
        .args(vcodec)
        .args(["-pix_fmt", pix_fmt, "-g", "48"])
        .args(["-c:a", "aac", "-b:a", "96k"])
        .arg(path)
        .output()
        .expect("ffmpeg must be installed for tests");
    if !out.status.success() {
        eprintln!(
            "skipping: ffmpeg could not encode {vcodec:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        return false;
    }
    true
}

fn probe_video(path: &Path) -> serde_json::Value {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-print_format", "json", "-show_streams"])
        .arg(path)
        .output()
        .expect("ffprobe must be installed for tests");
    assert!(
        out.status.success(),
        "ffprobe failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    json["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["codec_type"] == "video")
        .cloned()
        .expect("video stream missing")
}

fn decode_frames(path: &Path) -> usize {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(path)
        .args(["-map", "0:v", "-f", "framecrc", "-"])
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(
        out.status.success(),
        "ffmpeg decode failed on {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.starts_with('#'))
        .count()
}

/// Remuxes `src` to HLS, checks the playlists, and decodes every segment.
fn check_remux(src: &Path, codec_name: &str, codecs_prefix: &str) {
    let dir = src.parent().unwrap();
    let session = HlsSession::open_with_config(
        src,
        HlsConfig {
            target_segment_duration_secs: 2.0,
            ..HlsConfig::default()
        },
    )
    .expect("HlsSession::open must accept the clip");

    let master = session.build_master_playlist("media.m3u8");
    assert!(
        master.contains(&format!("CODECS=\"{codecs_prefix}")),
        "master playlist must announce {codecs_prefix}: {master}"
    );
    assert!(master.contains("RESOLUTION=320x240"), "{master}");

    let init = session.generate_init_segment().expect("init.mp4");
    let segments = u32::try_from(session.segments().len()).unwrap();
    assert!(segments >= 2, "expected several segments, got {segments}");

    let mut total_frames = 0;
    for i in 0..segments {
        let seg = session.generate_media_segment(i).expect("segment");
        let path = dir.join(format!("seg{i}.mp4"));
        let mut joined = init.clone();
        joined.extend_from_slice(&seg);
        fs::write(&path, &joined).unwrap();
        let video = probe_video(&path);
        assert_eq!(video["codec_name"], codec_name);
        assert_eq!(video["width"], 320);
        assert_eq!(video["height"], 240);
        total_frames += decode_frames(&path);
    }
    // 6 s at 24 fps: every frame of the source comes out of the segments.
    assert_eq!(total_frames, 144, "all source frames must be decodable");
}

#[test]
fn av1_mkv_remuxes_to_av01_hls() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("av1.mkv");
    if !make_clip(&src, &["-c:v", "libsvtav1", "-preset", "12"], "yuv420p") {
        return;
    }
    check_remux(&src, "av1", "av01.0.");
}

#[test]
fn av1_10bit_mp4_remuxes_to_av01_hls() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("av1.mp4");
    if !make_clip(&src, &["-c:v", "libsvtav1", "-preset", "12"], "yuv420p10le") {
        return;
    }
    check_remux(&src, "av1", "av01.0.");
    let session = HlsSession::open(&src).unwrap();
    assert!(
        session.build_master_playlist("m.m3u8").contains(".10,"),
        "10-bit in CODECS"
    );
}

#[test]
fn vp9_mkv_remuxes_to_vp09_hls() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("vp9.mkv");
    if !make_clip(
        &src,
        &[
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-b:v",
            "500k",
        ],
        "yuv420p",
    ) {
        return;
    }
    check_remux(&src, "vp9", "vp09.00.");
}

/// A VP9 film whose clock starts after zero (cut from a recording): its `vpcC` is still read
/// off the first key frame, wherever that is.
#[test]
fn vp9_mkv_starting_late_remuxes_to_vp09_hls() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("vp9-late.mkv");
    if !make_clip(
        &src,
        &[
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-b:v",
            "500k",
            "-output_ts_offset",
            "30",
        ],
        "yuv420p",
    ) {
        return;
    }
    check_remux(&src, "vp9", "vp09.00.");
}

#[test]
fn vp9_10bit_webm_remuxes_to_vp09_hls() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("vp9.webm");
    // WebM cannot carry AAC: build it with Opus audio instead.
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=24"])
        .args(["-t", "6", "-an"])
        .args([
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
        ])
        .args(["-profile:v", "2", "-pix_fmt", "yuv420p10le", "-g", "48"])
        .arg(&src)
        .output()
        .unwrap();
    if !out.status.success() {
        eprintln!("skipping: {}", String::from_utf8_lossy(&out.stderr));
        return;
    }
    check_remux(&src, "vp9", "vp09.02.");
}
