//! Differential tests for pure-Rust `rusty_aac` (5.1/7.1 decoder + AAC-LC encoder)
//! and `rusty_flac` (lossless FLAC encoder) in Caramel's HLS fMP4 pipeline.
//!
//! `ffmpeg` (test-only) generates MKV fixtures; `ffprobe` and `ffmpeg -v error -f null -`
//! verify the generated CMAF/fMP4 init + media segments.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_streamer::{AudioOutputCodec, HlsOptions, HlsSession};
use tempfile::tempdir;

const TONES_51: [u32; 6] = [440, 554, 659, 80, 880, 988];

fn generate_51_mkv(out: &Path, codec: &str, bitrate: Option<&str>, secs: u32) {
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
    cmd.arg(format!("testsrc2=size=320x240:rate=24:duration={secs}"));
    for f in TONES_51 {
        cmd.args(["-f", "lavfi", "-i"]);
        cmd.arg(format!(
            "sine=frequency={f}:sample_rate=48000:duration={secs}"
        ));
    }
    cmd.args([
        "-filter_complex",
        "[1][2][3][4][5][6]join=inputs=6:channel_layout=5.1(side)[a]",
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
        codec,
    ]);
    if let Some(br) = bitrate {
        cmd.args(["-b:a", br]);
    }
    cmd.args(["-strict", "-2"]);
    cmd.arg(out);
    let output = cmd.output().expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn generate_stereo_mkv(out: &Path, codec: &str, secs: u32) {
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
    cmd.arg(format!("testsrc2=size=320x240:rate=24:duration={secs}"));
    cmd.args(["-f", "lavfi", "-i"]);
    cmd.arg(format!(
        "sine=frequency=440:sample_rate=48000:duration={secs}"
    ));
    cmd.args(["-f", "lavfi", "-i"]);
    cmd.arg(format!(
        "sine=frequency=660:sample_rate=48000:duration={secs}"
    ));
    cmd.args([
        "-filter_complex",
        "[1][2]join=inputs=2:channel_layout=stereo[a]",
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
        codec,
        // The built-in Vorbis encoder is marked experimental.
        "-strict",
        "-2",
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

fn assert_decodes_cleanly(path: &Path) {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stderr.trim().is_empty(),
        "ffmpeg decode failed: {stderr}"
    );
}

fn decode_rms(path: &Path, channels: u16) -> f64 {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-ac",
            &channels.to_string(),
            "-ar",
            "48000",
            "-f",
            "f32le",
            "-",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (samples, _) = output.stdout.as_chunks::<4>();
    let sum_sq: f64 = samples
        .iter()
        .map(|b| f64::from(f32::from_le_bytes(*b)))
        .map(|s| s * s)
        .sum();
    (sum_sq / samples.len().max(1) as f64).sqrt()
}

#[test]
fn aac_51_mkv_night_mode_decodes_to_stereo_opus() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("aac51.mkv");
    generate_51_mkv(&mkv, "aac", Some("384k"), 6);

    let passthrough = HlsSession::open(&mkv).unwrap();
    assert!(
        passthrough.supports_night_mode(),
        "AAC 5.1 must support Night Mode via rusty_aac"
    );

    let session = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            night_mode: true,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(session.is_night_mode());
    assert_eq!(session.output_audio_codec(), Some(AudioOutputCodec::Opus));

    let out = dir.path().join("aac51_night.mp4");
    write_joined_stream(&session, &out);

    let stream = audio_stream(&out);
    assert_eq!(stream["codec_name"], "opus");
    assert_eq!(stream["channels"], 2);
    assert_decodes_cleanly(&out);
    let rms = decode_rms(&out, 2);
    assert!(rms > 0.05, "expected audible Night Mode output, rms={rms}");
}

#[test]
fn eac3_51_converts_to_aac_lc_hls_normal_and_night_mode() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("eac3_51.mkv");
    generate_51_mkv(&mkv, "eac3", Some("640k"), 6);

    // 1. Normal 5.1 E-AC-3 -> AAC-LC 5.1 (`mp4a.40.2`)
    let session_51 = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            audio_to_opus: true,
            audio_output_codec: AudioOutputCodec::Aac,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert_eq!(session_51.output_audio_codec(), Some(AudioOutputCodec::Aac));
    let master = session_51.build_master_playlist("media.m3u8");
    assert!(
        master.contains("mp4a.40.2"),
        "expected mp4a.40.2 in master playlist:\n{master}"
    );
    assert!(
        master.contains("audio_codec=aac"),
        "expected audio_codec=aac in master playlist:\n{master}"
    );

    let out_51 = dir.path().join("eac3_to_aac51.mp4");
    write_joined_stream(&session_51, &out_51);
    let stream_51 = audio_stream(&out_51);
    assert_eq!(stream_51["codec_name"], "aac");
    assert_eq!(stream_51["channels"], 6);
    assert_eq!(stream_51["sample_rate"], "48000");
    assert_decodes_cleanly(&out_51);
    let rms_51 = decode_rms(&out_51, 6);
    assert!(
        rms_51 > 0.05,
        "expected audible AAC 5.1 output, rms={rms_51}"
    );

    // 2. Night Mode 2.0 E-AC-3 -> AAC-LC 2.0 (`mp4a.40.2`)
    let session_night = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            night_mode: true,
            audio_output_codec: AudioOutputCodec::Aac,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(session_night.is_night_mode());
    let media_pl = session_night.build_media_playlist("init.mp4", "");
    assert!(
        media_pl.contains("night=1&audio_codec=aac"),
        "expected night=1&audio_codec=aac in media playlist:\n{media_pl}"
    );

    let out_night = dir.path().join("eac3_night_aac.mp4");
    write_joined_stream(&session_night, &out_night);
    let stream_night = audio_stream(&out_night);
    assert_eq!(stream_night["codec_name"], "aac");
    assert_eq!(stream_night["channels"], 2);
    assert_decodes_cleanly(&out_night);
    let rms_night = decode_rms(&out_night, 2);
    assert!(
        rms_night > 0.05,
        "expected audible Night Mode AAC output, rms={rms_night}"
    );
}

#[test]
fn dts_51_converts_to_aac_lc_hls() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("dts_51.mkv");
    generate_51_mkv(&mkv, "dca", Some("1536k"), 6);

    let session = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            audio_output_codec: AudioOutputCodec::Aac,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert_eq!(session.output_audio_codec(), Some(AudioOutputCodec::Aac));

    let out = dir.path().join("dts_to_aac51.mp4");
    write_joined_stream(&session, &out);
    let stream = audio_stream(&out);
    assert_eq!(stream["codec_name"], "aac");
    assert_eq!(stream["channels"], 6);
    assert_decodes_cleanly(&out);
    assert!(decode_rms(&out, 6) > 0.05);
}

#[test]
fn truehd_51_converts_to_lossless_flac_hls() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("truehd_51.mkv");
    generate_51_mkv(&mkv, "truehd", None, 6);

    let session = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            audio_output_codec: AudioOutputCodec::Flac,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert_eq!(session.output_audio_codec(), Some(AudioOutputCodec::Flac));
    let master = session.build_master_playlist("media.m3u8");
    assert!(
        master.contains("fLaC"),
        "expected fLaC in master playlist:\n{master}"
    );
    assert!(
        master.contains("audio_codec=flac"),
        "expected audio_codec=flac in master playlist:\n{master}"
    );

    let out = dir.path().join("truehd_to_flac51.mp4");
    write_joined_stream(&session, &out);
    let stream = audio_stream(&out);
    assert_eq!(stream["codec_name"], "flac");
    assert_eq!(stream["channels"], 6);
    assert_eq!(stream["sample_rate"], "48000");
    assert_decodes_cleanly(&out);
    let rms = decode_rms(&out, 6);
    assert!(rms > 0.05, "expected audible FLAC 5.1 output, rms={rms}");
}

#[test]
fn pcm_stereo_converts_to_lossless_flac_hls() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("pcm_stereo.mkv");
    generate_stereo_mkv(&mkv, "pcm_s16le", 6);

    let session = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            audio_output_codec: AudioOutputCodec::Flac,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert_eq!(session.output_audio_codec(), Some(AudioOutputCodec::Flac));

    let out = dir.path().join("pcm_to_flac.mp4");
    write_joined_stream(&session, &out);
    let stream = audio_stream(&out);
    assert_eq!(stream["codec_name"], "flac");
    assert_eq!(stream["channels"], 2);
    assert_eq!(stream["sample_rate"], "48000");
    assert_decodes_cleanly(&out);
    let rms = decode_rms(&out, 2);
    assert!(rms > 0.05, "expected audible FLAC stereo output, rms={rms}");
}

/// The biggest step between two samples of the first channel, away from both ends: a tone cut
/// or shifted where two pieces join jumps there.
fn biggest_step(path: &Path) -> f32 {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-af", "pan=mono|c0=c0", "-ar", "48000"])
        .args(["-f", "f32le", "-"])
        .output()
        .unwrap();
    let samples: Vec<f32> = output
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    let edge = 4_800;
    samples[edge..samples.len() - edge]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// A film whose only sound is one HLS does not carry as it is used to play silent.
#[test]
fn sounds_hls_does_not_carry_are_converted_without_being_asked() {
    let dir = tempdir().unwrap();
    for codec in [
        "flac",
        "pcm_s16le",
        "libmp3lame",
        "mp2",
        // FFmpeg's own encoder: Homebrew's FFmpeg has no libvorbis.
        "vorbis",
        "libopus",
    ] {
        let mkv = dir.path().join(format!("{codec}.mkv"));
        generate_stereo_mkv(&mkv, codec, 6);

        let session = HlsSession::open(&mkv).unwrap();
        assert_eq!(
            session.output_audio_codec(),
            Some(AudioOutputCodec::Opus),
            "{codec}"
        );
        let out = dir.path().join(format!("{codec}.mp4"));
        write_joined_stream(&session, &out);
        let stream = audio_stream(&out);
        assert_eq!(stream["codec_name"], "opus", "{codec}");
        assert_eq!(stream["channels"], 2, "{codec}");
        assert_decodes_cleanly(&out);
        let rms = decode_rms(&out, 2);
        assert!((0.07..0.11).contains(&rms), "{codec}: rms={rms}");
        // A 440 Hz tone at 1/8 of full scale moves by 0.0072 at most from one sample to the next.
        let step = biggest_step(&out);
        assert!(step < 0.012, "{codec}: a click of {step}");
    }
}

/// The first audio track of `path`, as 16-bit stereo.
fn decode_s16(path: &Path) -> Vec<i16> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-f", "s16le", "-"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let (samples, _) = output.stdout.as_chunks::<2>();
    samples.iter().map(|b| i16::from_le_bytes(*b)).collect()
}

/// The last frame of a file is shorter than the others, which must not move the last piece.
/// Noise, kept lossless to the end: a piece off by one sample shows.
#[test]
fn the_last_piece_is_in_step_when_the_last_frame_is_short() {
    let dir = tempdir().unwrap();
    for codec in ["flac", "pcm_s16le"] {
        for secs in ["7.3", "8.03", "9.555"] {
            let mkv = dir.path().join(format!("{codec}-{secs}.mkv"));
            let output = Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i"])
                .arg(format!("testsrc2=size=320x240:rate=24:duration={secs}"))
                .args(["-f", "lavfi", "-i"])
                .arg(format!(
                    "anoisesrc=sample_rate=48000:amplitude=0.3:seed=7:duration={secs}"
                ))
                .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "48"])
                .args(["-c:a", codec, "-sample_fmt", "s16", "-ac", "2"])
                .arg(&mkv)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let session = HlsSession::open_with_options(
                &mkv,
                HlsOptions {
                    audio_output_codec: AudioOutputCodec::Flac,
                    ..HlsOptions::default()
                },
            )
            .unwrap();
            let out = dir.path().join("out.mp4");
            write_joined_stream(&session, &out);
            let (source, played) = (decode_s16(&mkv), decode_s16(&out));
            assert!(played.len() >= source.len(), "{codec} {secs}: cut short");
            let wrong = source
                .iter()
                .zip(&played)
                .position(|(a, b)| (i32::from(*a) - i32::from(*b)).abs() > 1);
            assert_eq!(
                wrong.map(|n| n as f64 / 96_000.0),
                None,
                "{codec} {secs}: seconds of the first wrong sample"
            );
        }
    }
}
