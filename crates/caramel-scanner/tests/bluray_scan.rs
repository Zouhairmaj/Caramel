//! A Blu-ray disc copy in a library (`CAR-179`): one film, named by its folder, read from the
//! stream file of its longest playlist, with the playlist's languages.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_core::{LibraryKind, MediaKind, TrackKind};
use caramel_db::Database;
use caramel_scanner::{count_video_files, scan_library};
use tempfile::TempDir;

#[path = "../../caramel-probe/tests/support/bluray_disc.rs"]
mod disc;

use disc::{CLOCK, Stream, write_disc};

/// An `.m2ts` with H.264 video and two AC-3 tracks without language tags (PIDs 0x1011,
/// 0x1100 and 0x1101, as FFmpeg numbers them in Blu-ray mode).
fn m2ts(out: &Path, seconds: u32) {
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size=320x240:rate=24:duration={seconds}"),
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            &format!("sine=sample_rate=48000:duration={seconds}"),
        ])
        .args(["-map", "0:v", "-map", "1:a", "-map", "1:a"])
        .args(["-c:v", "libx264", "-c:a", "ac3"])
        .args(["-f", "mpegts", "-mpegts_m2ts_mode", "1"])
        .arg(out)
        .status()
        .expect("ffmpeg must be installed for tests");
    assert!(status.success());
}

#[tokio::test]
async fn a_disc_copy_is_one_film_with_the_languages_of_its_playlist() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let streams: &[Stream<'_>] = &[
        (0x1011, 0x1B, ""),
        (0x1100, 0x81, "eng"),
        (0x1101, 0x81, "fra"),
    ];
    // The film and a short menu clip.
    let bdmv = write_disc(
        &root.join("Project Hail Mary (2026)"),
        &[
            ("00800.mpls", &[("00055", 0, CLOCK * 4, streams)]),
            ("00000.mpls", &[("00001", 0, CLOCK, &[])]),
        ],
        &[],
    );
    m2ts(&bdmv.join("STREAM").join("00055.m2ts"), 4);
    m2ts(&bdmv.join("STREAM").join("00001.m2ts"), 1);
    // A film next to it is still found.
    fs::create_dir_all(root.join("Heat (1995)")).unwrap();
    m2ts(&root.join("Heat (1995)").join("Heat (1995).m2ts"), 1);

    assert_eq!(count_video_files(root, 100, None), (2, false));

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Movies", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");
    let report = scan_library(&db, &library).await.expect("scan");
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.scanned_files, 2);
    assert!(report.unrecognized.is_empty(), "{:?}", report.unrecognized);

    let mut titles: Vec<String> = db
        .list_library_media_items(library.id)
        .await
        .unwrap()
        .into_iter()
        .filter(|i| i.kind == MediaKind::Movie)
        .map(|i| i.title)
        .collect();
    titles.sort();
    assert_eq!(titles, ["Heat", "Project Hail Mary"]);

    let files = db.list_library_files(library.id).await.unwrap();
    let film = files
        .iter()
        .find(|f| f.path.ends_with("00055.m2ts"))
        .expect("the film's stream file");
    let languages: Vec<_> = db
        .list_media_tracks(film.id)
        .await
        .unwrap()
        .into_iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .map(|t| t.language)
        .collect();
    assert_eq!(languages, [Some("eng".to_owned()), Some("fra".to_owned())]);

    // A second scan changes nothing; a disc whose playlists can no longer be read keeps its
    // film (like an unplugged disk).
    let again = scan_library(&db, &library).await.expect("rescan");
    assert_eq!(again.removed, 0);
    assert_eq!(again.skipped_unchanged, 2);
    fs::remove_dir_all(bdmv.join("PLAYLIST")).unwrap();
    let after = scan_library(&db, &library)
        .await
        .expect("scan without playlists");
    assert_eq!(after.removed, 0);
    assert_eq!(db.list_library_files(library.id).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_film_cut_over_several_stream_files_is_reported_not_added() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let parts = [
        ("00011", 0, CLOCK * 2, &[][..]),
        ("00012", 0, CLOCK * 2, &[]),
    ];
    write_disc(&root.join("Split (2020)"), &[("00800.mpls", &parts)], &[]);
    for clip in ["00011", "00012"] {
        m2ts(
            &root
                .join("Split (2020)/BDMV/STREAM")
                .join(format!("{clip}.m2ts")),
            2,
        );
    }
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Movies", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");
    let report = scan_library(&db, &library).await.expect("scan");
    assert_eq!(report.scanned_files, 0);
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert!(
        report.errors[0].contains("cut over 2 stream files"),
        "{:?}",
        report.errors
    );
    assert!(db.list_library_files(library.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_library_folder_that_is_itself_a_disc_folder_is_refused() {
    let tmp = TempDir::new().expect("tempdir");
    let bdmv = write_disc(
        &tmp.path().join("Heat (1995)"),
        &[("00800.mpls", &[("00055", 0, CLOCK, &[])])],
        &[],
    );
    m2ts(&bdmv.join("STREAM").join("00055.m2ts"), 1);
    assert_eq!(count_video_files(&bdmv, 100, None), (0, false));
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Movies", LibraryKind::Movies, bdmv.to_str().unwrap())
        .await
        .expect("create library");
    let report = scan_library(&db, &library).await.expect("scan");
    assert_eq!(report.scanned_files, 0);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("add the folder above it")),
        "{:?}",
        report.errors
    );
}
