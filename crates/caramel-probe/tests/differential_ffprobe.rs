//! Differential test suite validating `caramel_probe` against `ffprobe` on real
//! FFmpeg-generated MKV and MP4 files.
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

        assert_eq!(
            track.codec,
            normalize_ffprobe_codec(&ff_stream.codec_name),
            "stream {idx} codec mismatch"
        );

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
