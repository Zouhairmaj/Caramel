//! Blu-ray disc folders (`CAR-179`).
//!
//! - The stream file of the film gets the languages its playlist gives, matched by the PIDs
//!   `ffprobe` reads from the same file.
//! - Differential test: on fake complete discs, the playlist Caramel takes for the film is
//!   the one FFmpeg's `bluray:` input (`libbluray`) selects, with the same length.

#[path = "support/bluray_disc.rs"]
mod disc;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_core::TrackKind;
use caramel_probe::bluray::{main_title, parse_playlist};
use caramel_probe::probe_file;
use disc::{CLOCK, Item, Stream, write_disc};

/// An `.m2ts` with H.264 video and two AC-3 tracks, without language tags.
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
    let root = dir.path().join("Hail Mary (2026)");
    let staged = dir.path().join("staged.m2ts");
    m2ts(&staged);
    let pids = ffprobe_pids(&staged);
    assert_eq!(pids.len(), 3, "{pids:?}");
    let streams: [Stream<'_>; 3] = [
        (pids[0], 0x1B, ""),
        (pids[1], 0x81, "eng"),
        (pids[2], 0x81, "fra"),
    ];
    let data = fs::read(&staged).unwrap();
    let bdmv = write_disc(
        &root,
        &[("00800.mpls", &[("00055", 0, CLOCK * 3, &streams)])],
        &[("00055", &data)],
    );
    let clip = bdmv.join("STREAM").join("00055.m2ts");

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
    let probe = probe_file(&staged).unwrap();
    assert!(probe.tracks.iter().all(|t| t.language.is_none()));
}

/// Whether this FFmpeg reads Blu-ray folders (built with `libbluray`: Linux packages are,
/// Homebrew's is not).
fn ffprobe_reads_blu_ray() -> bool {
    Command::new("ffprobe")
        .args(["-hide_banner", "-protocols"])
        .output()
        .is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|l| l.trim() == "bluray")
        })
}

/// What FFmpeg lists for a disc: the length of each playlist it keeps (seconds, rounded
/// down as it prints them), and the one it selects.
fn ffprobe_disc(root: &Path) -> (BTreeMap<String, u64>, String) {
    let output = Command::new("ffprobe")
        .args(["-hide_banner", "-v", "verbose"])
        .arg(format!("bluray:{}", root.display()))
        .output()
        .expect("ffprobe must be installed for tests");
    let log = String::from_utf8_lossy(&output.stderr);
    let mut lengths = BTreeMap::new();
    let mut selected = String::new();
    for line in log.lines() {
        let Some((_, rest)) = line.split_once("] ") else {
            continue;
        };
        if let Some(name) = rest.strip_prefix("selected ") {
            selected = name.trim().to_owned();
        } else if let Some(rest) = rest.strip_prefix("playlist ")
            && let Some((name, time)) = rest.split_once(" (")
        {
            let parts: Vec<u64> = time
                .trim_end_matches(')')
                .split(':')
                .map(|p| p.parse().unwrap())
                .collect();
            lengths.insert(name.to_owned(), parts[0] * 3600 + parts[1] * 60 + parts[2]);
        }
    }
    (lengths, selected)
}

/// A fake disc: what it shows, and its playlists (file name, items).
type Disc = (&'static str, Vec<(&'static str, Vec<Item<'static>>)>);

const AUDIO: &[Stream<'_>] = &[(0x1011, 0x1B, ""), (0x1100, 0x81, "eng")];

fn item(clip: &'static str, seconds: u32) -> Item<'static> {
    (clip, 0, CLOCK * seconds, AUDIO)
}

#[test]
fn caramel_takes_the_playlist_ffmpeg_selects() {
    if !ffprobe_reads_blu_ray() {
        eprintln!("skipped: this ffprobe has no bluray input (built without libbluray)");
        return;
    }
    let film = item("00055", 7_250);
    // FFmpeg keeps playlists of 3 minutes or more, so every one here lasts that long.
    let discs: Vec<Disc> = vec![
        (
            "film, menu and trailer",
            vec![
                ("00000.mpls", vec![item("00001", 1)]),
                ("00010.mpls", vec![item("00002", 200)]),
                ("00800.mpls", vec![film]),
            ],
        ),
        (
            "a decoy that loops one clip",
            vec![
                ("00100.mpls", vec![film, film, film]),
                ("00800.mpls", vec![film]),
                ("00801.mpls", vec![item("00003", 600), item("00004", 700)]),
            ],
        ),
        (
            "the film played twice",
            vec![("00800.mpls", vec![film]), ("00900.mpls", vec![film, film])],
        ),
        (
            "a studio logo before the film",
            vec![
                ("00800.mpls", vec![film]),
                ("00801.mpls", vec![item("00009", 12), film]),
                ("00802.mpls", vec![item("00006", 240)]),
            ],
        ),
        (
            "the film on a high playlist number",
            vec![
                ("00001.mpls", vec![item("00011", 2_400)]),
                ("00002.mpls", vec![item("00012", 2_500)]),
                ("01999.mpls", vec![item("00777", 6_100), item("00778", 300)]),
            ],
        ),
    ];
    for (case, playlists) in discs {
        let dir = tempfile::tempdir().unwrap();
        let borrowed: Vec<(&str, &[Item<'_>])> = playlists
            .iter()
            .map(|(n, items)| (*n, items.as_slice()))
            .collect();
        let bdmv = write_disc(dir.path(), &borrowed, &[]);
        let (lengths, selected) = ffprobe_disc(dir.path());
        assert!(!selected.is_empty(), "{case}: FFmpeg selects a playlist");

        let title = main_title(&bdmv).unwrap();
        assert_eq!(title.playlist, selected, "{case}");
        assert_eq!(title.seconds as u64, lengths[&selected], "{case}");
        // Every playlist FFmpeg keeps has the length Caramel reads.
        for (name, seconds) in &lengths {
            let data = fs::read(bdmv.join("PLAYLIST").join(name)).unwrap();
            let playlist = parse_playlist(&data).unwrap();
            assert_eq!(playlist.seconds() as u64, *seconds, "{case}: {name}");
        }
    }
}
