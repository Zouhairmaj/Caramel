//! A Blu-ray disc folder (`CAR-179`): the stream file of the film gets the languages its
//! playlist gives, matched by the PIDs `ffprobe` reads from the same file.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_core::TrackKind;
use caramel_probe::bluray::{main_title, write_playlist};
use caramel_probe::probe_file;

/// An `.m2ts` with HEVC video and two AC-3 tracks, without language tags.
fn m2ts(out: &Path) {
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24:duration=3",
        ])
        .args(["-f", "lavfi", "-i", "sine=sample_rate=48000:duration=3"])
        .args(["-map", "0:v", "-map", "1:a", "-map", "1:a"])
        .args(["-c:v", "libx264", "-c:a", "ac3"])
        .args(["-f", "mpegts", "-mpegts_m2ts_mode", "1"])
        .arg(out)
        .status()
        .expect("ffmpeg must be installed for tests");
    assert!(status.success());
}

/// The PIDs of the file's streams, in stream order, as ffprobe reads them.
fn ffprobe_pids(path: &Path) -> Vec<u16> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=id",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .expect("ffprobe must be installed for tests");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        // Program entries repeat the streams after an empty line.
        .take_while(|l| !l.trim().is_empty())
        .map(|l| u16::from_str_radix(l.trim().trim_start_matches("0x"), 16).unwrap())
        .collect()
}

#[test]
fn the_film_of_a_disc_gets_the_languages_of_its_playlist() {
    let dir = tempfile::tempdir().unwrap();
    let bdmv = dir.path().join("Hail Mary (2026)").join("BDMV");
    fs::create_dir_all(bdmv.join("PLAYLIST")).unwrap();
    fs::create_dir_all(bdmv.join("STREAM")).unwrap();
    let clip = bdmv.join("STREAM").join("00055.m2ts");
    m2ts(&clip);
    let pids = ffprobe_pids(&clip);
    assert_eq!(pids.len(), 3, "{pids:?}");
    let streams = [
        (pids[0], 0x1B, ""),
        (pids[1], 0x81, "eng"),
        (pids[2], 0x81, "fra"),
    ];
    fs::write(
        bdmv.join("PLAYLIST").join("00800.mpls"),
        write_playlist(&[("00055", 0, 45_000 * 3, &streams)]),
    )
    .unwrap();

    assert_eq!(main_title(&bdmv).unwrap().clip_path, clip);
    let probe = probe_file(&clip).unwrap();
    let audio: Vec<_> = probe
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .map(|t| t.language.as_deref())
        .collect();
    assert_eq!(audio, [Some("eng"), Some("fra")]);

    // The same file outside a disc folder has no languages.
    let loose = dir.path().join("loose.m2ts");
    fs::copy(&clip, &loose).unwrap();
    let probe = probe_file(&loose).unwrap();
    assert!(probe.tracks.iter().all(|t| t.language.is_none()));
}
