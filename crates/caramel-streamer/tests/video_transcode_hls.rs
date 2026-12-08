//! Fallback video transcoding to H.264 HLS (CAR-18 step 2): the source is decoded with
//! `craft-video`, scaled, and encoded again; `ffprobe` / `ffmpeg` (test-only) must read and fully
//! decode `init.mp4` + each segment as 8-bit H.264 of the expected size.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use caramel_streamer::remux::hls::{HlsOptions, HlsSession};
use caramel_streamer::remux::video_transcode::VideoTranscodeTarget;
use tempfile::tempdir;

/// Encodes a 4 s clip with AAC audio. `video` holds the source, size and codec options.
/// Returns `false` (test skipped) when this ffmpeg build lacks the encoder.
fn make_clip(path: &Path, size_rate: &str, video: &[&str]) -> bool {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", &format!("testsrc2=size={size_rate}")])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"])
        .args(["-t", "4"])
        .args(video)
        .args(["-c:a", "aac", "-b:a", "96k"])
        .arg(path)
        .output()
        .expect("ffmpeg must be installed for tests");
    if !out.status.success() {
        eprintln!(
            "skipping: ffmpeg could not encode {video:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        return false;
    }
    true
}

fn probe_video(path: &Path) -> serde_json::Value {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-print_format", "json", "-show_streams"])
        .arg(path)
        .output()
        .expect("ffprobe must be installed for tests");
    assert!(
        out.status.success(),
        "ffprobe failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    json["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["codec_type"] == "video")
        .cloned()
        .expect("video stream missing")
}

/// Decodes the video of `path`; returns the frame count.
fn decode_frames(path: &Path) -> usize {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(path)
        .args(["-map", "0:v", "-f", "framecrc", "-"])
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(
        out.status.success(),
        "ffmpeg decode failed on {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.starts_with('#'))
        .count()
}

/// PSNR (dB) of the luma of `encoded` against `reference`, both scaled to `w`×`h`, frame `n`
/// against frame `n` (the 90 kHz output rounds times by a few µs, which would pair the wrong
/// frames if they were matched by timestamp).
fn luma_psnr(reference: &Path, encoded: &Path, w: u32, h: u32) -> (f64, String) {
    let stats = encoded.with_extension("psnr.log");
    let out = Command::new("ffmpeg")
        .args(["-v", "info", "-i"])
        .arg(encoded)
        .arg("-i")
        .arg(reference)
        .args([
            "-lavfi",
            &format!(
                "[1:v]yadif,scale={w}:{h}:flags=bicubic,setsar=1,settb=1/25,setpts=N[r];[0:v]setsar=1,settb=1/25,setpts=N[e];[e][r]psnr=stats_file={}",
                stats.display()
            ),
            "-f",
            "null",
            "-",
        ])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    let line = log
        .lines()
        .find(|l| l.contains("PSNR y:"))
        .unwrap_or_else(|| panic!("no PSNR line: {log}"));
    let y = line.split("PSNR y:").nth(1).unwrap();
    // Per-frame luma PSNR, to tell a shifted or reordered frame from a blurry one.
    let per_frame = fs::read_to_string(&stats)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split("psnr_y:").nth(1)?.split_whitespace().next())
        .collect::<Vec<_>>()
        .join(" ");
    (
        y.split_whitespace().next().unwrap().parse().unwrap(),
        per_frame,
    )
}

/// Pixel format, profile and colour tags of the first video stream, for failure reports.
fn stream_colour(path: &Path) -> String {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0"])
        .args([
            "-show_entries",
            "stream=profile,pix_fmt,color_range,color_space,color_transfer,color_primaries,width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Y/U/V min, average and max of the first three frames (8-bit scale), for failure reports.
fn frame_levels(path: &Path) -> String {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "3",
            "-vf",
            "format=yuv420p,signalstats,metadata=print:file=-",
            "-f",
            "null",
            "-",
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| {
            ["YMIN", "YAVG", "YMAX", "UAVG", "VAVG"]
                .iter()
                .any(|k| l.contains(&format!("signalstats.{k}=")))
        })
        .map(|l| l.trim_start_matches("lavfi.signalstats."))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Presentation time (s) of the first video frame ffmpeg shows from `path`.
fn first_frame_time(path: &Path) -> f64 {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-read_intervals",
            "%+#1",
        ])
        .args(["-show_entries", "frame=pts_time", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .and_then(|l| l.trim().trim_end_matches(',').parse().ok())
        .unwrap_or_else(|| panic!("no first frame time for {}", path.display()))
}

/// Transcodes `src` to HLS and checks the playlists and every segment.
fn check_transcode(src: &Path, max_height: u32, size: (u32, u32), frames: usize) {
    let dir = src.parent().unwrap();
    let start = Instant::now();
    let session = HlsSession::open_with_options(
        src,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            video_transcode: Some(VideoTranscodeTarget { max_height }),
            ..HlsOptions::default()
        },
    )
    .expect("HlsSession must open the clip for transcoding");
    assert!(session.transcodes_video());

    let master = session.build_master_playlist("media.m3u8");
    assert!(master.contains("CODECS=\"avc1.64"), "H.264 High: {master}");
    assert!(
        master.contains(&format!("RESOLUTION={}x{}", size.0, size.1)),
        "{master}"
    );

    let init = session.generate_init_segment().expect("init.mp4");
    let segments = u32::try_from(session.segments().len()).unwrap();
    assert!(segments >= 2, "expected several segments, got {segments}");

    let mut total_frames = 0;
    let mut whole = init.clone();
    for i in 0..segments {
        let seg = session.generate_media_segment(i).expect("segment");
        whole.extend_from_slice(&seg);
        let path = dir.join(format!("seg{i}.mp4"));
        let mut joined = init.clone();
        joined.extend_from_slice(&seg);
        fs::write(&path, &joined).unwrap();
        let video = probe_video(&path);
        assert_eq!(video["codec_name"], "h264");
        assert_eq!(video["pix_fmt"], "yuv420p");
        assert_eq!(video["width"], size.0);
        assert_eq!(video["height"], size.1);
        total_frames += decode_frames(&path);
    }
    eprintln!(
        "{}: {total_frames} frames in {:.2}s",
        src.display(),
        start.elapsed().as_secs_f64()
    );
    assert_eq!(total_frames, frames, "every source frame comes out once");

    let all = dir.join("all.mp4");
    fs::write(&all, &whole).unwrap();
    // The converted picture starts when the source's does (else it drifts from the sound).
    let (src_t0, out_t0) = (first_frame_time(src), first_frame_time(&all));
    assert!(
        (src_t0 - out_t0).abs() < 0.002,
        "first picture at {out_t0}s, source at {src_t0}s"
    );
    let (psnr, per_frame) = luma_psnr(src, &all, size.0, size.1);
    eprintln!("luma PSNR vs ffmpeg-scaled source: {psnr:.1} dB");
    // About 38-41 dB here; a broken picture (wrong plane, a frame off, green screen) is far below.
    assert!(
        psnr > 32.0,
        "picture must match the source (PSNR {psnr:.1} dB)\nper frame: {per_frame}\nsource: {}\n{}\noutput: {}\n{}\n{}",
        stream_colour(src),
        frame_levels(src),
        stream_colour(&all),
        frame_levels(&all),
        String::from_utf8_lossy(
            &Command::new("ffmpeg")
                .arg("-version")
                .output()
                .unwrap()
                .stdout
        )
        .lines()
        .next()
        .unwrap_or_default()
    );
}

#[test]
fn interlaced_anamorphic_mpeg2_dvd_transcodes_to_square_h264() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("dvd.mkv");
    // PAL 16:9 DVD: 720×576 interlaced, SAR 64:45, GOP 12 with B-frames (open GOP).
    if !make_clip(
        &src,
        "720x576:rate=25",
        &[
            "-vf",
            "setsar=64/45",
            "-c:v",
            "mpeg2video",
            "-b:v",
            "6M",
            "-g",
            "12",
            "-bf",
            "2",
            "-flags",
            "+ilme+ildct",
            "-top",
            "1",
        ],
    ) {
        return;
    }
    check_transcode(&src, 480, (854, 480), 100);
}

#[test]
fn ten_bit_h264_transcodes_to_eight_bit() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("hi10.mkv");
    if !make_clip(
        &src,
        "960x540:rate=24",
        &[
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p10le",
            "-g",
            "48",
        ],
    ) {
        return;
    }
    check_transcode(&src, 360, (640, 360), 96);
}

#[test]
fn hevc_mp4_with_b_frames_transcodes() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("hevc.mp4");
    if !make_clip(
        &src,
        "1280x720:rate=24",
        &[
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-x265-params",
            "log-level=error:keyint=48:bframes=3",
            "-pix_fmt",
            "yuv420p10le",
            "-tag:v",
            "hvc1",
        ],
    ) {
        return;
    }
    check_transcode(&src, 480, (854, 480), 96);
}
