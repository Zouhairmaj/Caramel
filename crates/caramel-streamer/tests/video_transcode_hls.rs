//! Fallback video transcoding to H.264 HLS (CAR-18 step 2): the source is decoded with
//! `craft-video`, scaled, and encoded again; `ffprobe` / `ffmpeg` (test-only) must read and fully
//! decode `init.mp4` + each segment as 8-bit H.264 of the expected size.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use caramel_streamer::remux::hls::{HlsOptions, HlsSession, serve_hls_segment_session};
use caramel_streamer::remux::segment_jobs::ABANDON_GRACE;
use caramel_streamer::remux::video_transcode::{VideoTranscodeTarget, transcode_turn};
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

/// 8-bit luma of every `w`×`h` frame ffmpeg decodes from `path` after `filters`, frames back to
/// back. Frames come out as raw `yuv420p` and the Y plane is cut here: ffmpeg 8 changed how it
/// converts to `gray`, so a `gray` output differs between ffmpeg versions on the same frame.
fn luma_frames(path: &Path, filters: &str, w: u32, h: u32) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-vf", filters, "-fps_mode", "passthrough"])
        .args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg could not decode {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let (luma, chroma) = ((w * h) as usize, (w.div_ceil(2) * h.div_ceil(2)) as usize);
    let frame = luma + 2 * chroma;
    assert_eq!(
        out.stdout.len() % frame,
        0,
        "{} frames are {w}x{h}",
        path.display()
    );
    out.stdout
        .chunks(frame)
        .flat_map(|f| &f[..luma])
        .copied()
        .collect()
}

/// PSNR (dB) of the luma of `encoded` against `reference` scaled to `w`×`h`, frame `n` against
/// frame `n`, computed here rather than by ffmpeg's `psnr` filter: that filter pairs frames by
/// timestamp (the 90 kHz output rounds times by a few µs) and picks its own pixel format, and
/// ffmpeg 8 gave 22 dB where ffmpeg 6 gave 41 dB on the very same files. The source goes to
/// 8 bits before it is scaled, so both sides are plain 8-bit luma.
/// (On the same files, ffmpeg 6 and 8 decode bit for bit the same source and converted frames.)
fn luma_psnr(reference: &Path, encoded: &Path, w: u32, h: u32) -> (f64, String) {
    let frame = (w * h) as usize;
    let reference = luma_frames(
        reference,
        &format!("format=yuv420p,yadif,scale={w}:{h}:flags=bicubic"),
        w,
        h,
    );
    let encoded = luma_frames(encoded, &format!("scale={w}:{h}"), w, h);
    assert_eq!(reference.len() % frame, 0, "reference frames are {w}x{h}");
    assert_eq!(
        reference.len(),
        encoded.len(),
        "as many frames on both sides"
    );
    let mse: Vec<f64> = reference
        .chunks(frame)
        .zip(encoded.chunks(frame))
        .map(|(r, e)| {
            let sum: u64 = r
                .iter()
                .zip(e)
                .map(|(&a, &b)| u64::from(a.abs_diff(b)).pow(2))
                .sum();
            sum as f64 / frame as f64
        })
        .collect();
    let psnr = |mse: f64| 10.0 * (255.0 * 255.0 / mse.max(1e-10)).log10();
    let per_frame = mse
        .iter()
        .map(|&m| format!("{:.2}", psnr(m)))
        .collect::<Vec<_>>()
        .join(" ");
    (psnr(mse.iter().sum::<f64>() / mse.len() as f64), per_frame)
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

/// MD5 of the first three decoded frames of `path` after `filters`, for failure reports: tells
/// whether the converted picture or ffmpeg's view of the source changed between machines.
fn frame_md5s(path: &Path, filters: &str) -> String {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-frames:v", "3", "-vf", filters])
        .args(["-f", "framemd5", "-"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.rsplit(',').next())
        .map(str::trim)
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
            video_transcode: Some(VideoTranscodeTarget {
                max_height,
                hardware_max_height: None,
            }),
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
    // About 36-40 dB here; a broken picture (wrong plane, a frame off, green screen) is far below.
    if psnr <= 32.0 {
        let scale = format!(
            "format=yuv420p,yadif,scale={}:{}:flags=bicubic",
            size.0, size.1
        );
        let ffmpeg = Command::new("ffmpeg").arg("-version").output().unwrap();
        panic!(
            "picture must match the source (PSNR {psnr:.1} dB)\nper frame: {per_frame}\nsource: {}\n{} | scaled: {}\noutput: {}\n{} | yuv420p: {}\n{}",
            stream_colour(src),
            frame_md5s(src, "null"),
            frame_md5s(src, &scale),
            stream_colour(&all),
            frame_md5s(&all, "null"),
            frame_md5s(&all, "format=yuv420p"),
            String::from_utf8_lossy(&ffmpeg.stdout)
                .lines()
                .next()
                .unwrap_or_default()
        );
    }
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

/// ProRes, as cameras, Final Cut and recent iPhones write it (`CAR-388`): 10-bit 4:2:2 and
/// 12-bit 4:4:4. A Matroska file leaves out the first 8 bytes of each picture.
#[test]
fn prores_transcodes_to_h264() {
    let dir = tempdir().unwrap();
    for (name, profile) in [("hq.mov", "3"), ("4444.mov", "4"), ("hq.mkv", "3")] {
        let src = dir.path().join(name);
        let video = ["-c:v", "prores_ks", "-profile:v", profile];
        if make_clip(&src, "640x360:rate=25", &video) {
            check_transcode(&src, 240, (426, 240), 100);
        }
    }
}

#[test]
fn vp8_transcodes_to_h264() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("clip.mkv");
    let video = [
        "-c:v",
        "libvpx",
        "-b:v",
        "3M",
        "-g",
        "50",
        "-deadline",
        "realtime",
    ];
    if make_clip(&src, "640x360:rate=25", &video) {
        check_transcode(&src, 240, (426, 240), 100);
    }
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

/// A film cut out of a recording keeps its clock: its first picture can sit far after zero,
/// and the picture probed at open must be looked for there, not in the first five seconds.
#[test]
fn a_film_whose_clock_starts_late_transcodes() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("late.mkv");
    if !make_clip(
        &src,
        "720x576:rate=25",
        &[
            "-c:v",
            "mpeg2video",
            "-b:v",
            "6M",
            "-g",
            "12",
            "-output_ts_offset",
            "30",
        ],
    ) {
        return;
    }
    assert!(first_frame_time(&src) >= 30.0, "the clip must start late");
    check_transcode(&src, 480, (600, 480), 100);
}

fn open_dvd_clip(dir: &Path) -> Option<Arc<HlsSession>> {
    let src = dir.join("dvd.mkv");
    if !make_clip(
        &src,
        "720x576:rate=25",
        &["-c:v", "mpeg2video", "-b:v", "6M", "-g", "12"],
    ) {
        return None;
    }
    let session = HlsSession::open_with_options(
        &src,
        HlsOptions {
            target_segment_duration_secs: 2.0,
            video_transcode: Some(VideoTranscodeTarget {
                max_height: 480,
                hardware_max_height: None,
            }),
            ..HlsOptions::default()
        },
    )
    .expect("HlsSession must open the clip for transcoding");
    Some(Arc::new(session))
}

#[test]
fn a_cancelled_segment_is_not_converted() {
    let dir = tempdir().unwrap();
    let Some(session) = open_dvd_clip(dir.path()) else {
        return;
    };
    let err = session
        .generate_media_segment_cancellable(0, &AtomicBool::new(true))
        .expect_err("a cancelled conversion must not return a segment");
    assert!(err.to_string().contains("cancelled"), "{err}");
    // The same session still converts for a request that stays.
    session
        .generate_media_segment_cancellable(0, &AtomicBool::new(false))
        .expect("segment");
}

/// A player that seeks or closes drops its segment requests: those waiting for the transcode
/// turn leave the queue, and the turn comes back, so the request that stays is served.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropped_segment_requests_leave_the_transcode_queue() {
    let dir = tempdir().unwrap();
    let Some(session) = open_dvd_clip(dir.path()) else {
        return;
    };

    // Hold the turn so every request below has to wait for it.
    let turn = transcode_turn().await;
    let abandoned: Vec<_> = (0..3)
        .map(|_| tokio::spawn(serve_hls_segment_session(Arc::clone(&session), 0)))
        .collect();
    let kept = tokio::spawn(serve_hls_segment_session(Arc::clone(&session), 1));
    tokio::time::sleep(Duration::from_millis(50)).await;
    for request in &abandoned {
        assert!(!request.is_finished(), "requests wait for the turn");
        request.abort();
    }
    for request in abandoned {
        assert!(request.await.unwrap_err().is_cancelled());
    }
    // The work they shared waits ABANDON_GRACE for a retry, then leaves the queue before the
    // turn came: nothing of theirs still holds the session. Left: the test and the work of
    // segment 1 (the kept request handed its reference to that work).
    tokio::time::timeout(ABANDON_GRACE * 4, async {
        while Arc::strong_count(&session) != 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the abandoned work of segment 0 lets the session go");
    drop(turn);

    let response = tokio::time::timeout(Duration::from_secs(60), kept)
        .await
        .expect("the kept request is served")
        .unwrap()
        .expect("segment");
    assert_eq!(response.status(), 200);
    // Settings › Active Streams: the video conversion time of segment 1 is kept apart.
    let prep = session
        .recent_preparations()
        .into_iter()
        .find(|p| p.index == 1)
        .expect("segment 1 preparation noted");
    let video = prep.video_secs.expect("video conversion timed");
    assert!(video > 0.0 && video <= prep.prep_secs, "{prep:?}");
    assert!(prep.audio_secs.is_none());
    // Nothing abandoned is still holding the turn.
    tokio::time::timeout(Duration::from_secs(60), transcode_turn())
        .await
        .expect("the transcode turn is free again");
}

/// PSNR (dB) of the Y, Cb and Cr planes of `encoded` against `reference`, frame `n` against
/// frame `n`, both shrunk to `w`×`h` `yuv420p` by area averaging: colours are compared, not
/// the sharp edges that 4:2:0 and the H.264 encoder blur.
fn yuv_psnr(reference: &Path, encoded: &Path, w: u32, h: u32) -> [f64; 3] {
    let raw = |path: &Path| {
        let out = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-vf", &format!("scale={w}:{h}:flags=area")])
            .args(["-fps_mode", "passthrough"])
            .args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    let (reference, encoded) = (raw(reference), raw(encoded));
    assert_eq!(
        reference.len(),
        encoded.len(),
        "as many frames on both sides"
    );
    let (luma, chroma) = ((w * h) as usize, (w / 2 * (h / 2)) as usize);
    let frame = luma + 2 * chroma;
    let planes = [(0, luma), (luma, chroma), (luma + chroma, chroma)];
    planes.map(|(offset, len)| {
        let (mut sum, mut count) = (0u64, 0u64);
        for (r, e) in reference.chunks(frame).zip(encoded.chunks(frame)) {
            sum += r[offset..offset + len]
                .iter()
                .zip(&e[offset..offset + len])
                .map(|(&a, &b)| u64::from(a.abs_diff(b)).pow(2))
                .sum::<u64>();
            count += len as u64;
        }
        10.0 * (255.0 * 255.0 / (sum as f64 / count as f64).max(1e-10)).log10()
    })
}

/// Half brightness: the picture peaks near 40 cd/m², under the knee of the BT.2390 curve for a
/// 1000 cd/m² film, so it must come back exactly, as a film's shadows and mid-tones do.
const DIM: &str = "colorlevels=romax=0.5:gomax=0.5:bomax=0.5,";

/// Makes `sdr` (an SDR `testsrc2` clip, after the RGB filters `rgb_filters`, each ending in a
/// comma) and `hdr`, the same picture lifted to HDR by ffmpeg's `zscale` (`transfer`:
/// `smpte2084` or `arib-std-b67`, SDR white at the 203 cd/m² reference white) and encoded with
/// `video` (codec options). `false` when this ffmpeg cannot (no `zscale`, no encoder).
fn make_hdr_pair(
    sdr: &Path,
    hdr: &Path,
    transfer: &str,
    rgb_filters: &str,
    video: &[&str],
) -> bool {
    let ok = |cmd: &mut Command| {
        let out = cmd.output().unwrap();
        if !out.status.success() {
            eprintln!("skipping: {}", String::from_utf8_lossy(&out.stderr));
        }
        out.status.success()
    };
    ok(Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=24", "-t", "2"])
        // zscale, not the default scaler (which writes BT.601 Y'CbCr from RGB).
        .args([
            "-vf",
            &format!("format=gbrp,{rgb_filters}zscale=m=709:r=tv,format=yuv420p"),
        ])
        .args(["-c:v", "libx264", "-qp", "0"])
        .arg(sdr))
        && ok(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(sdr)
            .args([
                "-vf",
                &format!(
                    "zscale=tin=709:pin=709:min=709:rin=tv:t={transfer}:p=2020:m=2020_ncl:r=tv:npl=203,format=yuv420p10le"
                ),
            ])
            .args(video)
            .arg(hdr))
}

/// Converts `hdr` to H.264 HLS at 720p, checks the output is tagged BT.709 SDR, and returns
/// its PSNR (Y, Cb, Cr) against `sdr`.
fn transcode_hdr(sdr: &Path, hdr: &Path) -> [f64; 3] {
    let session = HlsSession::open_with_options(
        hdr,
        HlsOptions {
            target_segment_duration_secs: 1.0,
            video_transcode: Some(VideoTranscodeTarget {
                max_height: 720,
                hardware_max_height: None,
            }),
            ..HlsOptions::default()
        },
    )
    .expect("HlsSession must open the HDR clip for transcoding");
    let mut whole = session.generate_init_segment().expect("init.mp4");
    for i in 0..u32::try_from(session.segments().len()).unwrap() {
        whole.extend_from_slice(&session.generate_media_segment(i).expect("segment"));
    }
    let out = hdr.with_file_name("out.mp4");
    fs::write(&out, &whole).unwrap();

    let video = probe_video(&out);
    assert_eq!(video["pix_fmt"], "yuv420p");
    assert_eq!(
        video["color_transfer"],
        "bt709",
        "SDR tags: {}",
        stream_colour(&out)
    );
    assert_eq!(video["color_primaries"], "bt709");
    assert_eq!(video["color_space"], "bt709");
    let psnr = yuv_psnr(sdr, &out, 320, 180);
    eprintln!(
        "{}: PSNR vs the SDR picture: Y {:.1} dB, Cb {:.1} dB, Cr {:.1} dB",
        hdr.display(),
        psnr[0],
        psnr[1],
        psnr[2]
    );
    psnr
}

/// An HDR10 film is tone-mapped to BT.709 SDR (`CAR-172`). The source is an SDR picture
/// lifted to PQ / BT.2020 with SDR white at the HDR reference white (203 cd/m²) and tagged
/// `MaxCLL` 203: nothing needs compressing, so the conversion must give back the SDR picture,
/// colours included. Without tone mapping the PQ samples would be shown as BT.709 (washed out).
#[test]
fn hdr10_transcodes_to_the_sdr_picture_it_stands_for() {
    let dir = tempdir().unwrap();
    let (sdr, hdr) = (dir.path().join("sdr.mkv"), dir.path().join("hdr10.mp4"));
    if !make_hdr_pair(
        &sdr,
        &hdr,
        "smpte2084",
        "",
        &[
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-x265-params",
            "log-level=error:lossless=1:keyint=24:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:max-cll=203,50:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1)",
            "-tag:v",
            "hvc1",
        ],
    ) {
        return;
    }
    let [y, u, v] = transcode_hdr(&sdr, &hdr);
    // Measured Y 37.3, Cb 39.5, Cr 33.6 dB with ffmpeg 6.1 (ffmpeg's own zscale round trip
    // has the same worst block). The PQ samples shown as BT.709, as before `CAR-172`, give
    // 14.6, 12.7 and 11.0 dB.
    assert!(
        y > 34.0 && u > 34.0 && v > 30.0,
        "Y {y:.1} Cb {u:.1} Cr {v:.1}"
    );
}

/// 10-bit H.264 is decoded by `rust_h264`, whose pictures carry no colour description: the
/// HDR tags are read from the SPS. No HDR10 metadata here: the 1000 cd/m² default peak
/// applies, and the dim picture stays under its knee.
#[test]
fn ten_bit_h264_hdr10_is_tone_mapped_too() {
    let dir = tempdir().unwrap();
    let (sdr, hdr) = (dir.path().join("sdr.mkv"), dir.path().join("hdr10.mkv"));
    if !make_hdr_pair(
        &sdr,
        &hdr,
        "smpte2084",
        DIM,
        &[
            "-c:v",
            "libx264",
            // Not 0: lossless H.264 (transform bypass) is not decoded by `rust_h264`.
            "-qp",
            "2",
            "-g",
            "24",
            "-color_primaries",
            "bt2020",
            "-color_trc",
            "smpte2084",
            "-colorspace",
            "bt2020nc",
        ],
    ) {
        return;
    }
    let [y, u, v] = transcode_hdr(&sdr, &hdr);
    assert!(
        y > 25.0 && u > 25.0 && v > 25.0,
        "Y {y:.1} Cb {u:.1} Cr {v:.1}"
    );
}

/// HLG (broadcast HDR, Dolby Vision 8.4) goes through the BT.2100 OOTF for a 1000 cd/m²
/// display before the same tone mapping.
#[test]
fn hlg_transcodes_to_sdr() {
    let dir = tempdir().unwrap();
    let (sdr, hdr) = (dir.path().join("sdr.mkv"), dir.path().join("hlg.mp4"));
    if !make_hdr_pair(
        &sdr,
        &hdr,
        "arib-std-b67",
        // Greys only: zscale applies the HLG OOTF to each channel, where BT.2100 (and Caramel)
        // applies it to the luminance. Both agree on greys.
        &format!("hue=s=0,{DIM}"),
        &[
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-x265-params",
            "log-level=error:lossless=1:keyint=24:colorprim=bt2020:transfer=arib-std-b67:colormatrix=bt2020nc",
            "-tag:v",
            "hvc1",
        ],
    ) {
        return;
    }
    let [y, u, v] = transcode_hdr(&sdr, &hdr);
    assert!(
        y > 25.0 && u > 25.0 && v > 25.0,
        "Y {y:.1} Cb {u:.1} Cr {v:.1}"
    );
}
