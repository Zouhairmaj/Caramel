//! Differential test for the Dolby Vision → HDR10+ conversion of the HLS remux (`CAR-91`).
//!
//! The fixture is built in three steps, with test-only `ffmpeg`:
//! 1. a small HDR10 HEVC stream with an HDR10+ SEI on every frame (dark scene, then bright);
//! 2. Caramel's HDR10+ → Dolby Vision 8.1 remux (`CAR-86`), checked by its own test;
//! 3. `ffmpeg` copies that to MKV and removes every SEI, HDR10+ included: what is left is a
//!    Dolby Vision 8.1 film whose brightness lives only in the Dolby Vision RPUs.
//!
//! The Dolby Vision → HDR10+ remux of that film must give, as `ffprobe` reads it:
//! - no Dolby Vision left (no configuration record, no RPU);
//! - HDR10+ metadata on every frame, with the brightness of step 1;
//! - the same picture, frame for frame, as the plain remux.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_streamer::{HlsOptions, HlsSession};
use serde_json::Value;
use tempfile::tempdir;

const FRAMES: usize = 48;

fn run(cmd: &mut Command) -> Vec<u8> {
    let output = cmd.output().expect("ffmpeg / ffprobe must be installed");
    assert!(
        output.status.success(),
        "{:?} failed: {}",
        cmd.get_program(),
        String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(2000)
            .collect::<String>()
    );
    output.stdout
}

fn push_bits(bits: &mut Vec<bool>, count: u32, value: u32) {
    for i in (0..count).rev() {
        bits.push((value >> i) & 1 == 1);
    }
}

/// An HDR10+ SEI NAL in Annex B form: one window, 9 percentiles, no tone-mapping curve.
/// `peak` is the 99 % percentile and `average` the average MaxRGB, both in 0.1 nit.
fn hdr10_plus_sei_nal(peak: u32, average: u32) -> Vec<u8> {
    let mut bits = Vec::new();
    for byte in [0xB5u32, 0x00, 0x3C, 0x00, 0x01, 0x04, 0x01] {
        push_bits(&mut bits, 8, byte);
    }
    push_bits(&mut bits, 2, 1); // num_windows
    push_bits(&mut bits, 27, 400); // targeted_system_display_maximum_luminance
    push_bits(&mut bits, 1, 0);
    for _ in 0..3 {
        push_bits(&mut bits, 17, peak); // maxscl
    }
    push_bits(&mut bits, 17, average);
    push_bits(&mut bits, 4, 9);
    for (n, percentage) in [1u32, 5, 10, 25, 50, 75, 90, 95, 99]
        .into_iter()
        .enumerate()
    {
        push_bits(&mut bits, 7, percentage);
        push_bits(
            &mut bits,
            17,
            if n == 8 { peak } else { 10 * (n as u32 + 1) },
        );
    }
    push_bits(&mut bits, 10, 0); // fraction_bright_pixels
    push_bits(&mut bits, 3, 0); // no actual peak, no tone mapping, no saturation mapping
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let payload: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |acc, b| (acc << 1) | u8::from(*b)))
        .collect();

    let mut rbsp = vec![4u8, payload.len() as u8];
    rbsp.extend_from_slice(&payload);
    rbsp.push(0x80);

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

/// Inserts an HDR10+ SEI before every slice of an Annex B HEVC stream. The first half of the
/// frames is a dark scene (100 nits peak), the second half a bright one (1000 nits).
fn inject_hdr10_plus(stream: &[u8]) -> Vec<u8> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= stream.len() {
        if stream[i..i + 3] == [0, 0, 1] {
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
    let mut out = Vec::with_capacity(stream.len() + starts.len() * 64);
    let mut frame = 0;
    for (n, &(start, header)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(stream.len(), |next| next.0);
        if (stream[header] >> 1) & 0x3F < 32 {
            let (peak, average) = if frame < FRAMES / 2 {
                (1_000, 300)
            } else {
                (10_000, 2_000)
            };
            out.extend_from_slice(&hdr10_plus_sei_nal(peak, average));
            frame += 1;
        }
        out.extend_from_slice(&stream[start..end]);
    }
    assert_eq!(frame, FRAMES, "one slice per frame expected");
    out
}

fn build_fixture(dir: &Path, with_hdr10_plus: bool) -> std::path::PathBuf {
    let raw = dir.join("hdr10.hevc");
    run(Command::new("ffmpeg").args([
        "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
        "testsrc2=duration=2:size=320x180:rate=24",
        "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p10le",
        "-x265-params",
        "log-level=error:hdr-opt=1:repeat-headers=1:keyint=24:min-keyint=24:scenecut=0:bframes=0:slices=1:\
         colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:\
         master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(40000000,50):max-cll=4000,400",
        "-f", "hevc",
    ]).arg(&raw));
    let mut stream = fs::read(&raw).unwrap();
    if with_hdr10_plus {
        stream = inject_hdr10_plus(&stream);
    }
    let name = if with_hdr10_plus {
        "hdr10plus"
    } else {
        "hdr10"
    };
    let hevc = dir.join(format!("{name}.hevc"));
    fs::write(&hevc, stream).unwrap();
    let mkv = dir.join(format!("{name}.mkv"));
    run(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-fflags",
            "+genpts",
            "-r",
            "24",
            "-i",
        ])
        .arg(&hevc)
        .args(["-c", "copy", "-bsf:v", "setts=ts=N"])
        .arg(&mkv));
    mkv
}

/// Writes `init.mp4` followed by every media segment of the session to one fMP4 file.
fn write_fmp4(session: &HlsSession, out: &Path) {
    let mut bytes = session.generate_init_segment().unwrap();
    for segment in session.segments() {
        bytes.extend(session.generate_media_segment(segment.index).unwrap());
    }
    fs::write(out, bytes).unwrap();
}

fn ffprobe(path: &Path, what: &str) -> Value {
    let out = run(Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", what, "-of", "json"])
        .arg(path));
    serde_json::from_slice(&out).unwrap()
}

fn side_data<'a>(owner: &'a Value, kind: &str) -> Option<&'a Value> {
    owner["side_data_list"].as_array()?.iter().find(|s| {
        s["side_data_type"]
            .as_str()
            .is_some_and(|t| t.contains(kind))
    })
}

fn frame_hashes(path: &Path) -> Vec<u8> {
    run(Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-f", "framemd5", "-"]))
}

fn hdr10plus(frame: &Value) -> &Value {
    side_data(frame, "HDR Dynamic Metadata SMPTE2094-40").expect("HDR10+ metadata on every frame")
}

/// A rational printed by ffprobe (`"1001/100000"`) as a float.
fn ratio(value: &Value) -> f64 {
    let text = value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned);
    let (num, den) = text.split_once('/').unwrap_or((text.as_str(), "1"));
    num.parse::<f64>().unwrap() / den.parse::<f64>().unwrap()
}

/// Dolby Vision 8.1 MKV without any SEI (steps 2 and 3 of the module comment).
fn build_dv81_fixture(dir: &Path) -> std::path::PathBuf {
    let hdr10plus = build_fixture(dir, true);
    let options = HlsOptions {
        hdr10plus_to_dv81: true,
        ..HlsOptions::default()
    };
    let dv_mp4 = dir.join("dv81.mp4");
    write_fmp4(
        &HlsSession::open_with_options(&hdr10plus, options).unwrap(),
        &dv_mp4,
    );
    let dv_mkv = dir.join("dv81.mkv");
    run(Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&dv_mp4)
        .args(["-c", "copy", "-bsf:v", "filter_units=remove_types=39"])
        .arg(&dv_mkv));

    // Sanity: Dolby Vision 8.1, and no HDR10+ left anywhere.
    let streams = ffprobe(&dv_mkv, "-show_streams");
    let record = side_data(&streams["streams"][0], "DOVI configuration record")
        .expect("ffmpeg keeps the Dolby Vision configuration in MKV");
    assert_eq!(record["dv_profile"], 8);
    assert_eq!(record["dv_bl_signal_compatibility_id"], 1);
    let frames = ffprobe(&dv_mkv, "-show_frames");
    for frame in frames["frames"].as_array().unwrap() {
        assert!(side_data(frame, "Dolby Vision Metadata").is_some());
        assert!(side_data(frame, "SMPTE2094-40").is_none());
    }
    dv_mkv
}

#[test]
fn dolby_vision_film_is_served_as_hdr10plus() {
    let dir = tempdir().unwrap();
    let mkv = build_dv81_fixture(dir.path());

    let options = HlsOptions {
        dv_to_hdr10plus: true,
        ..HlsOptions::default()
    };
    let session = HlsSession::open_with_options(&mkv, options).unwrap();
    let converted = dir.path().join("hdr10plus.mp4");
    write_fmp4(&session, &converted);

    // Plain HEVC for the playlist: no Dolby Vision announced.
    let master = session.build_master_playlist("media.m3u8");
    assert!(master.contains("CODECS=\"hvc1."), "{master}");
    assert!(!master.contains("SUPPLEMENTAL-CODECS"), "{master}");

    let streams = ffprobe(&converted, "-show_streams");
    assert!(side_data(&streams["streams"][0], "DOVI configuration record").is_none());

    let frames = ffprobe(&converted, "-show_frames");
    let frames = frames["frames"].as_array().unwrap();
    assert_eq!(frames.len(), FRAMES);
    for (n, frame) in frames.iter().enumerate() {
        assert!(
            side_data(frame, "Dolby Vision Metadata").is_none(),
            "frame {n} still has Dolby Vision"
        );
        let meta = hdr10plus(frame);
        // Step 1 wrote a 100 nits peak / 30 nits average, then 1000 / 200. ffprobe prints
        // luminances as a fraction of 10 000 nits; 12-bit PQ keeps them within 1 %.
        let (peak, average) = if n < FRAMES / 2 {
            (100.0, 30.0)
        } else {
            (1000.0, 200.0)
        };
        let near = |value: &Value, nits: f64| {
            let got = ratio(value) * 10_000.0;
            assert!(
                (got - nits).abs() <= nits * 0.01,
                "frame {n}: {got} nits instead of {nits}: {meta}"
            );
        };
        // ffprobe 6.1 prints one value per field name: the last colour component of
        // `maxscl` and the last histogram entry (99.98 %, written as 99).
        assert_eq!(meta["application version"], 1, "frame {n}");
        assert_eq!(meta["num_windows"], 1, "frame {n}");
        near(&meta["maxscl"], peak);
        near(&meta["average_maxrgb"], average);
        assert_eq!(meta["num_distribution_maxrgb_percentiles"], 9);
        assert_eq!(meta["distribution_maxrgb_percentage"], 99);
        near(&meta["distribution_maxrgb_percentile"], peak);
        assert_eq!(meta["targeted_system_display_maximum_luminance"], "0/1");
    }

    // The picture is untouched: same decoded frames as the plain remux.
    let plain = dir.path().join("plain.mp4");
    write_fmp4(&HlsSession::open(&mkv).unwrap(), &plain);
    assert_eq!(frame_hashes(&converted), frame_hashes(&plain));
}

#[test]
fn non_dolby_vision_film_is_left_alone() {
    let dir = tempdir().unwrap();
    let mkv = build_fixture(dir.path(), false);
    let options = HlsOptions {
        dv_to_hdr10plus: true,
        ..HlsOptions::default()
    };
    let session = HlsSession::open_with_options(&mkv, options).unwrap();
    let out = dir.path().join("out.mp4");
    write_fmp4(&session, &out);
    let plain = dir.path().join("plain.mp4");
    write_fmp4(&HlsSession::open(&mkv).unwrap(), &plain);
    assert_eq!(fs::read(&out).unwrap(), fs::read(&plain).unwrap());
}
