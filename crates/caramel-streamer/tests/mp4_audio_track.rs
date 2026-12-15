//! The HLS remux of an MP4 plays the audio track a player asks for by its stream index
//! (`CAR-291`): the MP4 reader keeps every audio track, and the index is the one the scanner
//! gave, which counts subtitle tracks too.
//!
//! `ffmpeg` (test-only) writes an MP4 with video (index 0), a `mov_text` subtitle (1), a stereo
//! AAC track (2) and a mono AAC track (3); `ffprobe` reads what the remux sends.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_streamer::{HlsOptions, HlsSession};
use tempfile::tempdir;

fn generate_mp4(dir: &Path) -> std::path::PathBuf {
    let srt = dir.join("subs.srt");
    fs::write(&srt, "1\n00:00:00,000 --> 00:00:02,000\nHello\n").unwrap();
    let out = dir.join("two-audio.mp4");
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24:duration=4",
        ])
        .arg("-i")
        .arg(&srt)
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=4",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=660:sample_rate=48000:duration=4",
        ])
        .args(["-map", "0:v", "-map", "1:s", "-map", "2:a", "-map", "3:a"])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "48"])
        .args(["-c:s", "mov_text", "-c:a", "aac"])
        .args(["-ac:a:0", "2", "-ac:a:1", "1"])
        .args([
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:a:1",
            "language=fra",
        ])
        .arg(&out)
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    out
}

/// The channel count of the audio the session sends.
fn served_channels(session: &HlsSession, dir: &Path) -> u64 {
    let mut bytes = session.generate_init_segment().unwrap();
    for i in 0..session.segments().len() as u32 {
        bytes.extend(session.generate_media_segment(i).unwrap());
    }
    let out = dir.join("served.mp4");
    fs::write(&out, bytes).unwrap();
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(&out)
        .output()
        .expect("ffprobe must be installed for tests");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    json["streams"][0]["channels"].as_u64().unwrap()
}

#[test]
fn the_audio_track_asked_by_stream_index_is_the_one_served() {
    let dir = tempdir().unwrap();
    let mp4 = generate_mp4(dir.path());

    // No choice: the first track, stereo.
    let default = HlsSession::open(&mp4).unwrap();
    assert_eq!(served_channels(&default, dir.path()), 2);

    // Index 3 (after the subtitle at 1): the mono French track.
    let french = HlsSession::open_with_options(
        &mp4,
        HlsOptions {
            audio_track: Some(3),
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert_eq!(served_channels(&french, dir.path()), 1);

    // Index 2: the stereo English track, asked for explicitly.
    let english = HlsSession::open_with_options(
        &mp4,
        HlsOptions {
            audio_track: Some(2),
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert_eq!(served_channels(&english, dir.path()), 2);
}

/// MP4 cues hold sample numbers, not byte offsets: the memory check of the segment prepared
/// ahead (`CAR-362`) must not read a few dozen samples as a few dozen bytes.
#[test]
fn an_mp4_segment_has_no_byte_size_estimate() {
    let dir = tempdir().unwrap();
    let mp4 = dir.path().join("long.mp4");
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24:duration=30",
        ])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "48"])
        .arg(&mp4)
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(output.status.success(), "ffmpeg failed");
    let session = HlsSession::open(&mp4).unwrap();
    assert!(
        session.segments().len() > 2,
        "the test needs three segments"
    );
    assert_eq!(session.segment_source_bytes(0), None);
    assert_eq!(session.segment_source_bytes(1), None);
}
