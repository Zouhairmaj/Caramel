use chrono::{Duration, Utc};
use tempfile::tempdir;
use uuid::Uuid;

use caramel_core::{
    CaramelError, CreditRole, HdrFormat, LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack,
    PersonCredit, TrackKind, UserRole, WatchProgress,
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
        .create_user("Zouhair", "Zouhair", "super-secret-123", UserRole::Admin)
        .await
        .expect("create admin");
    assert_eq!(admin.role, UserRole::Admin);
    assert!(db.has_any_user().await.expect("has_any_user true"));

    // Case-insensitive username lookup
    let found = db
        .get_user_by_username("zouhair")
        .await
        .expect("get user")
        .expect("user exists");
    assert_eq!(found.id, admin.id);

    // Duplicate username (case-insensitive) fails with Conflict
    let dup = db
        .create_user("ZOUHAIR", "Dup", "another-pass", UserRole::Member)
        .await
        .expect_err("duplicate username should conflict");
    assert!(matches!(dup, CaramelError::Conflict(_)));

    // Authenticate valid & invalid passwords
    let (authed, epoch) = db
        .authenticate_user("zouhair", "super-secret-123", ())
        .await
        .expect("auth valid")
        .expect("should authenticate");
    assert_eq!(authed.id, admin.id);
    assert_eq!(epoch, 0, "a new account starts at session epoch 0");

    assert!(
        db.authenticate_user("zouhair", "wrong-password", ())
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
