//! Metadata enrichment and person photos against a fake TMDB on this machine (CAR-277):
//! a scan fills a film and a series, the next scans fill what older versions did not store
//! (release date, vote count, genres), Settings' language change translates the texts, a
//! person photo is fetched once and kept, and a TMDB outage leaves titles untouched without
//! a request per title.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{Request, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use caramel_core::{Library, LibraryKind, MediaFile, MediaItem, MediaKind};
use caramel_db::Database;
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::json;
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

use super::*;
use crate::state::AppState;

/// Requests the fake TMDB received (path only) and whether it answers at all.
#[derive(Clone, Default)]
struct FakeTmdb {
    hits: Arc<StdMutex<Vec<String>>>,
    down: bool,
}

impl FakeTmdb {
    fn hits(&self) -> Vec<String> {
        self.hits.lock().expect("hits lock").clone()
    }

    fn count(&self, prefix: &str) -> usize {
        self.hits().iter().filter(|h| h.starts_with(prefix)).count()
    }
}

fn french(q: &HashMap<String, String>) -> bool {
    q.get("language").is_some_and(|l| l.starts_with("fr"))
}

fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 255) as u8, (y % 255) as u8, 120])
    });
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image)
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .expect("encode jpeg");
    out.into_inner()
}

async fn movie_details(
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if id != 157_336 {
        return StatusCode::NOT_FOUND.into_response();
    }
    let (title, overview) = if french(&q) {
        (
            "Interstellaire",
            "Une équipe d'explorateurs voyage à travers un trou de ver.",
        )
    } else {
        (
            "Interstellar",
            "A team of explorers travel through a wormhole in space.",
        )
    };
    axum::Json(json!({
        "id": 157336,
        "imdb_id": "tt0816692",
        "title": title,
        "original_title": "Interstellar",
        "original_language": "en",
        "release_date": "2014-11-05",
        "overview": overview,
        "tagline": "Mankind was born on Earth. It was never meant to die here.",
        "runtime": 169,
        "genres": [{ "id": 12, "name": "Adventure" }, { "id": 878, "name": "Science Fiction" }],
        "vote_average": 8.4,
        "vote_count": 37200,
        "poster_path": "/interstellar_poster.jpg",
        "backdrop_path": "/interstellar_backdrop.jpg",
        "credits": {
            "cast": [{
                "id": 10297,
                "name": "Matthew McConaughey",
                "character": "Cooper",
                "profile_path": "/mcconaughey.jpg",
                "order": 0
            }, {
                "id": 1813,
                "name": "Anne Hathaway",
                "character": "Brand",
                "profile_path": "/brokenphoto.jpg",
                "order": 1
            }],
            "crew": []
        }
    }))
    .into_response()
}

async fn tv_details(
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if id != 83_867 {
        return StatusCode::NOT_FOUND.into_response();
    }
    let overview = if french(&q) {
        "Cassian Andor devient un héros rebelle."
    } else {
        "Cassian Andor embarks on a path destined to turn him into a rebel hero."
    };
    axum::Json(json!({
        "id": 83867,
        "name": "Andor",
        "original_name": "Andor",
        "original_language": "en",
        "first_air_date": "2022-09-21",
        "overview": overview,
        "episode_run_time": [45],
        "genres": [{ "id": 18, "name": "Drama" }],
        "vote_average": 8.3,
        "vote_count": 1500,
        "poster_path": "/andor_poster.jpg",
        "backdrop_path": "/andor_backdrop.jpg",
        "external_ids": { "imdb_id": "tt9253284" },
        "credits": { "cast": [], "crew": [] }
    }))
    .into_response()
}

fn youtube(key: &str, kind: &str, lang: &str) -> serde_json::Value {
    json!({
        "key": key,
        "site": "YouTube",
        "type": kind,
        "name": format!("{kind} ({lang})"),
        "official": true,
        "iso_639_1": lang,
        "size": 1080
    })
}

/// Interstellar has an English and a French trailer (the French one only when French
/// videos are asked for, as TMDB does), plus a featurette.
async fn movie_videos(
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if id != 157_336 {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut results = vec![
        youtube("featurette1", "Featurette", "en"),
        youtube("zSWdZVtXT7E", "Trailer", "en"),
    ];
    if q.get("include_video_language")
        .is_some_and(|l| l.split(',').any(|l| l == "fr"))
    {
        results.push(youtube("frTrailer01", "Trailer", "fr"));
    }
    axum::Json(json!({ "id": id, "results": results })).into_response()
}

/// Andor has only a teaser.
async fn tv_videos(AxumPath(id): AxumPath<i64>) -> Response {
    if id != 83_867 {
        return StatusCode::NOT_FOUND.into_response();
    }
    axum::Json(json!({ "id": id, "results": [youtube("andorTeaser", "Teaser", "en")] }))
        .into_response()
}

/// Starts the fake TMDB and points this thread's TMDB clients at it.
async fn start_fake_tmdb(down: bool) -> FakeTmdb {
    let fake = FakeTmdb {
        hits: Arc::default(),
        down,
    };
    let picture = jpeg(400, 600);
    let app = Router::new()
        .route(
            "/3/search/movie",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                let found = q
                    .get("query")
                    .is_some_and(|t| t.to_lowercase().contains("interstellar"));
                axum::Json(if found {
                    json!({ "results": [{
                        "id": 157336,
                        "title": "Interstellar",
                        "original_title": "Interstellar",
                        "release_date": "2014-11-05",
                        "poster_path": "/interstellar_poster.jpg"
                    }]})
                } else {
                    json!({ "results": [] })
                })
            }),
        )
        .route("/3/movie/{id}", get(movie_details))
        .route("/3/movie/{id}/videos", get(movie_videos))
        .route("/3/tv/{id}/videos", get(tv_videos))
        .route(
            "/3/search/tv",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                let found = q
                    .get("query")
                    .is_some_and(|t| t.to_lowercase().contains("andor"));
                axum::Json(if found {
                    json!({ "results": [{
                        "id": 83867,
                        "name": "Andor",
                        "original_name": "Andor",
                        "first_air_date": "2022-09-21"
                    }]})
                } else {
                    json!({ "results": [] })
                })
            }),
        )
        .route("/3/tv/{id}", get(tv_details))
        .route(
            "/3/tv/{id}/season/{season}",
            get(|AxumPath((id, season)): AxumPath<(i64, i32)>| async move {
                if id == 83_867 && season == 1 {
                    axum::Json(json!({
                        "season_number": 1,
                        "episodes": [
                            { "episode_number": 1, "name": "Kassa", "still_path": "/andor_s01e01.jpg" },
                            { "episode_number": 2, "name": "That Would Be Me", "still_path": null }
                        ]
                    }))
                    .into_response()
                } else {
                    StatusCode::NOT_FOUND.into_response()
                }
            }),
        )
        .route(
            "/t/p/{size}/{file}",
            get(move |AxumPath((_size, file)): AxumPath<(String, String)>| {
                // `brokenphoto.jpg` is not a picture: the conversion fails.
                let body = if file.starts_with("broken") {
                    b"not a picture".to_vec()
                } else {
                    picture.clone()
                };
                async move { (StatusCode::OK, body) }
            }),
        )
        .layer(axum::middleware::from_fn_with_state(
            fake.clone(),
            |State(fake): State<FakeTmdb>, uri: Uri, req: Request<Body>, next: axum::middleware::Next| async move {
                fake.hits.lock().expect("hits lock").push(uri.path().to_owned());
                if fake.down {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                next.run(req).await
            },
        ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake TMDB");
    let addr = listener.local_addr().expect("fake TMDB address");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve fake TMDB");
    });
    test_tmdb::set(format!("http://{addr}/3"), format!("http://{addr}/t/p"));
    fake
}

fn item(library: &Library, kind: MediaKind, title: &str, year: Option<i32>) -> MediaItem {
    let now = Utc::now();
    MediaItem {
        id: Uuid::new_v4(),
        library_id: library.id,
        parent_id: None,
        kind,
        title: title.to_owned(),
        sort_title: title.to_lowercase(),
        original_title: None,
        year,
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: None,
        rating: None,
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

async fn add_file(db: &Database, item: &MediaItem, path: &Path) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    std::fs::write(path, b"not a real video").expect("video file");
    let now = Utc::now();
    db.upsert_media_file(&MediaFile {
        id: Uuid::new_v4(),
        media_item_id: item.id,
        path: path.to_string_lossy().into_owned(),
        size_bytes: 16,
        container: "matroska".to_owned(),
        duration_seconds: Some(60.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    })
    .await
    .expect("file");
}

struct TmdbFixture {
    db: Database,
    library: Library,
    data_dir: PathBuf,
    film: MediaItem,
    series: MediaItem,
    episodes: Vec<MediaItem>,
    _dirs: (TempDir, TempDir),
}

/// A library with Interstellar (2014) and Andor (season 1, two episodes), and a server
/// with its own TMDB key.
async fn library_with_titles() -> TmdbFixture {
    let root = TempDir::new().expect("library dir");
    let data = TempDir::new().expect("data dir");
    let data_dir = data.path().to_path_buf();
    save_tmdb_api_key(&data_dir, &format!("test-key-{}", Uuid::new_v4())).expect("key");

    let db = Database::connect_in_memory().await.expect("db");
    let library = db
        .create_library(
            "Mixed",
            LibraryKind::Movies,
            root.path().to_str().expect("utf-8 path"),
        )
        .await
        .expect("library");
    let film = item(&library, MediaKind::Movie, "Interstellar", Some(2014));
    db.upsert_media_item(&film).await.expect("film");
    add_file(
        &db,
        &film,
        &root.path().join("Interstellar (2014)/Interstellar.mkv"),
    )
    .await;

    let series = item(&library, MediaKind::Series, "Andor", Some(2022));
    db.upsert_media_item(&series).await.expect("series");
    let mut season = item(&library, MediaKind::Season, "Season 1", None);
    season.parent_id = Some(series.id);
    season.season_number = Some(1);
    db.upsert_media_item(&season).await.expect("season");
    let mut episodes = Vec::new();
    for n in 1..=2 {
        let mut episode = item(&library, MediaKind::Episode, &format!("Episode {n}"), None);
        episode.parent_id = Some(season.id);
        episode.season_number = Some(1);
        episode.episode_number = Some(n);
        db.upsert_media_item(&episode).await.expect("episode");
        add_file(
            &db,
            &episode,
            &root
                .path()
                .join(format!("Andor/Season 01/Andor S01E0{n}.mkv")),
        )
        .await;
        episodes.push(episode);
    }
    TmdbFixture {
        db,
        library,
        data_dir,
        film,
        series,
        episodes,
        _dirs: (root, data),
    }
}

/// The router of a server on this library's data folder, and a signed-in owner's token.
async fn server(lib: &TmdbFixture) -> (Router, String) {
    // Made at run time: a password written in the source is reported by CodeQL, which
    // scans the unit tests under `src/`.
    let password = {
        use std::hash::{BuildHasher, Hasher};
        format!(
            "{:016x}",
            std::collections::hash_map::RandomState::new()
                .build_hasher()
                .finish()
        )
    };
    lib.db
        .create_user("owner", "Owner", &password, caramel_core::UserRole::Admin)
        .await
        .expect("owner");
    let app = crate::build_router(AppState::for_tests_with_data_dir(
        lib.db.clone(),
        lib.data_dir.clone(),
    ));
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "username": "owner", "password": password }).to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("response");
    let body = res.into_body().collect().await.expect("body").to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&body).expect("login json");
    let token = body["token"].as_str().expect("token").to_owned();
    (app, token)
}

async fn reload(db: &Database, id: Uuid) -> MediaItem {
    db.get_media_item(id).await.expect("load").expect("item")
}

async fn genres_of(db: &Database, id: Uuid) -> Vec<String> {
    db.list_media_genres_for_items(&[id])
        .await
        .expect("genres")
        .remove(&id)
        .unwrap_or_default()
}

#[tokio::test]
async fn a_scan_fills_films_and_series_from_tmdb() {
    let fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;

    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;

    let film = reload(&lib.db, lib.film.id).await;
    assert_eq!(film.tmdb_id, Some(157_336));
    assert_eq!(film.imdb_id.as_deref(), Some("tt0816692"));
    assert_eq!(
        film.overview.as_deref(),
        Some("A team of explorers travel through a wormhole in space.")
    );
    assert_eq!(film.release_date, Some("2014-11-05".to_owned()));
    assert_eq!(film.rating_votes, Some(37_200));
    let poster = film.poster_path.expect("poster cached");
    let poster_file = poster
        .strip_prefix("/api/v1/artwork/")
        .expect("artwork url");
    assert!(
        lib.data_dir
            .join("cache/artwork")
            .join(poster_file)
            .is_file(),
        "{poster}"
    );
    assert_eq!(
        genres_of(&lib.db, lib.film.id).await,
        ["Adventure", "Science Fiction"]
    );
    let credits = lib
        .db
        .list_media_credits(lib.film.id)
        .await
        .expect("credits");
    assert_eq!(credits.len(), 2);
    assert_eq!(credits[0].person_name, "Matthew McConaughey");

    let series = reload(&lib.db, lib.series.id).await;
    assert_eq!(series.tmdb_id, Some(83_867));
    assert_eq!(genres_of(&lib.db, lib.series.id).await, ["Drama"]);
    // Episode 1 has a TMDB still, episode 2 has none.
    assert!(
        reload(&lib.db, lib.episodes[0].id)
            .await
            .backdrop_path
            .is_some()
    );
    assert!(
        reload(&lib.db, lib.episodes[1].id)
            .await
            .backdrop_path
            .is_none()
    );

    // Nothing left to do: the next scan sends nothing to TMDB.
    let before = fake.hits().len();
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    let after: Vec<String> = fake.hits()[before..].to_vec();
    assert!(
        after.iter().all(|h| !h.starts_with("/3/search")),
        "titles searched again: {after:?}"
    );
}

#[tokio::test]
async fn later_scans_fill_what_older_versions_did_not_store() {
    let _fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;

    // A title enriched by an older Caramel: no release date, no vote count.
    let mut film = reload(&lib.db, lib.film.id).await;
    film.release_date = None;
    film.rating_votes = None;
    lib.db.upsert_media_item(&film).await.expect("save");
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    let film = reload(&lib.db, lib.film.id).await;
    assert_eq!(film.release_date, Some("2014-11-05".to_owned()));
    assert_eq!(film.rating_votes, Some(37_200));

    // CAR-313: stored by the first scan; a title enriched before gets it at the next one.
    assert_eq!(
        lib.db
            .get_original_language(lib.series.id)
            .await
            .unwrap()
            .as_deref(),
        Some("en")
    );
    lib.db
        .set_original_language(lib.film.id, None)
        .await
        .expect("forget");
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    assert_eq!(
        lib.db
            .get_original_language(lib.film.id)
            .await
            .unwrap()
            .as_deref(),
        Some("en")
    );

    // At start-up, without a scan: the vote count alone.
    let mut series = reload(&lib.db, lib.series.id).await;
    series.rating_votes = None;
    lib.db.upsert_media_item(&series).await.expect("save");
    backfill_rating_votes_for_all_libraries(&lib.db, &lib.data_dir).await;
    assert_eq!(
        reload(&lib.db, lib.series.id).await.rating_votes,
        Some(1500)
    );

    // Genres lost, then the TMDB key changes: they are asked for again.
    lib.db
        .replace_media_genres(lib.film.id, &[])
        .await
        .expect("clear genres");
    restart_genre_backfill_after_key_change(&lib.db, &lib.data_dir).await;
    assert_eq!(
        genres_of(&lib.db, lib.film.id).await,
        ["Adventure", "Science Fiction"]
    );
}

#[tokio::test]
async fn a_title_gone_from_tmdb_does_not_stop_the_original_language_backfill() {
    let fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;

    // Titles matched by an older Caramel: TMDB now answers 404 for all but the last one.
    for n in 0..3 {
        let mut film = item(&lib.library, MediaKind::Movie, &format!("Gone {n}"), None);
        film.tmdb_id = Some(9_000 + n);
        film.overview = Some("Matched long ago.".to_owned());
        lib.db.upsert_media_item(&film).await.expect("film");
    }
    let mut kept = item(&lib.library, MediaKind::Movie, "Still there", None);
    kept.tmdb_id = Some(157_336);
    kept.overview = Some("Matched long ago.".to_owned());
    lib.db.upsert_media_item(&kept).await.expect("film");

    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;

    // The titles after them still get theirs.
    assert_eq!(
        lib.db
            .get_original_language(kept.id)
            .await
            .unwrap()
            .as_deref(),
        Some("en")
    );

    // A 404 is an answer with no language: stored, so the next scan does not ask again.
    let before = fake.count("/3/movie/900");
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    assert_eq!(fake.count("/3/movie/900"), before);
}

#[tokio::test]
async fn changing_the_language_translates_the_texts() {
    let fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    let images_before = fake.count("/t/p/");

    set_metadata_language(&lib.data_dir, "fr").expect("language");
    translate_all_libraries(&lib.db, &lib.data_dir).await;

    let film = reload(&lib.db, lib.film.id).await;
    assert_eq!(film.title, "Interstellaire");
    assert_eq!(
        film.overview.as_deref(),
        Some("Une équipe d'explorateurs voyage à travers un trou de ver.")
    );
    assert_eq!(
        reload(&lib.db, lib.series.id).await.overview.as_deref(),
        Some("Cassian Andor devient un héros rebelle.")
    );
    // Texts only: no picture is downloaded again.
    assert_eq!(fake.count("/t/p/"), images_before);

    // Already in French: a second run asks TMDB nothing.
    let before = fake.hits().len();
    translate_all_libraries(&lib.db, &lib.data_dir).await;
    assert_eq!(fake.hits().len(), before);
}

#[tokio::test]
async fn a_tmdb_outage_leaves_titles_untouched_and_stops_early() {
    let fake = start_fake_tmdb(true).await;
    let lib = library_with_titles().await;

    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;

    let film = reload(&lib.db, lib.film.id).await;
    assert_eq!(film.tmdb_id, None);
    assert_eq!(film.overview, None);
    assert_eq!(reload(&lib.db, lib.series.id).await.tmdb_id, None);

    // Titles matched before the outage, missing their date and original language: one failed
    // request stops each backfill for the rest of the scan.
    clear_metadata_negative_cache();
    let mut titles = Vec::new();
    for n in 0..4 {
        let mut film = item(&lib.library, MediaKind::Movie, &format!("Old {n}"), None);
        film.tmdb_id = Some(1000 + n);
        film.overview = Some("Matched long ago.".to_owned());
        lib.db.upsert_media_item(&film).await.expect("film");
        titles.push(film);
    }
    let before = fake.count("/3/movie/");
    let alt_lookups = || {
        fake.hits()
            .iter()
            .filter(|h| h.contains("/alternative_titles"))
            .count()
    };
    let alt_before = alt_lookups();
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    // The other titles pass (CAR-349) stops at its first failure too.
    let alt_title_lookups = alt_lookups() - alt_before;
    assert!(
        alt_title_lookups <= 1,
        "{alt_title_lookups} other-title lookups for 4 titles while TMDB is down"
    );
    let release_date_lookups = fake.count("/3/movie/") - before - alt_title_lookups;
    assert!(
        // Release date, original language (CAR-313), then genres.
        release_date_lookups <= 2 + GENRE_BACKFILL_MAX_TMDB_FAILURES,
        "{release_date_lookups} lookups for 4 titles while TMDB is down"
    );
    for film in &titles {
        assert_eq!(reload(&lib.db, film.id).await.release_date, None);
        assert_eq!(lib.db.get_original_language(film.id).await.unwrap(), None);
    }
}

#[tokio::test]
async fn person_photos_are_fetched_once_then_served_from_disk() {
    let fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    let (app, token) = server(&lib).await;
    let filename = person_photo_filename("/mcconaughey.jpg").expect("photo filename");

    let get = |name: String| {
        let app = app.clone();
        let token = token.clone();
        async move {
            let res = app
                .oneshot(
                    Request::builder()
                        .uri(format!("/api/v1/artwork/{name}"))
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");
            let status = res.status();
            let headers = res.headers().clone();
            let body = res.into_body().collect().await.expect("body").to_bytes();
            (status, headers, body)
        }
    };

    let (status, headers, body) = get(filename.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    assert_eq!(&body[..3], [0xFF, 0xD8, 0xFF], "a JPEG picture");
    let decoded = image::load_from_memory(&body).expect("decodes");
    assert!(decoded.width() <= 320, "resized for the 120 px circles");
    assert!(lib.data_dir.join("cache/artwork").join(&filename).is_file());

    // Kept on disk: the second view does not ask TMDB.
    let downloads = fake.count("/t/p/h632/mcconaughey.jpg");
    assert_eq!(downloads, 1);
    let (status, _, again) = get(filename).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again, body);
    assert_eq!(fake.count("/t/p/h632/mcconaughey.jpg"), 1);

    // A photo no title credits is never fetched from TMDB.
    let stranger = person_photo_filename("/stranger.jpg").expect("photo filename");
    let (status, _, _) = get(stranger).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(fake.count("/t/p/h632/stranger.jpg"), 0);
}

#[tokio::test]
async fn a_person_photo_cached_as_webp_is_converted_without_asking_tmdb() {
    let fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    let (app, token) = server(&lib).await;

    // What an older version left in the cache: the photo as lossless WebP.
    let artwork_dir = lib.data_dir.join("cache/artwork");
    let filename = person_photo_filename("/mcconaughey.jpg").expect("photo filename");
    let legacy = artwork_dir.join(filename.replace(".jpg", ".webp"));
    let mut webp = std::io::Cursor::new(Vec::new());
    let photo = image::RgbImage::from_pixel(64, 96, image::Rgb([200, 120, 40]));
    image::DynamicImage::ImageRgb8(photo)
        .write_to(&mut webp, image::ImageFormat::WebP)
        .expect("legacy WebP photo");
    std::fs::create_dir_all(&artwork_dir).expect("artwork dir");
    std::fs::write(&legacy, webp.into_inner()).expect("write legacy photo");
    // Even with TMDB turned off: the picture is already here.
    set_tmdb_enabled(&lib.data_dir, false).expect("turn TMDB off");

    let res = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/artwork/{filename}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "image/jpeg");
    let body = res.into_body().collect().await.expect("body").to_bytes();
    let decoded = image::load_from_memory(&body).expect("decodes");
    assert_eq!((decoded.width(), decoded.height()), (64, 96));
    assert!(artwork_dir.join(&filename).is_file());
    assert!(!legacy.exists(), "the WebP it came from is removed");
    assert_eq!(fake.count("/t/p/h632/mcconaughey.jpg"), 0);
}

#[tokio::test]
async fn an_address_from_before_jpeg_answers_with_the_jpeg() {
    let _fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    let (app, token) = server(&lib).await;
    let get = |name: &str| {
        let app = app.clone();
        let uri = format!("/api/v1/artwork/{name}");
        let token = token.clone();
        async move {
            app.oneshot(
                Request::builder()
                    .uri(uri)
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        }
    };

    // After the conversion, the cache only holds the JPEG of this poster.
    let artwork_dir = lib.data_dir.join("cache/artwork");
    std::fs::create_dir_all(&artwork_dir).expect("artwork dir");
    let mut jpeg = std::io::Cursor::new(Vec::new());
    let poster = image::RgbImage::from_pixel(60, 90, image::Rgb([200, 120, 40]));
    image::DynamicImage::ImageRgb8(poster)
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .expect("JPEG poster");
    let jpeg = jpeg.into_inner();
    std::fs::write(artwork_dir.join("abc_poster.jpg"), &jpeg).expect("write poster");

    // The address a browser or an app kept from the older version still shows the poster.
    let res = get("abc_poster.webp").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "image/jpeg");
    let body = res.into_body().collect().await.expect("body").to_bytes();
    assert_eq!(body.as_ref(), jpeg.as_slice());

    // Nothing to fall back on: still not found, for a photograph and for a logo.
    assert_eq!(
        get("abc_backdrop.webp").await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(get("abc_logo.webp").await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_person_photo_tmdb_cannot_give_is_not_asked_for_again_at_once() {
    let fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    let (app, token) = server(&lib).await;
    let get = |name: String| {
        let app = app.clone();
        let token = token.clone();
        async move {
            app.oneshot(
                Request::builder()
                    .uri(format!("/api/v1/artwork/{name}"))
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
            .status()
        }
    };

    // TMDB sends something that is not a picture: not found, and remembered for an hour.
    let broken = person_photo_filename("/brokenphoto.jpg").expect("photo filename");
    assert_eq!(get(broken.clone()).await, StatusCode::NOT_FOUND);
    assert_eq!(get(broken.clone()).await, StatusCode::NOT_FOUND);
    assert_eq!(fake.count("/t/p/h632/brokenphoto.jpg"), 1);
    assert!(!lib.data_dir.join("cache/artwork").join(&broken).exists());

    // TMDB turned off in Settings: no photo is fetched at all.
    set_tmdb_enabled(&lib.data_dir, false).expect("turn TMDB off");
    let photo = person_photo_filename("/mcconaughey.jpg").expect("photo filename");
    assert_eq!(get(photo).await, StatusCode::NOT_FOUND);
    assert_eq!(fake.count("/t/p/h632/mcconaughey.jpg"), 0);

    // Not a picture name at all: refused before any lookup.
    assert_eq!(
        get("../secret.webp".to_owned()).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get("poster.png".to_owned()).await, StatusCode::BAD_REQUEST);
}

/// `GET /api/v1/media/{id}/trailer` as the signed-in owner: status and JSON body.
async fn trailer_of(app: &Router, token: &str, id: Uuid) -> (StatusCode, serde_json::Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/media/{id}/trailer"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    let status = res.status();
    let body = res.into_body().collect().await.expect("body").to_bytes();
    (
        status,
        serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null),
    )
}

#[tokio::test]
async fn a_film_and_a_series_get_their_youtube_trailer_once() {
    let fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    let (app, token) = server(&lib).await;

    let (status, film) = trailer_of(&app, &token, lib.film.id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        film["youtubeKey"], "zSWdZVtXT7E",
        "the trailer, not the featurette"
    );
    assert_eq!(film["language"], "en");
    assert_eq!(fake.count("/3/movie/157336/videos"), 1);

    // Kept in memory: opening the page again does not ask TMDB.
    let (_, again) = trailer_of(&app, &token, lib.film.id).await;
    assert_eq!(again, film);
    assert_eq!(fake.count("/3/movie/157336/videos"), 1);

    let (status, series) = trailer_of(&app, &token, lib.series.id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        series["youtubeKey"], "andorTeaser",
        "a teaser when there is no trailer"
    );
    assert_eq!(fake.count("/3/tv/83867/videos"), 1);

    // An episode has no trailer of its own: no button, no request.
    let (status, episode) = trailer_of(&app, &token, lib.episodes[0].id).await;
    assert_eq!(status, StatusCode::OK);
    assert!(episode.is_null());
    assert_eq!(fake.count("/3/tv/83867/videos"), 1);
}

#[tokio::test]
async fn the_trailer_follows_the_metadata_language() {
    let _fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    set_metadata_language(&lib.data_dir, "fr").expect("language");
    let (app, token) = server(&lib).await;

    let (_, film) = trailer_of(&app, &token, lib.film.id).await;
    assert_eq!(film["youtubeKey"], "frTrailer01");
    assert_eq!(film["language"], "fr");
}

#[tokio::test]
async fn no_trailer_without_tmdb_and_no_request_when_tmdb_is_off() {
    let fake = start_fake_tmdb(false).await;
    let lib = library_with_titles().await;
    let (app, token) = server(&lib).await;

    // Not matched on TMDB yet: nothing to ask for.
    let (status, film) = trailer_of(&app, &token, lib.film.id).await;
    assert_eq!(status, StatusCode::OK);
    assert!(film.is_null());

    enrich_library_metadata(&lib.db, &lib.library, &lib.data_dir).await;
    set_tmdb_enabled(&lib.data_dir, false).expect("TMDB off");
    let (status, film) = trailer_of(&app, &token, lib.film.id).await;
    assert_eq!(status, StatusCode::OK);
    assert!(film.is_null());
    assert_eq!(fake.count("/3/movie/157336/videos"), 0);

    let (status, _) = trailer_of(&app, &token, Uuid::new_v4()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_tmdb_outage_hides_the_button_without_breaking_the_page() {
    let _fake = start_fake_tmdb(true).await;
    let lib = library_with_titles().await;
    let mut film = reload(&lib.db, lib.film.id).await;
    film.tmdb_id = Some(157_336);
    lib.db.upsert_media_item(&film).await.expect("film");
    let (app, token) = server(&lib).await;

    let (status, body) = trailer_of(&app, &token, lib.film.id).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.is_null());
}
