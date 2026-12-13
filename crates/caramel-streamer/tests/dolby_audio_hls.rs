//! Differential tests for AC-3 / E-AC-3 audio in the HLS remux (`CAR-32`, `CAR-33`, `CAR-56`).
//!
//! `ffmpeg` (test-only) builds H.264 + AC-3 / E-AC-3 5.1 MKV fixtures; `ffprobe` and
//! `ffmpeg -f null -` check the generated fMP4:
//! - passthrough: the `dac3` / `dec3` box must announce the real layout (5.1, not 2.0);
//! - Opus conversion: the joined segments must decode cleanly, keep 5.1, last as long as the
//!   source, and sound like it across segment boundaries (no gaps or clicks at the joins).

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_streamer::{AudioOutputCodec, HlsOptions, HlsSession};
use tempfile::tempdir;

/// One distinct tone per channel (L R C LFE Ls Rs), so a swapped or missing channel shows.
const TONES: [u32; 6] = [440, 554, 659, 80, 880, 988];

fn generate_dolby_mkv(out: &Path, codec: &str, bitrate: &str, secs: u32) {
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
    for f in TONES {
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
        "-b:a",
        bitrate,
        // FFmpeg's DTS and TrueHD encoders are flagged experimental.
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

/// Decodes the first audio stream of `path` to interleaved f32 at 48 kHz, 5.1 (side).
fn decode_pcm(path: &Path) -> Vec<f32> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error"])
        .arg("-i")
        .arg(path)
        .args([
            "-map", "0:a:0", "-ac", "6", "-ar", "48000", "-f", "f32le", "-",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (samples, _) = output.stdout.as_chunks::<4>();
    samples.iter().map(|b| f32::from_le_bytes(*b)).collect()
}

#[test]
fn eac3_51_passthrough_announces_six_channels() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("eac3.mkv");
    generate_dolby_mkv(&mkv, "eac3", "640k", 6);

    let session = HlsSession::open(&mkv).unwrap();
    let out = dir.path().join("joined.mp4");
    write_joined_stream(&session, &out);

    let source = audio_stream(&mkv);
    let remuxed = audio_stream(&out);
    assert_eq!(remuxed["codec_name"], "eac3");
    assert_eq!(
        remuxed["channels"], source["channels"],
        "ffprobe: {remuxed}"
    );
    assert_eq!(remuxed["channels"], 6);
    assert_decodes_cleanly(&out);
}

/// Rewrites FFmpeg-encoded 5.1 E-AC-3 so every syncframe announces Dolby Atmos: sets
/// `addbsie` (bit 53 of the fixed header FFmpeg writes) and inserts a two-byte `addbsi` with
/// `flag_ec3_extension_type_a` and 16 objects, dropping as many padding bits before the CRC.
fn inject_eac3_atmos(stream: &[u8]) -> Vec<u8> {
    const ADDBSIE_BIT: usize = 53;
    let frame_bytes = ((usize::from(stream[2] & 0x07) << 8) | usize::from(stream[3])) * 2 + 2;
    assert_eq!(stream.len() % frame_bytes, 0, "constant frame size");
    let mut out = Vec::with_capacity(stream.len());
    for frame in stream.chunks(frame_bytes) {
        let bits: Vec<bool> = frame
            .iter()
            .flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1 == 1))
            .collect();
        assert!(!bits[50] && !bits[51] && !bits[52] && !bits[ADDBSIE_BIT]);
        let mut patched = bits[..ADDBSIE_BIT].to_vec();
        // addbsie, addbsil = 1, reserved(7), flag_ec3_extension_type_a, complexity 16.
        for (n, value) in [(1u32, 1u32), (6, 1), (7, 0), (1, 1), (8, 16)] {
            patched.extend((0..n).rev().map(|i| (value >> i) & 1 == 1));
        }
        let inserted = patched.len() - ADDBSIE_BIT - 1;
        let crc_start = bits.len() - 16;
        patched.extend_from_slice(&bits[ADDBSIE_BIT + 1..crc_start - inserted]);
        patched.extend_from_slice(&bits[crc_start..]);
        out.extend(
            patched
                .chunks(8)
                .map(|c| c.iter().fold(0u8, |acc, &b| (acc << 1) | u8::from(b))),
        );
    }
    out
}

fn run(cmd: &mut Command) {
    let output = cmd.output().expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The `dec3` payload of the first `ec-3` sample entry in an fMP4 init segment.
fn dec3_payload(init: &[u8]) -> &[u8] {
    let at = init
        .windows(4)
        .position(|w| w == b"dec3")
        .expect("init segment has a dec3 box");
    let size = u32::from_be_bytes(init[at - 4..at].try_into().unwrap()) as usize;
    &init[at + 4..at - 4 + size]
}

#[test]
fn eac3_atmos_passthrough_keeps_the_joc_flag() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("source.mkv");
    generate_dolby_mkv(&source, "eac3", "640k", 4);

    // Same film, with and without the Atmos flag in its E-AC-3 frames.
    let raw = dir.path().join("plain.eac3");
    run(Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&source)
        .args(["-map", "0:a", "-c", "copy", "-f", "eac3"])
        .arg(&raw));
    let atmos_raw = dir.path().join("atmos.eac3");
    fs::write(&atmos_raw, inject_eac3_atmos(&fs::read(&raw).unwrap())).unwrap();
    let atmos = dir.path().join("atmos.mkv");
    run(Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&source)
        .args(["-f", "eac3", "-i"])
        .arg(&atmos_raw)
        // Raw E-AC-3 has no timestamps: one 1536-sample frame every 32 ms.
        .args(["-map", "0:v", "-map", "1:a", "-c", "copy", "-bsf:a"])
        .arg("setts=ts=N*1536/48000/TB")
        .arg(&atmos));

    let plain_init = HlsSession::open(&source)
        .unwrap()
        .generate_init_segment()
        .unwrap();
    assert_eq!(
        dec3_payload(&plain_init).len(),
        5,
        "plain 5.1: no extension"
    );

    let session = HlsSession::open(&atmos).unwrap();
    let init = session.generate_init_segment().unwrap();
    let dec3 = dec3_payload(&init);
    // 5.1 description, then reserved(7) + flag_ec3_extension_type_a, then 16 objects.
    assert_eq!(dec3.len(), 7);
    assert_eq!(dec3[3], (7 << 1) | 1, "acmod 3/2 + LFE");
    assert_eq!(&dec3[5..], &[0x01, 16]);

    // The remuxed stream still decodes, as 5.1, and ffprobe reads it as Dolby Atmos.
    let joined = dir.path().join("atmos.mp4");
    write_joined_stream(&session, &joined);
    assert_decodes_cleanly(&joined);
    let stream = audio_stream(&joined);
    assert_eq!(stream["codec_name"], "eac3");
    assert_eq!(stream["channels"], 6);
    // ffprobe names the profile from the frames themselves: read them back out of the fMP4.
    let frames = dir.path().join("remuxed.eac3");
    run(Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&joined)
        .args(["-map", "0:a", "-c", "copy", "-f", "eac3"])
        .arg(&frames));
    let probed = Command::new("ffprobe")
        .args(["-v", "error", "-f", "eac3", "-show_streams", "-of", "json"])
        .arg(&frames)
        .output()
        .expect("ffprobe must be installed for tests");
    let json: serde_json::Value = serde_json::from_slice(&probed.stdout).unwrap();
    assert_eq!(
        json["streams"][0]["profile"],
        "Dolby Digital Plus + Dolby Atmos"
    );
}

#[test]
fn ac3_51_passthrough_announces_six_channels() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("ac3.mkv");
    generate_dolby_mkv(&mkv, "ac3", "448k", 6);

    let session = HlsSession::open(&mkv).unwrap();
    let out = dir.path().join("joined.mp4");
    write_joined_stream(&session, &out);

    let remuxed = audio_stream(&out);
    assert_eq!(remuxed["codec_name"], "ac3");
    assert_eq!(remuxed["channels"], 6, "ffprobe: {remuxed}");
    assert_decodes_cleanly(&out);
}

#[test]
fn eac3_51_converts_to_seamless_opus_51() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("eac3.mkv");
    generate_dolby_mkv(&mkv, "eac3", "640k", 10);
    assert_seamless_opus_51(&mkv, dir.path(), 0);
}

/// Copies `mkv`'s streams into an MP4 (`-c copy`), optionally with `moov` first.
fn remux_to_mp4(mkv: &Path, out: &Path, faststart: bool) {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    cmd.arg(mkv).args(["-c", "copy"]);
    if faststart {
        cmd.args(["-movflags", "+faststart"]);
    }
    let output = cmd.arg(out).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Number of packets ffprobe counts in the first video stream.
fn video_packets(path: &Path) -> u64 {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_packets",
            "-show_entries",
            "stream=nb_read_packets",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn mp4_eac3_converts_to_seamless_opus_51() {
    // An MP4 with its `moov` at the end, as ffmpeg writes by default (CAR-56).
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("eac3.mkv");
    generate_dolby_mkv(&mkv, "eac3", "640k", 10);
    let mp4 = dir.path().join("eac3.mp4");
    remux_to_mp4(&mkv, &mp4, false);
    assert!(HlsSession::open(&mp4).unwrap().mkv_index().is_none());
    // An edit list that keeps the encoder's 256 priming samples, as FFmpeg 6 writes it: the
    // file itself plays them, so the converted audio does too.
    set_audio_edit_media_time(&mp4, 0);
    assert_seamless_opus_51(&mp4, dir.path(), 256);
}

/// Sets the `media_time` of the audio track's edit list, as FFmpeg 9 writes it for the
/// encoder's priming samples (CAR-247): the audio then starts `ticks` into its first packet.
fn set_audio_edit_media_time(mp4: &Path, ticks: u32) {
    let mut bytes = fs::read(mp4).unwrap();
    let soun = bytes.windows(4).rposition(|w| w == b"soun").unwrap();
    let elst = bytes[..soun]
        .windows(4)
        .rposition(|w| w == b"elst")
        .unwrap();
    assert_eq!(bytes[elst + 4], 0, "version 0 edit list");
    // elst: version+flags (4), count (4), then segment_duration (4) and media_time (4).
    let at = elst + 4 + 4 + 4 + 4;
    bytes[at..at + 4].copy_from_slice(&ticks.to_be_bytes());
    fs::write(mp4, bytes).unwrap();
}

#[test]
fn mp4_eac3_with_priming_edit_list_converts_to_seamless_opus_51() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("eac3.mkv");
    generate_dolby_mkv(&mkv, "eac3", "640k", 10);
    let mp4 = dir.path().join("eac3.mp4");
    remux_to_mp4(&mkv, &mp4, false);
    // The edit list skips the encoder's 256 priming samples (FFmpeg 9 writes one).
    set_audio_edit_media_time(&mp4, 256);
    assert_seamless_opus_51(&mp4, dir.path(), 0);
}

#[test]
fn ac3_51_converts_to_seamless_opus_51() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("ac3.mkv");
    generate_dolby_mkv(&mkv, "ac3", "448k", 10);
    assert_seamless_opus_51(&mkv, dir.path(), 0);
}

#[test]
fn mp4_passthrough_keeps_every_frame() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("ac3.mkv");
    generate_dolby_mkv(&mkv, "ac3", "448k", 6);
    let mp4 = dir.path().join("ac3.mp4");
    remux_to_mp4(&mkv, &mp4, true);

    let session = HlsSession::open_with_options(
        &mp4,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(session.segments().len() >= 3);
    let out = dir.path().join("joined.mp4");
    write_joined_stream(&session, &out);

    assert_eq!(video_packets(&out), video_packets(&mp4));
    let remuxed = audio_stream(&out);
    assert_eq!(remuxed["codec_name"], "ac3");
    assert_eq!(remuxed["channels"], 6, "ffprobe: {remuxed}");
    assert_decodes_cleanly(&out);
}

/// The tones [`generate_dolby_mkv`] encodes, as FFmpeg's `sine` source makes them (amplitude
/// 1/8, phase 0 at the first sample), interleaved like `decoded` (5.1) and as long. Which tone
/// sits on which channel is read off `decoded`: it depends on how FFmpeg's `join` lays them out.
/// `unannounced_delay` is how many samples the source's encoder shifts its audio by without saying
/// so in the file (FFmpeg's DTS encoder: 512), which no player can take out either.
fn source_tones(decoded: &[f32], unannounced_delay: usize) -> Vec<f32> {
    let ch = 6;
    let len = decoded.len() / ch;
    let probe = (48_000..96_000).filter(|&n| n < len);
    let tones: Vec<f64> = (0..ch)
        .map(|c| {
            let strength = |f: u32| {
                let w = 2.0 * std::f64::consts::PI * f64::from(f) / 48_000.0;
                let (re, im) = probe.clone().fold((0f64, 0f64), |(re, im), n| {
                    let x = f64::from(decoded[n * ch + c]);
                    (re + x * (w * n as f64).cos(), im + x * (w * n as f64).sin())
                });
                re.hypot(im)
            };
            let best = TONES
                .into_iter()
                .max_by(|&a, &b| strength(a).total_cmp(&strength(b)))
                .expect("six tones");
            2.0 * std::f64::consts::PI * f64::from(best) / 48_000.0
        })
        .collect();
    (0..len)
        .flat_map(|n| {
            tones
                .iter()
                .map(move |w| match n.checked_sub(unannounced_delay) {
                    Some(t) => ((w * t as f64).sin() / 8.0) as f32,
                    None => 0.0,
                })
        })
        .collect()
}

/// Converts `source` (MKV or MP4 with E-AC-3 5.1 tones) to Opus through HLS and checks the
/// result against the source: 5.1, same length, in sync, and no gap or click at segment joins.
/// `unannounced_delay`: see [`source_tones`].
fn assert_seamless_opus_51(source: &Path, dir: &Path, unannounced_delay: usize) {
    let session = HlsSession::open_with_options(
        source,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            audio_to_opus: true,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(session.converts_audio_to_opus());
    assert!(session.segments().len() >= 4, "need several joins to test");
    assert!(
        session
            .build_master_playlist("media.m3u8")
            .contains(",opus\"")
    );
    assert!(
        session
            .build_media_playlist("init.mp4", "")
            .contains("seg_1.m4s?audio=opus")
    );

    let out = dir.join("joined.mp4");
    write_joined_stream(&session, &out);

    let remuxed = audio_stream(&out);
    assert_eq!(remuxed["codec_name"], "opus");
    assert_eq!(remuxed["channels"], 6, "ffprobe: {remuxed}");
    assert_decodes_cleanly(&out);

    // Compare with the tones the source was made from: same length, same content per channel
    // at the same time, and no broken joins. Opus is lossy, so we compare energy-normalised
    // error per 20 ms window. The tones, not a decode of the source, are the reference: the
    // encoder's priming samples come first in the source, and whether a decoder drops them
    // depends on its version (FFmpeg 9 does, FFmpeg 6 does not for Matroska), while the
    // converted audio must have dropped them to stay in sync with the picture (CAR-285).
    let ch = 6;
    let ref_len = decode_pcm(source).len() / ch;
    let converted = decode_pcm(&out);
    let conv_len = converted.len() / ch;
    let reference = source_tones(&converted, unannounced_delay);
    assert!(
        ref_len.abs_diff(conv_len) <= 48 * 40,
        "audio length differs: source {ref_len} vs converted {conv_len} samples"
    );

    let worst = worst_window_snr(&reference, &converted, ref_len.min(conv_len));
    eprintln!("worst window SNR: {worst:.1} dB");
    assert!(
        worst > 12.0,
        "a 20 ms window lost the source signal (worst SNR {worst:.1} dB): gap, click, swapped channel or audio out of sync"
    );
}

/// Lowest energy-normalised SNR, in dB, of `converted` against `reference` (both interleaved
/// 5.1) over the 20 ms windows of the full-range channels, the first and last 100 ms left out.
fn worst_window_snr(reference: &[f32], converted: &[f32], len: usize) -> f64 {
    let ch = 6;
    let window = 960;
    let start = 48 * 100; // skip the very start (encoder warm-up at t = 0)
    let end = len - 48 * 100;
    let mut worst = f64::INFINITY;
    let mut pos = start;
    while pos + window <= end {
        // LFE (index 3) is band-limited by both codecs; check the full-range channels.
        for c in [0usize, 1, 2, 4, 5] {
            let (mut sig, mut err) = (0f64, 0f64);
            for n in pos..pos + window {
                let a = f64::from(reference[n * ch + c]);
                let b = f64::from(converted[n * ch + c]);
                sig += a * a;
                err += (a - b) * (a - b);
            }
            let snr = 10.0 * (sig / err.max(1e-12)).log10();
            worst = worst.min(snr);
        }
        pos += window;
    }
    worst
}

/// The AAC encoder starts with 1024 priming samples (21 ms), which Matroska announces in the
/// track's `CodecDelay`: converted audio drops them, or it would play that late against the
/// picture (CAR-285). AAC frames last 1024 samples, not a whole number of milliseconds, so
/// every segment after the first must also start on the frame grid rather than on Matroska's
/// rounded timestamps, or the joins move by up to half a millisecond (CAR-293). Lossless FLAC
/// output shows any offset without codec noise.
#[test]
fn mkv_aac_51_converted_to_flac_stays_in_sync_across_every_join() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("aac.mkv");
    generate_dolby_mkv(&mkv, "aac", "384k", 10);
    let session = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            audio_output_codec: AudioOutputCodec::Flac,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(session.segments().len() >= 4, "need several joins to test");
    let out = dir.path().join("joined.mp4");
    write_joined_stream(&session, &out);
    assert_eq!(audio_stream(&out)["codec_name"], "flac");

    let ref_len = decode_pcm(&mkv).len() / 6;
    let converted = decode_pcm(&out);
    let len = converted.len() / 6;
    // FLAC fills its last 4096-sample block with silence.
    assert!(
        ref_len.abs_diff(len) <= 4096,
        "audio length differs: source {ref_len} vs converted {len} samples"
    );
    let len = len.min(ref_len);
    let worst = worst_window_snr(&source_tones(&converted, 0), &converted, len);
    eprintln!("worst window SNR: {worst:.1} dB");
    // FFmpeg's AAC encoder leaves 11 to 23 dB on these tones (it varies by build); audio
    // still holding its 1024 priming samples scores about -6 dB, and a segment 15 samples
    // off its neighbour about 0 dB.
    assert!(
        worst > 6.0,
        "converted AAC is out of sync with its source (worst SNR {worst:.1} dB)"
    );
}

/// An MP4 AAC track whose edit list skips the encoder's 1024 priming samples, converted to
/// FLAC: the frame grid must not keep the priming the edit list drops (CAR-293, CAR-247).
#[test]
fn mp4_aac_with_priming_edit_list_converted_to_flac_stays_in_sync() {
    let dir = tempdir().unwrap();
    // Encoded straight to MP4: exact sample timestamps (a copy from Matroska would keep its
    // millisecond-rounded ones), and the edit list FFmpeg writes for AAC's priming.
    let mp4 = dir.path().join("aac.mp4");
    generate_dolby_mkv(&mp4, "aac", "384k", 10);
    set_audio_edit_media_time(&mp4, 1024);
    let session = HlsSession::open_with_options(
        &mp4,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            audio_output_codec: AudioOutputCodec::Flac,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    let out = dir.path().join("joined.mp4");
    write_joined_stream(&session, &out);
    assert_eq!(audio_stream(&out)["codec_name"], "flac");
    let converted = decode_pcm(&out);
    let len = converted.len() / 6;
    let worst = worst_window_snr(&source_tones(&converted, 0), &converted, len);
    eprintln!("worst window SNR: {worst:.1} dB");
    assert!(
        worst > 6.0,
        "converted MP4 AAC is out of sync with its source (worst SNR {worst:.1} dB)"
    );
}

/// AC-3, E-AC-3 and AAC sent as is keep the encoder's priming samples (256, 256 and 1024) in
/// front of the sound. The init segment's edit list skips them, as Matroska's `CodecDelay`
/// asks, or the sound would play 5 ms (21 ms for AAC) late against the picture (CAR-293).
#[test]
fn mkv_audio_sent_as_is_skips_the_encoder_priming_with_an_edit_list() {
    for (codec, bitrate, priming) in [
        ("eac3", "640k", 256),
        ("ac3", "640k", 256),
        ("aac", "384k", 1024),
    ] {
        let dir = tempdir().unwrap();
        let mkv = dir.path().join(format!("{codec}.mkv"));
        generate_dolby_mkv(&mkv, codec, bitrate, 4);
        let session = HlsSession::open_with_options(
            &mkv,
            HlsOptions {
                target_segment_duration_secs: 2.0,
                ..HlsOptions::default()
            },
        )
        .unwrap();
        assert!(!session.converts_audio_to_opus(), "{codec}");
        let init = session.generate_init_segment().unwrap();
        let elst = init
            .windows(4)
            .position(|w| w == b"elst")
            .unwrap_or_else(|| panic!("{codec}: the init segment has no edit list"));
        // version + flags, entry_count, segment_duration, then media_time.
        let media_time = &init[elst + 16..elst + 20];
        assert_eq!(
            i32::from_be_bytes(media_time.try_into().unwrap()),
            priming,
            "{codec}"
        );

        // FFmpeg reads the edit list. For Dolby the stream starts the priming before 0, so
        // the first sample of real sound plays at 0, in step with the picture. For AAC it
        // treats the edit as gapless priming, drops it while decoding and starts at 0, as for
        // its own MKV → MP4 remux. (Its command-line decode of Dolby keeps the priming
        // samples whatever the container says, so a decode cannot show it.)
        let out = dir.path().join("joined.mp4");
        write_joined_stream(&session, &out);
        let stream = audio_stream(&out);
        assert_eq!(stream["codec_name"], codec);
        let start: f64 = stream["start_time"].as_str().unwrap().parse().unwrap();
        let expected = if codec == "aac" {
            0.0
        } else {
            -f64::from(priming) / 48_000.0
        };
        assert!(
            (start - expected).abs() < 1e-5,
            "the {codec} stream starts at {start} s"
        );
    }
}

#[test]
fn eac3_51_night_mode_outputs_stereo_opus_with_clean_decode() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("eac3_night.mkv");
    generate_dolby_mkv(&mkv, "eac3", "640k", 6);

    // 1. Standard Opus session advertises the virtual Night Mode rendition when enabled.
    let standard = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            audio_to_opus: true,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(standard.supports_night_mode());
    assert!(!standard.is_night_mode());
    let advertised = standard.build_master_playlist_with_night_mode(
        "media.m3u8",
        true,
        Some("FRE — Mode Nuit (2.0)"),
        Some("fre"),
    );
    assert!(
        advertised.contains("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\""),
        "expected #EXT-X-MEDIA audio group in master playlist:\n{advertised}"
    );
    assert!(
        advertised.contains("URI=\"media.m3u8?audio=opus&night=1\""),
        "expected night=1 URI in master playlist:\n{advertised}"
    );
    // The label and the language come from the file's track metadata: a hostile value must
    // not add a line or an attribute to the playlist.
    let hostile = standard.build_master_playlist_with_night_mode(
        "media.m3u8",
        true,
        Some("X\"\n#EXT-X-CONTENT-STEERING:SERVER-URI=\"https://evil.example/\""),
        Some("fr\"\n#EXT-X-CONTENT-STEERING:SERVER-URI=\"https://evil.example/"),
    );
    assert_eq!(
        hostile.lines().count(),
        advertised.lines().count(),
        "{hostile}"
    );
    assert!(
        !hostile
            .lines()
            .any(|l| l.starts_with("#EXT-X-CONTENT-STEERING")),
        "{hostile}"
    );
    assert!(!hostile.contains("LANGUAGE="), "{hostile}");

    // 2. Night Mode session downmixes 5.1 E-AC-3 to 2.0 stereo Opus with DRC + center boost.
    let session = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            night_mode: true,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(session.converts_audio_to_opus());
    assert!(session.is_night_mode());
    assert!(
        session
            .build_master_playlist("media.m3u8")
            .contains("media.m3u8?night=1")
    );
    let media_m3u8 = session.build_media_playlist("init.mp4", "");
    assert!(media_m3u8.contains("init.mp4?night=1"));
    assert!(media_m3u8.contains("seg_1.m4s?night=1"));

    let out = dir.path().join("joined_night.mp4");
    write_joined_stream(&session, &out);

    let remuxed = audio_stream(&out);
    assert_eq!(remuxed["codec_name"], "opus");
    assert_eq!(
        remuxed["channels"], 2,
        "Night Mode must output 2.0 stereo: {remuxed}"
    );
    assert_decodes_cleanly(&out);
}

/// Generates a short H.264 + `<audio_codec>` MKV for multi-codec Night Mode integration tests.
fn generate_audio_mkv(
    out: &Path,
    audio_codec: &str,
    sample_rate: u32,
    channels: u16,
    duration_secs: u32,
) {
    let layout = match channels {
        1 => "mono",
        2 => "stereo",
        6 => "5.1",
        _ => "stereo",
    };
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i"])
        .arg(format!(
            "testsrc2=size=160x90:rate=24:duration={duration_secs}"
        ))
        .args(["-f", "lavfi", "-i"])
        .arg(format!(
            "sine=frequency=440:sample_rate={sample_rate}:duration={duration_secs}"
        ))
        .args([
            "-c:v",
            "libx264",
            "-g",
            "24",
            "-keyint_min",
            "24",
            "-sc_threshold",
            "0",
        ])
        .args(["-c:a", audio_codec, "-ar"])
        .arg(sample_rate.to_string())
        .args(["-ac"])
        .arg(channels.to_string())
        .args(["-af"])
        .arg(format!("aformat=channel_layouts={layout}"))
        // FFmpeg's own Vorbis encoder is flagged experimental.
        .args(["-strict", "-2"])
        .arg(out);
    run(&mut cmd);
}

#[test]
fn aac_stereo_night_mode_outputs_stereo_opus_with_clean_decode() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("aac_stereo.mkv");
    generate_audio_mkv(&mkv, "aac", 48_000, 2, 4);

    // Normal HLS session for AAC 2.0 advertises the virtual Night Mode rendition.
    let standard = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(standard.supports_night_mode());
    assert!(!standard.is_night_mode());
    let master = standard.build_master_playlist_with_night_mode(
        "media.m3u8",
        true,
        Some("ENG — Mode Nuit (2.0)"),
        Some("eng"),
    );
    assert!(master.contains("URI=\"media.m3u8?night=1\""), "{master}");

    // Night Mode session decodes AAC 2.0 via Symphonia and emits 2.0 stereo Opus.
    let night = HlsSession::open_with_options(
        &mkv,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            night_mode: true,
            ..HlsOptions::default()
        },
    )
    .unwrap();
    assert!(night.is_night_mode());
    let out = dir.path().join("aac_stereo_night.mp4");
    write_joined_stream(&night, &out);

    let remuxed = audio_stream(&out);
    assert_eq!(remuxed["codec_name"], "opus");
    assert_eq!(remuxed["channels"], 2, "ffprobe: {remuxed}");
    assert_decodes_cleanly(&out);

    // AAC 5.1 is now eligible for Night Mode (rusty_aac decodes 1..=8 ch AAC-LC / HE-AAC).
    let mkv_51 = dir.path().join("aac_51.mkv");
    generate_audio_mkv(&mkv_51, "aac", 48_000, 6, 2);
    let session_51 = HlsSession::open(&mkv_51).unwrap();
    assert!(session_51.supports_night_mode());
}

#[test]
fn aac_44100_and_symphonia_opus_codecs_produce_valid_night_mode_opus() {
    let dir = tempdir().unwrap();
    let cases = [
        ("aac_44k", "aac", 44_100u32, 2u16),
        ("flac_51", "flac", 48_000, 6),
        ("flac_44k", "flac", 44_100, 2),
        ("mp3_44k", "libmp3lame", 44_100, 2),
        // FFmpeg's own Vorbis encoder: Homebrew's ffmpeg has no libvorbis (CAR-247).
        ("vorbis_48k", "vorbis", 48_000, 2),
        ("pcm_44k", "pcm_s16le", 44_100, 2),
        ("opus_48k", "libopus", 48_000, 2),
    ];

    for (name, ffmpeg_codec, sr, ch) in cases {
        let mkv = dir.path().join(format!("{name}.mkv"));
        generate_audio_mkv(&mkv, ffmpeg_codec, sr, ch, 4);

        let night = HlsSession::open_with_options(
            &mkv,
            HlsOptions {
                target_segment_duration_secs: 2.0,
                night_mode: true,
                ..HlsOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("failed to open Night Mode HLS for {name}: {e}"));
        assert!(night.is_night_mode(), "{name} must activate night_mode");

        let out = dir.path().join(format!("{name}_night.mp4"));
        write_joined_stream(&night, &out);

        let remuxed = audio_stream(&out);
        assert_eq!(remuxed["codec_name"], "opus", "{name}: {remuxed}");
        assert_eq!(remuxed["channels"], 2, "{name}: {remuxed}");
        assert_decodes_cleanly(&out);
    }
}

#[test]
fn dts_51_converts_to_seamless_opus_51() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("dts.mkv");
    generate_dolby_mkv(&mkv, "dca", "1509k", 10);
    // FFmpeg's DTS encoder delays its audio by 512 samples and does not say so.
    assert_seamless_opus_51(&mkv, dir.path(), 512);
}

#[test]
fn truehd_51_converts_to_seamless_opus_51() {
    let dir = tempdir().unwrap();
    let mkv = dir.path().join("truehd.mkv");
    generate_dolby_mkv(&mkv, "truehd", "0", 10);
    assert_seamless_opus_51(&mkv, dir.path(), 0);
}

/// No browser plays DTS or TrueHD: their sound becomes Opus even when the player did not ask
/// (Safari, which plays Dolby Digital, never adds `?audio=opus`). Night Mode still works.
#[test]
fn dts_and_truehd_always_convert_and_offer_night_mode() {
    let dir = tempdir().unwrap();
    for (codec, bitrate) in [("dca", "1509k"), ("truehd", "0")] {
        let mkv = dir.path().join(format!("{codec}.mkv"));
        generate_dolby_mkv(&mkv, codec, bitrate, 4);

        let plain = HlsSession::open_with_options(
            &mkv,
            HlsOptions {
                target_segment_duration_secs: 2.0,
                ..HlsOptions::default()
            },
        )
        .unwrap();
        assert!(plain.converts_audio_to_opus(), "{codec}");
        assert!(plain.supports_night_mode(), "{codec}");
        let out = dir.path().join(format!("{codec}_plain.mp4"));
        write_joined_stream(&plain, &out);
        let remuxed = audio_stream(&out);
        assert_eq!(remuxed["codec_name"], "opus", "{codec}");
        assert_eq!(remuxed["channels"], 6, "{codec}: {remuxed}");

        let night = HlsSession::open_with_options(
            &mkv,
            HlsOptions {
                target_segment_duration_secs: 2.0,
                night_mode: true,
                ..HlsOptions::default()
            },
        )
        .unwrap();
        assert!(night.is_night_mode(), "{codec}");
        let out = dir.path().join(format!("{codec}_night.mp4"));
        write_joined_stream(&night, &out);
        let remuxed = audio_stream(&out);
        assert_eq!(remuxed["codec_name"], "opus", "{codec}");
        assert_eq!(remuxed["channels"], 2, "{codec}: {remuxed}");
        assert_decodes_cleanly(&out);
        let pcm = decode_pcm(&out);
        let peak = pcm.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(
            peak > 0.05,
            "{codec}: Night Mode output is silent (peak {peak})"
        );
    }
}
