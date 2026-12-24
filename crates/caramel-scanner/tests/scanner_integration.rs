//! End-to-end integration tests for `caramel-scanner` + `caramel-probe` + `caramel-db`.

use std::fs;
use std::path::Path;
use std::time::Duration;

use caramel_core::{HdrFormat, LibraryKind, MediaKind, TrackKind};
use caramel_db::Database;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use caramel_scanner::{
    LibraryWatcher, ScanProgress, count_video_files, scan_library, scan_library_with_progress,
};
use tempfile::TempDir;

// -----------------------------------------------------------------------------
// Minimal synthetic Matroska (EBML) fixture builder (zero external deps)
// -----------------------------------------------------------------------------

const ID_EBML: u32 = 0x1A45_DFA3;
const ID_DOC_TYPE: u32 = 0x4282;
const ID_SEGMENT: u32 = 0x1853_8067;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const ID_DURATION: u32 = 0x4489;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_CODEC_ID: u32 = 0x86;
const ID_LANGUAGE: u32 = 0x22_B59C;
const ID_LANGUAGE_BCP47: u32 = 0x22_B59D;
const ID_NAME: u32 = 0x536E;
const ID_FLAG_DEFAULT: u32 = 0x88;
const ID_FLAG_FORCED: u32 = 0x55AA;
const ID_VIDEO: u32 = 0xE0;
const ID_PIXEL_WIDTH: u32 = 0xB0;
const ID_PIXEL_HEIGHT: u32 = 0xBA;
const ID_COLOUR: u32 = 0x55B0;
const ID_TRANSFER_CHARACTERISTICS: u32 = 0x55BA;
const ID_PRIMARIES: u32 = 0x55BB;
const ID_BLOCK_ADDITION_MAPPING: u32 = 0x41E4;
const ID_BLOCK_ADD_ID_TYPE: u32 = 0x41E7;
const ID_BLOCK_ADD_ID_EXTRA_DATA: u32 = 0x41ED;
const ID_AUDIO: u32 = 0xE1;
const ID_CHANNELS: u32 = 0x9F;
const ID_CLUSTER: u32 = 0x1F43_B675;
const DV_BLOCK_ADD_DVVC: u64 = 0x6476_7643;

fn encode_id(id: u32) -> Vec<u8> {
    if id <= 0xFF {
        vec![id as u8]
    } else if id <= 0xFFFF {
        (id as u16).to_be_bytes().to_vec()
    } else if id <= 0xFF_FFFF {
        vec![
            ((id >> 16) & 0xFF) as u8,
            ((id >> 8) & 0xFF) as u8,
            (id & 0xFF) as u8,
        ]
    } else {
        id.to_be_bytes().to_vec()
    }
}

fn encode_vint_size(size: u64) -> Vec<u8> {
    if size < 0x7F {
        vec![(size as u8) | 0x80]
    } else if size < 0x3FFF {
        let v = (size as u16) | 0x4000;
        v.to_be_bytes().to_vec()
    } else {
        let v = (size as u32) | 0x1000_0000;
        v.to_be_bytes().to_vec()
    }
}

fn elem(id: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = encode_id(id);
    out.extend_from_slice(&encode_vint_size(payload.len() as u64));
    out.extend_from_slice(payload);
    out
}

fn elem_uint(id: u32, val: u64) -> Vec<u8> {
    let bytes = val.to_be_bytes();
    let first_nz = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    elem(id, &bytes[first_nz..])
}

fn build_synthetic_mkv(
    duration_ms: f64,
    width: u64,
    height: u64,
    dv_profile: Option<u8>,
) -> Vec<u8> {
    let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));

    let mut info_payload = Vec::new();
    info_payload.extend_from_slice(&elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));
    info_payload.extend_from_slice(&elem(ID_DURATION, &duration_ms.to_be_bytes()));
    let info = elem(ID_INFO, &info_payload);

    let mut video_payload = Vec::new();
    video_payload.extend_from_slice(&elem_uint(ID_PIXEL_WIDTH, width));
    video_payload.extend_from_slice(&elem_uint(ID_PIXEL_HEIGHT, height));
    if dv_profile.is_some() {
        let mut colour = Vec::new();
        colour.extend_from_slice(&elem_uint(ID_TRANSFER_CHARACTERISTICS, 16));
        colour.extend_from_slice(&elem_uint(ID_PRIMARIES, 9));
        video_payload.extend_from_slice(&elem(ID_COLOUR, &colour));
    }

    let mut vtrack = Vec::new();
    vtrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 1));
    vtrack.extend_from_slice(&elem(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
    vtrack.extend_from_slice(&elem(ID_VIDEO, &video_payload));
    if let Some(prof) = dv_profile {
        let mut bam = Vec::new();
        bam.extend_from_slice(&elem_uint(ID_BLOCK_ADD_ID_TYPE, DV_BLOCK_ADD_DVVC));
        let dvcc = [1u8, 0, (prof << 1), 0x06, 0x10];
        bam.extend_from_slice(&elem(ID_BLOCK_ADD_ID_EXTRA_DATA, &dvcc));
        vtrack.extend_from_slice(&elem(ID_BLOCK_ADDITION_MAPPING, &bam));
    }

    let mut atrack = Vec::new();
    atrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 2));
    atrack.extend_from_slice(&elem(ID_CODEC_ID, b"A_TRUEHD"));
    atrack.extend_from_slice(&elem(ID_LANGUAGE_BCP47, b"fr"));
    atrack.extend_from_slice(&elem(ID_NAME, b"TrueHD Atmos 7.1"));
    atrack.extend_from_slice(&elem(ID_AUDIO, &elem_uint(ID_CHANNELS, 8)));

    let mut strack = Vec::new();
    strack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 17));
    strack.extend_from_slice(&elem(ID_CODEC_ID, b"S_TEXT/UTF8"));
    strack.extend_from_slice(&elem(ID_LANGUAGE, b"fre"));
    strack.extend_from_slice(&elem_uint(ID_FLAG_DEFAULT, 0));
    strack.extend_from_slice(&elem_uint(ID_FLAG_FORCED, 1));

    let mut tracks_payload = Vec::new();
    tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &vtrack));
    tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &atrack));
    tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &strack));
    let tracks = elem(ID_TRACKS, &tracks_payload);

    let mut seg_payload = Vec::new();
    seg_payload.extend_from_slice(&info);
    seg_payload.extend_from_slice(&tracks);
    seg_payload.extend_from_slice(&elem(ID_CLUSTER, &[0u8; 32]));

    let mut out = ebml;
    out.extend_from_slice(&elem(ID_SEGMENT, &seg_payload));
    out
}

fn write_fixture(root: &Path, rel: &str, bytes: &[u8]) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(full, bytes).expect("write fixture file");
}

#[tokio::test]
async fn full_incremental_scan_lifecycle_and_orphan_cleanup() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();

    let mkv_4k = build_synthetic_mkv(9_960_000.0, 3840, 2160, Some(8));
    let mkv_1080p = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);

    // Movies + TV Shows + Anime + Unrecognized/Sample files + non-video files
    write_fixture(
        root,
        "Dune.Part.Two.2024.2160p.REMUX.DV.HDR10.TrueHD.Atmos.mkv",
        &mkv_4k,
    );
    write_fixture(root, "The Matrix (1999).mkv", &mkv_1080p);
    write_fixture(
        root,
        "The Bear (2022)/Season 01/S01E01.System.1080p.mkv",
        &mkv_1080p,
    );
    write_fixture(
        root,
        "[SubsPlease] Frieren - 01 (1080p) [A1B2C3D4].mkv",
        &mkv_1080p,
    );

    // Unrecognized / sample / trailer — must NEVER become ghost movies
    write_fixture(root, "sample.mkv", &mkv_1080p);
    write_fixture(root, "Dune.Part.Two.2024.Trailer.mkv", &mkv_1080p);
    write_fixture(root, "deadbeef12345678.mkv", &mkv_1080p);

    // Non-video file — ignored during walk
    write_fixture(root, "readme.txt", b"hello");

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("NAS Media", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");

    // 1. Initial full scan
    let report1 = scan_library(&db, &library).await.expect("initial scan");
    assert_eq!(report1.scanned_files, 7);
    assert_eq!(report1.added, 4);
    assert_eq!(report1.updated, 0);
    assert_eq!(report1.skipped_unchanged, 0);
    assert_eq!(report1.removed, 0);
    assert_eq!(report1.unrecognized.len(), 3);
    assert!(report1.errors.is_empty(), "errors: {:?}", report1.errors);

    // Verify persisted items: 2 movies + 2 series + 2 seasons + 2 episodes = 8 media_items
    let items = db.list_library_media_items(library.id).await.unwrap();
    let movies: Vec<_> = items
        .iter()
        .filter(|i| i.kind == MediaKind::Movie)
        .collect();
    let series: Vec<_> = items
        .iter()
        .filter(|i| i.kind == MediaKind::Series)
        .collect();
    let seasons: Vec<_> = items
        .iter()
        .filter(|i| i.kind == MediaKind::Season)
        .collect();
    let episodes: Vec<_> = items
        .iter()
        .filter(|i| i.kind == MediaKind::Episode)
        .collect();

    assert_eq!(movies.len(), 2);
    assert_eq!(series.len(), 2);
    assert_eq!(seasons.len(), 2);
    assert_eq!(episodes.len(), 2);

    // Verify zero ghost movies from sample/trailer/garbage
    assert!(
        !items
            .iter()
            .any(|i| i.title.to_ascii_lowercase().contains("sample")
                || i.title.to_ascii_lowercase().contains("trailer")
                || i.title.to_ascii_lowercase().contains("deadbeef"))
    );

    // Verify sort_title on "The Matrix" -> "Matrix"
    let matrix = movies.iter().find(|m| m.title == "The Matrix").unwrap();
    assert_eq!(matrix.sort_title, "Matrix");
    assert_eq!(matrix.year, Some(1999));

    // Verify probed tracks were persisted for Dune Part Two (DV Profile 8 + TrueHD + Forced SRT)
    let files = db.list_library_files(library.id).await.unwrap();
    assert_eq!(files.len(), 4);
    let dune_file = files
        .iter()
        .find(|f| f.path.contains("Dune.Part.Two"))
        .unwrap();
    assert_eq!(dune_file.container, "mkv");

    let tracks = db.list_media_tracks(dune_file.id).await.unwrap();
    assert_eq!(tracks.len(), 3);
    assert_eq!(tracks[0].kind, TrackKind::Video);
    assert_eq!(tracks[0].codec, "hevc");
    assert_eq!(tracks[0].width, Some(3840));
    assert_eq!(tracks[0].height, Some(2160));
    assert_eq!(tracks[0].hdr_format, Some(HdrFormat::DolbyVision));
    assert_eq!(tracks[0].dv_profile, Some(8));
    assert_eq!(tracks[1].kind, TrackKind::Audio);
    assert_eq!(tracks[1].codec, "truehd");
    assert_eq!(tracks[1].channels, Some(8));
    assert_eq!(tracks[2].kind, TrackKind::Subtitle);
    assert!(tracks[2].is_forced);

    // 2. Second scan with no changes -> skips all 4 indexed files without re-probing
    let report2 = scan_library(&db, &library).await.expect("second scan");
    assert_eq!(report2.added, 0);
    assert_eq!(report2.updated, 0);
    assert_eq!(report2.skipped_unchanged, 4);
    assert_eq!(report2.removed, 0);
    assert_eq!(report2.unrecognized.len(), 3);

    // 3. Modify one file (replace with different size) -> updated == 1
    let mut modified_mkv = mkv_1080p.clone();
    modified_mkv.extend_from_slice(&[0u8; 64]);
    write_fixture(root, "The Matrix (1999).mkv", &modified_mkv);

    let report3 = scan_library(&db, &library).await.expect("third scan");
    assert_eq!(report3.added, 0);
    assert_eq!(report3.updated, 1);
    assert_eq!(report3.skipped_unchanged, 3);
    assert_eq!(report3.removed, 0);

    // 4. Delete a movie file on disk -> removed == 1 & orphaned movie pruned
    fs::remove_file(root.join("The Matrix (1999).mkv")).expect("delete movie file");

    let report4 = scan_library(&db, &library).await.expect("fourth scan");
    assert_eq!(report4.removed, 1);
    assert_eq!(report4.added, 0);
    assert_eq!(report4.skipped_unchanged, 3);

    let remaining_files = db.list_library_files(library.id).await.unwrap();
    assert_eq!(remaining_files.len(), 3);
    let remaining_items = db.list_library_media_items(library.id).await.unwrap();
    assert!(!remaining_items.iter().any(|i| i.title == "The Matrix"));

    // 5. Delete the only episode of Frieren -> removes file AND prunes orphaned Episode, Season, Series
    fs::remove_file(root.join("[SubsPlease] Frieren - 01 (1080p) [A1B2C3D4].mkv"))
        .expect("delete anime file");
    let report5 = scan_library(&db, &library).await.expect("fifth scan");
    assert_eq!(report5.removed, 1);
    let remaining_items = db.list_library_media_items(library.id).await.unwrap();
    assert!(!remaining_items.iter().any(|i| i.title == "Frieren"));
}

#[tokio::test]
async fn watcher_emits_debounced_library_id_on_file_creation() {
    let tmp = TempDir::new().expect("tempdir");
    let library_id = uuid::Uuid::new_v4();

    let (mut watcher, mut rx) =
        LibraryWatcher::new(Duration::from_millis(80)).expect("create watcher");
    watcher
        .watch_library(library_id, tmp.path())
        .expect("watch tempdir");

    // Give the OS watcher a brief moment to register
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Trigger multiple rapid writes -> should coalesce into library_id notifications
    fs::write(tmp.path().join("Inception (2010).mkv"), b"part1").unwrap();
    fs::write(tmp.path().join("Inception (2010).mkv"), b"part1-part2").unwrap();

    let received = tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .expect("watcher should emit within timeout")
        .expect("channel should remain open");

    assert_eq!(received, library_id);

    watcher.unwatch_library(library_id).expect("unwatch");
}

/// Regression: metadata enrichment renames items to their TMDB title. A later re-probe of the
/// same file (torrent finishing, file touched) or a new episode must reuse the renamed item,
/// not create a duplicate (seen on the NAS: « Avatar: Fire and Ash » twice on the home page).
#[tokio::test]
async fn renamed_items_are_reused_and_leftover_empty_items_are_pruned() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);

    write_fixture(root, "Avatar.Fire.And.Ash.2025.2160p.REMUX.mkv", &mkv);
    write_fixture(
        root,
        "The Bear (2022)/Season 01/S01E01.System.1080p.mkv",
        &mkv,
    );

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("NAS Media", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");
    scan_library(&db, &library).await.expect("initial scan");

    // Simulate metadata enrichment renaming both items.
    let items = db.list_library_media_items(library.id).await.unwrap();
    let mut movie = items
        .iter()
        .find(|i| i.kind == MediaKind::Movie)
        .unwrap()
        .clone();
    assert_eq!(movie.title, "Avatar Fire And Ash");
    movie.title = "Avatar: Fire and Ash".to_owned();
    db.upsert_media_item(&movie).await.unwrap();
    let mut show = items
        .iter()
        .find(|i| i.kind == MediaKind::Series)
        .unwrap()
        .clone();
    show.title = "The Bear (US)".to_owned();
    db.upsert_media_item(&show).await.unwrap();

    // The movie file grows (download finishing) and a new episode arrives.
    let mut bigger = mkv.clone();
    bigger.extend_from_slice(&[0u8; 64]);
    write_fixture(root, "Avatar.Fire.And.Ash.2025.2160p.REMUX.mkv", &bigger);
    write_fixture(
        root,
        "The Bear (2022)/Season 01/S01E02.Hands.1080p.mkv",
        &mkv,
    );

    let report = scan_library(&db, &library).await.expect("rescan");
    assert_eq!(report.updated, 1);
    assert_eq!(report.added, 1);
    assert!(report.errors.is_empty(), "errors: {:?}", report.errors);

    let items = db.list_library_media_items(library.id).await.unwrap();
    let movies: Vec<_> = items
        .iter()
        .filter(|i| i.kind == MediaKind::Movie)
        .collect();
    assert_eq!(movies.len(), 1, "duplicate movie: {movies:?}");
    assert_eq!(movies[0].id, movie.id);
    let series: Vec<_> = items
        .iter()
        .filter(|i| i.kind == MediaKind::Series)
        .collect();
    assert_eq!(series.len(), 1, "duplicate series: {series:?}");
    assert_eq!(series[0].id, show.id);
    assert_eq!(
        items
            .iter()
            .filter(|i| i.kind == MediaKind::Episode)
            .count(),
        2
    );

    // A movie left without files by an older build is cleaned up on the next scan,
    // even when no file vanished from disk.
    let mut ghost = movie.clone();
    ghost.id = uuid::Uuid::new_v4();
    db.upsert_media_item(&ghost).await.unwrap();
    let report = scan_library(&db, &library).await.expect("cleanup scan");
    assert_eq!(report.removed, 0);
    let items = db.list_library_media_items(library.id).await.unwrap();
    assert!(!items.iter().any(|i| i.id == ghost.id), "empty movie kept");
    assert_eq!(
        items.iter().filter(|i| i.kind == MediaKind::Movie).count(),
        1
    );
}

/// An empty leftover carrying the filename title must not steal the file from the renamed,
/// file-backed item (which holds watch progress and collections).
#[tokio::test]
async fn reprobed_file_stays_on_its_item_when_an_empty_leftover_has_the_parsed_title() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);
    write_fixture(root, "Avatar.Fire.And.Ash.2025.2160p.REMUX.mkv", &mkv);

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("NAS Media", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");
    scan_library(&db, &library).await.expect("initial scan");

    let items = db.list_library_media_items(library.id).await.unwrap();
    let mut movie = items[0].clone();
    let mut leftover = movie.clone();
    leftover.id = uuid::Uuid::new_v4();
    db.upsert_media_item(&leftover).await.unwrap(); // keeps "Avatar Fire And Ash"
    movie.title = "Avatar: Fire and Ash".to_owned();
    db.upsert_media_item(&movie).await.unwrap();

    let mut bigger = mkv.clone();
    bigger.extend_from_slice(&[0u8; 64]);
    write_fixture(root, "Avatar.Fire.And.Ash.2025.2160p.REMUX.mkv", &bigger);
    let report = scan_library(&db, &library).await.expect("rescan");
    assert_eq!(report.updated, 1);

    let files = db.list_library_files(library.id).await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(
        files[0].media_item_id, movie.id,
        "file moved to the leftover"
    );
    let items = db.list_library_media_items(library.id).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, movie.id);
}

/// Scans triggered at the same time (watcher + HTTP) must not create the same movie twice.
#[tokio::test]
async fn concurrent_scans_of_one_library_do_not_duplicate_items() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);
    for i in 0..8 {
        write_fixture(root, &format!("Movie Number {i} (2020).mkv"), &mkv);
    }

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("NAS Media", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");

    let (a, b) = tokio::join!(scan_library(&db, &library), scan_library(&db, &library));
    a.expect("scan a");
    b.expect("scan b");

    let items = db.list_library_media_items(library.id).await.unwrap();
    assert_eq!(items.len(), 8, "items: {items:?}");
    assert_eq!(db.list_library_files(library.id).await.unwrap().len(), 8);
}

/// Files are probed and saved a batch at a time: a library larger than several batches
/// must come out whole, with one item per film, and a second scan must find nothing to do.
#[tokio::test]
async fn a_library_larger_than_a_batch_is_scanned_whole() {
    const FILMS: usize = 150;
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);
    for i in 0..FILMS {
        write_fixture(
            root,
            &format!("Shelf {}/Movie Number {i} (2020).mkv", i % 7),
            &mkv,
        );
    }
    write_fixture(root, "Shelf 0/notes about nothing.mkv", b"not a film");

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("NAS Media", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");

    let first = scan_library(&db, &library).await.expect("first scan");
    assert_eq!(first.added, FILMS, "report: {first:?}");
    assert_eq!(
        db.list_library_files(library.id).await.unwrap().len(),
        FILMS
    );
    let items = db.list_library_media_items(library.id).await.unwrap();
    assert_eq!(items.len(), FILMS);

    let second = scan_library(&db, &library).await.expect("second scan");
    assert_eq!((second.added, second.updated), (0, 0), "report: {second:?}");
    assert_eq!(second.skipped_unchanged, FILMS);
}

/// NAS case after upgrade: an older build left an empty duplicate (same TMDB id) that holds
/// the watch progress. Pruning it must carry the progress over to the movie that has the file.
#[tokio::test]
async fn pruning_an_empty_duplicate_keeps_its_watch_progress() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);
    write_fixture(root, "Avatar.Fire.And.Ash.2025.2160p.REMUX.mkv", &mkv);

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("NAS Media", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");
    scan_library(&db, &library).await.expect("initial scan");

    let mut kept = db.list_library_media_items(library.id).await.unwrap()[0].clone();
    kept.title = "Avatar: Fire and Ash".to_owned();
    kept.tmdb_id = Some(83533);
    db.upsert_media_item(&kept).await.unwrap();
    let mut empty = kept.clone();
    empty.id = uuid::Uuid::new_v4();
    db.upsert_media_item(&empty).await.unwrap();

    let user = db
        .create_user("sam", "Sam", "password123", caramel_core::UserRole::Member)
        .await
        .unwrap();
    db.upsert_watch_progress(&caramel_core::WatchProgress {
        user_id: user.id,
        media_item_id: empty.id,
        position_seconds: 1200,
        duration_seconds: 11880,
        completed: false,
        last_watched_at: chrono::Utc::now(),
    })
    .await
    .unwrap();

    scan_library(&db, &library).await.expect("cleanup scan");

    let items = db.list_library_media_items(library.id).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, kept.id);
    let progress = db
        .get_watch_progress(user.id, kept.id)
        .await
        .unwrap()
        .expect("progress carried over");
    assert_eq!(progress.position_seconds, 1200);
}

/// Non-ASCII case differences (`É`/`é`, `À`/`à`, `Ç`/`ç`) must match the same catalog item.
#[tokio::test]
async fn catalog_index_matches_non_ascii_case_insensitively() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);
    write_fixture(root, "Étranger (2024).mkv", &mkv);

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("French Movies", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");

    scan_library(&db, &library).await.expect("initial scan");
    let items_before = db.list_library_media_items(library.id).await.unwrap();
    assert_eq!(items_before.len(), 1);
    let original_id = items_before[0].id;

    // Add a second version whose filename differs only in non-ASCII casing (`é` vs `É`).
    write_fixture(root, "étranger (2024) 2160p.mkv", &mkv);
    let report = scan_library(&db, &library).await.expect("rescan");
    assert_eq!(report.added, 1);

    let items_after = db.list_library_media_items(library.id).await.unwrap();
    assert_eq!(
        items_after.len(),
        1,
        "expected 1 movie, got {items_after:?}"
    );
    assert_eq!(items_after[0].id, original_id);
    assert_eq!(db.list_library_files(library.id).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_subtitle_file_keeps_its_number_and_id_when_others_come_and_go() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let srt = b"1\n00:00:01,000 --> 00:00:02,000\nHi\n";
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);
    write_fixture(root, "Heat.1995.mkv", &mkv);
    write_fixture(root, "Heat.1995.en.srt", srt);
    write_fixture(root, "Heat.1995.nl.srt", srt);

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Films", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");
    let scan = async || {
        let report = scan_library(&db, &library).await.expect("scan");
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let files = db.list_library_files(library.id).await.unwrap();
        let mut tracks = db.list_media_tracks(files[0].id).await.unwrap();
        tracks.retain(|t| t.external_path.is_some());
        tracks
    };
    let of = |tracks: &[caramel_core::MediaTrack], name: &str| {
        let file_name = format!("Heat.1995.{name}.srt");
        tracks
            .iter()
            .find(|t| {
                let path = t.external_path.as_deref().map(Path::new);
                path.is_some_and(|p| p.ends_with(&file_name))
            })
            .map(|t| (t.stream_index, t.id))
    };
    let before = scan().await;
    assert_eq!(before.len(), 2);

    // A file that sorts between the two: an app playing the film still asks for the Dutch
    // one by the number it was given, and the web player by its id.
    write_fixture(root, "Heat.1995.fr.srt", srt);
    let with_french = scan().await;
    assert_eq!(with_french.len(), 3);
    assert_eq!(of(&with_french, "en"), of(&before, "en"));
    assert_eq!(of(&with_french, "nl"), of(&before, "nl"));

    // Nothing changed: nothing is written again, although the numbers no longer follow the names.
    let version = db.change_counters().await.unwrap();
    scan().await;
    assert_eq!(db.change_counters().await.unwrap(), version);

    // The number of a file that went away is not given to the one that came at the same time.
    fs::remove_file(root.join("Heat.1995.fr.srt")).unwrap();
    write_fixture(root, "Heat.1995.de.srt", srt);
    let with_german = scan().await;
    assert_eq!(with_german.len(), 3);
    assert_eq!(of(&with_german, "nl"), of(&before, "nl"));
    let number = |found: Option<(i32, uuid::Uuid)>| found.map(|(index, _)| index);
    assert_ne!(
        number(of(&with_german, "de")),
        number(of(&with_french, "fr"))
    );
}

#[tokio::test]
async fn subtitle_files_next_to_a_video_become_subtitle_tracks() {
    use caramel_core::TrackKind;

    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);
    let dir = "One Piece Film Gold (2016) [1080p] [YTS.MX]";
    write_fixture(root, &format!("{dir}/One.Piece.Film.Gold.2016.mkv"), &mkv);
    write_fixture(
        root,
        &format!("{dir}/Subs/English Forced.eng.srt"),
        b"1\n00:00:01,000 --> 00:00:02,000\nHi\n",
    );

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("NAS Media", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");
    scan_library(&db, &library).await.expect("initial scan");

    let files = db.list_library_files(library.id).await.unwrap();
    assert_eq!(files.len(), 1);
    let subtitles = |tracks: Vec<caramel_core::MediaTrack>| {
        tracks
            .into_iter()
            .filter(|t| t.kind == TrackKind::Subtitle && t.external_path.is_some())
            .collect::<Vec<_>>()
    };
    let subs = subtitles(db.list_media_tracks(files[0].id).await.unwrap());
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0].codec, "srt");
    assert_eq!(subs[0].language.as_deref(), Some("eng"));
    assert!(subs[0].is_forced);
    assert!(
        subs[0].external_path.as_deref().is_some_and(
            |p| Path::new(p).ends_with(Path::new("Subs").join("English Forced.eng.srt"))
        )
    );

    // A subtitle added later is picked up although the video did not change.
    write_fixture(
        root,
        &format!("{dir}/One.Piece.Film.Gold.2016.fr.srt"),
        b"1\n00:00:01,000 --> 00:00:02,000\nSalut\n",
    );
    let report = scan_library(&db, &library).await.expect("rescan");
    assert_eq!(report.skipped_unchanged, 1);
    let subs = subtitles(db.list_media_tracks(files[0].id).await.unwrap());
    assert_eq!(subs.len(), 2);
    assert_eq!(subs[0].language.as_deref(), Some("eng"));
    assert_eq!(
        subs[1].language.as_deref(),
        Some("fra"),
        "a new file comes after those already numbered"
    );
    // The container's own streams are kept.
    assert!(
        db.list_media_tracks(files[0].id)
            .await
            .unwrap()
            .iter()
            .any(|t| t.kind == TrackKind::Video)
    );

    // Removing the files removes the tracks.
    fs::remove_dir_all(root.join(dir).join("Subs")).unwrap();
    fs::remove_file(root.join(dir).join("One.Piece.Film.Gold.2016.fr.srt")).unwrap();
    scan_library(&db, &library).await.expect("cleanup scan");
    assert!(subtitles(db.list_media_tracks(files[0].id).await.unwrap()).is_empty());
}

#[tokio::test]
async fn progress_counts_every_file_and_count_matches_the_scan() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);
    write_fixture(root, "The Matrix (1999).mkv", &mkv);
    write_fixture(root, "Heat (1995)/Heat (1995).mkv", &mkv);
    write_fixture(root, "deadbeef12345678.mkv", &mkv);
    write_fixture(root, "@eaDir/thumb.mkv", &mkv);
    write_fixture(root, "readme.txt", b"hello");

    assert_eq!(count_video_files(root, 100, None), (3, false));
    assert_eq!(count_video_files(root, 2, None), (2, true));
    let past = std::time::Instant::now();
    assert!(count_video_files(root, 100, Some(past)).1);

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Movies", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");

    let progress = Arc::new(ScanProgress::default());
    let report = scan_library_with_progress(&db, &library, Some(Arc::clone(&progress)))
        .await
        .expect("scan");
    assert_eq!(report.scanned_files, 3);
    assert_eq!(progress.total_files.load(Ordering::Relaxed), 3);
    assert_eq!(progress.processed_files.load(Ordering::Relaxed), 3);
    assert_eq!(progress.unrecognized_files.load(Ordering::Relaxed), 1);
    assert!(progress.current().is_some_and(|name| !name.contains('/')));

    // Second scan: everything unchanged still counts as looked at.
    let again = Arc::new(ScanProgress::default());
    scan_library_with_progress(&db, &library, Some(Arc::clone(&again)))
        .await
        .expect("rescan");
    assert_eq!(again.processed_files.load(Ordering::Relaxed), 3);
}

/// What the scanner should take as a file's arrival date (creation time, else last change).
fn arrival_date(path: &Path) -> chrono::DateTime<chrono::Utc> {
    use chrono::SubsecRound;
    let meta = fs::metadata(path).expect("metadata");
    let at = meta
        .created()
        .or_else(|_| meta.modified())
        .expect("file date");
    chrono::DateTime::<chrono::Utc>::from(at).trunc_subsecs(6)
}

async fn set_added_at(db: &Database, id: uuid::Uuid, at: &str) {
    sqlx::query("UPDATE media_items SET added_at = ?1 WHERE id = ?2")
        .bind(at)
        .bind(id.to_string())
        .execute(db.pool())
        .await
        .expect("set added_at");
}

#[tokio::test]
async fn titles_are_dated_by_their_files_not_by_the_scan() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(3_000_000.0, 1920, 1080, None);
    let movie_rel = "Arrival (2016)/Arrival.2016.mkv";
    let ep1_rel = "Severance/Season 1/Severance.S01E01.mkv";
    let ep2_rel = "Severance/Season 1/Severance.S01E02.mkv";
    for rel in [movie_rel, ep1_rel, ep2_rel] {
        write_fixture(root, rel, &mkv);
    }

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let movies = db
        .create_library(
            "Films",
            LibraryKind::Movies,
            root.join("Arrival (2016)").to_str().unwrap(),
        )
        .await
        .expect("create movies library");
    let shows = db
        .create_library(
            "Séries",
            LibraryKind::Shows,
            root.join("Severance").to_str().unwrap(),
        )
        .await
        .expect("create shows library");
    scan_library(&db, &movies).await.expect("scan movies");
    scan_library(&db, &shows).await.expect("scan shows");

    let item_of = async |rel: &str| {
        let path = root.join(rel);
        let lib = if rel == movie_rel {
            movies.id
        } else {
            shows.id
        };
        let file = db
            .list_library_files(lib)
            .await
            .unwrap()
            .into_iter()
            .find(|f| Path::new(&f.path) == path)
            .expect("file in db");
        db.get_media_item(file.media_item_id)
            .await
            .unwrap()
            .expect("item")
    };

    // A first scan dates each title by its file.
    let movie = item_of(movie_rel).await;
    assert_eq!(movie.added_at, arrival_date(&root.join(movie_rel)));
    let ep1 = item_of(ep1_rel).await;
    let ep2 = item_of(ep2_rel).await;
    assert_eq!(ep1.added_at, arrival_date(&root.join(ep1_rel)));
    assert_eq!(ep2.added_at, arrival_date(&root.join(ep2_rel)));
    let season = db
        .get_media_item(ep1.parent_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    let series = db
        .get_media_item(season.parent_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(series.kind, MediaKind::Series);
    let newest = ep1.added_at.max(ep2.added_at);
    assert_eq!(season.added_at, newest);
    assert_eq!(series.added_at, newest);

    // A library dated by an older Caramel (scan time, later than the files) is fixed by
    // the next scan, although no file changed.
    set_added_at(&db, movie.id, "2099-01-01T00:00:00.000000Z").await;
    set_added_at(&db, ep2.id, "2099-01-01T00:00:00.000000Z").await;
    let report = scan_library(&db, &movies).await.expect("rescan movies");
    assert_eq!(report.skipped_unchanged, 1);
    scan_library(&db, &shows).await.expect("rescan shows");
    assert_eq!(item_of(movie_rel).await.added_at, movie.added_at);
    assert_eq!(item_of(ep2_rel).await.added_at, ep2.added_at);

    // A date only moves back for a movie or an episode; a series follows its newest episode.
    set_added_at(&db, ep1.id, "2000-01-01T00:00:00.000000Z").await;
    set_added_at(&db, series.id, "2000-01-01T00:00:00.000000Z").await;
    scan_library(&db, &shows).await.expect("third scan");
    let ep1_after = item_of(ep1_rel).await;
    assert_eq!(ep1_after.added_at.to_rfc3339(), "2000-01-01T00:00:00+00:00");
    let series_after = db.get_media_item(series.id).await.unwrap().unwrap();
    assert_eq!(series_after.added_at, ep2.added_at);

    // An unchanged library writes nothing, so the catalog caches stay valid.
    let before = db.change_counters().await.unwrap();
    scan_library(&db, &shows).await.expect("idle scan");
    assert_eq!(db.change_counters().await.unwrap(), before);
}

async fn watch(db: &Database, user: uuid::Uuid, item: uuid::Uuid, position: i64, completed: bool) {
    db.upsert_watch_progress(&caramel_core::WatchProgress {
        user_id: user,
        media_item_id: item,
        position_seconds: position,
        duration_seconds: 7200,
        completed,
        last_watched_at: chrono::Utc::now(),
    })
    .await
    .unwrap();
}

fn rename(root: &Path, from: &str, to: &str) {
    let to = root.join(to);
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::rename(root.join(from), to).unwrap();
}

/// CAR-129: a file renamed so that it reads as another title keeps its progress and
/// collections on the new title.
#[tokio::test]
async fn renamed_file_keeps_progress_and_collections() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let mkv = build_synthetic_mkv(7_200_000.0, 1920, 1080, None);
    write_fixture(root, "Downloads/Dune.2021.1080p.mkv", &mkv);

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Films", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .unwrap();
    scan_library(&db, &library).await.unwrap();
    let old = db.list_library_media_items(library.id).await.unwrap()[0].clone();

    let user = db
        .create_user("sam", "Sam", "password123", caramel_core::UserRole::Member)
        .await
        .unwrap();
    watch(&db, user.id, old.id, 3600, true).await;
    let collection = db.upsert_collection("Sci-Fi", None, None).await.unwrap();
    db.add_item_to_collection(collection.id, old.id, 3)
        .await
        .unwrap();

    rename(
        root,
        "Downloads/Dune.2021.1080p.mkv",
        "Movies/Dune Part One (2021)/Dune Part One (2021).mkv",
    );
    let report = scan_library(&db, &library).await.unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);

    let items = db.list_library_media_items(library.id).await.unwrap();
    assert_eq!(items.len(), 1, "the old title is pruned");
    let new = &items[0];
    assert_ne!(new.id, old.id, "the new name reads as another title");
    let progress = db
        .get_watch_progress(user.id, new.id)
        .await
        .unwrap()
        .expect("progress kept");
    assert!(progress.completed);
    assert_eq!(progress.position_seconds, 3600);
    assert_eq!(
        db.list_collection_items(collection.id).await.unwrap(),
        vec![new.id]
    );

    // The note is used up: a later scan has nothing left to give back.
    assert_eq!(db.restore_moved_history(library.id).await.unwrap(), 0);
}

/// CAR-129: a file moved from one library to another keeps its progress, whichever
/// library is scanned first.
#[tokio::test]
async fn file_moved_between_libraries_keeps_progress_in_either_scan_order() {
    for downloads_first in [true, false] {
        let downloads = TempDir::new().unwrap();
        let movies = TempDir::new().unwrap();
        let mkv = build_synthetic_mkv(5_400_000.0, 1920, 1080, None);
        write_fixture(downloads.path(), "Arrival.2016.mkv", &mkv);

        let db = Database::connect_in_memory().await.unwrap();
        let lib_downloads = db
            .create_library(
                "Torrents",
                LibraryKind::Movies,
                downloads.path().to_str().unwrap(),
            )
            .await
            .unwrap();
        let lib_movies = db
            .create_library(
                "Films",
                LibraryKind::Movies,
                movies.path().to_str().unwrap(),
            )
            .await
            .unwrap();
        scan_library(&db, &lib_downloads).await.unwrap();
        scan_library(&db, &lib_movies).await.unwrap();
        let old = db.list_library_media_items(lib_downloads.id).await.unwrap()[0].clone();
        let user = db
            .create_user("sam", "Sam", "password123", caramel_core::UserRole::Member)
            .await
            .unwrap();
        watch(&db, user.id, old.id, 1234, false).await;

        fs::copy(
            downloads.path().join("Arrival.2016.mkv"),
            movies.path().join("Arrival (2016).mkv"),
        )
        .unwrap();
        fs::remove_file(downloads.path().join("Arrival.2016.mkv")).unwrap();
        // A downloads folder keeps something besides its films. Emptied entirely it would
        // read as an unmounted share, which deletes nothing (CAR-199).
        write_fixture(downloads.path(), "Arrival.2016.nfo", b"torrent notes");

        let order = if downloads_first {
            [&lib_downloads, &lib_movies]
        } else {
            [&lib_movies, &lib_downloads]
        };
        for library in order {
            let report = scan_library(&db, library).await.unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
        }

        assert!(
            db.list_library_media_items(lib_downloads.id)
                .await
                .unwrap()
                .is_empty()
        );
        let new = db.list_library_media_items(lib_movies.id).await.unwrap()[0].clone();
        let progress = db
            .get_watch_progress(user.id, new.id)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("progress kept (downloads first: {downloads_first})"));
        assert_eq!(progress.position_seconds, 1234);
    }
}

/// CAR-129: a deleted file whose title had no history leaves nothing behind, and a
/// different file (other size) never receives someone else's progress.
#[tokio::test]
async fn deleted_file_does_not_give_its_progress_to_another_file() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    write_fixture(
        root,
        "Heat.1995.mkv",
        &build_synthetic_mkv(6_000_000.0, 1920, 1080, None),
    );
    let db = Database::connect_in_memory().await.unwrap();
    let library = db
        .create_library("Films", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .unwrap();
    scan_library(&db, &library).await.unwrap();
    let old = db.list_library_media_items(library.id).await.unwrap()[0].clone();
    let user = db
        .create_user("sam", "Sam", "password123", caramel_core::UserRole::Member)
        .await
        .unwrap();
    watch(&db, user.id, old.id, 999, true).await;

    fs::remove_file(root.join("Heat.1995.mkv")).unwrap();
    let mut other = build_synthetic_mkv(6_000_000.0, 1920, 1080, None);
    other.extend_from_slice(&[0u8; 7]);
    write_fixture(root, "Ronin.1998.mkv", &other);
    scan_library(&db, &library).await.unwrap();

    let new = db.list_library_media_items(library.id).await.unwrap()[0].clone();
    assert_eq!(new.title, "Ronin");
    assert!(
        db.get_watch_progress(user.id, new.id)
            .await
            .unwrap()
            .is_none()
    );
}

/// CAR-129: two versions of a title vanish in one scan, one of them moved: the history
/// follows the moved one, whichever was deleted last. Deleting only one version of a
/// title that keeps the other leaves no note behind.
#[tokio::test]
async fn history_follows_whichever_version_moved() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let hd = build_synthetic_mkv(6_000_000.0, 1920, 1080, None);
    let mut uhd = build_synthetic_mkv(6_000_000.0, 3840, 2160, None);
    uhd.extend_from_slice(&[0u8; 11]);
    let mut extra = build_synthetic_mkv(6_000_000.0, 1280, 720, None);
    extra.extend_from_slice(&[0u8; 23]);
    write_fixture(root, "Old/Heat (1995)/Heat (1995) - 1080p.mkv", &hd);
    write_fixture(root, "Old/Heat (1995)/Heat (1995) - 2160p.mkv", &uhd);
    write_fixture(root, "Old/Heat (1995)/Heat (1995) - 720p.mkv", &extra);
    let db = Database::connect_in_memory().await.unwrap();
    let library = db
        .create_library("Films", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .unwrap();
    scan_library(&db, &library).await.unwrap();
    let items = db.list_library_media_items(library.id).await.unwrap();
    assert_eq!(items.len(), 1, "three versions of one title");
    let old = items[0].clone();
    let user = db
        .create_user("sam", "Sam", "password123", caramel_core::UserRole::Member)
        .await
        .unwrap();
    watch(&db, user.id, old.id, 777, true).await;

    // One version deleted, the title stays: its note is forgotten at the end of the scan.
    fs::remove_file(root.join("Old/Heat (1995)/Heat (1995) - 720p.mkv")).unwrap();
    scan_library(&db, &library).await.unwrap();
    let notes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM vanished_files")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(notes, 0);

    // The 1080p is deleted, the 4K moves to a name read as another title.
    fs::remove_file(root.join("Old/Heat (1995)/Heat (1995) - 1080p.mkv")).unwrap();
    rename(
        root,
        "Old/Heat (1995)/Heat (1995) - 2160p.mkv",
        "Films/Chaleur (1995)/Chaleur (1995).mkv",
    );
    scan_library(&db, &library).await.unwrap();
    let items = db.list_library_media_items(library.id).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_ne!(items[0].id, old.id);
    let progress = db
        .get_watch_progress(user.id, items[0].id)
        .await
        .unwrap()
        .expect("history follows the moved 4K");
    assert!(progress.completed);
}

/// CAR-129 (audit of 9/12): two unrelated files of the very same size, container and kind
/// but another duration are not the same file: no progress is passed on.
#[tokio::test]
async fn same_size_but_other_duration_is_another_file() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let mut heat = build_synthetic_mkv(6_000_000.0, 1920, 1080, None);
    let mut ronin = build_synthetic_mkv(5_000_000.0, 1920, 1080, None);
    let len = heat.len().max(ronin.len());
    heat.resize(len, 0);
    ronin.resize(len, 0);
    write_fixture(root, "Heat.1995.mkv", &heat);
    let db = Database::connect_in_memory().await.unwrap();
    let library = db
        .create_library("Films", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .unwrap();
    scan_library(&db, &library).await.unwrap();
    let old = db.list_library_media_items(library.id).await.unwrap()[0].clone();
    let user = db
        .create_user("sam", "Sam", "password123", caramel_core::UserRole::Member)
        .await
        .unwrap();
    watch(&db, user.id, old.id, 999, true).await;

    fs::remove_file(root.join("Heat.1995.mkv")).unwrap();
    write_fixture(root, "Ronin.1998.mkv", &ronin);
    scan_library(&db, &library).await.unwrap();

    let new = db.list_library_media_items(library.id).await.unwrap()[0].clone();
    assert_eq!(new.title, "Ronin");
    let files = db.list_media_files_for_item(new.id).await.unwrap();
    assert_eq!(files[0].size_bytes as usize, len, "same size on purpose");
    assert!(
        db.get_watch_progress(user.id, new.id)
            .await
            .unwrap()
            .is_none()
    );
}

// -----------------------------------------------------------------------------
// CAR-199: a disk or share going away must never delete titles nor their history
// -----------------------------------------------------------------------------

async fn films_library(root: &Path, count: usize) -> (Database, caramel_core::Library) {
    let mkv = build_synthetic_mkv(7_200_000.0, 1920, 1080, None);
    for i in 0..count {
        write_fixture(root, &format!("Film {i} ({})/Film {i}.mkv", 2000 + i), &mkv);
    }
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Torrent NAS", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .unwrap();
    let first = scan_library(&db, &library).await.unwrap();
    assert_eq!(first.added, count, "{first:?}");
    (db, library)
}

/// The 9/12 case: the share was being ejected, the folder was still there but listed no
/// file. The scan used to delete the 29 titles and what was watched.
#[tokio::test]
async fn a_folder_emptied_by_an_unmount_keeps_every_title_and_history() {
    let tmp = TempDir::new().expect("tempdir");
    let share = tmp.path().join("Torrents");
    fs::create_dir_all(&share).unwrap();
    let (db, library) = films_library(&share, 29).await;
    let item = db.list_library_media_items(library.id).await.unwrap()[0].clone();
    let user = db
        .create_user("sam", "Sam", "password123", caramel_core::UserRole::Member)
        .await
        .unwrap();
    watch(&db, user.id, item.id, 7200, true).await;

    // Unmounted: the mount point is left behind, empty.
    let parked = tmp.path().join("parked");
    fs::rename(&share, &parked).unwrap();
    fs::create_dir_all(&share).unwrap();
    let err = scan_library(&db, &library).await.expect_err("offline");
    assert!(err.to_string().contains("offline"), "{err}");
    assert_eq!(db.list_library_files(library.id).await.unwrap().len(), 29);
    assert_eq!(
        db.list_library_media_items(library.id).await.unwrap().len(),
        29
    );

    // Gone altogether (macOS removes /Volumes/X once the eject ends).
    fs::remove_dir(&share).unwrap();
    scan_library(&db, &library).await.expect_err("missing");
    assert_eq!(db.list_library_files(library.id).await.unwrap().len(), 29);

    // Mounted again: same titles, same history, nothing re-added.
    fs::rename(&parked, &share).unwrap();
    let back = scan_library(&db, &library).await.unwrap();
    assert_eq!((back.added, back.removed), (0, 0), "{back:?}");
    assert_eq!(back.skipped_unchanged, 29);
    let progress = db
        .get_watch_progress(user.id, item.id)
        .await
        .unwrap()
        .expect("watched kept");
    assert!(progress.completed);
}

/// Most of a library gone at once is held back; a second scan finding the same files
/// missing confirms it was a real deletion.
#[tokio::test]
async fn most_of_a_library_vanishing_at_once_waits_for_a_second_scan() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let (db, library) = films_library(root, 10).await;
    for i in 0..6 {
        fs::remove_dir_all(root.join(format!("Film {i} ({})", 2000 + i))).unwrap();
    }

    let held = scan_library(&db, &library).await.unwrap();
    assert_eq!((held.removed, held.kept_missing), (0, 6), "{held:?}");
    assert_eq!(held.errors.len(), 1, "{held:?}");
    assert_eq!(
        db.list_library_media_items(library.id).await.unwrap().len(),
        10
    );

    let confirmed = scan_library(&db, &library).await.unwrap();
    assert_eq!(
        (confirmed.removed, confirmed.kept_missing),
        (6, 0),
        "{confirmed:?}"
    );
    assert_eq!(
        db.list_library_media_items(library.id).await.unwrap().len(),
        4
    );
}

/// Files that come back between the two scans are never deleted.
#[tokio::test]
async fn a_held_back_vanish_is_forgotten_when_the_files_come_back() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let (db, library) = films_library(root, 8).await;
    let parked = TempDir::new().expect("tempdir");
    for i in 0..5 {
        let name = format!("Film {i} ({})", 2000 + i);
        fs::rename(root.join(&name), parked.path().join(&name)).unwrap();
    }
    let held = scan_library(&db, &library).await.unwrap();
    assert_eq!((held.removed, held.kept_missing), (0, 5), "{held:?}");

    for i in 0..5 {
        let name = format!("Film {i} ({})", 2000 + i);
        fs::rename(parked.path().join(&name), root.join(&name)).unwrap();
    }
    let back = scan_library(&db, &library).await.unwrap();
    assert_eq!(
        (back.removed, back.kept_missing, back.added),
        (0, 0, 0),
        "{back:?}"
    );
    assert_eq!(
        db.list_library_media_items(library.id).await.unwrap().len(),
        8
    );
}

/// A few films deleted by hand go at once, as before.
#[tokio::test]
async fn a_few_deleted_films_are_removed_at_once() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let (db, library) = films_library(root, 10).await;
    for i in 0..3 {
        fs::remove_dir_all(root.join(format!("Film {i} ({})", 2000 + i))).unwrap();
    }
    let report = scan_library(&db, &library).await.unwrap();
    assert_eq!((report.removed, report.kept_missing), (3, 0), "{report:?}");
    assert_eq!(
        db.list_library_media_items(library.id).await.unwrap().len(),
        7
    );
}

/// A sub-folder that cannot be read (permissions, a share dropping mid-walk) keeps its
/// files: missing from the walk is not proof they are gone.
#[cfg(unix)]
#[tokio::test]
async fn files_of_an_unreadable_folder_are_kept() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();
    let (db, library) = films_library(root, 4).await;
    let locked = root.join("Film 0 (2000)");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&locked).is_ok() {
        // Running as root: permissions do not stop it, nothing to test here.
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let report = scan_library(&db, &library).await.unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!((report.removed, report.kept_missing), (0, 1), "{report:?}");
    assert_eq!(
        db.list_library_media_items(library.id).await.unwrap().len(),
        4
    );
}

/// One 188-byte transport packet: header, then `payload` padded with stuffing bytes.
fn ts_packet(pid: u16, unit_start: bool, payload: &[u8]) -> Vec<u8> {
    let mut packet = vec![
        0x47,
        (if unit_start { 0x40 } else { 0 }) | ((pid >> 8) as u8 & 0x1F),
        pid as u8,
        0x10,
    ];
    packet.extend_from_slice(payload);
    packet.resize(188, 0xFF);
    packet
}

/// An audio PES with a PTS (90 kHz) and one stereo AAC ADTS frame header.
fn aac_pes(pts: u64) -> Vec<u8> {
    let mut pes = vec![0, 0, 1, 0xC0, 0, 0, 0x80, 0x80, 5];
    pes.extend_from_slice(&[
        0x21 | ((pts >> 29) as u8 & 0x0E),
        (pts >> 22) as u8,
        ((pts >> 14) as u8 & 0xFE) | 1,
        (pts >> 7) as u8,
        ((pts << 1) as u8 & 0xFE) | 1,
    ]);
    // ADTS: MPEG-4, AAC LC, 48 kHz, channel configuration 2.
    pes.extend_from_slice(&[0xFF, 0xF1, 0x4C, 0x80, 0x20, 0x1F, 0xFC]);
    pes
}

#[tokio::test]
async fn a_transport_stream_film_is_added_with_its_tracks() {
    let tmp = TempDir::new().expect("tempdir");
    let root = tmp.path();

    // PAT: program 1 → PMT on PID 0x100. PMT: AAC (type 0x0F) on PID 0x101, French.
    let pat = [
        0, 0x00, 0xB0, 13, 0, 1, 0xC1, 0, 0, 0, 1, 0xE1, 0x00, 0, 0, 0, 0,
    ];
    let pmt = [
        0, 0x02, 0xB0, 24, 0, 1, 0xC1, 0, 0, 0xE1, 0x01, 0xF0, 0, 0x0F, 0xE1, 0x01, 0xF0, 6, 0x0A,
        4, b'f', b'r', b'a', 0, 0, 0, 0, 0,
    ];
    let mut ts = Vec::new();
    ts.extend(ts_packet(0, true, &pat));
    ts.extend(ts_packet(0x100, true, &pmt));
    for second in 0..=60 {
        ts.extend(ts_packet(0x101, true, &aac_pes(second * 90_000)));
    }
    write_fixture(root, "Le Samouraï (1967).ts", &ts);

    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Films", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .expect("create library");
    let report = scan_library(&db, &library).await.expect("scan");
    assert!(report.errors.is_empty(), "errors: {:?}", report.errors);
    assert_eq!(report.added, 1);

    let files = db.list_library_files(library.id).await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].container, "ts");
    let tracks = db.list_media_tracks(files[0].id).await.unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].kind, TrackKind::Audio);
    assert_eq!(tracks[0].codec, "aac");
    assert_eq!(tracks[0].language.as_deref(), Some("fra"));
    assert_eq!(tracks[0].channels, Some(2));
    let duration = files[0]
        .duration_seconds
        .expect("duration from the timestamps");
    assert!((duration - 60.0).abs() < 0.01, "{duration}");
}
