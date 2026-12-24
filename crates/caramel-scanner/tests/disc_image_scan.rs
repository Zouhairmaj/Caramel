//! Disc images (`.iso`) in a library (`CAR-106`): a Blu-ray image is one film named by its file;
//! what cannot be played is reported, what is no film disc is ignored.

use std::fs;
use std::path::Path;

use caramel_core::{Library, LibraryKind, MediaItem, TrackKind};
use caramel_db::Database;
use caramel_scanner::{ScanReport, count_video_files, scan_library};
use tempfile::TempDir;

#[path = "../../caramel-probe/tests/support/bluray_disc.rs"]
mod disc;
#[path = "../../caramel-probe/tests/support/udf_image.rs"]
mod image;

use disc::{SPLIT_CLIPS, split_film};
use image::{BLU_RAY, iso9660, scramble, udf};

async fn library(root: &Path) -> (Database, Library) {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Movies", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");
    (db, library)
}

async fn scan(db: &Database, library: &Library) -> (ScanReport, Vec<MediaItem>) {
    let report = scan_library(db, library).await.expect("scan");
    let items = db.list_library_media_items(library.id).await.unwrap();
    (report, items)
}

#[tokio::test]
async fn a_blu_ray_image_is_one_film_named_by_its_file() {
    let staged = TempDir::new().unwrap();
    let bdmv = split_film(staged.path());
    let tmp = TempDir::new().unwrap();
    let iso = tmp.path().join("Dune (2021).iso");
    fs::write(&iso, udf(staged.path(), BLU_RAY)).unwrap();
    fs::write(
        tmp.path().join("Dune (2021).fr.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nOui\n",
    )
    .unwrap();

    assert_eq!(count_video_files(tmp.path(), 100, None), (1, false));
    let (db, library) = library(tmp.path()).await;
    let (report, items) = scan(&db, &library).await;
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!((report.scanned_files, report.added), (1, 1));
    assert_eq!(items.len(), 1);
    assert_eq!(
        (items[0].title.as_str(), items[0].year),
        ("Dune", Some(2021))
    );

    let files = db.list_library_files(library.id).await.unwrap();
    assert!(files[0].path.ends_with("Dune (2021).iso"));
    assert_eq!(files[0].container, "m2ts");
    let clips: u64 = SPLIT_CLIPS
        .iter()
        .map(|c| {
            fs::metadata(bdmv.join(format!("STREAM/{}.m2ts", c.0)))
                .unwrap()
                .len()
        })
        .sum();
    assert_eq!(files[0].size_bytes, i64::try_from(clips).unwrap());
    let tracks = db.list_media_tracks(files[0].id).await.unwrap();
    let languages = |kind| -> Vec<_> {
        let of_kind = tracks.iter().filter(|t| t.kind == kind);
        of_kind.map(|t| t.language.as_deref().unwrap()).collect()
    };
    assert_eq!(languages(TrackKind::Audio), ["eng", "fra"]);
    assert_eq!(
        languages(TrackKind::Subtitle).len(),
        1,
        "the file next to it"
    );

    // Nothing changed: not probed again.
    let (again, _) = scan(&db, &library).await;
    assert_eq!((again.skipped_unchanged, again.removed), (1, 0));

    // An image that can no longer be read (a copy going on, a bad disk) keeps its title, and
    // with it the watch history.
    let whole = fs::read(&iso).unwrap();
    for broken in [whole[..whole.len() / 2].to_vec(), Vec::new()] {
        fs::write(&iso, broken).unwrap();
        let (report, now) = scan(&db, &library).await;
        assert_eq!((report.removed, report.kept_missing), (0, 1));
        assert_eq!((now.len(), now[0].id), (1, items[0].id));
    }
    fs::write(&iso, whole).unwrap();
    let (report, now) = scan(&db, &library).await;
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!((now.len(), now[0].id), (1, items[0].id));

    // Deleted: gone.
    fs::remove_file(&iso).unwrap();
    fs::write(tmp.path().join("notes.txt"), "x").unwrap();
    let (report, now) = scan(&db, &library).await;
    assert_eq!((report.removed, now.len()), (1, 0));
}

#[tokio::test]
async fn what_cannot_be_played_is_reported_and_other_images_are_ignored() {
    let tmp = TempDir::new().unwrap();
    let write = |name: &str, data: &[u8]| fs::write(tmp.path().join(name), data).unwrap();
    write(
        "ubuntu-26.04-desktop-amd64.iso",
        &iso9660(&["CASPER", "BOOT"]),
    );
    write("Empty (2000).iso", b"");
    let (db, library) = library(tmp.path()).await;
    let (report, items) = scan(&db, &library).await;
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!((report.scanned_files, items.len()), (0, 0));

    write("Heat (1995).iso", &iso9660(&["AUDIO_TS", "VIDEO_TS"]));
    let staged = TempDir::new().unwrap();
    let bdmv = split_film(staged.path());
    for (clip, ..) in SPLIT_CLIPS {
        let path = bdmv.join(format!("STREAM/{clip}.m2ts"));
        let mut data = fs::read(&path).unwrap();
        scramble(&mut data);
        fs::write(&path, data).unwrap();
    }
    write("Alien (1979).iso", &udf(staged.path(), BLU_RAY));
    let (report, items) = scan(&db, &library).await;
    assert_eq!((report.scanned_files, items.len()), (0, 0));
    assert_eq!(report.errors.len(), 2, "{:?}", report.errors);
    let error = |name: &str| report.errors.iter().find(|e| e.contains(name)).unwrap();
    assert!(error("Heat").contains("DVD"), "{}", error("Heat"));
    assert!(error("Alien").contains("protected"), "{}", error("Alien"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_linked_image_is_not_followed() {
    let staged = TempDir::new().unwrap();
    split_film(staged.path());
    let outside = TempDir::new().unwrap();
    let iso = outside.path().join("Dune (2021).iso");
    fs::write(&iso, udf(staged.path(), BLU_RAY)).unwrap();
    let tmp = TempDir::new().unwrap();
    std::os::unix::fs::symlink(&iso, tmp.path().join("Dune (2021).iso")).unwrap();
    let (db, library) = library(tmp.path()).await;
    let (report, items) = scan(&db, &library).await;
    assert_eq!((report.scanned_files, items.len()), (0, 0));
}
