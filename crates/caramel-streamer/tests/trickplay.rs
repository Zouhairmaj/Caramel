//! End-to-end tests for zero-FFmpeg, pure-Rust scrubbing / trickplay keyframe
//! thumbnail extraction with HDR10 → SDR tone mapping (`CAR-71`).
//!
//! Uses `ffmpeg` (test-only!) to synthesize tiny 1-second H.264 SDR and HEVC
//! 10-bit HDR10 MKV/MP4 fixtures, then exercises `extract_keyframe_thumbnail`
//! (which uses zero FFmpeg, zero C/FFI, pure Rust `rust_h264` + `rust_h265`).

use std::path::Path;
use std::process::Command;

use caramel_streamer::{ThumbnailFormat, ThumbnailOptions, extract_keyframe_thumbnail};
use tempfile::tempdir;

fn has_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

fn generate_h264_fixture(out_path: &Path) {
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=24:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "24",
            "-keyint_min",
            "24",
            "-sc_threshold",
            "0",
        ])
        .arg(out_path)
        .output()
        .expect("ffmpeg must be installed for trickplay tests");
    assert!(
        output.status.success(),
        "ffmpeg failed to generate H.264 fixture: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn generate_hevc_10bit_hdr10_mkv(out_path: &Path) -> bool {
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=24:duration=1",
            "-c:v",
            "libx265",
            "-pix_fmt",
            "yuv420p10le",
            "-x265-params",
            "log-level=error:hdr10=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
            "-color_primaries",
            "bt2020",
            "-color_trc",
            "smpte2084",
            "-colorspace",
            "bt2020nc",
            "-g",
            "24",
        ])
        .arg(out_path)
        .output();
    matches!(output, Ok(out) if out.status.success())
}

#[test]
fn h264_mkv_extracts_scaled_jpeg_and_webp_thumbnails() {
    if !has_ffmpeg() {
        return;
    }
    let dir = tempdir().expect("tempdir");
    let mkv_path = dir.path().join("sample_h264.mkv");
    generate_h264_fixture(&mkv_path);

    let thumb = extract_keyframe_thumbnail(
        &mkv_path,
        None,
        1000,
        ThumbnailOptions {
            width: 320,
            format: ThumbnailFormat::Jpeg,
            hdr_hint: Some(false),
        },
    )
    .expect("extract H.264 MKV JPEG thumbnail");

    assert_eq!(thumb.content_type, "image/jpeg");
    assert_eq!(thumb.width, 320);
    assert_eq!(thumb.height, 180);
    assert!(
        thumb.bytes.len() > 256 && thumb.bytes[0] == 0xFF && thumb.bytes[1] == 0xD8,
        "expected valid JPEG header"
    );

    let decoded = image::load_from_memory(&thumb.bytes).expect("decode output JPEG");
    assert_eq!(decoded.width(), 320);
    assert_eq!(decoded.height(), 180);

    // Also verify WebP encoding path.
    let webp = extract_keyframe_thumbnail(
        &mkv_path,
        None,
        0,
        ThumbnailOptions {
            width: 240,
            format: ThumbnailFormat::Webp,
            hdr_hint: Some(false),
        },
    )
    .expect("extract H.264 MKV WebP thumbnail");
    assert_eq!(webp.content_type, "image/webp");
    assert_eq!(webp.width, 240);
    assert_eq!(webp.height, 135);
    assert!(webp.bytes.starts_with(b"RIFF"));
}

#[test]
fn h264_mp4_extracts_scaled_jpeg_thumbnail() {
    if !has_ffmpeg() {
        return;
    }
    let dir = tempdir().expect("tempdir");
    let mp4_path = dir.path().join("sample_h264.mp4");
    generate_h264_fixture(&mp4_path);

    let thumb = extract_keyframe_thumbnail(
        &mp4_path,
        None,
        0,
        ThumbnailOptions {
            width: 240,
            format: ThumbnailFormat::Jpeg,
            hdr_hint: None,
        },
    )
    .expect("extract H.264 MP4 JPEG thumbnail");

    assert_eq!(thumb.content_type, "image/jpeg");
    assert_eq!(thumb.width, 240);
    assert_eq!(thumb.height, 135);
    let decoded = image::load_from_memory(&thumb.bytes).expect("decode output JPEG");
    assert_eq!(decoded.width(), 240);
    assert_eq!(decoded.height(), 135);
}

#[test]
fn hevc_10bit_hdr10_mkv_extracts_tonemapped_sdr_thumbnail() {
    if !has_ffmpeg() {
        return;
    }
    let dir = tempdir().expect("tempdir");
    let mkv_path = dir.path().join("sample_hevc_hdr10.mkv");
    if !generate_hevc_10bit_hdr10_mkv(&mkv_path) {
        // libx265 10-bit encoder not available in this ffmpeg build; skip gracefully.
        return;
    }

    let thumb = extract_keyframe_thumbnail(
        &mkv_path,
        None,
        0,
        ThumbnailOptions {
            width: 320,
            format: ThumbnailFormat::Jpeg,
            hdr_hint: Some(true),
        },
    )
    .expect("extract HEVC 10-bit HDR10 MKV thumbnail");

    assert_eq!(thumb.content_type, "image/jpeg");
    assert_eq!(thumb.width, 320);
    assert_eq!(thumb.height, 180);
    let decoded = image::load_from_memory(&thumb.bytes)
        .expect("decode output HDR10→SDR JPEG")
        .to_rgb8();
    assert_eq!(decoded.width(), 320);
    assert_eq!(decoded.height(), 180);

    // Ensure the tone-mapped frame has real contrast (not flat grey / all black / all white).
    let (min_v, max_v) = decoded
        .pixels()
        .fold((255u8, 0u8), |(mn, mx), p| (mn.min(p[0]), mx.max(p[0])));
    assert!(
        max_v.saturating_sub(min_v) > 80,
        "expected strong contrast after HDR10→SDR tonemapping, got min={min_v}, max={max_v}"
    );
}
