use chrono::{Duration, Utc};
use tempfile::tempdir;
use uuid::Uuid;

use caramel_core::{
    CaramelError, CreditRole, HdrFormat, LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack,
    PersonCredit, TrackKind, UserPreferences, UserPreferencesPatch, UserRole, WatchProgress,
};
use caramel_db::{Database, hash_password, verify_password};

fn sample_movie(library_id: Uuid, title: &str, year: i32, overview: &str) -> MediaItem {
    let now = Utc::now();
    MediaItem {
        id: Uuid::new_v4(),
        library_id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: title.to_owned(),
        sort_title: title.to_lowercase(),
        original_title: None,
        year: Some(year),
        season_number: None,
        episode_number: None,
        overview: Some(overview.to_owned()),
        tagline: None,
        runtime_seconds: Some(7200),
        rating: Some(8.4),
        rating_votes: None,
        tmdb_id: None,
        imdb_id: None,
        poster_path: None,
        backdrop_path: None,
        logo_path: None,
        release_date: None,
        added_at: now,
        updated_at: now,
    }
}

/// CAR-358: a small page cache and few connections, so the server stays small at rest.
#[tokio::test]
async fn file_database_keeps_its_caches_small() {
    let dir = tempdir().expect("create temp dir");
    let url = format!("sqlite://{}", dir.path().join("caramel.db").display());
    let db = Database::connect(&url).await.expect("connect file db");

    let cache_size: i64 = sqlx::query_scalar("PRAGMA cache_size;")
        .fetch_one(db.pool())
        .await
        .expect("query cache_size");
    assert_eq!(cache_size, -512, "512 KiB per connection");
    assert_eq!(db.pool().options().get_max_connections(), 4);
}

#[tokio::test]
async fn file_database_enables_wal_mode_and_foreign_keys() {
    let dir = tempdir().expect("create temp dir");
    let db_path = dir.path().join("caramel.db");
    let url = format!("sqlite://{}", db_path.display());

    let db = Database::connect(&url).await.expect("connect file db");

    let journal_mode: String = sqlx::query_scalar("PRAGMA journal_mode;")
        .fetch_one(db.pool())
        .await
        .expect("query journal_mode");
    assert_eq!(journal_mode.to_lowercase(), "wal");

    let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys;")
        .fetch_one(db.pool())
        .await
        .expect("query foreign_keys");
    assert_eq!(foreign_keys, 1);

    // Reconnecting to an already-migrated DB must succeed idempotently.
    let db2 = Database::connect(&url).await.expect("reconnect file db");
    assert!(!db2.has_any_user().await.expect("has_any_user"));
}

#[tokio::test]
async fn libraries_crud_and_conflict() {
    let db = Database::connect_in_memory().await.expect("in-memory db");

    let movies = db
        .create_library("Movies", LibraryKind::Movies, "/media/movies")
        .await
        .expect("create movies library");
    let shows = db
        .create_library("Anime & Series", LibraryKind::Shows, "/media/shows")
        .await
        .expect("create shows library");

    // Duplicate root_path triggers Conflict
    let dup = db
        .create_library("Movies Dup", LibraryKind::Movies, "/media/movies")
        .await
        .expect_err("duplicate root_path should fail");
    assert!(matches!(dup, CaramelError::Conflict(_)));

    let all = db.list_libraries().await.expect("list libraries");
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, shows.id); // Alphabetical: "Anime & Series" before "Movies"
    assert_eq!(all[1].id, movies.id);

    let fetched = db
        .get_library(movies.id)
        .await
        .expect("get library")
        .expect("library should exist");
    assert_eq!(fetched.name, "Movies");
    assert_eq!(fetched.kind, LibraryKind::Movies);

    assert!(db.delete_library(movies.id).await.expect("delete library"));
    assert!(
        !db.delete_library(movies.id)
            .await
            .expect("delete missing library")
    );
    assert!(
        db.get_library(movies.id)
            .await
            .expect("get deleted")
            .is_none()
    );
}

#[tokio::test]
async fn media_items_files_tracks_and_credits_director_first() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/movies")
        .await
        .expect("create library");

    let mut dune = sample_movie(
        lib.id,
        "Dune: Part Two",
        2024,
        "Paul Atreides unites with the Fremen on Arrakis.",
    );
    dune.added_at = Utc::now() - Duration::minutes(10);
    db.upsert_media_item(&dune).await.expect("insert dune");

    let mut blade = sample_movie(
        lib.id,
        "Blade Runner 2049",
        2017,
        "A young blade runner unearths a long-buried secret.",
    );
    blade.added_at = Utc::now();
    db.upsert_media_item(&blade).await.expect("insert blade");

    // Upsert update
    dune.tagline = Some("Long live the fighters.".to_owned());
    dune.release_date = Some("2024-02-27".to_owned());
    dune.updated_at = Utc::now();
    db.upsert_media_item(&dune).await.expect("update dune");

    let fetched = db
        .get_media_item(dune.id)
        .await
        .expect("get dune")
        .expect("dune exists");
    assert_eq!(fetched.tagline.as_deref(), Some("Long live the fighters."));
    assert_eq!(fetched.release_date.as_deref(), Some("2024-02-27"));

    // Recent ordering (blade added later -> first)
    let recent = db.list_recent_media(10).await.expect("list recent");
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].id, blade.id);
    assert_eq!(recent[1].id, dune.id);

    // Media file & tracks
    let now = Utc::now();
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: dune.id,
        path: "/media/movies/Dune.Part.Two.2024.2160p.DV.mkv".to_owned(),
        size_bytes: 42_000_000_000,
        container: "matroska".to_owned(),
        duration_seconds: Some(9960.5),
        bitrate_bps: Some(33_700_000),
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.expect("upsert file");

    let tracks = vec![
        MediaTrack {
            id: Uuid::new_v4(),
            media_file_id: file.id,
            stream_index: 0,
            kind: TrackKind::Video,
            codec: "hevc".to_owned(),
            language: Some("und".to_owned()),
            title: Some("4K Dolby Vision".to_owned()),
            is_default: true,
            is_forced: false,
            width: Some(3840),
            height: Some(2160),
            hdr_format: Some(HdrFormat::DolbyVision),
            dv_profile: Some(7),
            channels: None,
            bitrate_bps: Some(28_000_000),
            atmos: false,
            external_path: None,
        },
        MediaTrack {
            id: Uuid::new_v4(),
            media_file_id: file.id,
            stream_index: 1,
            kind: TrackKind::Audio,
            codec: "truehd".to_owned(),
            language: Some("eng".to_owned()),
            title: Some("TrueHD Atmos 7.1".to_owned()),
            is_default: true,
            is_forced: false,
            width: None,
            height: None,
            hdr_format: None,
            dv_profile: None,
            channels: Some(8),
            bitrate_bps: Some(5_000_000),
            atmos: true,
            external_path: None,
        },
    ];
    db.replace_media_tracks(file.id, &tracks)
        .await
        .expect("replace tracks");

    let listed_tracks = db.list_media_tracks(file.id).await.expect("list tracks");
    assert_eq!(listed_tracks.len(), 2);
    assert_eq!(listed_tracks[0].hdr_format, Some(HdrFormat::DolbyVision));
    assert_eq!(listed_tracks[0].dv_profile, Some(7));
    assert_eq!(listed_tracks[1].channels, Some(8));
    assert!(!listed_tracks[0].atmos);
    assert!(
        listed_tracks[1].atmos,
        "Dolby Atmos flag survives the round trip"
    );

    // Credits: insert actors with lower display_order than director/creator to verify role priority
    let credits = vec![
        PersonCredit {
            id: Uuid::new_v4(),
            media_item_id: dune.id,
            person_name: "Timothée Chalamet".to_owned(),
            role: CreditRole::Actor,
            character_name: Some("Paul Atreides".to_owned()),
            profile_path: None,
            display_order: 0,
        },
        PersonCredit {
            id: Uuid::new_v4(),
            media_item_id: dune.id,
            person_name: "Zendaya".to_owned(),
            role: CreditRole::Actor,
            character_name: Some("Chani".to_owned()),
            profile_path: Some("/zendaya123.jpg".to_owned()),
            display_order: 1,
        },
        PersonCredit {
            id: Uuid::new_v4(),
            media_item_id: dune.id,
            person_name: "Frank Herbert".to_owned(),
            role: CreditRole::Creator,
            character_name: None,
            profile_path: Some("https://image.tmdb.org/t/p/original/herbert456.png".to_owned()),
            display_order: 5,
        },
        PersonCredit {
            id: Uuid::new_v4(),
            media_item_id: dune.id,
            person_name: "Denis Villeneuve".to_owned(),
            role: CreditRole::Director,
            character_name: None,
            profile_path: None,
            display_order: 10,
        },
    ];
    db.replace_media_credits(dune.id, &credits)
        .await
        .expect("replace credits");

    let ordered = db.list_media_credits(dune.id).await.expect("list credits");
    assert_eq!(ordered.len(), 4);
    assert_eq!(ordered[0].role, CreditRole::Director);
    assert_eq!(ordered[0].person_name, "Denis Villeneuve");
    assert_eq!(ordered[1].role, CreditRole::Creator);
    assert_eq!(ordered[1].person_name, "Frank Herbert");
    assert_eq!(ordered[2].role, CreditRole::Actor);
    assert_eq!(ordered[2].person_name, "Timothée Chalamet");
    assert_eq!(ordered[3].role, CreditRole::Actor);
    assert_eq!(ordered[3].person_name, "Zendaya");

    // Person photo lookup: bare TMDB path and full CDN URL both match; unknown files don't.
    assert!(
        db.credit_profile_file_exists("zendaya123.jpg")
            .await
            .unwrap()
    );
    assert!(
        db.credit_profile_file_exists("herbert456.png")
            .await
            .unwrap()
    );
    assert!(
        !db.credit_profile_file_exists("someone789.jpg")
            .await
            .unwrap()
    );
    assert!(
        !db.credit_profile_file_exists("zendaya123.png")
            .await
            .unwrap()
    );
}

fn playback_file(item: &MediaItem, path: &str) -> MediaFile {
    let now = Utc::now();
    MediaFile {
        id: Uuid::new_v4(),
        media_item_id: item.id,
        path: path.to_owned(),
        size_bytes: 1_000,
        container: "mkv".to_owned(),
        duration_seconds: Some(60.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    }
}

fn playback_track(file: &MediaFile, kind: TrackKind, dv_profile: Option<i32>) -> MediaTrack {
    MediaTrack {
        id: Uuid::new_v4(),
        media_file_id: file.id,
        stream_index: if kind == TrackKind::Video { 0 } else { 1 },
        kind,
        codec: if kind == TrackKind::Video {
            "hevc"
        } else {
            "truehd"
        }
        .to_owned(),
        language: None,
        title: None,
        is_default: true,
        is_forced: false,
        width: None,
        height: None,
        hdr_format: dv_profile.map(|_| HdrFormat::DolbyVision),
        dv_profile,
        channels: None,
        bitrate_bps: None,
        atmos: false,
        external_path: None,
    }
}

/// `CAR-309`: one query gives Direct Play the file, its title's name, its library and the
/// Dolby Vision Profile 7 flag, which only a video track sets.
#[tokio::test]
async fn playback_target_reads_file_title_library_and_dv_profile_7() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/movies")
        .await
        .expect("create library");
    let movie = sample_movie(lib.id, "Hail Mary", 2026, "");
    db.upsert_media_item(&movie).await.expect("movie");

    let p7 = playback_file(&movie, "/media/movies/p7.mkv");
    let p8 = playback_file(&movie, "/media/movies/p8.mkv");
    let odd = playback_file(&movie, "/media/movies/odd.mkv");
    for (file, track) in [
        (&p7, playback_track(&p7, TrackKind::Video, Some(7))),
        (&p8, playback_track(&p8, TrackKind::Video, Some(8))),
        // A Profile 7 number on a sound track (bad probe data) does not count.
        (&odd, playback_track(&odd, TrackKind::Audio, Some(7))),
    ] {
        db.upsert_media_file(file).await.expect("file");
        db.replace_media_tracks(file.id, &[track])
            .await
            .expect("tracks");
    }

    let target = db
        .get_playback_target(p7.id)
        .await
        .expect("query")
        .expect("p7 target");
    // Same row as the plain file lookup (timestamps come back at the stored precision).
    let stored = db.get_media_file(p7.id).await.expect("query").expect("p7");
    assert_eq!(target.file, stored);
    assert_eq!(target.item_title, "Hail Mary");
    assert_eq!(target.library_id, lib.id);
    assert_eq!(target.library_root_path, "/media/movies");
    assert!(target.has_dv_profile_7);

    for file in [&p8, &odd] {
        let target = db
            .get_playback_target(file.id)
            .await
            .expect("query")
            .expect("target");
        assert!(!target.has_dv_profile_7, "{}", file.path);
    }

    // A title id, or an unknown id, is not a file.
    assert!(
        db.get_playback_target(movie.id)
            .await
            .expect("query")
            .is_none()
    );
    assert!(
        db.get_playback_target(Uuid::new_v4())
            .await
            .expect("query")
            .is_none()
    );
}

#[tokio::test]
async fn fts5_search_indexes_inserts_and_updates() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Cinema", LibraryKind::Movies, "/media/cinema")
        .await
        .expect("create library");

    let mut spirited = sample_movie(
        lib.id,
        "Spirited Away",
        2001,
        "A young girl enters a world of spirits.",
    );
    spirited.original_title = Some("Sen to Chihiro no Kamikakushi".to_owned());
    db.upsert_media_item(&spirited)
        .await
        .expect("insert spirited");

    let arrival = sample_movie(
        lib.id,
        "Arrival",
        2016,
        "A linguist works with the military to communicate with alien spacecraft.",
    );
    db.upsert_media_item(&arrival)
        .await
        .expect("insert arrival");

    // Prefix search on title
    let res = db
        .search_media_fts("spirit", 10)
        .await
        .expect("fts search spirit");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, spirited.id);

    // Search on original_title
    let res = db
        .search_media_fts("Chihiro", 10)
        .await
        .expect("fts search chihiro");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, spirited.id);

    // Search on overview
    let res = db
        .search_media_fts("linguist spacecraft", 10)
        .await
        .expect("fts search overview");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, arrival.id);

    // Update triggers FTS re-indexing
    spirited.tagline = Some("The tunnel led Chihiro to a mysterious town.".to_owned());
    db.upsert_media_item(&spirited)
        .await
        .expect("update spirited");
    let res = db
        .search_media_fts("mysterious tunnel", 10)
        .await
        .expect("fts search updated tagline");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, spirited.id);

    // Punctuation-only / empty queries return empty safely without SQL error
    assert!(
        db.search_media_fts("   \"\"*** - ' ", 10)
            .await
            .expect("empty fts")
            .is_empty()
    );
}

#[tokio::test]
async fn fts5_handles_hyphens_apostrophes_and_survives_vacuum() {
    let dir = tempdir().expect("create temp dir");
    let db_path = dir.path().join("fts_vacuum.db");
    let url = format!("sqlite://{}", db_path.display());
    let db = Database::connect(&url).await.expect("connect file db");

    let lib = db
        .create_library("Cinema", LibraryKind::Movies, "/media/cinema")
        .await
        .expect("create library");

    // Insert a throwaway item first so deleting it before VACUUM forces rowid renumbering
    let throwaway = sample_movie(lib.id, "Temporary Film", 2000, "Will be deleted.");
    let dune = sample_movie(lib.id, "Dune: Part Two", 2024, "Desert epic.");
    let lhomme = sample_movie(lib.id, "L'Homme de Rio", 1964, "Aventure à Rio.");

    for m in [&throwaway, &dune, &lhomme] {
        db.upsert_media_item(m).await.expect("insert movie");
    }

    // Spaced hyphen query must not cause FTS5 syntax error and must match
    let res = db
        .search_media_fts("Dune - Part Two", 10)
        .await
        .expect("fts hyphen query");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, dune.id);

    // Apostrophe query must split cleanly and match
    let res = db
        .search_media_fts("L'Homme", 10)
        .await
        .expect("fts apostrophe query");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, lhomme.id);

    // Delete first row and run VACUUM to trigger implicit rowid renumbering
    sqlx::query("DELETE FROM media_items WHERE id = ?1")
        .bind(throwaway.id.to_string())
        .execute(db.pool())
        .await
        .expect("delete throwaway");
    sqlx::query("VACUUM;")
        .execute(db.pool())
        .await
        .expect("vacuum db");

    // FTS5 search must still return the exact surviving items after VACUUM
    let res = db
        .search_media_fts("Dune - Part Two", 10)
        .await
        .expect("fts after vacuum");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, dune.id);

    let res = db
        .search_media_fts("L'Homme", 10)
        .await
        .expect("fts lhomme after vacuum");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, lhomme.id);

    let deleted = db
        .search_media_fts("Temporary", 10)
        .await
        .expect("fts deleted after vacuum");
    assert!(deleted.is_empty());
}

#[tokio::test]
async fn fts5_indexed_triggers_stay_consistent_after_vacuum_and_skip_non_text_updates() {
    let dir = tempdir().expect("create temp dir");
    let db_path = dir.path().join("fts_vacuum_mutations.db");
    let url = format!("sqlite://{}", db_path.display());
    let db = Database::connect(&url).await.expect("connect file db");

    let lib = db
        .create_library("Cinema", LibraryKind::Movies, "/media/cinema")
        .await
        .expect("create library");

    let throwaway = sample_movie(lib.id, "Throwaway Film", 1999, "Deleted before vacuum.");
    let mut dune = sample_movie(lib.id, "Dune: Part Two", 2024, "Desert epic on Arrakis.");
    let blade = sample_movie(lib.id, "Blade Runner 2049", 2017, "Replicant mystery.");

    for m in [&throwaway, &dune, &blade] {
        db.upsert_media_item(m).await.expect("insert movie");
    }

    // Delete first row and run VACUUM to exercise FTS5 rowid stability across VACUUM.
    sqlx::query("DELETE FROM media_items WHERE id = ?1")
        .bind(throwaway.id.to_string())
        .execute(db.pool())
        .await
        .expect("delete throwaway");
    sqlx::query("VACUUM;")
        .execute(db.pool())
        .await
        .expect("vacuum db");

    // Record Dune's mapped FTS rowid right after VACUUM.
    let dune_rowid_before: i64 =
        sqlx::query_scalar("SELECT fts_rowid FROM media_items_fts_map WHERE media_item_id = ?1")
            .bind(dune.id.to_string())
            .fetch_one(db.pool())
            .await
            .expect("query fts_rowid before non-text update");

    // Non-text column update must NOT fire media_items_fts_au (fts_rowid stays unchanged).
    sqlx::query("UPDATE media_items SET rating = 9.5, poster_path = 'poster.webp' WHERE id = ?1")
        .bind(dune.id.to_string())
        .execute(db.pool())
        .await
        .expect("update non-text columns");

    let dune_rowid_after_nontext: i64 =
        sqlx::query_scalar("SELECT fts_rowid FROM media_items_fts_map WHERE media_item_id = ?1")
            .bind(dune.id.to_string())
            .fetch_one(db.pool())
            .await
            .expect("query fts_rowid after non-text update");
    assert_eq!(dune_rowid_before, dune_rowid_after_nontext);

    // Text column update AFTER VACUUM must delete the old FTS row and index the new text cleanly.
    dune.title = "Dune: Messiah".to_owned();
    dune.tagline = Some("Golden path unveiled.".to_owned());
    db.upsert_media_item(&dune)
        .await
        .expect("update dune text after vacuum");

    let old_search = db
        .search_media_fts("Part Two", 10)
        .await
        .expect("search old title");
    assert!(old_search.is_empty(), "old title must be removed from FTS5");

    let new_search = db
        .search_media_fts("Messiah", 10)
        .await
        .expect("search new title");
    assert_eq!(new_search.len(), 1);
    assert_eq!(new_search[0].id, dune.id);

    // Delete a surviving item AFTER VACUUM and verify zero orphan rows in FTS5 or map.
    sqlx::query("DELETE FROM media_items WHERE id = ?1")
        .bind(blade.id.to_string())
        .execute(db.pool())
        .await
        .expect("delete blade after vacuum");

    assert!(
        db.search_media_fts("Replicant", 10)
            .await
            .expect("search deleted blade")
            .is_empty()
    );

    let fts_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_items_fts")
        .fetch_one(db.pool())
        .await
        .expect("count media_items_fts");
    let map_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_items_fts_map")
        .fetch_one(db.pool())
        .await
        .expect("count media_items_fts_map");
    assert_eq!(fts_count, 1);
    assert_eq!(map_count, 1);
}

#[tokio::test]
async fn argon2id_auth_and_users() {
    let hash = hash_password("correct-horse-battery-staple").expect("hash password");
    assert!(hash.starts_with("$argon2id$"));
    assert!(verify_password("correct-horse-battery-staple", &hash).expect("verify valid"));
    assert!(!verify_password("wrong-password", &hash).expect("verify invalid"));

    let db = Database::connect_in_memory().await.expect("in-memory db");
    assert!(!db.has_any_user().await.expect("has_any_user false"));

    let admin = db
        .create_user("Owner", "Owner", "super-secret-123", UserRole::Admin)
        .await
        .expect("create admin");
    assert_eq!(admin.role, UserRole::Admin);
    assert!(db.has_any_user().await.expect("has_any_user true"));

    // Case-insensitive username lookup
    let found = db
        .get_user_by_username("owner")
        .await
        .expect("get user")
        .expect("user exists");
    assert_eq!(found.id, admin.id);

    // Duplicate username (case-insensitive) fails with Conflict
    let dup = db
        .create_user("OWNER", "Dup", "another-pass", UserRole::Member)
        .await
        .expect_err("duplicate username should conflict");
    assert!(matches!(dup, CaramelError::Conflict(_)));

    // Authenticate valid & invalid passwords
    let (authed, epoch) = db
        .authenticate_user("owner", "super-secret-123", ())
        .await
        .expect("auth valid")
        .expect("should authenticate");
    assert_eq!(authed.id, admin.id);
    assert_eq!(epoch, 0, "a new account starts at session epoch 0");

    assert!(
        db.authenticate_user("owner", "wrong-password", ())
            .await
            .expect("auth invalid")
            .is_none()
    );
    assert!(
        db.authenticate_user("nobody", "super-secret-123", ())
            .await
            .expect("auth missing")
            .is_none()
    );
}

#[tokio::test]
async fn watch_progress_and_continue_watching() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/movies")
        .await
        .expect("create library");
    let user = db
        .create_user("alice", "Alice", "secret-pass", UserRole::Member)
        .await
        .expect("create user");

    let m1 = sample_movie(lib.id, "Movie One", 2020, "First movie");
    let m2 = sample_movie(lib.id, "Movie Two", 2021, "Second movie");
    let m3 = sample_movie(lib.id, "Movie Three", 2022, "Third movie");
    for m in [&m1, &m2, &m3] {
        db.upsert_media_item(m).await.expect("insert movie");
    }

    let now = Utc::now();
    // m1: in progress (older)
    db.upsert_watch_progress(&WatchProgress {
        user_id: user.id,
        media_item_id: m1.id,
        position_seconds: 1200,
        duration_seconds: 7200,
        completed: false,
        last_watched_at: now - Duration::minutes(30),
    })
    .await
    .expect("upsert m1");

    // m2: in progress (newer)
    db.upsert_watch_progress(&WatchProgress {
        user_id: user.id,
        media_item_id: m2.id,
        position_seconds: 3600,
        duration_seconds: 7200,
        completed: false,
        last_watched_at: now,
    })
    .await
    .expect("upsert m2");

    // m3: completed (must not appear in continue watching)
    db.upsert_watch_progress(&WatchProgress {
        user_id: user.id,
        media_item_id: m3.id,
        position_seconds: 7100,
        duration_seconds: 7200,
        completed: true,
        last_watched_at: now + Duration::minutes(5),
    })
    .await
    .expect("upsert m3");

    let m1_progress = db
        .get_watch_progress(user.id, m1.id)
        .await
        .expect("get progress")
        .expect("progress exists");
    assert_eq!(m1_progress.position_seconds, 1200);
    assert!(!m1_progress.completed);

    let cw = db
        .list_continue_watching(user.id, 10)
        .await
        .expect("continue watching");
    assert_eq!(cw.len(), 2);
    assert_eq!(cw[0].media_item_id, m2.id);
    assert_eq!(cw[1].media_item_id, m1.id);

    // Update m1 to completed -> only m2 remains
    db.upsert_watch_progress(&WatchProgress {
        user_id: user.id,
        media_item_id: m1.id,
        position_seconds: 7150,
        duration_seconds: 7200,
        completed: true,
        last_watched_at: now + Duration::minutes(10),
    })
    .await
    .expect("complete m1");

    let cw_after = db
        .list_continue_watching(user.id, 10)
        .await
        .expect("continue watching after");
    assert_eq!(cw_after.len(), 1);
    assert_eq!(cw_after[0].media_item_id, m2.id);
}

#[tokio::test]
async fn single_film_collections_stay_hidden_until_a_second_film_joins() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/movies")
        .await
        .expect("create library");

    let first = sample_movie(lib.id, "Dune", 2021, "Part one");
    let second = sample_movie(lib.id, "Dune: Part Two", 2024, "Part two");
    for m in [&first, &second] {
        db.upsert_media_item(m).await.expect("insert movie");
    }

    let saga = db
        .upsert_collection("Dune Collection", None, None)
        .await
        .expect("create collection");
    db.add_item_to_collection(saga.id, first.id, 0)
        .await
        .expect("link first film");

    // One film: the collection is kept in the database but not shown.
    assert!(db.list_collections().await.expect("list").is_empty());
    assert!(
        db.list_collection_ids_for_item(first.id)
            .await
            .expect("ids for item")
            .is_empty()
    );
    assert_eq!(
        db.list_collection_items(saga.id).await.expect("items"),
        vec![first.id]
    );

    // A second film makes it appear, without rebuilding anything.
    db.add_item_to_collection(saga.id, second.id, 1)
        .await
        .expect("link second film");
    let visible = db.list_collections().await.expect("list");
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].0.id, saga.id);
    assert_eq!(visible[0].1, vec![first.id, second.id]);
    for m in [&first, &second] {
        assert_eq!(
            db.list_collection_ids_for_item(m.id)
                .await
                .expect("ids for item"),
            vec![saga.id]
        );
    }
}

#[tokio::test]
async fn series_counts_as_watched_only_when_every_episode_is() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Shows", LibraryKind::Shows, "/media/shows")
        .await
        .expect("create library");
    let user = db
        .create_user("bob", "Bob", "secret-pass", UserRole::Member)
        .await
        .expect("create user");

    let mut series = sample_movie(lib.id, "Show", 2024, "A show");
    series.kind = MediaKind::Series;
    let mut season = sample_movie(lib.id, "Season 1", 2024, "");
    season.kind = MediaKind::Season;
    season.parent_id = Some(series.id);
    season.season_number = Some(1);
    let mut episodes = Vec::new();
    for n in 1..=2 {
        let mut ep = sample_movie(lib.id, &format!("Episode {n}"), 2024, "");
        ep.kind = MediaKind::Episode;
        ep.parent_id = Some(season.id);
        ep.season_number = Some(1);
        ep.episode_number = Some(n);
        episodes.push(ep);
    }
    db.upsert_media_item(&series).await.expect("insert series");
    db.upsert_media_item(&season).await.expect("insert season");
    for ep in &episodes {
        db.upsert_media_item(ep).await.expect("insert episode");
    }

    let mark = |id: Uuid, completed: bool| WatchProgress {
        user_id: user.id,
        media_item_id: id,
        position_seconds: if completed { 2700 } else { 0 },
        duration_seconds: 2700,
        completed,
        last_watched_at: Utc::now(),
    };

    assert!(
        !db.is_series_watched(user.id, series.id)
            .await
            .expect("none watched")
    );

    db.upsert_watch_progress(&mark(episodes[0].id, true))
        .await
        .expect("ep1");
    assert!(
        !db.is_series_watched(user.id, series.id)
            .await
            .expect("one watched")
    );

    db.upsert_watch_progress(&mark(episodes[1].id, true))
        .await
        .expect("ep2");
    assert!(
        db.is_series_watched(user.id, series.id)
            .await
            .expect("all watched")
    );

    // Marking one episode as unwatched again clears the series badge.
    db.upsert_watch_progress(&mark(episodes[1].id, false))
        .await
        .expect("ep2 unwatched");
    assert!(
        !db.is_series_watched(user.id, series.id)
            .await
            .expect("back to one")
    );

    // A series without any episode is never "watched".
    let mut empty = sample_movie(lib.id, "Empty", 2024, "");
    empty.kind = MediaKind::Series;
    db.upsert_media_item(&empty)
        .await
        .expect("insert empty series");
    assert!(
        !db.is_series_watched(user.id, empty.id)
            .await
            .expect("empty")
    );
}

#[tokio::test]
async fn batch_queries_handle_empty_slices_and_multi_item_hydration() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let movies_lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/movies")
        .await
        .expect("create movies lib");
    let shows_lib = db
        .create_library("Shows", LibraryKind::Shows, "/media/shows")
        .await
        .expect("create shows lib");
    let user = db
        .create_user("claire", "Claire", "secret-pass", UserRole::Member)
        .await
        .expect("create user");

    // Empty slices return empty collections without touching SQLite IN () syntax.
    assert!(
        db.list_media_files_for_items(&[])
            .await
            .expect("empty files")
            .is_empty()
    );
    assert!(
        db.list_media_tracks_for_files(&[])
            .await
            .expect("empty tracks")
            .is_empty()
    );
    assert!(
        db.list_media_credits_for_items(&[])
            .await
            .expect("empty credits")
            .is_empty()
    );
    assert!(
        db.list_collection_ids_for_items(&[])
            .await
            .expect("empty collections")
            .is_empty()
    );
    assert!(
        db.get_watch_progress_for_items(user.id, &[])
            .await
            .expect("empty progress")
            .is_empty()
    );
    assert!(
        db.are_series_watched(user.id, &[])
            .await
            .expect("empty series")
            .is_empty()
    );
    assert!(
        db.list_distinct_years(None, &[])
            .await
            .expect("empty kinds years")
            .is_empty()
    );

    let m1 = sample_movie(movies_lib.id, "Dune", 2021, "Part one");
    let m2 = sample_movie(movies_lib.id, "Dune: Part Two", 2024, "Part two");
    let mut m3 = sample_movie(movies_lib.id, "No Year Film", 2024, "No year");
    m3.year = None;
    for m in [&m1, &m2, &m3] {
        db.upsert_media_item(m).await.expect("insert movie");
    }

    let now = Utc::now();
    let f1 = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: m1.id,
        path: "/media/movies/dune1.mkv".to_owned(),
        size_bytes: 1_000,
        container: "matroska".to_owned(),
        duration_seconds: Some(9000.0),
        bitrate_bps: Some(10_000_000),
        modified_at: now,
        created_at: now - Duration::seconds(10),
    };
    let f2 = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: m2.id,
        path: "/media/movies/dune2.mkv".to_owned(),
        size_bytes: 2_000,
        container: "matroska".to_owned(),
        duration_seconds: Some(9500.0),
        bitrate_bps: Some(12_000_000),
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&f1).await.expect("upsert f1");
    db.upsert_media_file(&f2).await.expect("upsert f2");

    let make_track = |file_id: Uuid, idx: i32, kind: TrackKind, codec: &str| MediaTrack {
        id: Uuid::new_v4(),
        media_file_id: file_id,
        stream_index: idx,
        kind,
        codec: codec.to_owned(),
        language: Some("eng".to_owned()),
        title: None,
        is_default: idx == 0,
        is_forced: false,
        width: (kind == TrackKind::Video).then_some(3840),
        height: (kind == TrackKind::Video).then_some(2160),
        hdr_format: None,
        dv_profile: None,
        channels: (kind == TrackKind::Audio).then_some(6),
        bitrate_bps: None,
        atmos: false,
        external_path: None,
    };
    db.replace_media_tracks(
        f1.id,
        &[
            make_track(f1.id, 1, TrackKind::Audio, "aac"),
            make_track(f1.id, 0, TrackKind::Video, "hevc"),
        ],
    )
    .await
    .expect("tracks f1");
    db.replace_media_tracks(f2.id, &[make_track(f2.id, 0, TrackKind::Video, "h264")])
        .await
        .expect("tracks f2");

    // Batch files & tracks (including duplicate IDs in input)
    let files_map = db
        .list_media_files_for_items(&[m1.id, m2.id, m3.id, m1.id])
        .await
        .expect("batch files");
    assert_eq!(files_map.len(), 2);
    assert_eq!(files_map[&m1.id].len(), 1);
    assert_eq!(files_map[&m2.id].len(), 1);
    assert!(!files_map.contains_key(&m3.id));

    let tracks_map = db
        .list_media_tracks_for_files(&[f1.id, f2.id, f1.id])
        .await
        .expect("batch tracks");
    assert_eq!(tracks_map[&f1.id].len(), 2);
    assert_eq!(tracks_map[&f1.id][0].stream_index, 0);
    assert_eq!(tracks_map[&f1.id][1].stream_index, 1);
    assert_eq!(tracks_map[&f2.id].len(), 1);

    // Batch credits (director before actor)
    db.replace_media_credits(
        m1.id,
        &[
            PersonCredit {
                id: Uuid::new_v4(),
                media_item_id: m1.id,
                person_name: "Actor A".to_owned(),
                role: CreditRole::Actor,
                character_name: None,
                profile_path: None,
                display_order: 0,
            },
            PersonCredit {
                id: Uuid::new_v4(),
                media_item_id: m1.id,
                person_name: "Director D".to_owned(),
                role: CreditRole::Director,
                character_name: None,
                profile_path: None,
                display_order: 5,
            },
        ],
    )
    .await
    .expect("credits m1");
    let credits_map = db
        .list_media_credits_for_items(&[m1.id, m2.id])
        .await
        .expect("batch credits");
    assert_eq!(credits_map.len(), 1);
    assert_eq!(credits_map[&m1.id][0].role, CreditRole::Director);
    assert_eq!(credits_map[&m1.id][1].role, CreditRole::Actor);

    // Batch collection IDs (visible collection with >= 2 items vs hidden single-item collection)
    let visible_col = db
        .upsert_collection("Dune Saga", None, None)
        .await
        .expect("visible col");
    let hidden_col = db
        .upsert_collection("Solo Saga", None, None)
        .await
        .expect("hidden col");
    db.add_item_to_collection(visible_col.id, m1.id, 0)
        .await
        .expect("link m1");
    db.add_item_to_collection(visible_col.id, m2.id, 1)
        .await
        .expect("link m2");
    db.add_item_to_collection(hidden_col.id, m3.id, 0)
        .await
        .expect("link m3");

    let cols_map = db
        .list_collection_ids_for_items(&[m1.id, m2.id, m3.id])
        .await
        .expect("batch col ids");
    assert_eq!(cols_map.get(&m1.id), Some(&vec![visible_col.id]));
    assert_eq!(cols_map.get(&m2.id), Some(&vec![visible_col.id]));
    assert!(!cols_map.contains_key(&m3.id));

    let listed_cols = db.list_collections().await.expect("list collections");
    assert_eq!(listed_cols.len(), 1);
    assert_eq!(listed_cols[0].0.id, visible_col.id);
    assert_eq!(listed_cols[0].1, vec![m1.id, m2.id]);

    // Series watched batch check: one fully watched, one partial, one empty.
    let mut s_done = sample_movie(shows_lib.id, "Done Show", 2020, "");
    s_done.kind = MediaKind::Series;
    let mut s_part = sample_movie(shows_lib.id, "Partial Show", 2021, "");
    s_part.kind = MediaKind::Series;
    let mut s_empty = sample_movie(shows_lib.id, "Empty Show", 2022, "");
    s_empty.kind = MediaKind::Series;

    let mut sea_done = sample_movie(shows_lib.id, "S1", 2020, "");
    sea_done.kind = MediaKind::Season;
    sea_done.parent_id = Some(s_done.id);
    let mut ep_done = sample_movie(shows_lib.id, "E1", 2020, "");
    ep_done.kind = MediaKind::Episode;
    ep_done.parent_id = Some(sea_done.id);

    let mut sea_part = sample_movie(shows_lib.id, "S1", 2021, "");
    sea_part.kind = MediaKind::Season;
    sea_part.parent_id = Some(s_part.id);
    let mut ep_part1 = sample_movie(shows_lib.id, "E1", 2021, "");
    ep_part1.kind = MediaKind::Episode;
    ep_part1.parent_id = Some(sea_part.id);
    let mut ep_part2 = sample_movie(shows_lib.id, "E2", 2021, "");
    ep_part2.kind = MediaKind::Episode;
    ep_part2.parent_id = Some(sea_part.id);

    for item in [
        &s_done, &s_part, &s_empty, &sea_done, &ep_done, &sea_part, &ep_part1, &ep_part2,
    ] {
        db.upsert_media_item(item).await.expect("insert tv item");
    }

    let mark = |id: Uuid, completed: bool, pos: i64| WatchProgress {
        user_id: user.id,
        media_item_id: id,
        position_seconds: pos,
        duration_seconds: 3600,
        completed,
        last_watched_at: now,
    };
    db.upsert_watch_progress(&mark(m1.id, true, 3600))
        .await
        .expect("wp m1");
    db.upsert_watch_progress(&mark(ep_done.id, true, 3600))
        .await
        .expect("wp ep_done");
    db.upsert_watch_progress(&mark(ep_part1.id, true, 3600))
        .await
        .expect("wp ep_part1");

    let wp_map = db
        .get_watch_progress_for_items(user.id, &[m1.id, m2.id, ep_done.id])
        .await
        .expect("batch wp");
    assert_eq!(wp_map.len(), 2);
    assert!(wp_map[&m1.id].completed);
    assert!(wp_map[&ep_done.id].completed);

    let watched_series = db
        .are_series_watched(user.id, &[s_done.id, s_part.id, s_empty.id])
        .await
        .expect("are_series_watched");
    assert_eq!(watched_series.len(), 1);
    assert!(watched_series.contains(&s_done.id));

    // Counts & distinct years
    let by_kind = db.count_media_by_kind(None).await.expect("count by kind");
    assert_eq!(by_kind.get(&MediaKind::Movie), Some(&3));
    assert_eq!(by_kind.get(&MediaKind::Series), Some(&3));
    assert_eq!(by_kind.get(&MediaKind::Season), Some(&2));
    assert_eq!(by_kind.get(&MediaKind::Episode), Some(&3));

    let movies_only_kind = db
        .count_media_by_kind(Some(movies_lib.id))
        .await
        .expect("count movies lib");
    assert_eq!(movies_only_kind.get(&MediaKind::Movie), Some(&3));
    assert_eq!(movies_only_kind.get(&MediaKind::Series), None);

    let by_lib = db
        .count_top_level_media_by_library()
        .await
        .expect("count by lib");
    assert_eq!(by_lib.get(&movies_lib.id), Some(&3));
    assert_eq!(by_lib.get(&shows_lib.id), Some(&3));

    let movie_years = db
        .list_distinct_years(Some(movies_lib.id), &[MediaKind::Movie])
        .await
        .expect("movie years");
    assert_eq!(movie_years, vec![2021, 2024]);

    let all_top_years = db
        .list_distinct_years(None, &[MediaKind::Movie, MediaKind::Series])
        .await
        .expect("all top years");
    assert_eq!(all_top_years, vec![2020, 2021, 2022, 2024]);
}

#[tokio::test]
async fn genres_are_replaced_listed_in_order_and_marked_as_synced() {
    let db = Database::connect_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/genres")
        .await
        .unwrap();
    let dune = sample_movie(lib.id, "Dune", 2021, "Spice.");
    let heat = sample_movie(lib.id, "Heat", 1995, "Crew.");
    db.upsert_media_item(&dune).await.unwrap();
    db.upsert_media_item(&heat).await.unwrap();

    // Nothing looked up yet: both titles are waiting for their genres.
    let waiting = db
        .list_library_items_without_genre_sync(lib.id)
        .await
        .unwrap();
    assert_eq!(waiting.len(), 2);
    assert!(db.list_all_media_genres().await.unwrap().is_empty());

    let genres = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    db.replace_media_genres(
        dune.id,
        &genres(&["Science Fiction", "Adventure", "adventure", " "]),
    )
    .await
    .unwrap();
    // A title with no genre at all still counts as looked up.
    db.replace_media_genres(heat.id, &[]).await.unwrap();

    let by_item = db
        .list_media_genres_for_items(&[dune.id, heat.id])
        .await
        .unwrap();
    assert_eq!(by_item[&dune.id], ["Science Fiction", "Adventure"]);
    assert!(!by_item.contains_key(&heat.id));
    assert!(
        db.list_library_items_without_genre_sync(lib.id)
            .await
            .unwrap()
            .is_empty()
    );

    assert_eq!(
        db.count_library_items_without_genre_sync(lib.id)
            .await
            .unwrap(),
        0
    );
    // A new TMDB key: only the title left without genre is asked again.
    assert_eq!(
        db.reset_genre_sync_for_items_without_genres()
            .await
            .unwrap(),
        1
    );
    let waiting = db
        .list_library_items_without_genre_sync(lib.id)
        .await
        .unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, heat.id);
    // Marking "looked up, no genre" never removes genres, and a title that has genres is
    // not asked again.
    db.mark_genres_looked_up(heat.id).await.unwrap();
    db.mark_genres_looked_up(dune.id).await.unwrap();
    db.clear_genre_sync_if_no_genres(dune.id).await.unwrap();
    assert_eq!(
        db.count_library_items_without_genre_sync(lib.id)
            .await
            .unwrap(),
        0
    );
    let by_item = db.list_media_genres_for_items(&[dune.id]).await.unwrap();
    assert_eq!(by_item[&dune.id], ["Science Fiction", "Adventure"]);
    db.clear_genre_sync_if_no_genres(heat.id).await.unwrap();
    assert_eq!(
        db.count_library_items_without_genre_sync(lib.id)
            .await
            .unwrap(),
        1
    );
    db.mark_genres_looked_up(heat.id).await.unwrap();

    // Replacing drops the old list; saving the item again keeps genres and the marker.
    db.replace_media_genres(dune.id, &genres(&["Drama"]))
        .await
        .unwrap();
    db.upsert_media_item(&dune).await.unwrap();
    let all = db.list_all_media_genres().await.unwrap();
    assert_eq!(all[&dune.id], ["Drama"]);
    assert!(
        db.list_library_items_without_genre_sync(lib.id)
            .await
            .unwrap()
            .is_empty()
    );

    // Genres go away with their title.
    db.delete_library(lib.id).await.unwrap();
    assert!(db.list_all_media_genres().await.unwrap().is_empty());
}

#[tokio::test]
async fn media_seek_index_roundtrips_validates_freshness_and_cascades() {
    use caramel_core::MkvCuePoint;

    let db = Database::connect_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/seek")
        .await
        .unwrap();
    let movie = sample_movie(lib.id, "Blade Runner 2049", 2017, "Replicant.");
    db.upsert_media_item(&movie).await.unwrap();

    let now = Utc::now();
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: movie.id,
        path: "/media/seek/Blade.Runner.2049.mkv".into(),
        size_bytes: 80_000_000_000,
        container: "mkv".into(),
        duration_seconds: Some(9840.0),
        bitrate_bps: Some(65_000_000),
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.unwrap();

    let mtime = now.timestamp();
    let cues = vec![
        MkvCuePoint {
            timestamp_ms: 0,
            cluster_offset: 8192,
        },
        MkvCuePoint {
            timestamp_ms: 4004,
            cluster_offset: 32_000_000,
        },
        MkvCuePoint {
            timestamp_ms: 8008,
            cluster_offset: 64_000_000,
        },
    ];

    db.upsert_media_seek_index(file.id, mtime, file.size_bytes, &cues)
        .await
        .unwrap();

    // Exact (mtime, size) hit returns all cached cues.
    let loaded = db
        .get_media_seek_index(file.id, mtime, file.size_bytes)
        .await
        .unwrap();
    assert_eq!(loaded, Some(cues.clone()));

    // Stale mtime or file size returns None (seamless fallback to disk).
    assert_eq!(
        db.get_media_seek_index(file.id, mtime + 1, file.size_bytes)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        db.get_media_seek_index(file.id, mtime, file.size_bytes + 1)
            .await
            .unwrap(),
        None
    );

    // Upserting empty cues removes the cached row.
    db.upsert_media_seek_index(file.id, mtime, file.size_bytes, &[])
        .await
        .unwrap();
    assert_eq!(
        db.get_media_seek_index(file.id, mtime, file.size_bytes)
            .await
            .unwrap(),
        None
    );

    // Re-insert and verify ON DELETE CASCADE when media_file is deleted.
    db.upsert_media_seek_index(file.id, mtime, file.size_bytes, &cues)
        .await
        .unwrap();
    assert!(db.delete_media_file_by_path(&file.path).await.unwrap());
    assert_eq!(
        db.get_media_seek_index(file.id, mtime, file.size_bytes)
            .await
            .unwrap(),
        None
    );
}

/// Every preference on (the default), Night Mode tracks set to `show`.
fn night_mode(show: bool) -> UserPreferences {
    UserPreferences {
        show_night_mode_tracks: show,
        ..UserPreferences::default()
    }
}

#[tokio::test]
async fn user_playback_preferences_default_on_and_round_trip() {
    // CAR-313: Settings › Playback and Subtitles & Audio switches are kept per account.
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let user = db
        .create_user("mama", "Mama", "secret-pass", UserRole::Member)
        .await
        .expect("create user");
    assert_eq!(user.preferences(), UserPreferences::default());
    assert!(user.prefer_direct_play && user.prefer_original_audio && user.auto_subtitles);

    let chosen = UserPreferences {
        show_night_mode_tracks: true,
        prefer_direct_play: false,
        prefer_original_audio: false,
        auto_subtitles: false,
    };
    let updated = db
        .update_user_preferences(user.id, chosen.into())
        .await
        .expect("update")
        .expect("user exists");
    assert_eq!(updated.preferences(), chosen);
    let (session_user, _) = db
        .get_user_session(user.id)
        .await
        .expect("session")
        .expect("found");
    assert_eq!(session_user.preferences(), chosen);
    let listed = db.list_users().await.expect("list");
    assert_eq!(listed[0].preferences(), chosen);
}

#[tokio::test]
async fn two_preference_changes_do_not_overwrite_each_other() {
    // CAR-353: two tabs each change one switch from the same old copy; both changes stay.
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let user = db
        .create_user("mama", "Mama", "secret-pass", UserRole::Member)
        .await
        .expect("create user");
    db.update_user_preferences(
        user.id,
        UserPreferencesPatch {
            auto_subtitles: Some(false),
            ..UserPreferencesPatch::default()
        },
    )
    .await
    .expect("first change");
    let updated = db
        .update_user_preferences(
            user.id,
            UserPreferencesPatch {
                prefer_direct_play: Some(false),
                ..UserPreferencesPatch::default()
            },
        )
        .await
        .expect("second change")
        .expect("user exists");
    assert_eq!(
        updated.preferences(),
        UserPreferences {
            auto_subtitles: false,
            prefer_direct_play: false,
            ..UserPreferences::default()
        }
    );
}

#[tokio::test]
async fn user_night_mode_preference_defaults_true_and_round_trips() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let user = db
        .create_user("alice", "Alice", "secret-pass", UserRole::Admin)
        .await
        .expect("create user");
    assert!(user.show_night_mode_tracks);

    let fetched = db
        .get_user_by_id(user.id)
        .await
        .expect("get by id")
        .expect("user exists");
    assert!(fetched.show_night_mode_tracks);

    let updated = db
        .update_user_preferences(user.id, night_mode(false).into())
        .await
        .expect("disable night mode tracks")
        .expect("user exists");
    assert!(!updated.show_night_mode_tracks);

    let (session_user, _) = db
        .get_user_session(user.id)
        .await
        .expect("get session")
        .expect("session exists");
    assert!(!session_user.show_night_mode_tracks);

    let re_enabled = db
        .update_user_preferences(user.id, night_mode(true).into())
        .await
        .expect("re-enable night mode tracks")
        .expect("user exists");
    assert!(re_enabled.show_night_mode_tracks);

    assert!(
        db.update_user_preferences(Uuid::new_v4(), night_mode(false).into())
            .await
            .expect("missing user")
            .is_none()
    );
}

#[tokio::test]
async fn media_segments_cache_roundtrips_checks_freshness_and_cascades() {
    use caramel_db::SegmentsCacheRow;

    let db = Database::connect_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/segments")
        .await
        .unwrap();
    let movie = sample_movie(lib.id, "Arrival", 2016, "Heptapods.");
    db.upsert_media_item(&movie).await.unwrap();
    let now = Utc::now();
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: movie.id,
        path: "/media/segments/Arrival.mkv".into(),
        size_bytes: 1_000,
        container: "mkv".into(),
        duration_seconds: Some(6960.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.unwrap();
    let mtime = now.timestamp();

    assert_eq!(
        db.get_media_segments_cache(file.id, mtime, 1_000)
            .await
            .unwrap(),
        None
    );
    let first = SegmentsCacheRow {
        segments_json: "[]".into(),
        online_checked_at: None,
        online_failed_at: Some(7),
    };
    db.put_media_segments_cache(file.id, mtime, 1_000, &first)
        .await
        .unwrap();
    assert_eq!(
        db.get_media_segments_cache(file.id, mtime, 1_000)
            .await
            .unwrap(),
        Some(first)
    );
    let second = SegmentsCacheRow {
        segments_json: "[1]".into(),
        online_checked_at: Some(42),
        online_failed_at: None,
    };
    db.put_media_segments_cache(file.id, mtime, 1_000, &second)
        .await
        .unwrap();
    assert_eq!(
        db.get_media_segments_cache(file.id, mtime, 1_000)
            .await
            .unwrap(),
        Some(second)
    );
    // A changed file is a miss.
    assert_eq!(
        db.get_media_segments_cache(file.id, mtime, 1_001)
            .await
            .unwrap(),
        None
    );
    // Deleting the file removes its cache row.
    assert!(db.delete_media_file_by_path(&file.path).await.unwrap());
    assert_eq!(
        db.get_media_segments_cache(file.id, mtime, 1_000)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn watched_titles_group_episodes_under_their_series_newest_first() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Mixed", LibraryKind::Movies, "/media/mixed")
        .await
        .expect("create library");
    let user = db
        .create_user("eve", "Eve", "secret-pass", UserRole::Member)
        .await
        .expect("create user");

    let movie = sample_movie(lib.id, "Movie", 2024, "");
    let untouched = sample_movie(lib.id, "Untouched", 2024, "");
    let mut series = sample_movie(lib.id, "Show", 2024, "");
    series.kind = MediaKind::Series;
    let mut season = sample_movie(lib.id, "Season 1", 2024, "");
    season.kind = MediaKind::Season;
    season.parent_id = Some(series.id);
    let mut episodes = Vec::new();
    for n in 1..=2 {
        let mut ep = sample_movie(lib.id, &format!("Episode {n}"), 2024, "");
        ep.kind = MediaKind::Episode;
        ep.parent_id = Some(season.id);
        episodes.push(ep);
    }
    for item in [
        &movie,
        &untouched,
        &series,
        &season,
        &episodes[0],
        &episodes[1],
    ] {
        db.upsert_media_item(item).await.expect("insert");
    }

    let now = Utc::now();
    let progress = |id: Uuid, position: i64, completed: bool, minutes: i64| WatchProgress {
        user_id: user.id,
        media_item_id: id,
        position_seconds: position,
        duration_seconds: 2700,
        completed,
        last_watched_at: now + Duration::minutes(minutes),
    };
    db.upsert_watch_progress(&progress(episodes[0].id, 2700, true, 1))
        .await
        .expect("ep1");
    db.upsert_watch_progress(&progress(movie.id, 600, false, 5))
        .await
        .expect("movie");
    db.upsert_watch_progress(&progress(episodes[1].id, 300, false, 10))
        .await
        .expect("ep2");
    // Opened but never played: not part of the history.
    db.upsert_watch_progress(&progress(untouched.id, 0, false, 20))
        .await
        .expect("untouched");

    let titles = db
        .list_watched_titles(user.id, 10)
        .await
        .expect("watched titles");
    assert_eq!(titles, vec![series.id, movie.id]);
    assert_eq!(
        db.list_watched_titles(user.id, 1).await.expect("limit"),
        vec![series.id]
    );
}

#[tokio::test]
async fn lists_episodes_for_several_series_in_season_order() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Shows", LibraryKind::Shows, "/media/shows")
        .await
        .expect("create library");

    let mut series = sample_movie(lib.id, "Show", 2024, "");
    series.kind = MediaKind::Series;
    let mut other = sample_movie(lib.id, "Other", 2024, "");
    other.kind = MediaKind::Series;
    db.upsert_media_item(&series).await.expect("series");
    db.upsert_media_item(&other).await.expect("other");

    // Season 3 inserted before season 1: the query must still order by season.
    let mut ep_ids = Vec::new();
    for season_number in [3, 1] {
        let mut season = sample_movie(lib.id, &format!("Season {season_number}"), 2024, "");
        season.kind = MediaKind::Season;
        season.parent_id = Some(series.id);
        season.season_number = Some(season_number);
        db.upsert_media_item(&season).await.expect("season");
        let mut ep = sample_movie(lib.id, &format!("S{season_number}E1"), 2024, "");
        ep.kind = MediaKind::Episode;
        ep.parent_id = Some(season.id);
        ep.episode_number = Some(1);
        db.upsert_media_item(&ep).await.expect("episode");
        ep_ids.push((season_number, ep.id));
    }

    let by_series = db
        .list_episodes_for_series(&[series.id, other.id])
        .await
        .expect("list episodes");
    let eps = by_series.get(&series.id).expect("series episodes");
    assert_eq!(eps.len(), 2);
    assert_eq!(eps[0].0, Some(1));
    assert_eq!(eps[0].1.id, ep_ids[1].1);
    assert_eq!(eps[1].0, Some(3));
    assert!(!by_series.contains_key(&other.id));
}

#[tokio::test]
async fn series_episode_stats_sum_files_and_keep_the_largest_video() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Shows", LibraryKind::Shows, "/media/shows")
        .await
        .expect("create library");
    let mut series = sample_movie(lib.id, "Show", 2024, "");
    series.kind = MediaKind::Series;
    db.upsert_media_item(&series).await.expect("series");
    let mut season = sample_movie(lib.id, "Season 1", 2024, "");
    season.kind = MediaKind::Season;
    season.parent_id = Some(series.id);
    season.season_number = Some(1);
    db.upsert_media_item(&season).await.expect("season");

    let mut eps = Vec::new();
    for n in 1..=2 {
        let mut ep = sample_movie(lib.id, &format!("E{n}"), 2024, "");
        ep.kind = MediaKind::Episode;
        ep.parent_id = Some(season.id);
        ep.episode_number = Some(n);
        db.upsert_media_item(&ep).await.expect("episode");
        eps.push(ep);
    }
    // Episode 1 has a file with a 4K video track; episode 2 has no file.
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: eps[0].id,
        path: "/media/shows/Show/S01E01.mkv".to_owned(),
        size_bytes: 5_000,
        container: "mkv".to_owned(),
        duration_seconds: None,
        bitrate_bps: None,
        modified_at: Utc::now(),
        created_at: Utc::now(),
    };
    db.upsert_media_file(&file).await.expect("file");
    let video = MediaTrack {
        id: Uuid::new_v4(),
        media_file_id: file.id,
        stream_index: 0,
        kind: TrackKind::Video,
        codec: "hevc".to_owned(),
        language: None,
        title: None,
        is_default: true,
        is_forced: false,
        width: Some(3840),
        height: Some(1606),
        hdr_format: None,
        dv_profile: None,
        channels: None,
        bitrate_bps: None,
        atmos: false,
        external_path: None,
    };
    db.replace_media_tracks(file.id, &[video])
        .await
        .expect("tracks");

    let stats = db
        .list_series_episode_stats(&[series.id])
        .await
        .expect("stats");
    assert_eq!(stats.len(), 2);
    assert_eq!(stats[0].episode_id, eps[0].id);
    assert_eq!(stats[0].season_number, Some(1));
    assert_eq!(stats[0].file_count, 1);
    assert_eq!(stats[0].size_bytes, 5_000);
    assert_eq!((stats[0].width, stats[0].height), (Some(3840), Some(1606)));
    assert_eq!(stats[1].file_count, 0);
    assert_eq!(stats[1].size_bytes, 0);
    assert_eq!(stats[1].width, None);
}

#[tokio::test]
async fn active_playback_lists_recent_unfinished_progress_only() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    assert_eq!(db.count_users().await.expect("count users"), 0);
    let lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/movies")
        .await
        .expect("create library");
    let sarah = db
        .create_user("sarah", "Sarah", "secret-pass", UserRole::Member)
        .await
        .expect("create user");
    assert_eq!(db.count_users().await.expect("count users"), 1);

    let dune = sample_movie(lib.id, "Dune: Part Two", 2024, "Spice");
    let old = sample_movie(lib.id, "Old Movie", 2000, "Paused yesterday");
    let done = sample_movie(lib.id, "Finished Movie", 2001, "Credits rolled");
    for m in [&dune, &old, &done] {
        db.upsert_media_item(m).await.expect("insert movie");
    }
    let now = Utc::now();
    for (item, at, completed) in [
        (dune.id, now, false),
        (old.id, now - Duration::hours(20), false),
        (done.id, now, true),
    ] {
        db.upsert_watch_progress(&WatchProgress {
            user_id: sarah.id,
            media_item_id: item,
            position_seconds: 3000,
            duration_seconds: 9000,
            completed,
            last_watched_at: at,
        })
        .await
        .expect("upsert progress");
    }

    let active = db
        .list_active_playback(now - Duration::seconds(60), 5)
        .await
        .expect("active playback");
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].user_name, "Sarah");
    assert_eq!(active[0].username, "sarah");
    assert_eq!(active[0].title, "Dune: Part Two");
    assert_eq!(active[0].series_title, None);
    assert_eq!(active[0].position_seconds, 3000);
    assert_eq!(active[0].duration_seconds, 9000);
}

/// Tables whose content no cached answer is computed from: accounts (looked up by the
/// session cache, which has its own invalidation), per-file indexes read at play time,
/// the search index (it mirrors `media_items`), and bookkeeping (the history notes of
/// moved files are only read by the scan, which writes what they restore).
const TABLES_WITHOUT_CHANGE_COUNTER: &[&str] = &[
    "users",
    // Read at play time only (CAR-111), never by a cached list.
    "series_track_prefs",
    "vanished_files",
    "vanished_watch_progress",
    "vanished_collection_items",
    "media_seek_index",
    "media_segments_cache",
    "media_items_fts_map",
    // BlurHashes (CAR-343): kept in memory by the server and read when each Jellyfin item
    // is built, never part of a cached list.
    "artwork_blurhashes",
    // Read by the automatic subtitle downloads only (CAR-169).
    "auto_subtitle_lookups",
    "catalog_state",
    "_sqlx_migrations",
];

#[tokio::test]
async fn every_table_moves_a_change_counter_or_is_exempt() {
    let db = Database::connect_in_memory().await.expect("connect");
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' \
         AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'media_items_fts%' ORDER BY name",
    )
    .fetch_all(db.pool())
    .await
    .expect("tables");
    let triggers: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'trigger'")
            .fetch_all(db.pool())
            .await
            .expect("triggers");
    assert!(tables.len() >= 10, "unexpected schema: {tables:?}");
    for table in tables
        .iter()
        .filter(|t| !TABLES_WITHOUT_CHANGE_COUNTER.contains(&t.as_str()))
    {
        for event in ["ai", "au", "ad"] {
            let wanted = format!("catalog_state_{table}_{event}");
            assert!(
                triggers.contains(&wanted),
                "table `{table}` has no `{wanted}` trigger: add it in a migration (the caches \
                 of the server would serve stale answers), or list the table as exempt here"
            );
        }
    }
}

#[tokio::test]
async fn change_counters_follow_catalog_and_progress_writes() {
    let db = Database::connect_in_memory().await.expect("connect");
    let start = db.change_counters().await.expect("counters");

    let library = db
        .create_library("Films", LibraryKind::Movies, "/films")
        .await
        .expect("library");
    let movie = sample_movie(library.id, "Arrival", 2016, "Heptapods.");
    db.upsert_media_item(&movie).await.expect("movie");
    let scanned = db.change_counters().await.expect("counters");
    assert!(
        scanned.catalog > start.catalog,
        "a new title moves the catalog"
    );
    assert_eq!(scanned.progress, start.progress);
    assert!(scanned > start);

    db.replace_media_genres(movie.id, &["Science Fiction".to_owned()])
        .await
        .expect("genres");
    let tagged = db.change_counters().await.expect("counters");
    assert!(tagged.catalog > scanned.catalog, "genres move the catalog");

    let user = db
        .create_user("sam", "Sam", "password-123", UserRole::Admin)
        .await
        .expect("user");
    assert_eq!(
        db.change_counters().await.expect("counters"),
        tagged,
        "accounts move nothing"
    );
    db.upsert_watch_progress(&WatchProgress {
        user_id: user.id,
        media_item_id: movie.id,
        position_seconds: 600,
        duration_seconds: 7200,
        completed: false,
        last_watched_at: Utc::now(),
    })
    .await
    .expect("progress");
    let watched = db.change_counters().await.expect("counters");
    assert_eq!(
        watched.catalog, tagged.catalog,
        "watching leaves the catalog alone"
    );
    assert!(watched.progress > tagged.progress);

    // A write that is rolled back moves nothing.
    let mut tx = db.pool().begin().await.expect("begin");
    sqlx::query("UPDATE media_items SET title = 'Nope'")
        .execute(&mut *tx)
        .await
        .expect("update");
    tx.rollback().await.expect("rollback");
    assert_eq!(db.change_counters().await.expect("counters"), watched);

    // Deleting the library takes its titles and their watch state with it (cascades).
    sqlx::query("DELETE FROM libraries WHERE id = ?1")
        .bind(library.id.to_string())
        .execute(db.pool())
        .await
        .expect("delete");
    let emptied = db.change_counters().await.expect("counters");
    assert!(emptied.catalog > watched.catalog);
    assert!(
        emptied.progress > watched.progress,
        "cascaded deletes count too"
    );
}

#[tokio::test]
async fn an_account_write_ends_even_when_nobody_waits_for_it() {
    let db = Database::connect_in_memory().await.expect("connect");
    db.create_user("owner", "Owner", "password-123", UserRole::Admin)
        .await
        .expect("admin");
    let user = db
        .create_user("nora", "Nora", "password-123", UserRole::Member)
        .await
        .expect("user");
    db.get_user_session(user.id)
        .await
        .expect("session")
        .expect("remembered");

    // The request goes away right after it started (client gone): the future is polled
    // once and dropped. The write runs in its own task, which cannot have finished within
    // that single step on this one-thread runtime.
    {
        let mut delete = std::pin::pin!(db.delete_user(user.id));
        let done_at_once =
            std::future::poll_fn(|cx| std::task::Poll::Ready(delete.as_mut().poll(cx).is_ready()))
                .await;
        assert!(!done_at_once, "nobody waited for the answer");
    }

    // The account is deleted all the same, and never answered from memory afterwards.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while db
        .list_users()
        .await
        .expect("users")
        .iter()
        .any(|u| u.id == user.id)
    {
        assert!(std::time::Instant::now() < deadline, "the delete never ran");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    // The row is gone; the task empties the memory right after its commit.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(
        db.get_user_session(user.id)
            .await
            .expect("session")
            .is_none(),
        "a deleted account must not stay signed in"
    );
}

#[tokio::test]
async fn a_signed_in_user_is_forgotten_as_soon_as_the_account_changes() {
    let db = Database::connect_in_memory().await.expect("connect");
    let user = db
        .create_user("nora", "Nora", "password-123", UserRole::Member)
        .await
        .expect("user");
    // Twice: the second answer comes from memory and must say the same.
    let (first, epoch) = db
        .get_user_session(user.id)
        .await
        .expect("session")
        .expect("found");
    let (again, same_epoch) = db
        .get_user_session(user.id)
        .await
        .expect("session")
        .expect("found");
    assert_eq!((first.id, epoch), (again.id, same_epoch));
    assert!(first.show_night_mode_tracks);

    db.update_user_preferences(user.id, night_mode(false).into())
        .await
        .expect("preferences");
    let (changed, _) = db
        .get_user_session(user.id)
        .await
        .expect("session")
        .expect("found");
    assert!(
        !changed.show_night_mode_tracks,
        "a preference shows at once"
    );

    db.update_user_password(user.id, "another-password-1")
        .await
        .expect("password");
    let (_, new_epoch) = db
        .get_user_session(user.id)
        .await
        .expect("session")
        .expect("found");
    assert_ne!(new_epoch, epoch, "old sessions end with the old password");

    assert!(db.delete_user(user.id).await.expect("delete"));
    assert!(
        db.get_user_session(user.id)
            .await
            .expect("session")
            .is_none()
    );
}

#[tokio::test]
async fn watched_series_from_the_users_history_match_the_per_series_check() {
    let db = Database::connect_in_memory().await.expect("connect");
    let library = db
        .create_library("Séries", LibraryKind::Shows, "/series")
        .await
        .expect("library");
    let user = db
        .create_user("sam", "Sam", "password-123", UserRole::Admin)
        .await
        .expect("user");
    let other = db
        .create_user("nora", "Nora", "password-123", UserRole::Member)
        .await
        .expect("user");

    // Four series of two episodes: untouched, half watched, started but not finished,
    // fully watched. And one without any episode.
    let mut series_ids = Vec::new();
    let mut episodes = Vec::new();
    for n in 0..5 {
        let mut series = sample_movie(library.id, &format!("Show {n}"), 2020, "");
        series.kind = MediaKind::Series;
        db.upsert_media_item(&series).await.expect("series");
        series_ids.push(series.id);
        if n == 4 {
            continue;
        }
        let mut season = sample_movie(library.id, "Season 1", 2020, "");
        season.kind = MediaKind::Season;
        season.parent_id = Some(series.id);
        season.season_number = Some(1);
        db.upsert_media_item(&season).await.expect("season");
        let mut pair = Vec::new();
        for e in 1..=2 {
            let mut episode = sample_movie(library.id, &format!("Episode {e}"), 2020, "");
            episode.kind = MediaKind::Episode;
            episode.parent_id = Some(season.id);
            episode.season_number = Some(1);
            episode.episode_number = Some(e);
            db.upsert_media_item(&episode).await.expect("episode");
            pair.push(episode.id);
        }
        episodes.push(pair);
    }
    let watch = |who: Uuid, episode: Uuid, completed: bool| WatchProgress {
        user_id: who,
        media_item_id: episode,
        position_seconds: 100,
        duration_seconds: 1200,
        completed,
        last_watched_at: Utc::now(),
    };
    for progress in [
        watch(user.id, episodes[1][0], true),
        watch(user.id, episodes[2][0], true),
        watch(user.id, episodes[2][1], false),
        watch(user.id, episodes[3][0], true),
        watch(user.id, episodes[3][1], true),
        // Someone else finishing a series changes nothing for this user.
        watch(other.id, episodes[0][0], true),
        watch(other.id, episodes[0][1], true),
    ] {
        db.upsert_watch_progress(&progress).await.expect("progress");
    }

    for who in [user.id, other.id] {
        let from_history = db.list_watched_series(who).await.expect("history");
        let per_series = db
            .are_series_watched(who, &series_ids)
            .await
            .expect("per series");
        assert_eq!(from_history, per_series);
    }
    let mine = db.list_watched_series(user.id).await.expect("history");
    assert_eq!(mine.into_iter().collect::<Vec<_>>(), [series_ids[3]]);
}

#[tokio::test]
async fn tmdb_rating_and_votes_are_stored_without_touching_the_rest() {
    let db = Database::connect_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies, "/media/votes")
        .await
        .unwrap();
    let mut endgame = sample_movie(lib.id, "Avengers: Endgame", 2019, "Part of the journey.");
    endgame.rating = Some(8.2);
    db.upsert_media_item(&endgame).await.unwrap();

    db.set_tmdb_rating(endgame.id, 8.247, 29_653).await.unwrap();

    let saved = db.get_media_item(endgame.id).await.unwrap().unwrap();
    assert_eq!(saved.rating, Some(8.247));
    assert_eq!(saved.rating_votes, Some(29_653));
    assert_eq!(saved.title, "Avengers: Endgame");
    assert_eq!(saved.overview.as_deref(), Some("Part of the journey."));
}

#[tokio::test]
async fn first_admin_is_created_once_even_when_two_setups_race() {
    // A file database, like a real install: several pool connections, so the two setups can
    // really run side by side (the in-memory database has a single connection).
    let dir = tempdir().expect("create temp dir");
    let url = format!("sqlite://{}", dir.path().join("caramel.db").display());
    let db = Database::connect(&url).await.expect("connect file db");

    // Both setups saw "no user yet" and hash their password at the same time.
    let (a, b) = tokio::join!(
        db.create_first_admin("alice", "Alice", "first-password"),
        db.create_first_admin("mallory", "Mallory", "other-password"),
    );
    let created = [a.expect("first setup"), b.expect("second setup")];
    assert_eq!(
        created.iter().filter(|user| user.is_some()).count(),
        1,
        "exactly one setup may create the admin account"
    );
    assert_eq!(db.list_users().await.expect("list users").len(), 1);

    // Later attempts are refused too, and ordinary account creation still works.
    assert!(
        db.create_first_admin("late", "Late", "third-password")
            .await
            .expect("late setup")
            .is_none()
    );
    db.create_user("bob", "Bob", "secret-pass", UserRole::Member)
        .await
        .expect("create member");
}

#[tokio::test]
async fn original_language_is_kept_and_missing_ones_are_listed() {
    // CAR-313: the web player starts in a title's original language (from TMDB).
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let library = db
        .create_library("Movies", LibraryKind::Movies, "/media/movies")
        .await
        .expect("library");
    let mut matched = sample_movie(library.id, "Parasite", 2019, "A family.");
    matched.tmdb_id = Some(496_243);
    let unmatched = sample_movie(library.id, "Home video", 2020, "Holidays.");
    db.upsert_media_item(&matched).await.expect("matched");
    db.upsert_media_item(&unmatched).await.expect("unmatched");

    assert_eq!(db.get_original_language(matched.id).await.unwrap(), None);
    // Only titles matched on TMDB can get one.
    assert_eq!(
        db.list_titles_without_original_language(library.id)
            .await
            .unwrap(),
        vec![matched.id]
    );

    db.set_original_language(matched.id, Some("ko"))
        .await
        .unwrap();
    assert_eq!(
        db.get_original_language(matched.id)
            .await
            .unwrap()
            .as_deref(),
        Some("ko")
    );
    assert!(
        db.list_titles_without_original_language(library.id)
            .await
            .unwrap()
            .is_empty()
    );
    // A rescan saves the item again: the language stays.
    db.upsert_media_item(&matched).await.expect("rescan");
    assert_eq!(
        db.get_original_language(matched.id)
            .await
            .unwrap()
            .as_deref(),
        Some("ko")
    );
}

/// Migration 0025 (CAR-388): files whose tracks carry a raw QuickTime code are read again at the
/// next scan, the others are not.
#[tokio::test]
async fn files_with_raw_quicktime_codes_are_read_again() {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Films", LibraryKind::Movies, "/media/movies")
        .await
        .expect("library");
    let movie = sample_movie(lib.id, "Clip", 2020, "");
    db.upsert_media_item(&movie).await.expect("movie");
    let mut files = Vec::new();
    for (path, codec, channels, read_again) in [
        ("/media/movies/a.mov", "sowt", 2, true),
        ("/media/movies/b.mkv", "V_PRORES", 2, true),
        ("/media/movies/c.mov", "raw ", 2, true),
        ("/media/movies/d.mov", "pcm_s16le", 2, false),
        ("/media/movies/e.mkv", "flac", 8, false),
        // What was stored for 96 kHz sound.
        ("/media/movies/f.mov", "alac", 1_089_957_888, true),
        ("/media/movies/g.mov", "aac", 1_089_957_888, true),
    ] {
        let file = playback_file(&movie, path);
        let mut track = playback_track(&file, TrackKind::Audio, None);
        track.codec = codec.to_owned();
        track.channels = Some(channels);
        db.upsert_media_file(&file).await.expect("file");
        db.replace_media_tracks(file.id, &[track])
            .await
            .expect("track");
        files.push((path, read_again));
    }
    sqlx::raw_sql(include_str!("../migrations/0025_quicktime_codec_names.sql"))
        .execute(db.pool())
        .await
        .expect("migration");
    for (path, read_again) in files {
        let modified_at: String =
            sqlx::query_scalar("SELECT modified_at FROM media_files WHERE path = ?")
                .bind(path)
                .fetch_one(db.pool())
                .await
                .expect("modified_at");
        assert_eq!(modified_at.starts_with("1970-"), read_again, "{path}");
    }
}
