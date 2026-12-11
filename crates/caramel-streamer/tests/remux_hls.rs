//! End-to-end differential tests for the pure-Rust MKV → fMP4/HLS remuxer (`CAR-11`).
//!
//! Uses `ffmpeg` (test-only!) to synthesize real H.264 + AAC MKV fixtures and `ffprobe` /
//! `ffmpeg -f null -` to prove the generated CMAF/fMP4 segments are 100% standards-compliant
//! and decodable without a single warning or error.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use axum::http::{StatusCode, header};
use caramel_core::{CaramelError, CaramelResult, TrackKind};
use caramel_streamer::{
    FrameContext, FrameTransform, HlsConfig, HlsSession, serve_hls_init, serve_hls_master,
    serve_hls_media, serve_hls_segment,
};
use http_body_util::BodyExt;
use tempfile::tempdir;

/// Generates a real multi-second H.264 + AAC MKV fixture via `ffmpeg` (test-only).
fn generate_test_mkv(out_path: &Path, duration_secs: u32, omit_cues: bool) {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        &format!("testsrc2=size=320x240:rate=24:duration={duration_secs}"),
        "-f",
        "lavfi",
        "-i",
        &format!("sine=frequency=440:sample_rate=48000:duration={duration_secs}"),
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
        "aac",
        "-ac",
        "2",
        "-ar",
        "48000",
        "-b:a",
        "128k",
    ]);

    if omit_cues {
        // Streaming Matroska mode omits Cues at EOF, exercising the Cluster-scan fallback.
        cmd.args(["-live", "1"]);
    }

    cmd.arg(out_path);

    let output = cmd.output().expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "ffmpeg failed to generate test MKV: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn ffprobe_json(path: &Path) -> serde_json::Value {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .expect("ffprobe must be installed for tests");

    assert!(
        output.status.success(),
        "ffprobe rejected fMP4 output {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );

    serde_json::from_slice(&output.stdout).expect("ffprobe JSON output must parse")
}

fn verify_decodable_with_ffmpeg(path: &Path) {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "null", "-"])
        .output()
        .expect("ffmpeg must be installed for decode verification");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stderr.trim().is_empty(),
        "ffmpeg decode check failed on {}: {stderr}",
        path.display()
    );
}

#[test]
fn remuxes_h264_aac_mkv_to_valid_cmaf_hls_under_300ms() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("sample.mkv");
    generate_test_mkv(&mkv_path, 6, false);

    // Measure end-to-end startup + first-segment remux latency (< 300 ms SLA).
    let start = Instant::now();
    let session = HlsSession::open_with_config(
        &mkv_path,
        HlsConfig {
            target_segment_duration_secs: 2.0,
            ..HlsConfig::default()
        },
    )
    .expect("HlsSession::open must succeed");

    let master_m3u8 = session.build_master_playlist("media.m3u8");
    let media_m3u8 = session.build_media_playlist("init.mp4", "");
    let init_mp4 = session
        .generate_init_segment()
        .expect("init.mp4 generation must succeed");
    let seg_0 = session
        .generate_media_segment(0)
        .expect("seg_0.m4s generation must succeed");
    let startup_elapsed = start.elapsed();

    eprintln!(
        "[CAR-11] MKV→fMP4/HLS startup + init + seg_0 latency: {:.2} ms (init={} B, seg_0={} B, segments={})",
        startup_elapsed.as_secs_f64() * 1000.0,
        init_mp4.len(),
        seg_0.len(),
        session.segments().len()
    );
    assert!(
        startup_elapsed.as_millis() < 300,
        "startup + first-segment remux exceeded 300 ms SLA: {startup_elapsed:?}"
    );

    // Verify MKV Cues were used natively.
    assert!(session.mkv_index().unwrap().has_native_cues);
    assert!(
        session.segments().len() >= 2,
        "expected >= 2 segments for 6s MKV with 2s target, got {}",
        session.segments().len()
    );

    // Verify HLS v7 master playlist.
    assert!(master_m3u8.starts_with("#EXTM3U\n"));
    assert!(master_m3u8.contains("#EXT-X-VERSION:7"));
    assert!(master_m3u8.contains("RESOLUTION=320x240"));
    assert!(master_m3u8.contains("CODECS=\"avc1."));
    assert!(master_m3u8.contains("mp4a.40."));
    assert!(master_m3u8.contains("media.m3u8"));

    // Verify HLS v7 media playlist.
    assert!(media_m3u8.starts_with("#EXTM3U\n"));
    assert!(media_m3u8.contains("#EXT-X-VERSION:7"));
    assert!(media_m3u8.contains("#EXT-X-MAP:URI=\"init.mp4\""));
    assert!(media_m3u8.contains("#EXTINF:"));
    assert!(media_m3u8.contains("seg_0.m4s"));
    assert!(media_m3u8.contains("seg_1.m4s"));
    assert!(media_m3u8.trim_end().ends_with("#EXT-X-ENDLIST"));

    // Concatenate init.mp4 + seg_0.m4s and validate with ffprobe + full decode.
    let seg0_mp4_path = dir.path().join("seg0_combined.mp4");
    let mut combined_0 = Vec::with_capacity(init_mp4.len() + seg_0.len());
    combined_0.extend_from_slice(&init_mp4);
    combined_0.extend_from_slice(&seg_0);
    fs::write(&seg0_mp4_path, &combined_0).unwrap();

    let probe_0 = ffprobe_json(&seg0_mp4_path);
    let streams_0 = probe_0["streams"].as_array().unwrap();
    assert_eq!(streams_0.len(), 2, "expected 1 video + 1 audio stream");

    let video = streams_0
        .iter()
        .find(|s| s["codec_type"] == "video")
        .expect("video stream missing");
    assert_eq!(video["codec_name"], "h264");
    assert_eq!(video["width"], 320);
    assert_eq!(video["height"], 240);

    let audio = streams_0
        .iter()
        .find(|s| s["codec_type"] == "audio")
        .expect("audio stream missing");
    assert_eq!(audio["codec_name"], "aac");
    assert_eq!(audio["sample_rate"], "48000");
    assert_eq!(audio["channels"], 2);

    let duration_0: f64 = probe_0["format"]["duration"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        duration_0 >= 1.5,
        "expected seg_0 duration >= 1.5s, got {duration_0}"
    );
    verify_decodable_with_ffmpeg(&seg0_mp4_path);

    // Seek directly to seg_1.m4s and validate with ffprobe + full decode.
    let seg_1 = session
        .generate_media_segment(1)
        .expect("seg_1.m4s generation must succeed");
    let seg1_mp4_path = dir.path().join("seg1_combined.mp4");
    let mut combined_1 = Vec::with_capacity(init_mp4.len() + seg_1.len());
    combined_1.extend_from_slice(&init_mp4);
    combined_1.extend_from_slice(&seg_1);
    fs::write(&seg1_mp4_path, &combined_1).unwrap();

    let probe_1 = ffprobe_json(&seg1_mp4_path);
    let streams_1 = probe_1["streams"].as_array().unwrap();
    assert_eq!(streams_1.len(), 2);
    verify_decodable_with_ffmpeg(&seg1_mp4_path);
}

#[test]
fn falls_back_to_cluster_scan_when_mkv_has_no_cues() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("no_cues.mkv");
    generate_test_mkv(&mkv_path, 4, true);

    let session = HlsSession::open_with_config(
        &mkv_path,
        HlsConfig {
            target_segment_duration_secs: 2.0,
            ..HlsConfig::default()
        },
    )
    .expect("HlsSession::open must fall back cleanly without Cues");

    assert!(!session.mkv_index().unwrap().has_native_cues);
    assert!(!session.segments().is_empty());

    let init_mp4 = session.generate_init_segment().unwrap();
    let seg_0 = session.generate_media_segment(0).unwrap();

    let combined_path = dir.path().join("no_cues_seg0.mp4");
    let mut combined = Vec::with_capacity(init_mp4.len() + seg_0.len());
    combined.extend_from_slice(&init_mp4);
    combined.extend_from_slice(&seg_0);
    fs::write(&combined_path, &combined).unwrap();

    let probe = ffprobe_json(&combined_path);
    assert_eq!(probe["streams"].as_array().unwrap().len(), 2);
    verify_decodable_with_ffmpeg(&combined_path);
}

struct CountingTransform {
    video_frames: AtomicUsize,
    audio_frames: AtomicUsize,
    video_keyframes: AtomicUsize,
    config_calls: AtomicUsize,
}

impl FrameTransform for CountingTransform {
    fn transform_frame(&self, ctx: &FrameContext, payload: Vec<u8>) -> CaramelResult<Vec<u8>> {
        match ctx.track_kind {
            TrackKind::Video => {
                self.video_frames.fetch_add(1, Ordering::Relaxed);
                if ctx.is_keyframe {
                    self.video_keyframes.fetch_add(1, Ordering::Relaxed);
                }
            }
            TrackKind::Audio => {
                self.audio_frames.fetch_add(1, Ordering::Relaxed);
            }
            TrackKind::Subtitle => {}
        }
        Ok(payload)
    }

    fn transform_codec_config(
        &self,
        _track_kind: TrackKind,
        config: Vec<u8>,
    ) -> CaramelResult<Vec<u8>> {
        self.config_calls.fetch_add(1, Ordering::Relaxed);
        Ok(config)
    }
}

#[test]
fn invokes_frame_transform_hook_for_car12_extensibility() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("hook.mkv");
    generate_test_mkv(&mkv_path, 2, false);

    let transform = Arc::new(CountingTransform {
        video_frames: AtomicUsize::new(0),
        audio_frames: AtomicUsize::new(0),
        video_keyframes: AtomicUsize::new(0),
        config_calls: AtomicUsize::new(0),
    });

    let session = HlsSession::open_with_config(
        &mkv_path,
        HlsConfig {
            target_segment_duration_secs: 4.0,
            transform: Arc::clone(&transform) as Arc<dyn FrameTransform>,
        },
    )
    .unwrap();

    let _ = session.generate_init_segment().unwrap();
    let _ = session.generate_media_segment(0).unwrap();

    assert_eq!(transform.config_calls.load(Ordering::Relaxed), 2);
    assert!(transform.video_frames.load(Ordering::Relaxed) >= 40);
    assert!(transform.audio_frames.load(Ordering::Relaxed) >= 40);
    assert!(transform.video_keyframes.load(Ordering::Relaxed) >= 1);
}

#[tokio::test]
async fn axum_hls_handlers_serve_playlists_segments_and_enforce_path_safety() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("movie.mkv");
    generate_test_mkv(&mkv_path, 4, false);

    // Master playlist
    let res = serve_hls_master(dir.path(), Path::new("movie.mkv"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/vnd.apple.mpegurl"
    );
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("#EXT-X-VERSION:7"));

    // Media playlist
    let res = serve_hls_media(dir.path(), Path::new("movie.mkv"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/vnd.apple.mpegurl"
    );
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("#EXT-X-MAP:URI=\"init.mp4\""));

    // Init segment
    let res = serve_hls_init(dir.path(), Path::new("movie.mkv"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_TYPE).unwrap(),
        "video/mp4"
    );
    let init_bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert!(init_bytes.len() > 64);

    // Media segment 0
    let res = serve_hls_segment(dir.path(), Path::new("movie.mkv"), 0)
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_TYPE).unwrap(),
        "video/mp4"
    );
    let seg_bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert!(seg_bytes.len() > 100);

    // Path traversal blocked
    let err = serve_hls_master(dir.path(), Path::new("../etc/passwd"))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        CaramelError::Validation(_) | CaramelError::NotFound(_)
    ));
}

/// Generates an HEVC (open-GOP, B-frames) MKV whose *default* audio track is DTS (not
/// fMP4/browser compatible) followed by a non-default AC-3 track, mirroring UHD Blu-ray remuxes.
fn generate_hevc_open_gop_dts_mkv(out_path: &Path, duration_secs: u32) {
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size=320x240:rate=24:duration={duration_secs}"),
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=440:sample_rate=48000:duration={duration_secs}"),
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "1:a",
            "-c:v",
            "libx265",
            "-pix_fmt",
            "yuv420p",
            "-x265-params",
            "log-level=error:keyint=24:min-keyint=24:scenecut=0:open-gop=1:bframes=4:b-pyramid=1",
            "-c:a:0",
            "dca",
            "-strict",
            "-2",
            "-ac:a:0",
            "2",
            "-c:a:1",
            "ac3",
            "-ac:a:1",
            "2",
            "-disposition:a:0",
            "default",
            "-disposition:a:1",
            "0",
        ])
        .arg(out_path)
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "ffmpeg failed to generate HEVC/DTS test MKV: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn count_video_frames(path: &Path) -> u64 {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=nb_read_frames",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .expect("ffprobe must be installed for tests");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("ffprobe must report a frame count")
}

#[test]
fn hevc_open_gop_segments_decode_continuously_and_skip_dts_default_audio() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("hevc_open_gop_dts.mkv");
    generate_hevc_open_gop_dts_mkv(&mkv_path, 8);

    let session = HlsSession::open_with_config(
        &mkv_path,
        HlsConfig {
            target_segment_duration_secs: 2.0,
            ..HlsConfig::default()
        },
    )
    .expect("HlsSession::open must succeed");
    assert!(
        session.segments().len() >= 3,
        "expected >= 3 segments, got {}",
        session.segments().len()
    );

    // The DTS default track is not playable in fMP4/browsers: the AC-3 track must be used.
    let master = session.build_master_playlist("media.m3u8");
    assert!(
        master.contains("ac-3"),
        "expected AC-3 fallback audio in CODECS: {master}"
    );

    let mut joined = session.generate_init_segment().unwrap();
    for i in 0..session.segments().len() {
        joined.extend_from_slice(&session.generate_media_segment(i as u32).unwrap());
    }
    let joined_path = dir.path().join("joined.mp4");
    fs::write(&joined_path, &joined).unwrap();

    let probe = ffprobe_json(&joined_path);
    let streams = probe["streams"].as_array().unwrap();
    assert!(
        streams
            .iter()
            .any(|s| s["codec_type"] == "audio" && s["codec_name"] == "ac3"),
        "expected an AC-3 audio stream, got {streams:?}"
    );

    // Every source frame must appear exactly once, and the whole stream must decode cleanly
    // across segment boundaries (no missing references / duplicate POCs).
    assert_eq!(
        count_video_frames(&joined_path),
        count_video_frames(&mkv_path)
    );
    verify_decodable_with_ffmpeg(&joined_path);
}

/// Long-GOP MKV without Cues, clusters shorter than the GOP: the Cluster-scan fallback only
/// cuts segments at clusters that start with a keyframe (CAR-31). Every segment must be
/// generated (none without video), stay bounded (no read to EOF), and every frame must
/// appear exactly once across the playlist.
#[test]
fn long_gop_without_cues_keeps_every_frame_and_bounded_reads() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("long_gop_no_cues.mkv");
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24:duration=24",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "240",
            "-keyint_min",
            "240",
            "-sc_threshold",
            "0",
            "-cluster_time_limit",
            "1000",
            "-live",
            "1",
        ])
        .arg(&mkv_path)
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let session = HlsSession::open_with_config(
        &mkv_path,
        HlsConfig {
            target_segment_duration_secs: 2.0,
            ..HlsConfig::default()
        },
    )
    .unwrap();
    assert!(!session.mkv_index().unwrap().has_native_cues);
    // The duration comes from the last cluster (~23 s), not from the last keyframe kept in
    // the index (20 s), when the file has no Duration (CAR-254).
    assert!(
        session.mkv_index().unwrap().duration_ms >= 23_000,
        "duration {} ms is shorter than the file",
        session.mkv_index().unwrap().duration_ms
    );
    // 24 s with a keyframe every 10 s: three GOPs, so three segments.
    assert_eq!(
        session.segments().len(),
        3,
        "expected one segment per GOP, got {}",
        session.segments().len()
    );

    let start = Instant::now();
    let mut joined = session.generate_init_segment().unwrap();
    for i in 0..session.segments().len() {
        let bytes = session
            .generate_media_segment(i as u32)
            .unwrap_or_else(|err| panic!("segment {i} must have video: {err}"));
        joined.extend_from_slice(&bytes);
    }
    assert!(
        start.elapsed().as_secs() < 10,
        "segment generation took {:?}",
        start.elapsed()
    );

    let joined_path = dir.path().join("joined.mp4");
    fs::write(&joined_path, &joined).unwrap();
    assert_eq!(
        count_video_frames(&joined_path),
        count_video_frames(&mkv_path)
    );
    verify_decodable_with_ffmpeg(&joined_path);
}
