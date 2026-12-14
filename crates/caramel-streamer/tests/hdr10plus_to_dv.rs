//! Differential test for the HDR10+ → Dolby Vision 8.1 conversion of the HLS remux.
//!
//! `ffmpeg` (test-only) encodes a small HDR10 HEVC stream; an HDR10+ (SMPTE ST 2094-40) SEI
//! is added to every frame, as the x265 of the test machines cannot write one. `ffprobe` then
//! reads the generated fMP4 and must see what a Dolby Vision player needs:
//! - a `DOVI configuration record` announcing profile 8, RPU present, HDR10 compatible;
//! - Dolby Vision metadata on every frame, with the brightness taken from the HDR10+ SEI;
//! - the same picture, frame for frame, as the plain remux.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_streamer::{HlsOptions, HlsSession};
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::extension_metadata::blocks::ExtMetadataBlock;
use dolby_vision::utils::nits_to_pq_12_bit;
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

/// `(min_pq, max_pq, avg_pq)` of the Dolby Vision level 1 block of every frame, in order.
fn level1_of_every_frame(fmp4: &Path, dir: &Path) -> Vec<(u16, u16, u16)> {
    let annexb = dir.join("out.hevc");
    run(Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(fmp4)
        .args(["-c", "copy", "-bsf:v", "hevc_mp4toannexb", "-f", "hevc"])
        .arg(&annexb));
    let stream = fs::read(&annexb).unwrap();
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= stream.len() {
        if stream[i..i + 3] == [0, 0, 1] {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (n, &start) in starts.iter().enumerate() {
        let mut end = starts.get(n + 1).map_or(stream.len(), |next| next - 3);
        while end > start && stream[end - 1] == 0 {
            end -= 1;
        }
        let nal = &stream[start..end];
        if (nal[0] >> 1) & 0x3F != 62 {
            continue;
        }
        let rpu = DoviRpu::parse_unspec62_nalu(nal).expect("valid Dolby Vision RPU");
        assert_eq!(rpu.dovi_profile, 8);
        let dm = rpu.vdr_dm_data.as_ref().expect("display management data");
        let Some(ExtMetadataBlock::Level1(l1)) = dm.get_block(1) else {
            panic!("RPU without a level 1 block");
        };
        out.push((l1.min_pq, l1.max_pq, l1.avg_pq));
    }
    out
}

fn frame_hashes(path: &Path) -> Vec<u8> {
    run(Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-f", "framemd5", "-"]))
}

#[test]
fn hdr10plus_film_is_served_as_dolby_vision_81() {
    let dir = tempdir().unwrap();
    let mkv = build_fixture(dir.path(), true);

    let options = HlsOptions {
        hdr10plus_to_dv81: true,
        ..HlsOptions::default()
    };
    let session = HlsSession::open_with_options(&mkv, options).unwrap();
    let converted = dir.path().join("dv.mp4");
    write_fmp4(&session, &converted);

    // The playlist announces HEVC with Dolby Vision 8.1 on top, as for a converted profile 7.
    let master = session.build_master_playlist("media.m3u8");
    assert!(master.contains("CODECS=\"hvc1."), "{master}");
    assert!(
        master.contains("SUPPLEMENTAL-CODECS=\"dvh1.08.01/db1p\""),
        "{master}"
    );
    assert!(master.contains("VIDEO-RANGE=PQ"), "{master}");

    // The init segment carries the Dolby Vision configuration ffprobe reads back.
    let streams = ffprobe(&converted, "-show_streams");
    let record = side_data(&streams["streams"][0], "DOVI configuration record")
        .expect("DOVI configuration record in the init segment");
    assert_eq!(record["dv_profile"], 8);
    assert_eq!(record["rpu_present_flag"], 1);
    assert_eq!(record["el_present_flag"], 0);
    assert_eq!(record["bl_present_flag"], 1);
    assert_eq!(record["dv_bl_signal_compatibility_id"], 1);

    // Every frame carries Dolby Vision metadata, and still its HDR10+ metadata.
    let frames = ffprobe(&converted, "-show_frames");
    let frames = frames["frames"].as_array().unwrap();
    assert_eq!(frames.len(), FRAMES);
    for (n, frame) in frames.iter().enumerate() {
        assert!(
            side_data(frame, "Dolby Vision Metadata").is_some(),
            "frame {n} has no Dolby Vision metadata: {frame}"
        );
        assert!(
            side_data(frame, "HDR Dynamic Metadata SMPTE2094-40").is_some(),
            "frame {n} lost its HDR10+ metadata"
        );
    }

    // A new scene is flagged where the HDR10+ statistics change (frame 24), not inside one.
    let scene_refresh = |n: usize| {
        side_data(&frames[n], "Dolby Vision Metadata").unwrap()["scene_refresh_flag"].clone()
    };
    assert_eq!(scene_refresh(0), 1);
    assert_eq!(scene_refresh(12), 0);
    assert_eq!(scene_refresh(24), 1);
    assert_eq!(scene_refresh(30), 0);
    // The mastering display of the HDR10 SEI (4000 nits) ends up in the Dolby Vision metadata.
    let source_max_pq = side_data(&frames[0], "Dolby Vision Metadata").unwrap()["source_max_pq"]
        .as_u64()
        .unwrap();
    assert_eq!(source_max_pq, u64::from(nits_to_pq_12_bit(4000.0)));

    // ffprobe does not print the per-frame brightness (level 1): read the RPUs back with
    // the reference parser. Dark scene: 100 nits peak; bright scene: 1000 nits peak.
    let level1 = level1_of_every_frame(&converted, dir.path());
    assert_eq!(level1.len(), FRAMES);
    for (n, (min_pq, max_pq, avg_pq)) in level1.iter().enumerate() {
        let (peak, average) = if n < FRAMES / 2 {
            (100.0, 30.0)
        } else {
            (1000.0, 200.0)
        };
        assert_eq!(*min_pq, 0, "frame {n}");
        assert_eq!(*max_pq, nits_to_pq_12_bit(peak), "frame {n} max");
        assert_eq!(*avg_pq, nits_to_pq_12_bit(average), "frame {n} average");
    }

    // The picture is untouched: same decoded frames as the plain remux.
    let plain = dir.path().join("plain.mp4");
    write_fmp4(&HlsSession::open(&mkv).unwrap(), &plain);
    assert_eq!(frame_hashes(&converted), frame_hashes(&plain));

    // Without the option the same file stays plain HDR10+: no Dolby Vision anywhere.
    let streams = ffprobe(&plain, "-show_streams");
    assert!(side_data(&streams["streams"][0], "DOVI configuration record").is_none());
    assert!(
        !HlsSession::open(&mkv)
            .unwrap()
            .build_master_playlist("media.m3u8")
            .contains("SUPPLEMENTAL-CODECS")
    );
}

#[test]
fn plain_hdr10_film_is_not_converted() {
    let dir = tempdir().unwrap();
    let mkv = build_fixture(dir.path(), false);
    let options = HlsOptions {
        hdr10plus_to_dv81: true,
        ..HlsOptions::default()
    };
    let session = HlsSession::open_with_options(&mkv, options).unwrap();
    let out = dir.path().join("out.mp4");
    write_fmp4(&session, &out);

    assert!(
        !session
            .build_master_playlist("media.m3u8")
            .contains("SUPPLEMENTAL-CODECS")
    );
    let streams = ffprobe(&out, "-show_streams");
    assert!(side_data(&streams["streams"][0], "DOVI configuration record").is_none());
    let frames = ffprobe(&out, "-show_frames");
    for frame in frames["frames"].as_array().unwrap() {
        assert!(side_data(frame, "Dolby Vision Metadata").is_none());
    }
}

/// A player that gives up on a segment asks for it again, and two segments are often prepared
/// at once: whatever was prepared before or beside it, a segment comes out the same.
#[test]
fn a_segment_is_the_same_whatever_was_prepared_before_it() {
    let dir = tempdir().unwrap();
    let mkv = build_fixture(dir.path(), true);
    let options = HlsOptions {
        hdr10plus_to_dv81: true,
        target_segment_duration_secs: 1.0,
        ..HlsOptions::default()
    };

    // Reference: each segment prepared alone, by a session that prepared nothing else.
    let alone = |index: u32| {
        HlsSession::open_with_options(&mkv, options)
            .unwrap()
            .generate_media_segment(index)
            .unwrap()
    };
    let session = HlsSession::open_with_options(&mkv, options).unwrap();
    assert!(session.segments().len() >= 2, "the test needs two segments");
    let first = alone(0);
    let second = alone(1);

    // Asked twice in a row: the second answer must not lose the scene start of its first picture.
    // (`assert!` and not `assert_eq!`: a failure would print two whole segments.)
    assert!(session.generate_media_segment(0).unwrap() == first);
    assert!(
        session.generate_media_segment(0).unwrap() == first,
        "segment 0 changed when asked again"
    );
    assert!(session.generate_media_segment(1).unwrap() == second);

    // Prepared at the same time, many times over.
    for round in 0..20 {
        let (a, b) = std::thread::scope(|scope| {
            let a = scope.spawn(|| session.generate_media_segment(0).unwrap());
            let b = scope.spawn(|| session.generate_media_segment(1).unwrap());
            (a.join().unwrap(), b.join().unwrap())
        });
        assert!(a == first, "segment 0 changed in round {round}");
        assert!(b == second, "segment 1 changed in round {round}");
    }
}
