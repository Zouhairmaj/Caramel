//! Phone videos (QuickTime `.mov`) through the HLS remux: `ffmpeg` (test-only) writes them the
//! way a phone does, `ffprobe` reads what the remux sends.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_streamer::remux::video_transcode::VideoTranscodeTarget;
use caramel_streamer::{HlsOptions, HlsSession};
use serde_json::Value;
use tempfile::tempdir;

fn ffmpeg(args: &[&str], out: &Path) {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(out)
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The streams `session` sends, as `ffprobe` shows them.
fn served_streams(session: &HlsSession, dir: &Path) -> Vec<Value> {
    let mut bytes = session.generate_init_segment().unwrap();
    for i in 0..session.segments().len() as u32 {
        bytes.extend(session.generate_media_segment(i).unwrap());
    }
    let out = dir.join("served.mp4");
    fs::write(&out, bytes).unwrap();
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-show_streams", "-of", "json"])
        .arg(&out)
        .output()
        .expect("ffprobe must be installed for tests");
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    json["streams"].as_array().unwrap().clone()
}

/// QuickTime puts the AAC settings of a sound track one box deeper than MP4 (`wave`), and a
/// phone held upright films a lying picture with a note to turn it.
#[test]
fn a_phone_video_keeps_its_sound_and_its_direction() {
    let dir = tempdir().unwrap();
    let flat = dir.path().join("flat.mp4");
    #[rustfmt::skip]
    ffmpeg(&[
        "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=24:duration=4",
        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4",
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "48", "-c:a", "aac",
    ], &flat);

    for degrees in [0, 90, 180, -90] {
        let mov = dir.path().join("phone.mov");
        #[rustfmt::skip]
        ffmpeg(&[
            "-display_rotation", &degrees.to_string(), "-i", flat.to_str().unwrap(), "-c", "copy",
        ], &mov);
        let converted = VideoTranscodeTarget {
            max_height: 480,
            hardware_max_height: None,
        };
        for video_transcode in [None, Some(converted)] {
            let session = HlsSession::open_with_options(
                &mov,
                HlsOptions {
                    video_transcode,
                    ..HlsOptions::default()
                },
            )
            .unwrap();
            let streams = served_streams(&session, dir.path());
            let of = |kind: &str| streams.iter().find(|s| s["codec_type"] == kind);
            assert_eq!(
                of("audio").expect("the sound of the video")["codec_name"],
                "aac"
            );
            let video = of("video").unwrap();
            let rotation = video["side_data_list"][0]["rotation"].as_i64().unwrap_or(0);
            assert_eq!(rotation.abs(), i64::from(degrees).abs(), "{degrees}");
            assert_eq!(rotation.rem_euclid(360), i64::from(degrees).rem_euclid(360));
        }
    }
}
