//! "Zero N+1" guard: counts the SQL queries each main route runs (web and Jellyfin API)
//! and fails
//!
//! - if that number grows with the size of the library (one query per title, per file or
//!   per episode: the classic N+1);
//! - or if it goes over the budget written next to the route.
//!
//! Counting: `sqlx` publishes each executed query as a `tracing` event with the target
//! `sqlx::query` (DEBUG level by default). These events come from the worker thread of the
//! SQLite connection, not from the task of the HTTP request: a global subscriber counts
//! them, only while a measured request is running. The in-memory database has a single
//! connection and the test is alone in this binary, so nothing else slips in.
//!
//! Each measurement starts from a fresh server: the catalogue's memory caches are empty,
//! so the worst case is measured (first display after a change).

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{
    CreditRole, HdrFormat, LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack, PersonCredit,
    TrackKind, User, UserRole, WatchProgress,
};
use caramel_db::Database;
use caramel_server::auth::issue_session_token;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use tower::ServiceExt;
use tracing::field::{Field, Visit};
use tracing_subscriber::filter::Targets;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use uuid::Uuid;

const PASSWORD: &str = "admin-password-1";

/// Small and large library: `n` films (each in its own collection) and `n` series of
/// `n` seasons of `n` episodes. Everything counted per title, season, episode, file or
/// collection therefore grows between the two; tracks, genres and credits per title stay
/// fixed.
const SMALL: usize = 2;
const LARGE: usize = 7;

// ---------------------------------------------------------------------------------------
// SQL query counter
// ---------------------------------------------------------------------------------------

static ARMED: AtomicBool = AtomicBool::new(false);
static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Keeps the summary of each `sqlx` query seen during a measurement.
struct SqlRecorder;

#[derive(Default)]
struct SqlText {
    summary: String,
    statement: String,
}

impl Visit for SqlText {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "summary" => value.clone_into(&mut self.summary),
            "db.statement" => value.clone_into(&mut self.statement),
            _ => {}
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if matches!(field.name(), "summary" | "db.statement") {
            self.record_str(field, &format!("{value:?}"));
        }
    }
}

impl<S: tracing::Subscriber> Layer<S> for SqlRecorder {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        if event.metadata().target() != "sqlx::query" || !ARMED.load(Ordering::SeqCst) {
            return;
        }
        let mut text = SqlText::default();
        event.record(&mut text);
        let full = if text.statement.trim().is_empty() {
            text.summary
        } else {
            text.statement
        };
        let one_line = full.split_whitespace().collect::<Vec<_>>().join(" ");
        SEEN.lock().unwrap().push(one_line);
    }
}

fn install_recorder() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        // Only the `sqlx::query` target is on: the rest of the code pays nothing.
        let only_sql = Targets::new().with_target("sqlx::query", tracing::Level::TRACE);
        let subscriber = tracing_subscriber::registry().with(SqlRecorder.with_filter(only_sql));
        tracing::subscriber::set_global_default(subscriber).expect("a single global subscriber");
    });
}

// ---------------------------------------------------------------------------------------
// Test library
// ---------------------------------------------------------------------------------------

fn top_level_kind(kind: MediaKind) -> bool {
    matches!(kind, MediaKind::Movie | MediaKind::Series)
}

fn item(library: Uuid, parent: Option<Uuid>, kind: MediaKind, title: &str, n: i32) -> MediaItem {
    // Seasons and episodes added the day before: "recently added" in /api/v1/home keeps
    // the last 24 additions of any kind before dropping episodes, and would be empty.
    let now = if top_level_kind(kind) {
        Utc::now()
    } else {
        Utc::now() - chrono::Duration::days(1)
    };
    // Poster and backdrop for films and series: the hero and "discover" require them.
    let top_level = top_level_kind(kind);
    MediaItem {
        id: Uuid::new_v4(),
        library_id: library,
        parent_id: parent,
        kind,
        title: title.to_owned(),
        sort_title: title.to_lowercase(),
        original_title: None,
        year: Some(2020),
        season_number: matches!(kind, MediaKind::Season | MediaKind::Episode).then_some(1),
        episode_number: (kind == MediaKind::Episode).then_some(n),
        overview: Some(format!("About {title}.")),
        tagline: None,
        runtime_seconds: Some(3_000),
        rating: Some(7.5),
        rating_votes: Some(1_000),
        tmdb_id: None,
        imdb_id: None,
        poster_path: top_level.then(|| format!("{title}_poster.webp")),
        backdrop_path: top_level.then(|| format!("{title}_backdrop.webp")),
        logo_path: None,
        release_date: None,
        added_at: now,
        updated_at: now,
    }
}

fn track(file_id: Uuid, index: i32, kind: TrackKind, codec: &str) -> MediaTrack {
    MediaTrack {
        id: Uuid::new_v4(),
        media_file_id: file_id,
        stream_index: index,
        kind,
        codec: codec.to_owned(),
        language: Some("fre".to_owned()),
        title: None,
        is_default: true,
        is_forced: false,
        width: (kind == TrackKind::Video).then_some(3840),
        height: (kind == TrackKind::Video).then_some(2160),
        hdr_format: (kind == TrackKind::Video).then_some(HdrFormat::Hdr10),
        dv_profile: None,
        channels: (kind == TrackKind::Audio).then_some(6),
        bitrate_bps: None,
        atmos: false,
        external_path: None,
    }
}

/// A file and its 3 tracks. With `dir`, the file is written there (4 KiB), so that Direct Play
/// can send it; otherwise the path does not exist and no measured route reads the disk.
async fn add_file(db: &Database, item: &MediaItem, dir: Option<&std::path::Path>) -> Uuid {
    let id = Uuid::new_v4();
    let path = match dir {
        Some(dir) => {
            let path = dir.join(format!("{id}.mkv"));
            std::fs::write(&path, [0u8; 4096]).expect("film file");
            path.to_string_lossy().into_owned()
        }
        None => format!("/nonexistent/{}.mkv", item.id),
    };
    let file = MediaFile {
        id,
        media_item_id: item.id,
        path,
        size_bytes: 4096,
        container: "mkv".to_owned(),
        duration_seconds: Some(3_000.0),
        bitrate_bps: Some(20_000_000),
        modified_at: Utc::now(),
        created_at: Utc::now(),
    };
    db.upsert_media_file(&file).await.expect("file");
    db.replace_media_tracks(
        file.id,
        &[
            track(file.id, 0, TrackKind::Video, "hevc"),
            track(file.id, 1, TrackKind::Audio, "eac3"),
            track(file.id, 2, TrackKind::Subtitle, "srt"),
        ],
    )
    .await
    .expect("tracks");
    file.id
}

async fn add_details(db: &Database, item: &MediaItem) {
    let genres = vec!["Drama".to_owned(), "Science Fiction".to_owned()];
    db.replace_media_genres(item.id, &genres)
        .await
        .expect("genres");
    let credit = |name: &str, role, order| PersonCredit {
        id: Uuid::new_v4(),
        media_item_id: item.id,
        person_name: format!("{name} {}", item.title),
        role,
        character_name: (role == CreditRole::Actor).then(|| "Rôle".to_owned()),
        profile_path: None,
        display_order: order,
    };
    db.replace_media_credits(
        item.id,
        &[
            credit("Réalisateur", CreditRole::Director, 0),
            credit("Acteur", CreditRole::Actor, 1),
            credit("Actrice", CreditRole::Actor, 2),
        ],
    )
    .await
    .expect("credits");
}

async fn progress(db: &Database, user: Uuid, item: Uuid, completed: bool) {
    db.upsert_watch_progress(&WatchProgress {
        user_id: user,
        media_item_id: item,
        position_seconds: if completed { 3_000 } else { 900 },
        duration_seconds: 3_000,
        completed,
        last_watched_at: Utc::now(),
    })
    .await
    .expect("progress");
}

/// The library of a given size, built once: each measurement puts a fresh server
/// in front of it (empty caches).
struct Library {
    db: Database,
    admin: User,
    movie: Uuid,
    /// The film Direct Play sends, and its file.
    direct_play_item: Uuid,
    direct_play_file: Uuid,
    /// A film with two versions on disk.
    two_versions: Uuid,
    series: Uuid,
    season: Uuid,
    /// Holds the films' files on disk.
    _films_dir: tempfile::TempDir,
}

/// What a route needs to know to build its address.
struct Fixture {
    jf_user: String,
    movie: Uuid,
    direct_play_item: Uuid,
    direct_play_file: Uuid,
    /// A film with two versions on disk.
    two_versions: Uuid,
    series: Uuid,
    season: Uuid,
}

/// `n` films (file, tracks, genres, credits, one collection each, half of them watched) and
/// `n` series of `n` seasons of `n` episodes (episodes with files; in season 1, the
/// first one watched, the second one started).
async fn library(n: usize) -> Library {
    let db = Database::connect_in_memory()
        .await
        .expect("in-memory database");
    let admin = db
        .create_user("owner", "Owner", PASSWORD, UserRole::Admin)
        .await
        .expect("admin");
    let films_dir = tempfile::tempdir().expect("films folder");
    let films = db
        .create_library(
            "Films",
            LibraryKind::Movies,
            films_dir.path().to_str().expect("UTF-8 temp path"),
        )
        .await
        .expect("films library")
        .id;
    let shows = db
        .create_library("Séries", LibraryKind::Shows, "/nonexistent/series")
        .await
        .expect("series library")
        .id;
    let mut first_movie = None;
    for i in 0..n {
        let movie = item(films, None, MediaKind::Movie, &format!("Film {i}"), 0);
        db.upsert_media_item(&movie).await.expect("film");
        add_file(&db, &movie, None).await;
        add_details(&db, &movie).await;
        let collection = db
            .upsert_collection(&format!("Saga {i}"), None, None)
            .await
            .expect("collection");
        db.add_item_to_collection(collection.id, movie.id, 0)
            .await
            .expect("in the collection");
        progress(&db, admin.id, movie.id, i % 2 == 0).await;
        first_movie.get_or_insert(movie.id);
    }

    let mut first_series = None;
    let mut first_season = None;
    for i in 0..n {
        let series = item(shows, None, MediaKind::Series, &format!("Série {i}"), 0);
        db.upsert_media_item(&series).await.expect("series");
        add_details(&db, &series).await;
        first_series.get_or_insert(series.id);
        for s in 1..=i32::try_from(n).unwrap() {
            let mut season = item(shows, Some(series.id), MediaKind::Season, "Saison", 0);
            season.season_number = Some(s);
            db.upsert_media_item(&season).await.expect("season");
            first_season.get_or_insert(season.id);
            for e in 1..=n {
                let e = i32::try_from(e).unwrap();
                let mut episode = item(
                    shows,
                    Some(season.id),
                    MediaKind::Episode,
                    &format!("É{e}"),
                    e,
                );
                episode.season_number = Some(s);
                db.upsert_media_item(&episode).await.expect("episode");
                add_file(&db, &episode, None).await;
                if s == 1 && e <= 2 {
                    progress(&db, admin.id, episode.id, e == 1).await;
                }
            }
        }
    }

    // One more film, whose file is on disk: Direct Play sends it. The other films' files do
    // not exist, so that their pages read nothing from the disk.
    let played = item(films, None, MediaKind::Movie, "Direct Play", 0);
    db.upsert_media_item(&played).await.expect("played film");
    let direct_play_file = add_file(&db, &played, Some(films_dir.path())).await;
    // And one with two versions: by title id, Direct Play ranks them by their tracks.
    let two_versions = item(films, None, MediaKind::Movie, "Two Versions", 0);
    db.upsert_media_item(&two_versions)
        .await
        .expect("two-version film");
    add_file(&db, &two_versions, Some(films_dir.path())).await;
    add_file(&db, &two_versions, Some(films_dir.path())).await;

    Library {
        db,
        admin,
        movie: first_movie.expect("at least one film"),
        direct_play_item: played.id,
        direct_play_file,
        two_versions: two_versions.id,
        series: first_series.expect("at least one series"),
        season: first_season.expect("at least one season"),
        _films_dir: films_dir,
    }
}

// ---------------------------------------------------------------------------------------
// Measured routes
// ---------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Api {
    Web,
    Jellyfin,
}

struct Route {
    name: &'static str,
    api: Api,
    /// Maximum number of SQL queries on the first call (empty caches): the number measured
    /// on 2026-12-10, plus a margin of 2. A route that needs more must justify it here.
    budget: usize,
    uri: fn(&Fixture) -> String,
}

fn jf(id: Uuid) -> String {
    id.simple().to_string()
}

#[rustfmt::skip]
fn routes() -> Vec<Route> {
    vec![
        Route { name: "web home", api: Api::Web, budget: 22,
            uri: |_| "/api/v1/home".into() },
        Route { name: "web home, hero", api: Api::Web, budget: 21,
            uri: |_| "/api/v1/home/featured".into() },
        Route { name: "web home, discover", api: Api::Web, budget: 15,
            uri: |_| "/api/v1/home/discover".into() },
        Route { name: "web list (cards)", api: Api::Web, budget: 14,
            uri: |_| "/api/v1/media?limit=2000&fields=card".into() },
        Route { name: "web list (full)", api: Api::Web, budget: 13,
            uri: |_| "/api/v1/media?limit=2000".into() },
        Route { name: "web film page", api: Api::Web, budget: 9,
            uri: |f| format!("/api/v1/media/{}", f.movie) },
        Route { name: "web series page", api: Api::Web, budget: 13,
            uri: |f| format!("/api/v1/media/{}", f.series) },
        Route { name: "web related titles", api: Api::Web, budget: 14,
            uri: |f| format!("/api/v1/media/{}/related", f.movie) },
        Route { name: "web search", api: Api::Web, budget: 13,
            uri: |_| "/api/v1/search?q=a".into() },
        Route { name: "web collections", api: Api::Web, budget: 3,
            uri: |_| "/api/v1/collections".into() },
        Route { name: "jellyfin views", api: Api::Jellyfin, budget: 4,
            uri: |f| format!("/Users/{}/Views", f.jf_user) },
        Route { name: "jellyfin films", api: Api::Jellyfin, budget: 8,
            uri: |f| format!("/Users/{}/Items?IncludeItemTypes=Movie&Recursive=true&Fields=Overview,Genres,People,MediaSources,MediaStreams", f.jf_user) },
        Route { name: "jellyfin series", api: Api::Jellyfin, budget: 7,
            uri: |f| format!("/Users/{}/Items?IncludeItemTypes=Series&Recursive=true&Fields=Overview,Genres,People", f.jf_user) },
        Route { name: "jellyfin latest", api: Api::Jellyfin, budget: 7,
            uri: |f| format!("/Users/{}/Items/Latest?Limit=50", f.jf_user) },
        Route { name: "jellyfin resume", api: Api::Jellyfin, budget: 8,
            uri: |f| format!("/Users/{}/Items/Resume", f.jf_user) },
        Route { name: "jellyfin film page", api: Api::Jellyfin, budget: 9,
            uri: |f| format!("/Users/{}/Items/{}", f.jf_user, jf(f.movie)) },
        Route { name: "jellyfin series page", api: Api::Jellyfin, budget: 8,
            uri: |f| format!("/Users/{}/Items/{}", f.jf_user, jf(f.series)) },
        Route { name: "jellyfin seasons", api: Api::Jellyfin, budget: 6,
            uri: |f| format!("/Shows/{}/Seasons?UserId={}", jf(f.series), f.jf_user) },
        Route { name: "jellyfin episodes", api: Api::Jellyfin, budget: 8,
            uri: |f| format!("/Shows/{}/Episodes?UserId={}&SeasonId={}&Fields=MediaSources", jf(f.series), f.jf_user, jf(f.season)) },
        Route { name: "jellyfin next up", api: Api::Jellyfin, budget: 5,
            uri: |f| format!("/Shows/NextUp?UserId={}&Limit=50", f.jf_user) },
        // Direct Play runs at the start and at every seek (`CAR-309`). By file id (the web
        // `streamUrl`, a Jellyfin `MediaSourceId`) it is one query, kept with no margin: a
        // second one would be a regression. By title id (older links, apps without
        // `MediaSourceId`): 3 queries, 4 when the title has several versions (was 6 + 1 per
        // version until 2026-12-13).
        Route { name: "web direct play, file id", api: Api::Web, budget: 1,
            uri: |f| format!("/api/v1/stream/{}", f.direct_play_file) },
        Route { name: "web direct play, title id", api: Api::Web, budget: 4,
            uri: |f| format!("/api/v1/stream/{}", f.direct_play_item) },
        Route { name: "web direct play, 2 versions", api: Api::Web, budget: 4,
            uri: |f| format!("/api/v1/stream/{}", f.two_versions) },
        Route { name: "jellyfin direct play, source", api: Api::Jellyfin, budget: 1,
            uri: |f| format!("/Videos/{}/stream?static=true&MediaSourceId={}", jf(f.direct_play_item), f.direct_play_file) },
        Route { name: "jellyfin direct play, title", api: Api::Jellyfin, budget: 4,
            uri: |f| format!("/Videos/{}/stream?static=true", jf(f.direct_play_item)) },
    ]
}

/// Runs the route on a fresh server and returns the SQL queries it made.
async fn measure(route: &Route, lib: &Library) -> Vec<String> {
    let state = AppState::for_tests(lib.db.clone());
    // Token signed directly: a password sign-in costs a second in debug builds.
    let token = issue_session_token(&state, &lib.admin)
        .await
        .expect("session token");
    let app = build_router(state);
    let fx = Fixture {
        jf_user: jf(lib.admin.id),
        movie: lib.movie,
        direct_play_item: lib.direct_play_item,
        direct_play_file: lib.direct_play_file,
        two_versions: lib.two_versions,
        series: lib.series,
        season: lib.season,
    };
    let uri = (route.uri)(&fx);
    let builder = Request::builder().method(Method::GET).uri(&uri);
    let builder = match route.api {
        Api::Web => builder.header(header::AUTHORIZATION, format!("Bearer {token}")),
        Api::Jellyfin => builder.header(
            "X-Emby-Authorization",
            format!(r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="abc", Version="8.0", Token="{token}""#),
        ),
    };
    let request = builder.body(Body::empty()).unwrap();

    SEEN.lock().unwrap().clear();
    ARMED.store(true, Ordering::SeqCst);
    let res = app.oneshot(request).await.unwrap();
    let status = res.status();
    let _ = res.into_body().collect().await.unwrap();
    ARMED.store(false, Ordering::SeqCst);
    assert_eq!(status, StatusCode::OK, "{}: GET {uri}", route.name);
    std::mem::take(&mut *SEEN.lock().unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn main_routes_keep_a_fixed_number_of_sql_queries() {
    install_recorder();
    let mut report = String::new();
    let mut failures = Vec::new();
    let small_library = library(SMALL).await;
    let large_library = library(LARGE).await;
    for route in routes() {
        let small = measure(&route, &small_library).await;
        let large = measure(&route, &large_library).await;
        let _ = writeln!(
            report,
            "{:<28} {:>3} queries ({SMALL} titles) {:>3} queries ({LARGE} titles), budget {}",
            route.name,
            small.len(),
            large.len(),
            route.budget
        );
        if large.len() > small.len() {
            let mut detail = format!(
                "{}: N+1, {} queries with {SMALL} titles but {} with {LARGE}. Queries (large library):",
                route.name,
                small.len(),
                large.len()
            );
            for sql in &large {
                let _ = write!(detail, "\n    {sql}");
            }
            failures.push(detail);
        } else if large.len() > route.budget {
            let mut detail = format!(
                "{}: {} queries, budget {}. Queries:",
                route.name,
                large.len(),
                route.budget
            );
            for sql in &large {
                let _ = write!(detail, "\n    {sql}");
            }
            failures.push(detail);
        }
    }
    println!("{report}");
    assert!(
        failures.is_empty(),
        "Too many SQL queries:\n{report}\n{}",
        failures.join("\n\n")
    );
}
