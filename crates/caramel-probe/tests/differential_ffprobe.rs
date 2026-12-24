//! Differential test suite validating `caramel_probe` against `ffprobe` on real
//! FFmpeg-generated MKV, MP4, MPEG-TS / M2TS and AVI files.
//!
//! Note: `ffprobe` is strictly confined to this test file and is NEVER invoked in `src/`.

use std::path::Path;
use std::process::Command;

use caramel_core::{HdrFormat, TrackKind};
use caramel_probe::{ProbeResult, probe_file};
use serde::Deserialize;
use tempfile::TempDir;

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    format: FfprobeFormat,
    streams: Vec<FfprobeStream>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    format_name: String,
    duration: Option<String>,
    size: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    codec_type: String,
    codec_name: String,
    width: Option<i32>,
    height: Option<i32>,
    channels: Option<i32>,
    color_transfer: Option<String>,
    profile: Option<String>,
    tags: Option<FfprobeTags>,
}

#[derive(Debug, Deserialize)]
struct FfprobeTags {
    language: Option<String>,
}

fn run_ffmpeg(args: &[&str]) {
    let output = Command::new("ffmpeg")
        .args(args)
        .output()
        .expect("failed to execute ffmpeg (ensure ffmpeg is installed in PATH)");
    assert!(
        output.status.success(),
        "ffmpeg failed ({:?}):\n{}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_ffprobe(path: &Path) -> FfprobeOutput {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .expect("failed to execute ffprobe (ensure ffprobe is installed in PATH)");
    assert!(
        output.status.success(),
        "ffprobe failed on {}:\n{}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("valid ffprobe JSON output")
}

fn normalize_ffprobe_codec(codec_name: &str) -> &str {
    match codec_name {
        "subrip" => "srt",
        "hdmv_pgs_subtitle" => "pgs",
        other => other,
    }
}

fn normalize_ffprobe_lang(tags: Option<&FfprobeTags>) -> Option<String> {
    tags.and_then(|t| t.language.as_deref())
        .map(str::to_ascii_lowercase)
        .filter(|l| !l.is_empty() && l != "und")
}

fn assert_matches_ffprobe(probe: &ProbeResult, ff: &FfprobeOutput, expected_container: &str) {
    assert_eq!(probe.container, expected_container);
    match expected_container {
        "mkv" | "webm" => assert!(
            ff.format.format_name.contains("matroska"),
            "ffprobe format_name '{}' should include matroska",
            ff.format.format_name
        ),
        "mp4" | "m4v" | "mov" => assert!(
            ff.format.format_name.contains("mp4") || ff.format.format_name.contains("mov"),
            "ffprobe format_name '{}' should include mp4/mov",
            ff.format.format_name
        ),
        "ts" | "m2ts" => assert_eq!(ff.format.format_name, "mpegts"),
        "avi" => assert_eq!(ff.format.format_name, "avi"),
        other => panic!("unexpected container {other}"),
    }

    if let Some(ref sz) = ff.format.size {
        let ff_size: u64 = sz.parse().expect("numeric ffprobe size");
        assert_eq!(probe.size_bytes, ff_size);
    }

    if let Some(ref dur_str) = ff.format.duration {
        let ff_dur: f64 = dur_str.parse().expect("numeric ffprobe duration");
        let probe_dur = probe
            .duration_seconds
            .expect("caramel-probe should extract duration");
        assert!(
            (probe_dur - ff_dur).abs() <= 0.1,
            "duration mismatch: caramel-probe={probe_dur:.3}s vs ffprobe={ff_dur:.3}s"
        );
    }

    assert_eq!(
        probe.tracks.len(),
        ff.streams.len(),
        "stream count mismatch: caramel-probe={} vs ffprobe={}",
        probe.tracks.len(),
        ff.streams.len()
    );

    for (idx, (track, ff_stream)) in probe.tracks.iter().zip(ff.streams.iter()).enumerate() {
        assert_eq!(track.stream_index, idx as i32);

        let expected_kind = match ff_stream.codec_type.as_str() {
            "video" => TrackKind::Video,
            "audio" => TrackKind::Audio,
            "subtitle" => TrackKind::Subtitle,
            other => panic!("unexpected ffprobe codec_type: {other}"),
        };
        assert_eq!(track.kind, expected_kind, "stream {idx} kind mismatch");

        // An AVI only says "PCM" and the size of a sample; ffprobe names the kind.
        let expected_codec = match normalize_ffprobe_codec(&ff_stream.codec_name) {
            "pcm_s16le" if expected_container == "avi" => "pcm",
            other => other,
        };
        assert_eq!(track.codec, expected_codec, "stream {idx} codec mismatch");

        let ff_lang = normalize_ffprobe_lang(ff_stream.tags.as_ref());
        assert_eq!(track.language, ff_lang, "stream {idx} language mismatch");

        match expected_kind {
            TrackKind::Video => {
                assert_eq!(track.width, ff_stream.width, "stream {idx} width mismatch");
                assert_eq!(
                    track.height, ff_stream.height,
                    "stream {idx} height mismatch"
                );
                if ff_stream.color_transfer.as_deref() == Some("smpte2084") {
                    assert_eq!(
                        track.hdr_format,
                        Some(HdrFormat::Hdr10),
                        "stream {idx} should detect HDR10"
                    );
                } else if ff_stream.color_transfer.as_deref() == Some("arib-std-b67") {
                    assert_eq!(
                        track.hdr_format,
                        Some(HdrFormat::Hlg),
                        "stream {idx} should detect HLG"
                    );
                }
            }
            TrackKind::Audio => {
                assert_eq!(
                    track.channels, ff_stream.channels,
                    "stream {idx} channels mismatch"
                );
            }
            TrackKind::Subtitle => {}
        }
    }
}

fn write_sample_srt(dir: &TempDir) -> std::path::PathBuf {
    let path = dir.path().join("sample.srt");
    std::fs::write(&path, "1\n00:00:00,000 --> 00:00:01,500\nHello Caramel\n").unwrap();
    path
}

#[test]
fn differential_mkv_multitrack_h264_aac_ac3_srt() {
    let dir = tempfile::tempdir().unwrap();
    let srt = write_sample_srt(&dir);
    let mkv_path = dir.path().join("multitrack.mkv");

    run_ffmpeg(&[
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=2:size=320x240:rate=24",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=2:sample_rate=48000",
        "-f",
        "lavfi",
        "-i",
        "anoisesrc=duration=2:sample_rate=48000:amplitude=0.05",
        "-i",
        srt.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-map",
        "2:a:0",
        "-map",
        "3:s:0",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a:0",
        "aac",
        "-ac:a:0",
        "2",
        "-c:a:1",
        "ac3",
        "-ac:a:1",
        "6",
        "-c:s",
        "srt",
        "-metadata:s:a:0",
        "language=eng",
        "-metadata:s:a:1",
        "language=fre",
        "-metadata:s:s:0",
        "language=eng",
        mkv_path.to_str().unwrap(),
    ]);

    let probe = probe_file(&mkv_path).expect("probe multitrack MKV");
    let ff = run_ffprobe(&mkv_path);
    assert_matches_ffprobe(&probe, &ff, "mkv");
    assert_eq!(probe.tracks[1].channels, Some(2));
    assert_eq!(probe.tracks[2].channels, Some(6));
    assert_eq!(probe.tracks[3].kind, TrackKind::Subtitle);
}

#[test]
fn differential_webm_vp9_opus_webvtt() {
    let dir = tempfile::tempdir().unwrap();
    let srt = write_sample_srt(&dir);
    let webm_path = dir.path().join("subtitled.webm");
    run_ffmpeg(&[
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=2:size=160x120:rate=24",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=2:sample_rate=48000",
        "-i",
        srt.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-map",
        "2:s:0",
        "-c:v",
        "libvpx-vp9",
        "-deadline",
        "realtime",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "libopus",
        "-c:s",
        "webvtt",
        "-metadata:s:s:0",
        "language=fre",
        webm_path.to_str().unwrap(),
    ]);

    let probe = probe_file(&webm_path).expect("probe WebM");
    let ff = run_ffprobe(&webm_path);
    assert_matches_ffprobe(&probe, &ff, "webm");
    // FFmpeg names the older WebM id (`D_WEBVTT/SUBTITLES`) like the Matroska one.
    assert_eq!(probe.tracks[2].kind, TrackKind::Subtitle);
    assert_eq!(probe.tracks[2].codec, "webvtt");
}

#[test]
fn differential_mkv_hevc_hdr10() {
    let dir = tempfile::tempdir().unwrap();
    let mkv_path = dir.path().join("hdr10.mkv");

    run_ffmpeg(&[
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=1:size=320x180:rate=24",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=1:sample_rate=48000",
        "-vf",
        "setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc",
        "-c:v",
        "libx265",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p10le",
        "-color_primaries",
        "bt2020",
        "-color_trc",
        "smpte2084",
        "-colorspace",
        "bt2020nc",
        "-x265-params",
        "log-level=error:hdr-opt=1:repeat-headers=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
        "-c:a",
        "aac",
        "-ac",
        "2",
        "-metadata:s:a:0",
        "language=eng",
        mkv_path.to_str().unwrap(),
    ]);

    let probe = probe_file(&mkv_path).expect("probe HDR10 MKV");
    let ff = run_ffprobe(&mkv_path);
    assert_matches_ffprobe(&probe, &ff, "mkv");
    assert_eq!(probe.tracks[0].codec, "hevc");
    assert_eq!(probe.tracks[0].hdr_format, Some(HdrFormat::Hdr10));
}

#[test]
fn differential_mp4_multitrack_trailing_moov_and_faststart() {
    let dir = tempfile::tempdir().unwrap();
    let srt = write_sample_srt(&dir);

    for (name, extra_args) in [
        ("trailing_moov.mp4", &[][..]),
        ("faststart.mp4", &["-movflags", "+faststart"][..]),
    ] {
        let mp4_path = dir.path().join(name);
        let mut args = vec![
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=2:size=640x360:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2:sample_rate=48000",
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=duration=2:sample_rate=48000:amplitude=0.05",
            "-i",
            srt.to_str().unwrap(),
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-map",
            "2:a:0",
            "-map",
            "3:s:0",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a:0",
            "aac",
            "-ac:a:0",
            "2",
            "-c:a:1",
            "ac3",
            "-ac:a:1",
            "6",
            "-c:s",
            "mov_text",
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:a:1",
            "language=fre",
            "-metadata:s:s:0",
            "language=eng",
        ];
        args.extend_from_slice(extra_args);
        args.push(mp4_path.to_str().unwrap());

        run_ffmpeg(&args);

        let probe = probe_file(&mp4_path).expect("probe multitrack MP4");
        let ff = run_ffprobe(&mp4_path);
        assert_matches_ffprobe(&probe, &ff, "mp4");
        assert_eq!(probe.tracks[1].channels, Some(2));
        assert_eq!(probe.tracks[2].channels, Some(6));
        assert_eq!(probe.tracks[3].kind, TrackKind::Subtitle);
        assert_eq!(probe.tracks[3].codec, "mov_text");
    }
}

#[test]
fn differential_mp4_hevc_hdr10() {
    let dir = tempfile::tempdir().unwrap();
    let mp4_path = dir.path().join("hdr10.mp4");

    run_ffmpeg(&[
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=1:size=320x180:rate=24",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=1:sample_rate=48000",
        "-vf",
        "setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc",
        "-c:v",
        "libx265",
        "-tag:v",
        "hvc1",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p10le",
        "-color_primaries",
        "bt2020",
        "-color_trc",
        "smpte2084",
        "-colorspace",
        "bt2020nc",
        "-x265-params",
        "log-level=error:hdr-opt=1:repeat-headers=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
        "-c:a",
        "aac",
        "-ac",
        "2",
        "-metadata:s:a:0",
        "language=eng",
        mp4_path.to_str().unwrap(),
    ]);

    let probe = probe_file(&mp4_path).expect("probe HDR10 MP4");
    let ff = run_ffprobe(&mp4_path);
    assert_matches_ffprobe(&probe, &ff, "mp4");
    assert_eq!(probe.tracks[0].codec, "hevc");
    assert_eq!(probe.tracks[0].hdr_format, Some(HdrFormat::Hdr10));
}

/// MSB-first bit string helpers for patching real bitstreams.
fn to_bits(bytes: &[u8]) -> Vec<bool> {
    bytes
        .iter()
        .flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1 == 1))
        .collect()
}

fn from_bits(bits: &[bool]) -> Vec<u8> {
    bits.chunks(8)
        .map(|c| c.iter().fold(0u8, |acc, &b| (acc << 1) | u8::from(b)))
        .collect()
}

fn push_bits(out: &mut Vec<bool>, n: u32, value: u32) {
    for i in (0..n).rev() {
        out.push((value >> i) & 1 == 1);
    }
}

/// Turns FFmpeg-encoded 5.1 E-AC-3 into a stream announcing Dolby Atmos: sets `addbsie` and
/// inserts a two-byte `addbsi` (`flag_ec3_extension_type_a`, 16 objects) in every syncframe,
/// dropping as many padding bits before the final CRC so each frame keeps its size.
///
/// FFmpeg's encoder writes a fixed header for this input (no `compr`, no mixing or
/// informational metadata, 6 blocks), which puts `addbsie` at bit 53; the asserts check it.
fn inject_eac3_atmos(stream: &[u8]) -> Vec<u8> {
    const ADDBSIE_BIT: usize = 53;
    let frame_bytes = ((usize::from(stream[2] & 0x07) << 8) | usize::from(stream[3])) * 2 + 2;
    assert_eq!(stream.len() % frame_bytes, 0, "constant frame size");
    let mut out = Vec::with_capacity(stream.len());
    for frame in stream.chunks(frame_bytes) {
        let bits = to_bits(frame);
        assert_eq!(&frame[..2], &[0x0B, 0x77]);
        assert!(!bits[50], "compre must be 0");
        assert!(!bits[51] && !bits[52], "mixmdate / infomdate must be 0");
        assert!(!bits[ADDBSIE_BIT], "addbsie must be 0 before patching");

        let mut patched = bits[..ADDBSIE_BIT].to_vec();
        push_bits(&mut patched, 1, 1); // addbsie
        push_bits(&mut patched, 6, 1); // addbsil: 2 bytes
        push_bits(&mut patched, 7, 0); // reserved
        push_bits(&mut patched, 1, 1); // flag_ec3_extension_type_a
        push_bits(&mut patched, 8, 16); // complexity_index_type_a
        let inserted = patched.len() - ADDBSIE_BIT - 1;
        let crc_start = bits.len() - 16;
        patched.extend_from_slice(&bits[ADDBSIE_BIT + 1..crc_start - inserted]);
        patched.extend_from_slice(&bits[crc_start..]);
        assert_eq!(patched.len(), bits.len());
        out.extend_from_slice(&from_bits(&patched));
    }
    out
}

fn encode_raw_eac3(dir: &TempDir) -> Vec<u8> {
    let raw = dir.path().join("real.eac3");
    run_ffmpeg(&[
        "-y",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=2:sample_rate=48000",
        "-ac",
        "6",
        "-c:a",
        "eac3",
        "-b:a",
        "384k",
        raw.to_str().unwrap(),
    ]);
    std::fs::read(&raw).unwrap()
}

fn ffprobe_says_atmos(ff: &FfprobeOutput) -> bool {
    ff.streams[0]
        .profile
        .as_deref()
        .is_some_and(|p| p.contains("Dolby Atmos"))
}

#[test]
fn differential_eac3_dolby_atmos_flag() {
    let dir = tempfile::tempdir().unwrap();
    let plain = encode_raw_eac3(&dir);
    let atmos = inject_eac3_atmos(&plain);

    for (name, stream, expect_atmos) in [("plain", &plain, false), ("atmos", &atmos, true)] {
        let raw = dir.path().join(format!("{name}.eac3"));
        std::fs::write(&raw, stream).unwrap();
        for ext in ["mkv", "mp4"] {
            let path = dir.path().join(format!("{name}.{ext}"));
            run_ffmpeg(&[
                "-y",
                "-f",
                "eac3",
                "-i",
                raw.to_str().unwrap(),
                "-c",
                "copy",
                path.to_str().unwrap(),
            ]);
            let probe = probe_file(&path).expect("probe E-AC-3 file");
            let ff = run_ffprobe(&path);
            assert_eq!(probe.tracks[0].codec, "eac3");
            assert_eq!(probe.tracks[0].channels, Some(6));
            assert_eq!(
                ffprobe_says_atmos(&ff),
                expect_atmos,
                "ffprobe profile of {name}.{ext}: {:?}",
                ff.streams[0].profile
            );
            assert_eq!(
                probe.tracks[0].atmos, expect_atmos,
                "caramel-probe Atmos flag of {name}.{ext}"
            );
        }
    }
}

#[test]
fn differential_mkv_truehd_without_atmos() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("truehd.mkv");
    run_ffmpeg(&[
        "-y",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=2:sample_rate=48000",
        "-ac",
        "6",
        "-c:a",
        "truehd",
        "-strict",
        "-2",
        path.to_str().unwrap(),
    ]);
    let probe = probe_file(&path).expect("probe TrueHD MKV");
    let ff = run_ffprobe(&path);
    assert_eq!(probe.tracks[0].codec, "truehd");
    assert!(!ffprobe_says_atmos(&ff));
    assert!(!probe.tracks[0].atmos);
}

/// An HDR10+ (SMPTE ST 2094-40) SEI NAL in Annex B form, laid out as FFmpeg's
/// `ff_parse_itu_t_t35_to_dynamic_hdr10_plus` reads it: one window, 9 percentiles, no curve.
fn hdr10_plus_sei_nal() -> Vec<u8> {
    let mut bits = Vec::new();
    for byte in [0xB5u32, 0x00, 0x3C, 0x00, 0x01, 0x04, 0x01] {
        push_bits(&mut bits, 8, byte);
    }
    push_bits(&mut bits, 2, 1); // num_windows
    push_bits(&mut bits, 27, 400); // targeted_system_display_maximum_luminance
    push_bits(&mut bits, 1, 0); // targeted_system_display_actual_peak_luminance_flag
    for _ in 0..3 {
        push_bits(&mut bits, 17, 1000); // maxscl
    }
    push_bits(&mut bits, 17, 100); // average_maxrgb
    push_bits(&mut bits, 4, 9); // num_distribution_maxrgb_percentiles
    for (percentage, percentile) in [1u32, 5, 10, 25, 50, 75, 90, 95, 99]
        .into_iter()
        .zip(1u32..)
    {
        push_bits(&mut bits, 7, percentage);
        push_bits(&mut bits, 17, percentile * 10);
    }
    push_bits(&mut bits, 10, 0); // fraction_bright_pixels
    push_bits(&mut bits, 1, 0); // mastering_display_actual_peak_luminance_flag
    push_bits(&mut bits, 1, 0); // tone_mapping_flag
    push_bits(&mut bits, 1, 0); // color_saturation_mapping_flag
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let payload = from_bits(&bits);

    let mut rbsp = vec![4u8, payload.len() as u8];
    rbsp.extend_from_slice(&payload);
    rbsp.push(0x80);

    // Annex B start code, prefix SEI NAL header, payload with emulation prevention.
    let mut nal = vec![0, 0, 0, 1, 39 << 1, 1];
    let mut zeros = 0;
    for byte in rbsp {
        if zeros >= 2 && byte <= 3 {
            nal.push(3);
            zeros = 0;
        }
        nal.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    nal
}

/// Inserts `sei` in front of every coded slice of an Annex B HEVC stream.
fn inject_sei_before_slices(stream: &[u8], sei: &[u8]) -> Vec<u8> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= stream.len() {
        if stream[i..i + 3] == [0, 0, 1] {
            // Keep the leading zero of a 4-byte start code with its NAL.
            let start = if i > 0 && stream[i - 1] == 0 {
                i - 1
            } else {
                i
            };
            starts.push((start, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(stream.len() + starts.len() * sei.len());
    for (n, &(start, header)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(stream.len(), |next| next.0);
        let nal_type = (stream[header] >> 1) & 0x3F;
        if nal_type < 32 {
            out.extend_from_slice(sei);
        }
        out.extend_from_slice(&stream[start..end]);
    }
    out
}

#[derive(Debug, Deserialize)]
struct FfprobeFrames {
    frames: Vec<FfprobeFrame>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFrame {
    #[serde(default)]
    side_data_list: Vec<FfprobeSideData>,
}

#[derive(Debug, Deserialize)]
struct FfprobeSideData {
    side_data_type: String,
}

/// Whether ffprobe finds HDR10+ dynamic metadata on the first video frame.
fn ffprobe_first_frame_has_hdr10_plus(path: &Path) -> bool {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-select_streams",
            "v:0",
            "-show_frames",
            "-read_intervals",
            "%+#1",
        ])
        .arg(path)
        .output()
        .expect("failed to execute ffprobe");
    assert!(output.status.success());
    let frames: FfprobeFrames = serde_json::from_slice(&output.stdout).expect("ffprobe frames");
    frames.frames.iter().any(|f| {
        f.side_data_list
            .iter()
            .any(|s| s.side_data_type.contains("HDR10+"))
    })
}

#[test]
fn differential_hevc_hdr10_plus() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("hdr10.hevc");
    run_ffmpeg(&[
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=1:size=320x180:rate=24",
        "-c:v",
        "libx265",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p10le",
        "-x265-params",
        "log-level=error:hdr-opt=1:repeat-headers=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
        "-f",
        "hevc",
        raw.to_str().unwrap(),
    ]);
    let plain = std::fs::read(&raw).unwrap();
    let with_sei = inject_sei_before_slices(&plain, &hdr10_plus_sei_nal());

    for (name, stream, expected) in [
        ("hdr10", &plain, HdrFormat::Hdr10),
        ("hdr10plus", &with_sei, HdrFormat::Hdr10Plus),
    ] {
        let hevc = dir.path().join(format!("{name}.hevc"));
        std::fs::write(&hevc, stream).unwrap();
        for ext in ["mkv", "mp4"] {
            let mkv = dir.path().join(format!("{name}.{ext}"));
            run_ffmpeg(&[
                "-y",
                "-fflags",
                "+genpts",
                "-r",
                "24",
                "-i",
                hevc.to_str().unwrap(),
                "-c",
                "copy",
                "-bsf:v",
                "setts=ts=N",
                "-color_primaries",
                "bt2020",
                "-color_trc",
                "smpte2084",
                "-colorspace",
                "bt2020nc",
                mkv.to_str().unwrap(),
            ]);
            let probe = probe_file(&mkv).expect("probe HEVC file");
            assert_eq!(probe.tracks[0].codec, "hevc");
            assert_eq!(
                ffprobe_first_frame_has_hdr10_plus(&mkv),
                expected == HdrFormat::Hdr10Plus,
                "ffprobe HDR10+ side data of {name}.{ext}"
            );
            assert_eq!(probe.tracks[0].hdr_format, Some(expected), "{name}.{ext}");
        }
    }
}

#[derive(Debug, Deserialize)]
struct FfprobeChapters {
    chapters: Vec<FfprobeChapter>,
}

#[derive(Debug, Deserialize)]
struct FfprobeChapter {
    start_time: String,
    end_time: String,
    tags: Option<FfprobeChapterTags>,
}

#[derive(Debug, Deserialize)]
struct FfprobeChapterTags {
    title: Option<String>,
}

fn run_ffprobe_chapters(path: &Path) -> FfprobeChapters {
    let output = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_chapters"])
        .arg(path)
        .output()
        .expect("failed to execute ffprobe (ensure ffprobe is installed in PATH)");
    assert!(output.status.success(), "ffprobe -show_chapters failed");
    serde_json::from_slice(&output.stdout).expect("valid ffprobe chapters JSON")
}

#[test]
fn differential_mkv_chapters_match_ffprobe() {
    let dir = tempfile::tempdir().unwrap();
    let meta = dir.path().join("chapters.txt");
    // Intro 0-1.5 s, Episode 1.5-4.25 s, Credits until the end (no explicit END on purpose
    // would be invalid ffmetadata, so every chapter carries one).
    std::fs::write(
        &meta,
        ";FFMETADATA1\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1500\ntitle=Intro\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=1500\nEND=4250\ntitle=Épisode\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=4250\nEND=5000\ntitle=Générique de fin\n",
    )
    .unwrap();
    let mkv_path = dir.path().join("chapters.mkv");
    run_ffmpeg(&[
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=5:size=160x120:rate=24",
        "-i",
        meta.to_str().unwrap(),
        "-map_metadata",
        "1",
        "-map_chapters",
        "1",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        mkv_path.to_str().unwrap(),
    ]);

    let probe = probe_file(&mkv_path).expect("probe MKV with chapters");
    let ff = run_ffprobe_chapters(&mkv_path);
    assert_eq!(probe.chapters.len(), ff.chapters.len(), "chapter count");
    assert_eq!(probe.chapters.len(), 3);
    for (ours, theirs) in probe.chapters.iter().zip(&ff.chapters) {
        let ff_start: f64 = theirs.start_time.parse().unwrap();
        let ff_end: f64 = theirs.end_time.parse().unwrap();
        assert!((ours.start_ms as f64 / 1000.0 - ff_start).abs() < 0.002);
        let end = ours.end_ms.expect("chapter end") as f64 / 1000.0;
        assert!((end - ff_end).abs() < 0.05, "end {end} vs ffprobe {ff_end}");
        assert_eq!(
            ours.title.as_deref(),
            theirs.tags.as_ref().and_then(|t| t.title.as_deref())
        );
    }
}

/// Writes a transport stream with FFmpeg: `inputs` then `codecs`, `.m2ts` when `m2ts`.
fn write_ts(dir: &TempDir, name: &str, m2ts: bool, args: &[&str]) -> std::path::PathBuf {
    let path = dir.path().join(name);
    let mut all: Vec<&str> = vec!["-y"];
    all.extend_from_slice(args);
    if m2ts {
        all.extend_from_slice(&["-mpegts_m2ts_mode", "1"]);
    }
    all.extend_from_slice(&["-f", "mpegts", path.to_str().unwrap()]);
    run_ffmpeg(&all);
    path
}

#[test]
fn differential_ts_h264_aac_ac3_with_languages() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_ts(
        &dir,
        "broadcast.ts",
        false,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=3:size=320x180:rate=25",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3:sample_rate=48000",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "1:a",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-c:a:0",
            "aac",
            "-ac:a:0",
            "2",
            "-c:a:1",
            "ac3",
            "-ac:a:1",
            "6",
            "-metadata:s:a:0",
            "language=fra",
            "-metadata:s:a:1",
            "language=eng",
        ],
    );
    let probe = probe_file(&path).expect("probe TS");
    assert_matches_ffprobe(&probe, &run_ffprobe(&path), "ts");
    assert_eq!(probe.tracks[1].codec, "aac");
    assert_eq!(probe.tracks[2].channels, Some(6));
}

#[test]
fn differential_m2ts_hevc_hdr10_eac3_mp2() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_ts(
        &dir,
        "00001.m2ts",
        true,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=2:size=640x360:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2:sample_rate=48000",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "1:a",
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p10le",
            "-x265-params",
            "log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
            "-c:a:0",
            "eac3",
            "-ac:a:0",
            "6",
            "-c:a:1",
            "mp2",
            "-ac:a:1",
            "2",
            "-metadata:s:a:1",
            "language=deu",
        ],
    );
    let probe = probe_file(&path).expect("probe M2TS");
    assert_matches_ffprobe(&probe, &run_ffprobe(&path), "m2ts");
    assert_eq!(probe.tracks[0].codec, "hevc");
    assert_eq!(probe.tracks[0].hdr_format, Some(HdrFormat::Hdr10));
    assert_eq!(probe.tracks[1].codec, "eac3");
}

#[test]
fn differential_ts_mpeg2_mp3_mono_cropped_h264() {
    let dir = tempfile::tempdir().unwrap();
    // MPEG-2 video and MP3 (layer III) audio, as on old DVB recordings.
    let path = write_ts(
        &dir,
        "dvb.ts",
        false,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=2:size=720x576:rate=25",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2:sample_rate=48000",
            "-c:v",
            "mpeg2video",
            "-c:a",
            "libmp3lame",
            "-ac",
            "1",
        ],
    );
    let probe = probe_file(&path).expect("probe MPEG-2 TS");
    assert_matches_ffprobe(&probe, &run_ffprobe(&path), "ts");
    assert_eq!(probe.tracks[1].codec, "mp3");

    // 1080 lines: the SPS crops 1088 coded lines, interlaced coding doubles the map units.
    let path = write_ts(
        &dir,
        "1080i.ts",
        false,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=1:size=1920x1080:rate=25",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-flags",
            "+ildct+ilme",
            "-x264-params",
            "tff=1",
        ],
    );
    let probe = probe_file(&path).expect("probe 1080i TS");
    assert_matches_ffprobe(&probe, &run_ffprobe(&path), "ts");
    assert_eq!(
        (probe.tracks[0].width, probe.tracks[0].height),
        (Some(1920), Some(1080))
    );
}

#[test]
fn differential_m2ts_dts_and_truehd() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_ts(
        &dir,
        "00002.m2ts",
        true,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=2:size=320x240:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2:sample_rate=48000",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "1:a",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-strict",
            "-2",
            "-c:a:0",
            "dca",
            "-ac:a:0",
            "6",
            "-c:a:1",
            "truehd",
            "-ac:a:1",
            "6",
        ],
    );
    let probe = probe_file(&path).expect("probe M2TS with DTS and TrueHD");
    let mut ff = run_ffprobe(&path);
    // FFmpeg also shows the AC-3 core a Blu-ray TrueHD stream may carry (same PID) as a
    // fourth stream; Caramel lists the TrueHD track once.
    assert_eq!(ff.streams.len(), 4);
    assert_eq!(ff.streams[3].codec_name, "ac3");
    ff.streams.truncate(3);
    assert_matches_ffprobe(&probe, &ff, "m2ts");
    assert_eq!(probe.tracks[1].codec, "dts");
    assert_eq!(probe.tracks[2].codec, "truehd");
}

/// The 33-bit clock of a transport stream comes back to 0 after 26.5 hours: a span over half
/// of it is a long recording, or one whose clock went back.
#[test]
fn differential_ts_longer_than_half_the_clock() {
    let dir = tempfile::tempdir().unwrap();
    let part = |name, source, offset| {
        let args = [
            "-f",
            "lavfi",
            "-i",
            source,
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-output_ts_offset",
            offset,
        ];
        write_ts(&dir, name, false, &args)
    };
    let day = part(
        "day.ts",
        "testsrc2=size=64x64:rate=1/20:duration=50400",
        "0",
    );
    let probe = probe_file(&day).expect("probe TS");
    let ours = probe.duration_seconds.expect("a length");
    let theirs: f64 = run_ffprobe(&day).format.duration.unwrap().parse().unwrap();
    // FFprobe adds the time the last picture stays, here one every 20 seconds.
    assert!(
        (0.0..20.0).contains(&(theirs - ours)),
        "{ours} vs ffprobe {theirs}"
    );

    // From 5:00:00, then from 0: the last time is 21.5 hours after the first one on the clock.
    let first = part(
        "first.ts",
        "testsrc2=size=320x180:rate=25:duration=30",
        "18000",
    );
    let second = part(
        "second.ts",
        "testsrc2=size=320x180:rate=25:duration=30",
        "0",
    );
    let cut = dir.path().join("cut.ts");
    let bytes = [first, second].map(|path| std::fs::read(path).unwrap());
    std::fs::write(&cut, bytes.concat()).unwrap();
    assert_eq!(probe_file(&cut).unwrap().duration_seconds, None);
}

#[test]
fn differential_ts_aac_latm() {
    let dir = tempfile::tempdir().unwrap();
    for channels in ["1", "2", "6"] {
        let path = write_ts(
            &dir,
            "dvb-t2.ts",
            false,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=320x240:rate=25",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2:sample_rate=48000",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-c:a",
                "aac",
                "-ac",
                channels,
                "-mpegts_flags",
                "latm",
            ],
        );
        let probe = probe_file(&path).expect("probe TS with LATM sound");
        assert_matches_ffprobe(&probe, &run_ffprobe(&path), "ts");
        assert_eq!(probe.tracks[1].codec, "aac_latm");
    }
}

#[test]
fn ts_reads_a_bounded_part_of_a_large_file() {
    use std::io::{Read, Seek, SeekFrom};

    struct Counting<R> {
        inner: R,
        read: u64,
    }
    impl<R: Read> Read for Counting<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n as u64;
            Ok(n)
        }
    }
    impl<R: Seek> Seek for Counting<R> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    let dir = tempfile::tempdir().unwrap();
    // About 40 MB of video: the probe must not read it all.
    let path = write_ts(
        &dir,
        "big.ts",
        false,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=12:size=640x360:rate=25",
            "-vf",
            "noise=alls=100:allf=t+u",
            "-c:v",
            "mpeg2video",
            "-q:v",
            "1",
            "-g",
            "250",
        ],
    );
    let size = std::fs::metadata(&path).unwrap().len();
    assert!(size > 30_000_000, "{size}");
    let mut reader = Counting {
        inner: std::fs::File::open(&path).unwrap(),
        read: 0,
    };
    let probe = caramel_probe::probe_reader(&mut reader).expect("probe big TS");
    assert!(reader.read < 6 * 1024 * 1024, "read {} bytes", reader.read);
    assert_matches_ffprobe(&probe, &run_ffprobe(&path), "ts");
}

/// Chroma format and bit depths that `es::video_params` reads from the first sequence header
/// of each video stream, against ffprobe's `pix_fmt` (the TS reader of the HLS remux writes
/// them into the `avcC` / `hvcC` records, CAR-104).
#[test]
fn differential_ts_video_chroma_format_and_bit_depths() {
    let dir = TempDir::new().unwrap();
    let cases: [(&str, &[&str]); 4] = [
        ("h264-420-8.ts", &["-c:v", "libx264", "-pix_fmt", "yuv420p"]),
        (
            "h264-422-10.ts",
            &["-c:v", "libx264", "-pix_fmt", "yuv422p10le"],
        ),
        (
            "hevc-420-10.ts",
            &[
                "-c:v",
                "libx265",
                "-x265-params",
                "log-level=none",
                "-pix_fmt",
                "yuv420p10le",
            ],
        ),
        (
            "hevc-444-8.ts",
            &[
                "-c:v",
                "libx265",
                "-x265-params",
                "log-level=none",
                "-pix_fmt",
                "yuv444p",
            ],
        ),
    ];
    for (name, codec) in cases {
        let mut args = vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=25:duration=1",
        ];
        args.extend_from_slice(codec);
        let path = write_ts(&dir, name, false, &args);

        let output = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0"])
            .args(["-show_entries", "stream=pix_fmt", "-of", "csv=p=0"])
            .arg(&path)
            .output()
            .unwrap();
        // ffprobe prints the stream once per program it is in: the first line is enough.
        let pix_fmt = String::from_utf8_lossy(&output.stdout)
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or_default()
            .trim()
            .to_owned();
        let expected = match pix_fmt.as_str() {
            "yuv420p" => (1, 8),
            "yuv420p10le" => (1, 10),
            "yuv422p10le" => (2, 10),
            "yuv444p" => (3, 8),
            other => panic!("{name}: unexpected pix_fmt {other}"),
        };

        let mut file = std::fs::File::open(&path).unwrap();
        let size = file.metadata().unwrap().len();
        let program = caramel_probe::ts::read_program(&mut file, size).unwrap();
        let video = program
            .tracks
            .iter()
            .find(|t| t.track.kind == TrackKind::Video)
            .unwrap();
        let params = caramel_probe::es::video_params(&video.track.codec, &video.head)
            .unwrap_or_else(|| panic!("{name}: no sequence header read"));
        assert_eq!(
            (params.chroma_format_idc, params.bit_depth_luma),
            expected,
            "{name} ({pix_fmt})"
        );
        assert_eq!(params.bit_depth_chroma, params.bit_depth_luma, "{name}");
        assert_eq!((params.width, params.height), (320, 240), "{name}");
    }
}

/// An HEVC SPS cut short after its size (before or inside the bit depths) still gives the
/// size, as it did before the bit depths were read.
#[test]
fn an_hevc_sps_cut_after_its_size_keeps_the_size() {
    let dir = TempDir::new().unwrap();
    let args = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x240:rate=25:duration=1",
        "-c:v",
        "libx265",
        "-x265-params",
        "log-level=none",
        "-pix_fmt",
        "yuv420p10le",
    ];
    let path = write_ts(&dir, "hevc-cut.ts", false, &args);
    let mut file = std::fs::File::open(&path).unwrap();
    let size = file.metadata().unwrap().len();
    let program = caramel_probe::ts::read_program(&mut file, size).unwrap();
    let head = &program
        .tracks
        .iter()
        .find(|t| t.track.kind == TrackKind::Video)
        .unwrap()
        .head;
    // The start code of the SPS NAL unit (type 33: first byte 0x42).
    let sps = head
        .windows(4)
        .position(|w| w == [0, 0, 1, 0x42])
        .expect("an SPS in the first bytes");
    let full = caramel_probe::es::video_params("hevc", &head[sps..]).unwrap();
    assert_eq!(
        (full.width, full.height, full.bit_depth_luma),
        (320, 240, 10)
    );
    let mut sized_without_depth = false;
    let mut sized = false;
    for len in 7..=64 {
        let Some(cut) = head.get(sps..sps + len) else {
            break;
        };
        match caramel_probe::es::video_params("hevc", cut) {
            Some(p) => {
                assert_eq!((p.width, p.height), (320, 240), "cut at {len}");
                sized = true;
                sized_without_depth |= p.bit_depth_luma == 8;
            }
            None => assert!(!sized, "a longer cut ({len}) lost the size"),
        }
    }
    assert!(
        sized_without_depth,
        "no cut between the size and the bit depths"
    );
}

/// Uncompressed sound in a `.mov` or `.mp4`: the same name as ffprobe's, whatever the four-letter
/// code, the byte order and the version of the sample entry (`CAR-388`).
#[test]
fn differential_quicktime_pcm_and_alac() {
    let dir = tempfile::tempdir().unwrap();
    let mut files: Vec<(&str, &str, &str, &str)> = [
        "pcm_s16le",
        "pcm_s16be",
        "pcm_s24le",
        "pcm_s24be",
        "pcm_s32le",
        "pcm_s32be",
        "pcm_f32le",
        "pcm_f32be",
        "pcm_f64le",
        "pcm_f64be",
        "pcm_alaw",
        "pcm_mulaw",
        "pcm_u8",
        "pcm_s8",
        "alac",
    ]
    .into_iter()
    .map(|codec| (codec, "48000", "2", "mov"))
    .collect();
    // Above 65,535 Hz the rate no longer fits the old entry: `lpcm`, version 2.
    files.extend([
        ("pcm_s24le", "96000", "2", "mov"),
        ("pcm_f32le", "96000", "6", "mov"),
        ("pcm_s16be", "96000", "1", "mov"),
        ("pcm_s16le", "48000", "6", "mov"),
        ("alac", "44100", "6", "m4v"),
    ]);
    for (codec, rate, channels, ext) in files {
        let path = dir.path().join(format!("{codec}-{rate}-{channels}.{ext}"));
        run_ffmpeg(&[
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=1:size=320x240:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            codec,
            "-ar",
            rate,
            "-ac",
            channels,
            path.to_str().unwrap(),
        ]);
        let probe = probe_file(&path).expect("probe");
        assert_eq!(probe.tracks[1].codec, codec);
        assert_matches_ffprobe(&probe, &run_ffprobe(&path), ext);
    }
}

#[test]
fn differential_prores() {
    let dir = tempfile::tempdir().unwrap();
    for (name, profile) in [
        ("proxy.mov", "0"),
        ("hq.mov", "3"),
        ("4444.mov", "4"),
        ("hq.mkv", "3"),
    ] {
        let path = dir.path().join(name);
        run_ffmpeg(&[
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=1:size=320x240:rate=24",
            "-c:v",
            "prores_ks",
            "-profile:v",
            profile,
            path.to_str().unwrap(),
        ]);
        let probe = probe_file(&path).expect("probe");
        let ext = path.extension().unwrap().to_str().unwrap();
        assert_matches_ffprobe(&probe, &run_ffprobe(&path), ext);
    }
}

/// Writes a 12 s AVI with FFmpeg: a 640x352 film at 23.976 pictures per second and a 48 kHz
/// tone, encoded as `codecs` say.
fn write_avi(dir: &TempDir, name: &str, codecs: &[&str]) -> std::path::PathBuf {
    let path = dir.path().join(name);
    let mut args: Vec<&str> = vec!["-y", "-f", "lavfi", "-i"];
    args.push("testsrc2=duration=12:size=640x352:rate=24000/1001");
    args.extend_from_slice(&["-f", "lavfi", "-i"]);
    args.push("sine=frequency=440:duration=12:sample_rate=48000");
    args.extend_from_slice(codecs);
    args.extend_from_slice(&["-f", "avi", path.to_str().unwrap()]);
    run_ffmpeg(&args);
    path
}

/// A film as DivX and Xvid collections hold it: B-frames, and MP3 sound of variable bit rate.
const XVID_VBR_MP3: [&str; 12] = [
    "-c:v",
    "mpeg4",
    "-vtag",
    "XVID",
    "-bf",
    "2",
    "-b:v",
    "800k",
    "-c:a",
    "libmp3lame",
    "-q:a",
    "4",
];

fn find(data: &[u8], name: &[u8; 4], from: usize) -> usize {
    from + data[from..]
        .windows(4)
        .position(|w| w == name)
        .expect("chunk in the sample")
}

/// Sets the 32-bit field `field` bytes into the chunk whose name is at `chunk`.
fn set_field(data: &mut [u8], chunk: usize, field: usize, value: u32) {
    data[chunk + 8 + field..][..4].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn differential_avi_codecs_channels_and_length() {
    let dir = tempfile::tempdir().unwrap();
    #[rustfmt::skip]
    let films: [(&str, &[&str], &str, &str); 9] = [
        ("xvid.avi", &XVID_VBR_MP3, "mpeg4", "mp3"),
        ("divx5.divx", &["-c:v", "mpeg4", "-vtag", "DX50", "-c:a", "libmp3lame", "-b:a", "128k"], "mpeg4", "mp3"),
        ("divx3.avi", &["-c:v", "msmpeg4v3", "-vtag", "DIV3", "-c:a", "wmav2"], "msmpeg4v3", "wmav2"),
        ("ac3.avi", &["-c:v", "mpeg4", "-c:a", "ac3", "-ac", "6"], "mpeg4", "ac3"),
        // FFmpeg 6 names it by a GUID in an extended header.
        ("eac3.avi", &["-c:v", "mpeg4", "-c:a", "eac3", "-ac", "6"], "mpeg4", "eac3"),
        ("dts.avi", &["-c:v", "mpeg4", "-c:a", "dca", "-strict", "-2", "-ac", "6"], "mpeg4", "dts"),
        ("camera.avi", &["-c:v", "mjpeg", "-c:a", "pcm_s16le"], "mjpeg", "pcm"),
        ("h264.avi", &["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "mp2"], "h264", "mp2"),
        ("mpeg2.avi", &["-c:v", "mpeg2video", "-c:a", "ac3"], "mpeg2video", "ac3"),
    ];
    for (name, codecs, video, audio) in films {
        let path = write_avi(&dir, name, codecs);
        let probe = probe_file(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_matches_ffprobe(&probe, &run_ffprobe(&path), "avi");
        assert_eq!(probe.tracks[0].codec, video, "{name}");
        assert_eq!(probe.tracks[1].codec, audio, "{name}");
        assert!(probe.tracks.iter().all(|t| t.is_default), "{name}");
        assert!(probe.bitrate_bps.is_some_and(|b| b > 0), "{name}");
    }
}

#[test]
fn differential_avi_with_two_named_sound_tracks() {
    let dir = tempfile::tempdir().unwrap();
    #[rustfmt::skip]
    let path = write_avi(&dir, "two.avi", &[
        "-map", "0:v", "-map", "1:a", "-map", "1:a", "-c:v", "mpeg4",
        "-c:a:0", "ac3", "-ac:a:0", "6", "-c:a:1", "libmp3lame", "-ac:a:1", "2",
        "-metadata:s:a:0", "title=French 5.1", "-metadata:s:a:1", "title=English",
    ]);
    let probe = probe_file(&path).expect("probe AVI");
    assert_matches_ffprobe(&probe, &run_ffprobe(&path), "avi");
    assert_eq!(probe.tracks[1].title.as_deref(), Some("French 5.1"));
    assert_eq!(probe.tracks[2].title.as_deref(), Some("English"));
    assert!(probe.tracks[1].is_default && !probe.tracks[2].is_default);
}

#[test]
fn differential_avi_with_sound_only() {
    let dir = tempfile::tempdir().unwrap();
    for (name, quality) in [("vbr.avi", ["-q:a", "4"]), ("cbr.avi", ["-b:a", "128k"])] {
        let codecs = ["-map", "1:a", "-c:a", "libmp3lame", quality[0], quality[1]];
        let path = write_avi(&dir, name, &codecs);
        let probe = probe_file(&path).expect("probe AVI");
        assert_matches_ffprobe(&probe, &run_ffprobe(&path), "avi");
    }
}

/// A missing or wrong index changes nothing: it is never read.
#[test]
fn avi_index_missing_or_wrong_gives_the_same_film() {
    let dir = tempfile::tempdir().unwrap();
    let whole = std::fs::read(write_avi(&dir, "film.avi", &XVID_VBR_MP3)).unwrap();
    let expected = caramel_probe::probe_bytes(&whole).unwrap();
    let index = whole.windows(4).rposition(|w| w == b"idx1").unwrap();
    let mut wrong = whole.clone();
    wrong[index + 8..].fill(0xFF);
    for data in [&wrong[..], &whole[..index]] {
        let probe = caramel_probe::probe_bytes(data).expect("still a film");
        assert_eq!(probe.tracks, expected.tracks);
        assert_eq!(probe.duration_seconds, expected.duration_seconds);
    }
}

/// An unfinished download plays as far as it goes, and has that length, as in ffprobe.
#[test]
fn differential_avi_cut_short() {
    let dir = tempfile::tempdir().unwrap();
    let whole = std::fs::read(write_avi(&dir, "film.avi", &XVID_VBR_MP3)).unwrap();
    let cut = dir.path().join("cut.avi");
    std::fs::write(&cut, &whole[..whole.len() / 2]).unwrap();
    let probe = probe_file(&cut).expect("probe the cut AVI");
    let ff = run_ffprobe(&cut);
    let ff_seconds: f64 = ff.format.duration.unwrap().parse().unwrap();
    let seconds = probe.duration_seconds.unwrap();
    assert!((seconds - ff_seconds).abs() < 0.6, "{seconds} {ff_seconds}");
    assert_eq!(probe.tracks.len(), 2);

    // Down to the headers, and into them, the title stays.
    let movi = find(&whole, b"movi", 0);
    for end in [movi + 4, movi, movi / 2, find(&whole, b"strf", 0) + 48] {
        let probe = caramel_probe::probe_bytes(&whole[..end]).expect("headers only");
        assert_eq!(probe.tracks[0].codec, "mpeg4", "cut at {end}");
        assert_eq!(probe.tracks[0].width, Some(640), "cut at {end}");
    }
}

/// A capture that stopped before its headers were filled in: sizes and lengths of 0, no index.
/// ffprobe gives it no length.
#[test]
fn avi_never_finished_gets_an_estimated_length() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = std::fs::read(write_avi(&dir, "film.avi", &XVID_VBR_MP3)).unwrap();
    let index = data.windows(4).rposition(|w| w == b"idx1").unwrap();
    data.truncate(index);
    let avih = find(&data, b"avih", 0);
    set_field(&mut data, avih, 16, 0);
    if let Some(dmlh) = data.windows(4).position(|w| w == b"dmlh") {
        set_field(&mut data, dmlh, 0, 0);
    }
    let video = find(&data, b"strh", 0);
    set_field(&mut data, video, 32, 0);
    let audio = find(&data, b"strh", video + 4);
    set_field(&mut data, audio, 32, 0);
    let movi = find(&data, b"movi", 0);
    data[movi - 4..movi].fill(0);
    data[4..8].fill(0);
    let probe = caramel_probe::probe_bytes(&data).expect("probe the capture");
    let seconds = probe.duration_seconds.unwrap();
    assert!((seconds - 12.0).abs() < 0.2, "{seconds}");
    assert_eq!(probe.tracks.len(), 2);
}

/// The largest size, signed or not, stands for "not known yet": the film is not a cut one.
#[test]
fn avi_with_a_placeholder_size_keeps_its_length() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = std::fs::read(write_avi(&dir, "film.avi", &XVID_VBR_MP3)).unwrap();
    let expected = caramel_probe::probe_bytes(&data).unwrap().duration_seconds;
    assert!(expected.is_some());
    let movi = find(&data, b"movi", 0);
    for size in [0x7FFF_FFFF_u32, 0x7FFF_FFFE, 0xFFFF_FFFF] {
        data[movi - 4..movi].copy_from_slice(&size.to_le_bytes());
        let probe = caramel_probe::probe_bytes(&data).unwrap();
        assert_eq!(probe.duration_seconds, expected, "{size:#x}");
    }
}

/// A camcorder capture saved as "type 1" DV: one stream (`iavs`) holds the picture and the
/// sound, and its header is a `DVINFO`, not a picture header.
#[test]
fn differential_avi_dv_with_its_sound_inside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dv.avi");
    #[rustfmt::skip]
    run_ffmpeg(&[
        "-y", "-f", "lavfi", "-i", "testsrc2=duration=2:size=720x576:rate=25",
        "-c:v", "dvvideo", "-pix_fmt", "yuv420p", path.to_str().unwrap(),
    ]);
    // FFmpeg writes "type 2" (`vids`) only.
    let mut data = std::fs::read(&path).unwrap();
    let strh = find(&data, b"strh", 0);
    data[strh + 8..strh + 12].copy_from_slice(b"iavs");
    let strf = find(&data, b"strf", 0);
    for word in data[strf + 8..strf + 40].as_chunks_mut::<4>().0 {
        *word = 0x5F31_0080_u32.to_le_bytes();
    }
    std::fs::write(&path, &data).unwrap();

    let probe = probe_file(&path).expect("probe the capture");
    let ff = run_ffprobe(&path);
    assert_eq!(probe.tracks.len(), 1);
    let track = &probe.tracks[0];
    assert_eq!(track.codec, ff.streams[0].codec_name);
    assert_eq!(track.codec, "dvvideo");
    assert_eq!((track.width, track.height), (Some(720), Some(576)));
    assert_eq!(probe.duration_seconds, Some(2.0));
}

/// Old programs wrote track names in Windows-1252.
#[test]
fn avi_track_name_in_windows_1252() {
    let dir = tempfile::tempdir().unwrap();
    #[rustfmt::skip]
    let path = write_avi(&dir, "named.avi", &[
        "-c:v", "mpeg4", "-c:a", "libmp3lame", "-metadata:s:a:0", "title=Fran_ais",
    ]);
    let mut data = std::fs::read(path).unwrap();
    let name = find(&data, b"Fran", 0);
    data[name + 4] = 0xE7;
    let probe = caramel_probe::probe_bytes(&data).unwrap();
    assert_eq!(probe.tracks[1].title.as_deref(), Some("Français"));
}

/// Over 1 GiB, some programs count only the first part in the stream header: the OpenDML
/// header has the whole length.
#[test]
fn avi_in_several_parts_has_its_whole_length() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = std::fs::read(write_avi(&dir, "film.avi", &XVID_VBR_MP3)).unwrap();
    let video = find(&data, b"strh", 0);
    // `dmlh` takes the place of the last eight bytes of padding before `movi`.
    let movi = find(&data, b"movi", 0) - 8;
    let junk = data[..movi].windows(4).rposition(|w| w == b"JUNK").unwrap();
    let size = u32::try_from(movi - junk - 8 - 12).unwrap();
    data[junk + 4..junk + 8].copy_from_slice(&size.to_le_bytes());
    data[movi - 12..movi - 8].copy_from_slice(b"dmlh");
    data[movi - 8..movi - 4].copy_from_slice(&4_u32.to_le_bytes());
    set_field(&mut data, movi - 12, 0, 200_000);
    set_field(&mut data, video, 32, 288);
    let probe = caramel_probe::probe_bytes(&data).unwrap();
    let seconds = probe.duration_seconds.unwrap();
    assert!(
        (seconds - 200_000.0 * 1001.0 / 24_000.0).abs() < 0.01,
        "{seconds}"
    );
}

/// The headers and the first chunks only, whatever the size of the film.
#[test]
fn avi_reads_a_small_part_of_the_file() {
    struct Counting<R>(R, u64);
    impl<R: std::io::Read> std::io::Read for Counting<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(buf)?;
            self.1 += n as u64;
            Ok(n)
        }
    }
    impl<R: std::io::Seek> std::io::Seek for Counting<R> {
        fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
            self.0.seek(pos)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = write_avi(&dir, "film.avi", &XVID_VBR_MP3);
    let mut reader = Counting(std::fs::File::open(&path).unwrap(), 0);
    let probe = caramel_probe::probe_reader(&mut reader).unwrap();
    assert!(probe.size_bytes > 500_000, "{}", probe.size_bytes);
    assert!(reader.1 < 16 * 1024, "{} bytes read", reader.1);
}
