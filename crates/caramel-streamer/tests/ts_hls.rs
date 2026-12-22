//! The HLS remux plays MPEG transport streams (`CAR-104`): broadcast `.ts` files and Blu-ray
//! `.m2ts` files, written here by `ffmpeg` (test-only). `ffprobe` counts what the remux sends:
//! every picture of the file once, the sound from start to end, the track asked for.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use caramel_streamer::{AudioOutputCodec, HlsOptions, HlsSession};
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

/// `seconds` of picture and of the `audio` lavfi source, with `sound` as the audio options.
fn recording(dir: &Path, name: &str, audio: &str, sound: &[&str], m2ts: bool) -> PathBuf {
    let out = dir.join(name);
    let video = format!("testsrc2=size=320x240:rate={FPS}:duration={SECONDS}");
    let mut args = vec![
        "-f",
        "lavfi",
        "-i",
        &video,
        "-f",
        "lavfi",
        "-i",
        audio,
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-g",
        "25",
    ];
    args.extend_from_slice(sound);
    args.extend_from_slice(&["-f", "mpegts"]);
    if m2ts {
        args.extend_from_slice(&["-mpegts_m2ts_mode", "1"]);
    }
    ffmpeg(&args, &out);
    out
}

/// A different tone in each of `channels` channels, so that a swapped channel shows.
fn tones(channels: usize) -> String {
    let each: Vec<String> = (1..=channels)
        .map(|n| format!("0.4*sin(2*PI*{}*t)", 150 * n))
        .collect();
    let layout = match channels {
        1 => "mono",
        2 => "stereo",
        6 => "5.1",
        7 => "7.0",
        _ => "7.1",
    };
    format!(
        "aevalsrc={}:s=48000:d={SECONDS}:c={layout}",
        each.join("|").replace(',', "\\,")
    )
}

/// The first audio track decoded by FFmpeg to 32-bit integers, one row per channel frame.
fn samples(path: &Path, channels: usize) -> Vec<Vec<i32>> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-f", "s32le", "-"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
        .stdout
        .chunks_exact(4 * channels)
        .map(|row| {
            row.as_chunks::<4>()
                .0
                .iter()
                .map(|s| i32::from_le_bytes(*s))
                .collect()
        })
        .collect()
}

#[test]
fn the_latm_sound_of_an_hd_channel_is_copied_like_adts() {
    let dir = tempdir().unwrap();
    // The same AAC frames and pictures, packed both ways.
    let source = dir.path().join("source.mp4");
    let video = format!("testsrc2=size=320x240:rate={FPS}:duration={SECONDS}");
    ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            &video,
            "-f",
            "lavfi",
            "-i",
            &tones(6),
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-c:a",
            "aac",
            "-b:a",
            "256k",
        ],
        &source,
    );
    let packed = |name: &str, flags: &str| {
        let out = dir.path().join(name);
        let source = source.to_str().unwrap();
        ffmpeg(
            &[
                "-i",
                source,
                "-c",
                "copy",
                "-f",
                "mpegts",
                "-mpegts_flags",
                flags,
            ],
            &out,
        );
        out
    };
    let adts = packed("adts.ts", "resend_headers");
    let latm = packed("latm.ts", "latm");
    assert_eq!(
        probe(&latm, "a:0", "stream=codec_name")["codec_name"],
        "aac_latm"
    );

    let session = HlsSession::open(&latm).unwrap();
    let out = served(&session, dir.path(), "latm.mp4");
    let expected = served(&HlsSession::open(&adts).unwrap(), dir.path(), "adts.mp4");
    let sound = probe(&out, "a:0", "stream=codec_name,channels,nb_read_frames");
    assert_eq!(sound["codec_name"], "aac", "{sound}");
    assert_eq!(sound["channels"], 6);
    assert_eq!(decode_errors(&out), "");
    assert_eq!(samples(&out, 6), samples(&expected, 6));

    // A seek reads from between two configurations: the same bytes as in order.
    let last = u32::try_from(session.segments().len()).unwrap() - 1;
    let alone = HlsSession::open(&latm).unwrap();
    assert_eq!(
        alone.generate_media_segment(last).unwrap(),
        session.generate_media_segment(last).unwrap()
    );
}

#[test]
fn the_mp3_sound_of_a_recording_is_converted_to_opus() {
    let dir = tempdir().unwrap();
    for (name, rate) in [("mp3.ts", "48000"), ("mp3-low.ts", "24000")] {
        let ts = recording(
            dir.path(),
            name,
            &tones(2),
            &["-c:a", "libmp3lame", "-ar", rate],
            false,
        );
        let out = served(&HlsSession::open(&ts).unwrap(), dir.path(), "mp3.mp4");
        let audio = probe(&out, "a:0", "stream=codec_name,channels,duration");
        assert_eq!(audio["codec_name"], "opus", "{audio}");
        assert_eq!(audio["channels"], 2);
        let seconds: f64 = audio["duration"].as_str().unwrap().parse().unwrap();
        assert!((seconds - f64::from(SECONDS)).abs() < 0.3, "{seconds}");
        assert_eq!(frames(&out, "v:0"), u64::from(SECONDS * FPS));
        assert_eq!(decode_errors(&out), "");
        // The tone plays from one end to the other: no hole where two pieces join.
        let sound = samples(&out, 2);
        for (at, window) in sound.chunks(4_800).enumerate().skip(2).take(114) {
            let peak = window.iter().map(|row| row[0].unsigned_abs()).max();
            assert!(peak > Some(1 << 28), "quiet at {at} tenths of a second");
        }
    }
}

#[test]
fn the_lpcm_sound_of_a_bluray_stream_keeps_every_sample_in_its_channel() {
    let dir = tempdir().unwrap();
    for (channels, format) in [(1, "s16"), (2, "s16"), (6, "s32"), (7, "s16"), (8, "s32")] {
        let m2ts = recording(
            dir.path(),
            "lpcm.m2ts",
            &tones(channels),
            &["-c:a", "pcm_bluray", "-sample_fmt", format],
            true,
        );
        // What the web player asks for.
        let web = served(&HlsSession::open(&m2ts).unwrap(), dir.path(), "web.mp4");
        // 7.0 plays in a 7.1 layout, with a silent LFE.
        let played = if channels == 7 { 8 } else { channels };
        let audio = probe(&web, "a:0", "stream=codec_name,channels");
        assert_eq!(audio["codec_name"], "opus", "{audio}");
        assert_eq!(audio["channels"], played);
        assert_eq!(decode_errors(&web), "");

        // Lossless, to compare with FFmpeg's own reading of the file.
        let options = HlsOptions {
            audio_output_codec: AudioOutputCodec::Flac,
            ..HlsOptions::default()
        };
        let session = HlsSession::open_with_options(&m2ts, options).unwrap();
        let flac = samples(&served(&session, dir.path(), "flac.mp4"), played);
        let source = samples(&m2ts, channels);
        assert!(
            flac.len() >= source.len(),
            "{} < {}",
            flac.len(),
            source.len()
        );
        for (at, (ours, theirs)) in flac.iter().zip(&source).enumerate() {
            let mut ours = ours.clone();
            if channels == 7 {
                assert_eq!(ours.remove(3), 0);
            }
            assert_eq!(&ours, theirs, "{channels} channels, sample {at}");
        }
    }
}
