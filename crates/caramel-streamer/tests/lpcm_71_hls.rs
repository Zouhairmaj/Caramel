//! 7.1 and the lossless LPCM bridge in the HLS fMP4 pipeline (CAR-249), checked against
//! `ffmpeg` / `ffprobe` (test-only): a 24-bit PCM 7.1 film converted to LPCM or FLAC must
//! announce 8 channels and decode back to the source samples, bit for bit.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_streamer::{AudioOutputCodec, HlsOptions, HlsSession};
use tempfile::tempdir;

const TONES_71: [u32; 8] = [440, 554, 659, 80, 880, 988, 1175, 1319];

/// A 6-second MKV with H.264 video and 24-bit PCM 7.1, one tone per channel.
fn generate_pcm_71_mkv(out: &Path) {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
    ]);
    cmd.arg("testsrc2=size=320x240:rate=24:duration=6");
    for f in TONES_71 {
        cmd.args(["-f", "lavfi", "-i"]);
        cmd.arg(format!("sine=frequency={f}:sample_rate=48000:duration=6"));
    }
    cmd.args([
        "-filter_complex",
        "[1][2][3][4][5][6][7][8]join=inputs=8:channel_layout=7.1[a]",
        "-map",
        "0:v",
        "-map",
        "[a]",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-g",
        "48",
        "-keyint_min",
        "48",
        "-sc_threshold",
        "0",
        "-c:a",
        "pcm_s24le",
    ]);
    cmd.arg(out);
    let output = cmd.output().expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_joined_stream(session: &HlsSession, out: &Path) {
    let mut bytes = session.generate_init_segment().unwrap();
    for i in 0..session.segments().len() as u32 {
        bytes.extend(session.generate_media_segment(i).unwrap());
    }
    fs::write(out, bytes).unwrap();
}

fn audio_stream(path: &Path) -> serde_json::Value {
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
        .arg(path)
        .output()
        .expect("ffprobe must be installed for tests");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    json["streams"][0].clone()
}

/// Every sample of the first audio track as 32-bit integers, channels interleaved in the
/// order the file declares.
fn decode_s32(path: &Path) -> Vec<i32> {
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
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| i32::from_le_bytes(*b))
        .collect()
}

fn assert_same_samples(source: &Path, converted: &Path) {
    let want = decode_s32(source);
    let got = decode_s32(converted);
    // The converted stream ends on a whole sample; compare what both hold.
    let common = want.len().min(got.len());
    assert!(
        common >= 48_000 * 8 * 5,
        "too little audio: {} samples",
        got.len()
    );
    let first_diff = want[..common]
        .iter()
        .zip(&got[..common])
        .position(|(a, b)| a != b)
        .map(|i| i / 8);
    assert_eq!(
        first_diff, None,
        "decoded samples differ from the source at this frame"
    );
}

fn open(mkv: &Path, codec: AudioOutputCodec) -> HlsSession {
    let session = HlsSession::open_with_options(
        mkv,
        HlsOptions {
            audio_output_codec: codec,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert_eq!(session.output_audio_codec(), Some(codec));
    session
}

#[test]
fn pcm_71_converts_to_bit_exact_lpcm_71() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("pcm71.mkv");
    generate_pcm_71_mkv(&mkv);

    let session = open(&mkv, AudioOutputCodec::Lpcm);
    let master = session.build_master_playlist("media.m3u8");
    assert!(
        master.contains("ipcm"),
        "expected ipcm in master playlist:\n{master}"
    );
    assert!(
        master.contains("audio_codec=lpcm"),
        "expected audio_codec=lpcm in master playlist:\n{master}"
    );

    let out = dir.path().join("lpcm71.mp4");
    write_joined_stream(&session, &out);
    let stream = audio_stream(&out);
    assert_eq!(stream["codec_name"], "pcm_s24le");
    assert_eq!(stream["channels"], 8);
    assert_eq!(stream["sample_rate"], "48000");
    assert_same_samples(&mkv, &out);
}

#[test]
fn pcm_71_converts_to_bit_exact_flac_71() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("pcm71.mkv");
    generate_pcm_71_mkv(&mkv);

    let session = open(&mkv, AudioOutputCodec::Flac);
    let out = dir.path().join("flac71.mp4");
    write_joined_stream(&session, &out);
    let stream = audio_stream(&out);
    assert_eq!(stream["codec_name"], "flac");
    assert_eq!(stream["channels"], 8);
    assert_same_samples(&mkv, &out);
}

#[test]
fn aac_output_of_a_71_source_stays_51() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("pcm71.mkv");
    generate_pcm_71_mkv(&mkv);

    let session = open(&mkv, AudioOutputCodec::Aac);
    let out = dir.path().join("aac51.mp4");
    write_joined_stream(&session, &out);
    let stream = audio_stream(&out);
    assert_eq!(stream["codec_name"], "aac");
    assert_eq!(stream["channels"], 6);
}
