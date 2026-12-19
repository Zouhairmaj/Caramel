//! The HLS remux plays MPEG transport streams (`CAR-104`): broadcast `.ts` files and Blu-ray
//! `.m2ts` files, written here by `ffmpeg` (test-only). `ffprobe` counts what the remux sends:
//! every picture of the file once, the sound from start to end, the track asked for.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use caramel_streamer::{HlsOptions, HlsSession};
use tempfile::tempdir;

const SECONDS: u32 = 12;
const FPS: u32 = 25;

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

/// A broadcast-like recording: H.264 with B-frames and a key frame every second, stereo AAC
/// (English) and 5.1 AC-3 (French).
fn broadcast_ts(dir: &Path) -> PathBuf {
    let out = dir.join("recording.ts");
    let video = format!("testsrc2=size=320x240:rate={FPS}:duration={SECONDS}");
    let tone = format!("sine=frequency=440:sample_rate=48000:duration={SECONDS}");
    let gop = FPS.to_string();
    ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            &video,
            "-f",
            "lavfi",
            "-i",
            &tone,
            "-f",
            "lavfi",
            "-i",
            &tone,
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:a",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-bf",
            "2",
            "-g",
            &gop,
            "-c:a:0",
            "aac",
            "-ac:a:0",
            "2",
            "-c:a:1",
            "ac3",
            "-ac:a:1",
            "6",
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:a:1",
            "language=fra",
            "-f",
            "mpegts",
        ],
        &out,
    );
    out
}

/// A Blu-ray-like stream: HEVC in 192-byte packets, E-AC-3 sound.
fn bluray_m2ts(dir: &Path) -> PathBuf {
    let out = dir.join("00001.m2ts");
    let video = format!("testsrc2=size=320x240:rate={FPS}:duration={SECONDS}");
    let tone = format!("sine=frequency=440:sample_rate=48000:duration={SECONDS}");
    let gop = FPS.to_string();
    ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            &video,
            "-f",
            "lavfi",
            "-i",
            &tone,
            "-c:v",
            "libx265",
            "-x265-params",
            "log-level=none",
            "-pix_fmt",
            "yuv420p",
            "-g",
            &gop,
            "-c:a",
            "eac3",
            "-ac",
            "2",
            "-f",
            "mpegts",
            "-mpegts_m2ts_mode",
            "1",
        ],
        &out,
    );
    out
}

/// Init segment and every media segment of the session, in one file.
fn served(session: &HlsSession, dir: &Path, name: &str) -> PathBuf {
    let mut bytes = session.generate_init_segment().unwrap();
    for i in 0..u32::try_from(session.segments().len()).unwrap() {
        bytes.extend(session.generate_media_segment(i).unwrap());
    }
    let out = dir.join(name);
    fs::write(&out, bytes).unwrap();
    out
}

fn probe(path: &Path, stream: &str, entries: &str) -> serde_json::Value {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-count_frames", "-select_streams", stream])
        .args(["-show_entries", entries, "-of", "json"])
        .arg(path)
        .output()
        .expect("ffprobe must be installed for tests");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["streams"][0].clone()
}

fn frames(path: &Path, stream: &str) -> u64 {
    probe(path, stream, "stream=nb_read_frames")["nb_read_frames"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

/// Decodes the whole file and returns what FFmpeg complained about.
fn decode_errors(path: &Path) -> String {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "error", "-i"])
        .arg(path)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_broadcast_recording_is_remuxed_with_every_picture_and_its_sound() {
    let dir = tempdir().unwrap();
    let ts = broadcast_ts(dir.path());
    let session = HlsSession::open(&ts).unwrap();
    assert!(session.segments().len() >= 2, "{:?}", session.segments());

    let out = served(&session, dir.path(), "served.mp4");
    assert_eq!(frames(&out, "v:0"), u64::from(SECONDS * FPS));
    let audio = probe(&out, "a:0", "stream=codec_name,channels,nb_read_frames");
    assert_eq!(audio["codec_name"], "aac");
    assert_eq!(audio["channels"], 2);
    // 1024 samples a frame at 48 kHz: the whole length, give or take the encoder's padding.
    let audio_frames: u64 = audio["nb_read_frames"].as_str().unwrap().parse().unwrap();
    let expected = u64::from(SECONDS) * 48_000 / 1024;
    assert!(
        audio_frames.abs_diff(expected) <= 3,
        "{audio_frames} vs {expected}"
    );
    assert_eq!(decode_errors(&out), "");
}

#[test]
fn the_audio_track_asked_by_stream_index_is_served() {
    let dir = tempdir().unwrap();
    let ts = broadcast_ts(dir.path());
    // Index 2: the French AC-3 track (video 0, English 1).
    let session = HlsSession::open_with_options(
        &ts,
        HlsOptions {
            audio_track: Some(2),
            ..HlsOptions::default()
        },
    )
    .unwrap();
    let out = served(&session, dir.path(), "french.mp4");
    let audio = probe(&out, "a:0", "stream=codec_name,channels");
    assert_eq!(audio["codec_name"], "ac3");
    assert_eq!(audio["channels"], 6);
}

#[test]
fn a_segment_read_alone_is_the_same_as_in_order() {
    let dir = tempdir().unwrap();
    let ts = broadcast_ts(dir.path());
    let in_order = HlsSession::open(&ts).unwrap();
    let all: Vec<Vec<u8>> = (0..u32::try_from(in_order.segments().len()).unwrap())
        .map(|i| in_order.generate_media_segment(i).unwrap())
        .collect();
    // A fresh session, as after a seek: no place of the file known yet.
    for i in [2_u32, 1, 0] {
        let fresh = HlsSession::open(&ts).unwrap();
        assert_eq!(
            fresh.generate_media_segment(i).unwrap(),
            all[i as usize],
            "segment {i}"
        );
    }
}

#[test]
fn a_bluray_stream_is_remuxed() {
    let dir = tempdir().unwrap();
    let m2ts = bluray_m2ts(dir.path());
    let session = HlsSession::open(&m2ts).unwrap();
    let out = served(&session, dir.path(), "bluray.mp4");
    let video = probe(&out, "v:0", "stream=codec_name,width,nb_read_frames");
    assert_eq!(video["codec_name"], "hevc");
    assert_eq!(video["width"], 320);
    assert_eq!(video["nb_read_frames"], (SECONDS * FPS).to_string());
    assert_eq!(
        probe(&out, "a:0", "stream=codec_name")["codec_name"],
        "eac3"
    );
    assert_eq!(decode_errors(&out), "");
}

/// A DVB-like recording: MPEG-2 video (which no browser plays) with AC-3 sound.
fn dvb_ts(dir: &Path) -> PathBuf {
    let out = dir.join("dvb.ts");
    let video = "testsrc2=size=320x240:rate=25:duration=6";
    let tone = "sine=frequency=440:sample_rate=48000:duration=6";
    ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            video,
            "-f",
            "lavfi",
            "-i",
            tone,
            "-c:v",
            "mpeg2video",
            "-b:v",
            "2M",
            "-g",
            "12",
            "-bf",
            "2",
            "-c:a",
            "ac3",
            "-f",
            "mpegts",
        ],
        &out,
    );
    out
}

#[test]
fn the_mpeg2_video_of_a_dvb_recording_is_converted_to_h264() {
    use caramel_streamer::remux::video_transcode::VideoTranscodeTarget;
    let dir = tempdir().unwrap();
    let ts = dvb_ts(dir.path());
    let session = HlsSession::open_with_options(
        &ts,
        HlsOptions {
            video_transcode: Some(VideoTranscodeTarget {
                max_height: 720,
                hardware_max_height: None,
            }),
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(session.transcodes_video());
    let out = served(&session, dir.path(), "dvb.mp4");
    let video = probe(&out, "v:0", "stream=codec_name,width,nb_read_frames");
    assert_eq!(video["codec_name"], "h264");
    assert_eq!(video["width"], 320);
    assert_eq!(video["nb_read_frames"], "150");
    assert_eq!(probe(&out, "a:0", "stream=codec_name")["codec_name"], "ac3");
}

/// A DVB SD recording: MPEG-2 video and MP2 stereo sound, the only audio track (many European
/// channels broadcast it that way).
fn dvb_mp2_ts(dir: &Path) -> PathBuf {
    let out = dir.join("dvb-mp2.ts");
    let video = format!("testsrc2=size=320x240:rate={FPS}:duration={SECONDS}");
    let tone = format!("sine=frequency=440:sample_rate=48000:duration={SECONDS}");
    ffmpeg(
        &[
            "-f", "lavfi", "-i", &video, "-f", "lavfi", "-i", &tone, "-c:v", "libx264", "-g", "25",
            "-c:a", "mp2", "-b:a", "192k", "-ac", "2", "-f", "mpegts",
        ],
        &out,
    );
    out
}

#[test]
fn the_mp2_sound_of_a_dvb_recording_is_converted_to_opus() {
    let dir = tempdir().unwrap();
    let ts = dvb_mp2_ts(dir.path());
    let session = HlsSession::open(&ts).unwrap();
    let out = served(&session, dir.path(), "mp2.mp4");
    let audio = probe(&out, "a:0", "stream=codec_name,channels,duration");
    assert_eq!(audio["codec_name"], "opus", "{audio}");
    assert_eq!(audio["channels"], 2);
    // The sound runs the whole recording, not a few pieces of it.
    let seconds: f64 = audio["duration"].as_str().unwrap().parse().unwrap();
    assert!((seconds - f64::from(SECONDS)).abs() < 0.3, "{seconds}");
    assert_eq!(frames(&out, "v:0"), u64::from(SECONDS * FPS));
    assert_eq!(decode_errors(&out), "");
}
