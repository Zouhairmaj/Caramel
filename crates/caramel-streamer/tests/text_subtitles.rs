//! Text subtitles read from MP4 (mov_text) and MKV (SRT, ASS) for the web player (CAR-57).
//!
//! `ffmpeg` (test-only) builds the fixtures from a small SRT file.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_core::{TrackKind, TrackedReader};
use caramel_streamer::read_text_subtitle_cues;
use caramel_streamer::remux::MkvIndex;
use tempfile::tempdir;

const SRT: &str = "1\n00:00:01,000 --> 00:00:02,500\nHello <i>there</i>\n\n\
2\n00:00:04,000 --> 00:00:05,000\nLine one\nLine two & more\n\n\
3\n00:00:07,000 --> 00:00:08,000\nLast one\n";

fn build(dir: &Path, name: &str, sub_codec: &str) -> std::path::PathBuf {
    let srt = dir.join("in.srt");
    fs::write(&srt, SRT).unwrap();
    let out = dir.join(name);
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("testsrc2=size=160x90:rate=24:duration=9")
        .arg("-i")
        .arg(&srt)
        .args([
            "-map",
            "0:v",
            "-map",
            "1:s",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:s",
            sub_codec,
            "-metadata:s:s:0",
            "language=fre",
        ])
        .arg(&out)
        .status()
        .expect("ffmpeg must be installed for tests");
    assert!(status.success());
    out
}

fn assert_cues(path: &Path) {
    let cues = read_text_subtitle_cues(path, 0, 0, 60_000)
        .unwrap()
        .unwrap();
    let texts: Vec<&str> = cues.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Hello <i>there</i>",
            "Line one\nLine two &amp; more",
            "Last one"
        ],
        "{cues:?}"
    );
    assert!(cues[0].start_ms.abs_diff(1000) <= 50, "{cues:?}");
    assert!(cues[0].end_ms.abs_diff(2500) <= 50, "{cues:?}");
    assert!(cues[1].start_ms.abs_diff(4000) <= 50, "{cues:?}");

    // A window only returns the cues that start inside it.
    let window = read_text_subtitle_cues(path, 0, 3000, 6000)
        .unwrap()
        .unwrap();
    assert_eq!(window.len(), 1, "{window:?}");
    assert!(window[0].text.starts_with("Line one"));

    // No second subtitle track.
    assert!(
        read_text_subtitle_cues(path, 1, 0, 60_000)
            .unwrap()
            .is_none()
    );
}

#[test]
fn reads_mp4_mov_text() {
    let dir = tempdir().unwrap();
    // mov_text keeps no markup: ffmpeg turns <i> into a style record we don't render.
    let path = build(dir.path(), "film.mp4", "mov_text");
    let cues = read_text_subtitle_cues(&path, 0, 0, 60_000)
        .unwrap()
        .unwrap();
    let texts: Vec<&str> = cues.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(
        texts,
        ["Hello there", "Line one\nLine two &amp; more", "Last one"]
    );
    assert!(cues[0].start_ms.abs_diff(1000) <= 50, "{cues:?}");
    assert!(cues[0].end_ms.abs_diff(2500) <= 50, "{cues:?}");
    let window = read_text_subtitle_cues(&path, 0, 3000, 6000)
        .unwrap()
        .unwrap();
    assert_eq!(window.len(), 1, "{window:?}");
}

#[test]
fn reads_mkv_srt() {
    let dir = tempdir().unwrap();
    assert_cues(&build(dir.path(), "film.mkv", "srt"));
}

#[test]
fn reads_mkv_ass() {
    let dir = tempdir().unwrap();
    assert_cues(&build(dir.path(), "film.mkv", "ass"));
}

/// FFmpeg writes a cue entry for every subtitle block. Reading the blocks through those
/// entries gives the very blocks found by walking the file (CAR-188).
#[test]
fn mkv_subtitle_cue_entries_give_the_blocks_of_the_walk() {
    let dir = tempdir().unwrap();
    for (name, codec) in [("subs.mkv", "srt"), ("ass.mkv", "ass")] {
        let path = build(dir.path(), name, codec);
        let plain = MkvIndex::open(&path).unwrap();
        let with_cues = MkvIndex::open_with_subtitle_cues(&path).unwrap();
        let track = plain
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle)
            .unwrap()
            .track_number;
        assert!(plain.subtitle_cues.is_empty());
        assert_eq!(with_cues.subtitle_cues.len(), 3, "{name}");

        for (start, end) in [
            (0, u64::MAX),
            (0, 3000),
            (3000, 6000),
            (4000, 4001),
            (8000, 9000),
        ] {
            let read = |index: &MkvIndex| {
                let file = fs::File::open(&path).unwrap();
                let mut reader = TrackedReader::new(file);
                index
                    .read_sparse_blocks(&mut reader, track, start, end)
                    .unwrap()
            };
            assert_eq!(read(&with_cues), read(&plain), "{name} {start}..{end}");
        }
        assert_eq!(
            with_cues
                .read_sparse_blocks(
                    &mut TrackedReader::new(fs::File::open(&path).unwrap()),
                    track,
                    0,
                    u64::MAX
                )
                .unwrap()
                .len(),
            3
        );
    }
}
