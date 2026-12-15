use std::fs;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use caramel_core::CreditRole;
use caramel_metadata::{
    ArtworkCache, ArtworkKind, BACKDROP_MAX_WIDTH, MetadataResolver, MetadataSource, NfoKind,
    POSTER_MAX_WIDTH, STILL_MAX_WIDTH, TmdbClient, TmdbConfig, discover_local_artwork,
    find_episode_nfo, find_movie_nfo, find_series_nfo, parse_nfo_str,
};
use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use serde::Deserialize;
use serde_json::json;
use tempfile::TempDir;
use tokio::net::TcpListener;
use uuid::Uuid;

fn make_png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut img = RgbaImage::new(width, height);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]);
    }
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png)
        .expect("encode test PNG");
    buf.into_inner()
}

fn make_jpeg_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut img = RgbImage::new(width, height);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = Rgb([((x * 3) % 256) as u8, ((y * 5) % 256) as u8, 90]);
    }
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Jpeg)
        .expect("encode test JPEG");
    buf.into_inner()
}

fn assert_jpeg_magic(bytes: &[u8]) {
    assert!(
        bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        "expected JPEG magic bytes, got {:?}",
        &bytes[..bytes.len().min(12)]
    );
}

fn assert_webp_magic(bytes: &[u8]) {
    assert!(
        bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        "expected RIFF....WEBP magic bytes, got {:?}",
        &bytes[..bytes.len().min(12)]
    );
}

#[test]
fn parses_movie_nfo_with_director_always_before_actors() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<movie>
  <title>Dune: Part Two</title>
  <originaltitle>Dune: Part Two</originaltitle>
  <sorttitle>Dune 02</sorttitle>
  <year>2024</year>
  <plot>Paul Atreides unites with Chani and the Fremen while seeking revenge.</plot>
  <outline>Short outline that should not override plot.</outline>
  <tagline>Long live the fighters.</tagline>
  <runtime>166</runtime>
  <ratings>
    <rating name="imdb" max="10" default="true">
      <value>8.5</value>
      <votes>500000</votes>
    </rating>
  </ratings>
  <uniqueid type="tmdb" default="true">693134</uniqueid>
  <uniqueid type="imdb">tt15239678</uniqueid>
  <set>
    <name>Dune Collection</name>
    <overview>Frank Herbert's sci-fi saga.</overview>
  </set>
  <actor>
    <name>Timothée Chalamet</name>
    <role>Paul Atreides</role>
    <order>0</order>
    <thumb>https://image.tmdb.org/t/p/original/timothee.jpg</thumb>
  </actor>
  <actor>
    <name>Zendaya</name>
    <role>Chani</role>
    <order>1</order>
  </actor>
  <director>Denis Villeneuve</director>
</movie>"#;

    let meta = parse_nfo_str(xml).expect("parse movie NFO");

    assert_eq!(meta.kind, Some(NfoKind::Movie));
    assert_eq!(meta.title.as_deref(), Some("Dune: Part Two"));
    assert_eq!(meta.original_title.as_deref(), Some("Dune: Part Two"));
    assert_eq!(meta.sort_title.as_deref(), Some("Dune 02"));
    assert_eq!(meta.year, Some(2024));
    assert_eq!(
        meta.overview.as_deref(),
        Some("Paul Atreides unites with Chani and the Fremen while seeking revenge.")
    );
    assert_eq!(meta.tagline.as_deref(), Some("Long live the fighters."));
    assert_eq!(meta.runtime_seconds, Some(166 * 60));
    assert_eq!(meta.rating, Some(8.5));
    assert_eq!(meta.tmdb_id, Some(693_134));
    assert_eq!(meta.imdb_id.as_deref(), Some("tt15239678"));
    assert_eq!(meta.collection_name.as_deref(), Some("Dune Collection"));
    assert_eq!(
        meta.collection_overview.as_deref(),
        Some("Frank Herbert's sci-fi saga.")
    );

    // CRITICAL UI RULE: Director MUST appear first even though <actor> preceded <director> in XML.
    assert_eq!(meta.credits.len(), 3);
    assert_eq!(meta.credits[0].role, CreditRole::Director);
    assert_eq!(meta.credits[0].person_name, "Denis Villeneuve");
    assert_eq!(meta.credits[0].display_order, 0);

    assert_eq!(meta.credits[1].role, CreditRole::Actor);
    assert_eq!(meta.credits[1].person_name, "Timothée Chalamet");
    assert_eq!(
        meta.credits[1].character_name.as_deref(),
        Some("Paul Atreides")
    );
    assert_eq!(meta.credits[1].display_order, 1);

    assert_eq!(meta.credits[2].role, CreditRole::Actor);
    assert_eq!(meta.credits[2].person_name, "Zendaya");
    assert_eq!(meta.credits[2].character_name.as_deref(), Some("Chani"));
    assert_eq!(meta.credits[2].display_order, 2);
}

#[test]
fn parses_tvshow_and_episode_nfo_with_creator_first() {
    let tvshow_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<tvshow>
  <title>Severance</title>
  <premiered>2022-02-18</premiered>
  <outline>Mark leads a team of office workers whose memories have been surgically divided.</outline>
  <rating>8.7</rating>
  <tmdbid>95396</tmdbid>
  <imdbid>tt11280740</imdbid>
  <actor>
    <name>Adam Scott</name>
    <role>Mark Scout</role>
    <order>0</order>
  </actor>
  <creator>Dan Erickson</creator>
</tvshow>"#;

    let show = parse_nfo_str(tvshow_xml).expect("parse tvshow NFO");
    assert_eq!(show.kind, Some(NfoKind::TvShow));
    assert_eq!(show.title.as_deref(), Some("Severance"));
    assert_eq!(show.year, Some(2022));
    assert_eq!(show.release_date.as_deref(), Some("2022-02-18"));
    assert_eq!(show.tmdb_id, Some(95_396));
    assert_eq!(show.imdb_id.as_deref(), Some("tt11280740"));
    assert_eq!(show.rating, Some(8.7));

    // Creator MUST appear before Actor.
    assert_eq!(show.credits.len(), 2);
    assert_eq!(show.credits[0].role, CreditRole::Creator);
    assert_eq!(show.credits[0].person_name, "Dan Erickson");
    assert_eq!(show.credits[1].role, CreditRole::Actor);
    assert_eq!(show.credits[1].person_name, "Adam Scott");

    let episode_xml = r#"<episodedetails>
  <title>Good News About Hell</title>
  <season>1</season>
  <episode>1</episode>
  <aired>2022-02-18</aired>
  <plot>Mark is promoted to lead a team of employees.</plot>
  <actor><name>Britt Lower</name><role>Helly R.</role></actor>
  <director>Ben Stiller</director>
</episodedetails>"#;

    let ep = parse_nfo_str(episode_xml).expect("parse episode NFO");
    assert_eq!(ep.kind, Some(NfoKind::Episode));
    assert_eq!(ep.season_number, Some(1));
    assert_eq!(ep.episode_number, Some(1));
    assert_eq!(ep.credits[0].role, CreditRole::Director);
    assert_eq!(ep.credits[0].person_name, "Ben Stiller");
    assert_eq!(ep.credits[1].role, CreditRole::Actor);
}

#[test]
fn discovers_local_artwork_and_caches_resized_jpeg() {
    let dir = TempDir::new().expect("temp dir");
    let media_dir = dir.path().join("Inception (2010)");
    let cache_dir = dir.path().join("cache");
    fs::create_dir_all(&media_dir).expect("create media dir");

    let video_path = media_dir.join("Inception (2010).mkv");
    fs::write(&video_path, b"fake-mkv").expect("write video stub");

    // Oversized local poster (1200x1800 JPEG) and backdrop (2400x1350 PNG).
    let poster_src = media_dir.join("Inception (2010)-poster.jpg");
    let backdrop_src = media_dir.join("fanart.png");
    fs::write(&poster_src, make_jpeg_bytes(1200, 1800)).expect("write poster");
    fs::write(&backdrop_src, make_png_bytes(2400, 1350)).expect("write fanart");

    // Also test generic movie.nfo vs stem.nfo discovery.
    let movie_nfo = media_dir.join("movie.nfo");
    fs::write(&movie_nfo, "<movie><title>Inception</title></movie>").expect("write movie.nfo");
    assert_eq!(find_movie_nfo(&video_path), Some(movie_nfo));

    let local_art = discover_local_artwork(&video_path);
    assert_eq!(local_art.poster.as_deref(), Some(poster_src.as_path()));
    assert_eq!(local_art.backdrop.as_deref(), Some(backdrop_src.as_path()));

    let cache = ArtworkCache::new(&cache_dir);
    let media_id = Uuid::new_v4();

    let cached_poster = cache
        .cache_from_file(media_id, ArtworkKind::Poster, &poster_src)
        .expect("cache poster");
    let cached_backdrop = cache
        .cache_from_file(media_id, ArtworkKind::Backdrop, &backdrop_src)
        .expect("cache backdrop");

    assert_eq!(
        cached_poster,
        cache_dir
            .join("artwork")
            .join(format!("{media_id}_poster.jpg"))
    );
    assert_eq!(
        cached_backdrop,
        cache_dir
            .join("artwork")
            .join(format!("{media_id}_backdrop.jpg"))
    );

    let poster_bytes = fs::read(&cached_poster).expect("read cached poster");
    let backdrop_bytes = fs::read(&cached_backdrop).expect("read cached backdrop");
    assert_jpeg_magic(&poster_bytes);
    assert_jpeg_magic(&backdrop_bytes);

    let decoded_poster = image::load_from_memory(&poster_bytes).expect("decode poster");
    assert_eq!(decoded_poster.width(), POSTER_MAX_WIDTH);
    assert_eq!(decoded_poster.height(), 900);

    let decoded_backdrop = image::load_from_memory(&backdrop_bytes).expect("decode backdrop");
    assert_eq!(decoded_backdrop.width(), BACKDROP_MAX_WIDTH);
    assert_eq!(decoded_backdrop.height(), 1080);

    // Ensure atomic rename left zero .tmp files behind.
    let leftover_tmp: Vec<_> = fs::read_dir(cache.artwork_dir())
        .expect("read artwork dir")
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "tmp"))
        .collect();
    assert!(leftover_tmp.is_empty(), "found leftover .tmp files");
}

#[derive(Clone)]
struct MockTmdbState {
    image_hits: Arc<AtomicUsize>,
    poster_jpeg: Vec<u8>,
    backdrop_png: Vec<u8>,
}

#[derive(Deserialize)]
struct SearchQuery {
    query: String,
}

async fn start_mock_tmdb() -> (String, Arc<AtomicUsize>) {
    let image_hits = Arc::new(AtomicUsize::new(0));
    let state = MockTmdbState {
        image_hits: Arc::clone(&image_hits),
        poster_jpeg: make_jpeg_bytes(900, 1350),
        backdrop_png: make_png_bytes(2000, 1125),
    };

    let app = Router::new()
        .route(
            "/3/search/movie",
            get(|Query(q): Query<SearchQuery>| async move {
                if q.query.to_lowercase().contains("interstellar") {
                    axum::Json(json!({
                        "results": [{
                            "id": 157336,
                            "title": "Interstellar",
                            "original_title": "Interstellar",
                            "release_date": "2014-11-05",
                            "poster_path": "/interstellar_poster.jpg",
                            "backdrop_path": "/interstellar_backdrop.png"
                        }]
                    }))
                } else {
                    axum::Json(json!({ "results": [] }))
                }
            }),
        )
        .route(
            "/3/movie/{id}",
            get(|AxumPath(id): AxumPath<i64>| async move {
                if id == 157_336 {
                    (
                        StatusCode::OK,
                        axum::Json(json!({
                            "id": 157336,
                            "imdb_id": "tt0816692",
                            "title": "Interstellar",
                            "original_title": "Interstellar",
                            "original_language": "en",
                            "release_date": "2014-11-05",
                            "overview": "A team of explorers travel through a wormhole in space.",
                            "tagline": "Mankind was born on Earth. It was never meant to die here.",
                            "runtime": 169,
                            "genres": [
                                { "id": 12, "name": "Aventure" },
                                { "id": 18, "name": "Drame" },
                                { "id": 878, "name": "Science-Fiction" }
                            ],
                            "keywords": {
                                "keywords": [
                                    { "id": 1, "name": "wormhole" },
                                    { "id": 2, "name": "space travel" }
                                ]
                            },
                            "vote_average": 8.4,
                            "vote_count": 37200,
                            "poster_path": "/interstellar_poster.jpg",
                            "backdrop_path": "/interstellar_backdrop.png",
                            "images": {
                                "logos": [
                                    {
                                        "file_path": "/interstellar_vector.svg",
                                        "iso_639_1": "en",
                                        "vote_average": 9.9,
                                        "vote_count": 50
                                    },
                                    {
                                        "file_path": "/interstellar_logo_fr.png",
                                        "iso_639_1": "fr",
                                        "vote_average": 8.0,
                                        "vote_count": 10
                                    },
                                    {
                                        "file_path": "/interstellar_logo_en.png",
                                        "iso_639_1": "en",
                                        "vote_average": 5.5,
                                        "vote_count": 5
                                    }
                                ]
                            },
                            "belongs_to_collection": {
                                "id": 999001,
                                "name": "Nolan Sci-Fi Saga",
                                "poster_path": "/saga_poster.jpg",
                                "backdrop_path": "/saga_backdrop.jpg"
                            },
                            "credits": {
                                "cast": [
                                    {
                                        "name": "Matthew McConaughey",
                                        "character": "Cooper",
                                        "profile_path": "/mcconaughey.jpg",
                                        "order": 0
                                    },
                                    {
                                        "name": "Anne Hathaway",
                                        "character": "Brand",
                                        "profile_path": "/hathaway.jpg",
                                        "order": 1
                                    }
                                ],
                                "crew": [
                                    {
                                        "name": "Hans Zimmer",
                                        "job": "Original Music Composer",
                                        "profile_path": "/zimmer.jpg"
                                    },
                                    {
                                        "name": "Christopher Nolan",
                                        "job": "Director",
                                        "profile_path": "/nolan.jpg"
                                    }
                                ]
                            }
                        })),
                    )
                        .into_response()
                } else {
                    StatusCode::NOT_FOUND.into_response()
                }
            }),
        )
        .route(
            "/3/search/tv",
            get(|Query(q): Query<SearchQuery>| async move {
                if q.query.to_lowercase().contains("andor") {
                    axum::Json(json!({
                        "results": [{
                            "id": 83867,
                            "name": "Andor",
                            "original_name": "Andor",
                            "first_air_date": "2022-09-21",
                            "poster_path": "/andor_poster.jpg",
                            "backdrop_path": "/andor_backdrop.png"
                        }]
                    }))
                } else {
                    axum::Json(json!({ "results": [] }))
                }
            }),
        )
        .route(
            "/3/tv/{id}",
            get(|AxumPath(id): AxumPath<i64>| async move {
                if id == 83_867 {
                    (
                        StatusCode::OK,
                        axum::Json(json!({
                            "id": 83867,
                            "name": "Andor",
                            "original_name": "Andor",
                            "original_language": "en",
                            "first_air_date": "2022-09-21",
                            "overview": "In an era filled with danger, Cassian Andor embarks on a path destined to turn him into a rebel hero.",
                            "tagline": "The rebellion begins.",
                            "episode_run_time": [45],
                            "genres": [
                                { "id": 10765, "name": "Sci-Fi & Fantasy" },
                                { "id": 10759, "name": "Action & Adventure" },
                                { "id": 10768, "name": "War & Politics" },
                                { "id": 18, "name": "Drama" }
                            ],
                            "vote_average": 8.3,
                            "poster_path": "/andor_poster.jpg",
                            "backdrop_path": "/andor_backdrop.png",
                            "images": {
                                "logos": [
                                    {
                                        "file_path": "/andor_logo_en.png",
                                        "iso_639_1": "en",
                                        "vote_average": 7.5,
                                        "vote_count": 12
                                    }
                                ]
                            },
                            "external_ids": { "imdb_id": "tt9253284" },
                            "keywords": {
                                "results": [
                                    { "id": 1, "name": "space war" },
                                    { "id": 2, "name": "space opera" },
                                    { "id": 3, "name": "rebellion" },
                                    { "id": 4, "name": "heist" }
                                ]
                            },
                            "created_by": [
                                { "name": "Tony Gilroy", "profile_path": "/gilroy.jpg" }
                            ],
                            "credits": {
                                "cast": [
                                    { "name": "Diego Luna", "character": "Cassian Andor", "order": 0 }
                                ],
                                "crew": []
                            }
                        })),
                    )
                        .into_response()
                } else {
                    StatusCode::NOT_FOUND.into_response()
                }
            }),
        )
        .route(
            "/3/tv/{id}/season/{season}",
            get(
                |AxumPath((id, season)): AxumPath<(i64, i32)>| async move {
                    if id == 83_867 && season == 1 {
                        (
                            StatusCode::OK,
                            axum::Json(json!({
                                "season_number": 1,
                                "episodes": [
                                    { "episode_number": 1, "name": "Kassa", "still_path": "/andor_s01e01.png" },
                                    { "episode_number": 2, "name": "That Would Be Me", "still_path": "/andor_s01e02.jpg" },
                                    { "episode_number": 3, "name": "Reckoning", "still_path": null }
                                ]
                            })),
                        )
                            .into_response()
                    } else {
                        StatusCode::NOT_FOUND.into_response()
                    }
                },
            ),
        )
        .route(
            "/t/p/{size}/{file}",
            get(
                |State(state): State<MockTmdbState>,
                 AxumPath((_size, file)): AxumPath<(String, String)>| async move {
                    state.image_hits.fetch_add(1, Ordering::SeqCst);
                    if file.ends_with(".png") {
                        (StatusCode::OK, state.backdrop_png.clone()).into_response()
                    } else {
                        (StatusCode::OK, state.poster_jpeg.clone()).into_response()
                    }
                },
            ),
        )
        .with_state(state);

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock TMDB listener");
    let addr = listener.local_addr().expect("mock TMDB local addr");

    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve mock TMDB");
    });

    (format!("http://{addr}"), image_hits)
}

#[tokio::test]
async fn tmdb_enrichment_extracts_saga_director_first_and_caches_artwork() {
    let (base, image_hits) = start_mock_tmdb().await;
    let dir = TempDir::new().expect("temp dir");
    let movie_dir = dir.path().join("Interstellar");
    let cache_dir = dir.path().join("cache");
    fs::create_dir_all(&movie_dir).expect("create movie dir");

    let movie_file = movie_dir.join("Interstellar (2014).mkv");
    fs::write(&movie_file, b"stub").expect("write stub");

    let client = TmdbClient::new(
        TmdbConfig::new("test-key")
            .with_base_url(format!("{base}/3"))
            .with_image_base_url(format!("{base}/t/p"))
            .with_min_request_interval(Duration::ZERO),
    )
    .expect("create TMDB client");

    let resolver = MetadataResolver::new(&cache_dir, Some(client));
    let media_id = Uuid::new_v4();

    let resolved = resolver
        .resolve_movie(media_id, &movie_file, "Interstellar", Some(2014))
        .await
        .expect("resolve movie from mock TMDB");

    assert_eq!(resolved.source, MetadataSource::TmdbOnly);
    assert_eq!(resolved.title, "Interstellar");
    assert_eq!(resolved.year, Some(2014));
    assert_eq!(resolved.release_date.as_deref(), Some("2014-11-05"));
    assert_eq!(resolved.tmdb_id, Some(157_336));
    assert_eq!(resolved.imdb_id.as_deref(), Some("tt0816692"));
    assert_eq!(resolved.runtime_seconds, Some(169 * 60));
    // TMDB score comes with its own vote count (shown as « on TMDB · 37.2K votes »).
    assert_eq!(resolved.rating, Some(8.4));
    assert_eq!(resolved.rating_votes, Some(37_200));
    // CAR-313: the player starts in the original language when the account prefers it.
    assert_eq!(resolved.original_language.as_deref(), Some("en"));

    // Genres by TMDB id: the same English names whatever the answer's language.
    // Movie keywords come as {"keywords": [...]}: the Space theme follows the genres.
    assert_eq!(
        resolved.genres,
        ["Adventure", "Drama", "Science Fiction", "Space"]
    );

    let saga = resolved.collection.as_ref().expect("collection extracted");
    assert_eq!(saga.tmdb_id, Some(999_001));
    assert_eq!(saga.name, "Nolan Sci-Fi Saga");

    // Director MUST be first, before Matthew McConaughey and Anne Hathaway.
    assert_eq!(resolved.credits.len(), 3);
    assert_eq!(resolved.credits[0].role, CreditRole::Director);
    assert_eq!(resolved.credits[0].person_name, "Christopher Nolan");
    assert_eq!(resolved.credits[1].role, CreditRole::Actor);
    assert_eq!(resolved.credits[1].person_name, "Matthew McConaughey");
    assert_eq!(resolved.credits[2].role, CreditRole::Actor);
    assert_eq!(resolved.credits[2].person_name, "Anne Hathaway");

    // Verify conversion to caramel-core PersonCredit preserves ordering.
    let db_credits = resolved.to_person_credits(media_id);
    assert_eq!(db_credits[0].role, CreditRole::Director);
    assert_eq!(db_credits[0].media_item_id, media_id);

    // Poster & backdrop cached as JPEG, the title logo as WebP (.svg skipped).
    let poster_path = resolved.poster_path.expect("cached poster");
    let backdrop_path = resolved.backdrop_path.expect("cached backdrop");
    let logo_path = resolved.logo_path.expect("cached title logo");
    assert_jpeg_magic(&fs::read(&poster_path).expect("read cached poster"));
    assert_jpeg_magic(&fs::read(&backdrop_path).expect("read cached backdrop"));
    assert_webp_magic(&fs::read(&logo_path).expect("read cached logo"));
    assert_eq!(image_hits.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn local_nfo_and_artwork_take_priority_over_tmdb_and_tv_creator_is_first() {
    let (base, image_hits) = start_mock_tmdb().await;
    let dir = TempDir::new().expect("temp dir");
    let movie_dir = dir.path().join("Interstellar");
    let series_dir = dir.path().join("Andor");
    let cache_dir = dir.path().join("cache");
    fs::create_dir_all(&movie_dir).expect("create movie dir");
    fs::create_dir_all(&series_dir).expect("create series dir");

    let movie_file = movie_dir.join("Interstellar.mkv");
    fs::write(&movie_file, b"stub").expect("write stub");
    fs::write(
        movie_dir.join("Interstellar.nfo"),
        r#"<movie>
  <title>Interstellar (Custom Local Title)</title>
  <tmdbid>157336</tmdbid>
  <rating>7.0</rating>
</movie>"#,
    )
    .expect("write local nfo");
    // Local poster exists, backdrop does not → local poster wins (no remote poster download),
    // backdrop falls back to TMDB!
    fs::write(movie_dir.join("poster.png"), make_png_bytes(400, 600)).expect("write local poster");

    let client = TmdbClient::new(
        TmdbConfig::new("test-key")
            .with_base_url(format!("{base}/3"))
            .with_image_base_url(format!("{base}/t/p"))
            .with_min_request_interval(Duration::ZERO),
    )
    .expect("create TMDB client");

    let resolver = MetadataResolver::new(&cache_dir, Some(client));
    let movie_id = Uuid::new_v4();

    let movie = resolver
        .resolve_movie(movie_id, &movie_file, "Interstellar", Some(2014))
        .await
        .expect("resolve merged movie");

    assert_eq!(movie.source, MetadataSource::Merged);
    // Local title wins over TMDB title.
    assert_eq!(movie.title, "Interstellar (Custom Local Title)");
    // A local .nfo score wins, and TMDB's vote count must not be attached to it.
    assert_eq!(movie.rating, Some(7.0));
    assert_eq!(movie.rating_votes, None);
    // Missing overview & tagline are enriched from TMDB.
    assert_eq!(
        movie.tagline.as_deref(),
        Some("Mankind was born on Earth. It was never meant to die here.")
    );
    // Only backdrop and logo were downloaded from TMDB (local poster had priority).
    assert_eq!(image_hits.load(Ordering::SeqCst), 2);

    let cached_poster_bytes = fs::read(movie.poster_path.expect("poster")).expect("read poster");
    assert_jpeg_magic(&cached_poster_bytes);
    let img = image::load_from_memory(&cached_poster_bytes).expect("decode local poster");
    // 400x600 local poster was not upscaled and came from local file, not 900x1350 TMDB poster.
    assert_eq!(img.width(), 400);
    assert_eq!(img.height(), 600);

    // Also verify TV series resolution puts Creator first.
    let series_id = Uuid::new_v4();
    let series = resolver
        .resolve_series(series_id, &series_dir, "Andor", Some(2022))
        .await
        .expect("resolve TV series");

    assert_eq!(series.source, MetadataSource::TmdbOnly);
    assert_eq!(series.title, "Andor");
    assert_eq!(series.imdb_id.as_deref(), Some("tt9253284"));
    assert_eq!(series.original_language.as_deref(), Some("en"));
    // Combined series genres keep the half their TMDB keywords back; themes come last.
    assert_eq!(
        series.genres,
        ["Science Fiction", "Action", "War", "Drama", "Space"]
    );
    assert_eq!(series.credits.len(), 2);
    assert_eq!(series.credits[0].role, CreditRole::Creator);
    assert_eq!(series.credits[0].person_name, "Tony Gilroy");
    assert_eq!(series.credits[1].role, CreditRole::Actor);
    assert_eq!(series.credits[1].person_name, "Diego Luna");
}

#[tokio::test]
async fn works_gracefully_offline_without_tmdb_api_key() {
    let dir = TempDir::new().expect("temp dir");
    let series_dir = dir.path().join("Dark");
    let cache_dir = dir.path().join("cache");
    fs::create_dir_all(&series_dir).expect("create series dir");

    let tvshow_nfo = series_dir.join("tvshow.nfo");
    fs::write(
        &tvshow_nfo,
        r#"<tvshow>
  <title>Dark</title>
  <year>2017</year>
  <actor><name>Louis Hofmann</name><role>Jonas Kahnwald</role></actor>
  <creator>Baran bo Odar, Jantje Friese</creator>
</tvshow>"#,
    )
    .expect("write tvshow.nfo");

    assert_eq!(find_series_nfo(&series_dir), Some(tvshow_nfo));

    let ep_path = series_dir.join("Dark S01E01.mkv");
    let ep_nfo = series_dir.join("Dark S01E01.nfo");
    fs::write(&ep_path, b"stub").expect("write ep");
    fs::write(
        &ep_nfo,
        "<episodedetails><title>Secrets</title></episodedetails>",
    )
    .expect("write ep nfo");
    assert_eq!(find_episode_nfo(&ep_path), Some(ep_nfo));

    // Offline resolver (`tmdb: None`) works with zero network calls.
    let resolver = MetadataResolver::new(&cache_dir, None);
    let resolved = resolver
        .resolve_series(Uuid::new_v4(), &series_dir, "Dark", None)
        .await
        .expect("offline resolve");

    assert_eq!(resolved.source, MetadataSource::LocalOnly);
    assert_eq!(resolved.title, "Dark");
    assert_eq!(resolved.year, Some(2017));
    assert_eq!(resolved.credits.len(), 3);
    assert_eq!(resolved.credits[0].role, CreditRole::Creator);
    assert_eq!(resolved.credits[0].person_name, "Baran bo Odar");
    assert_eq!(resolved.credits[1].role, CreditRole::Creator);
    assert_eq!(resolved.credits[1].person_name, "Jantje Friese");
    assert_eq!(resolved.credits[2].role, CreditRole::Actor);
    assert_eq!(resolved.credits[2].person_name, "Louis Hofmann");

    // Completely bare file with no NFO and no TMDB falls back gracefully.
    let bare_file = dir.path().join("Home Video.mp4");
    fs::write(&bare_file, b"stub").expect("write bare file");
    let fallback = resolver
        .resolve_movie(Uuid::new_v4(), &bare_file, "Home Video", Some(2025))
        .await
        .expect("offline fallback");
    assert_eq!(fallback.source, MetadataSource::Fallback);
    assert_eq!(fallback.title, "Home Video");
    assert_eq!(fallback.year, Some(2025));
}

#[tokio::test]
async fn episode_stills_prefer_local_thumb_then_tmdb_and_skip_missing() {
    let (base, image_hits) = start_mock_tmdb().await;
    let dir = TempDir::new().expect("temp dir");
    let season_dir = dir.path().join("Andor").join("Season 01");
    fs::create_dir_all(&season_dir).expect("create season dir");

    let ep1 = season_dir.join("Andor S01E01.mkv");
    let ep2 = season_dir.join("Andor S01E02.mkv");
    let ep3 = season_dir.join("Andor S01E03.mkv");
    for ep in [&ep1, &ep2, &ep3] {
        fs::write(ep, b"").expect("write episode");
    }
    // Episode 2 has a local Kodi-style thumbnail: it must win over TMDB.
    fs::write(
        season_dir.join("andor s01e02-THUMB.jpg"),
        make_jpeg_bytes(1280, 720),
    )
    .expect("write local thumb");

    let tmdb = TmdbClient::new(
        TmdbConfig::new("test-key")
            .with_base_url(format!("{base}/3"))
            .with_image_base_url(format!("{base}/t/p"))
            .with_min_request_interval(Duration::ZERO),
    )
    .expect("tmdb client");
    let resolver = MetadataResolver::new(dir.path().join("cache"), Some(tmdb));

    let (id1, id2, id3) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let stills = resolver
        .resolve_episode_stills(
            Some(83_867),
            1,
            &[
                (id1, 1, ep1.clone()),
                (id2, 2, ep2.clone()),
                (id3, 3, ep3.clone()),
            ],
        )
        .await;

    let ids: Vec<Uuid> = stills.iter().map(|(id, _)| *id).collect();
    assert!(ids.contains(&id1), "episode 1 should get its TMDB still");
    assert!(ids.contains(&id2), "episode 2 should get its local thumb");
    assert!(
        !ids.contains(&id3),
        "episode 3 has no still and must fall back"
    );
    // Only episode 1 downloads from TMDB; episode 2 used the local file.
    assert_eq!(image_hits.load(Ordering::SeqCst), 1);

    for (id, path) in &stills {
        assert!(path.ends_with(format!("{id}_still.jpg")));
        let bytes = fs::read(path).expect("read cached still");
        assert_jpeg_magic(&bytes);
        let img = image::load_from_memory(&bytes).expect("decode still");
        assert!(img.width() <= STILL_MAX_WIDTH);
    }

    // Without a series TMDB id, only local thumbs are used.
    let local_only = resolver
        .resolve_episode_stills(None, 1, &[(id1, 1, ep1), (id2, 2, ep2)])
        .await;
    assert_eq!(local_only.len(), 1);
    assert_eq!(local_only[0].0, id2);
}

#[test]
fn nfo_genres_are_read_from_the_root_only_and_normalized() {
    let xml = r#"<tvshow>
  <title>Fast &amp; Furious</title>
  <genre>Sci-Fi &amp; Fantasy</genre>
  <genre>Action &amp; Adventure</genre>
  <genre>Drama</genre>
  <actor><name>Diego Luna</name><genre>Ignored</genre></actor>
</tvshow>"#;
    let meta = parse_nfo_str(xml).expect("valid NFO");
    // The spaces around an entity are kept.
    assert_eq!(meta.title.as_deref(), Some("Fast & Furious"));
    assert_eq!(
        meta.genres,
        ["Science Fiction", "Fantasy", "Action", "Adventure", "Drama"]
    );
}

#[tokio::test]
async fn a_client_stops_calling_tmdb_once_its_off_switch_exists() {
    let (base, image_hits) = start_mock_tmdb().await;
    let dir = TempDir::new().expect("temp dir");
    let flag = dir.path().join(".tmdb_disabled");
    let client = TmdbClient::new(
        TmdbConfig::new("test-key")
            .with_base_url(format!("{base}/3"))
            .with_image_base_url(format!("{base}/t/p"))
            .with_min_request_interval(Duration::ZERO)
            .with_off_switch(&flag),
    )
    .expect("create TMDB client");

    client
        .download_image("/poster.jpg", "w500")
        .await
        .expect("on: the picture is fetched");
    let hits = image_hits.load(Ordering::SeqCst);

    // Turned off while the client is alive: nothing more leaves, JSON or picture.
    fs::write(&flag, b"").expect("write flag");
    assert!(client.download_image("/poster.jpg", "w500").await.is_err());
    assert!(
        client
            .search_movie("Interstellar", Some(2014))
            .await
            .is_err()
    );
    assert_eq!(image_hits.load(Ordering::SeqCst), hits);

    fs::remove_file(&flag).expect("remove flag");
    assert!(client.download_image("/poster.jpg", "w500").await.is_ok());
}

/// Fake TMDB for one season of 20 episodes whose stills answer in 100 to 300 ms, counting
/// every call and the most image downloads in flight at once (CAR-339).
async fn start_slow_still_tmdb() -> (String, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    #[derive(Clone)]
    struct Slow {
        calls: Arc<AtomicUsize>,
        in_flight: Arc<AtomicUsize>,
        peak: Arc<AtomicUsize>,
        still: Arc<[u8]>,
    }
    let state = Slow {
        calls: Arc::new(AtomicUsize::new(0)),
        in_flight: Arc::new(AtomicUsize::new(0)),
        peak: Arc::new(AtomicUsize::new(0)),
        still: Arc::from(make_jpeg_bytes(1280, 720)),
    };
    let (calls, peak) = (Arc::clone(&state.calls), Arc::clone(&state.peak));
    let app = Router::new()
        .route(
            "/3/tv/{id}/season/{season}",
            get(|State(s): State<Slow>| async move {
                s.calls.fetch_add(1, Ordering::SeqCst);
                let episodes: Vec<_> = (1..=20)
                    .map(|n| json!({ "episode_number": n, "name": format!("Episode {n}"), "still_path": format!("/still_{n}.jpg") }))
                    .collect();
                axum::Json(json!({ "episodes": episodes }))
            }),
        )
        .route(
            "/t/p/{size}/{file}",
            get(|State(s): State<Slow>, AxumPath((_, file)): AxumPath<(String, String)>| async move {
                s.calls.fetch_add(1, Ordering::SeqCst);
                let now = s.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                s.peak.fetch_max(now, Ordering::SeqCst);
                let n: u64 = file
                    .trim_start_matches("still_")
                    .trim_end_matches(".jpg")
                    .parse()
                    .unwrap_or(1);
                tokio::time::sleep(Duration::from_millis(100 + (n * 37) % 201)).await;
                s.in_flight.fetch_sub(1, Ordering::SeqCst);
                (
                    [(axum::http::header::CONTENT_TYPE, "image/jpeg")],
                    s.still.to_vec(),
                )
            }),
        )
        .with_state(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
    (format!("http://{addr}"), calls, peak)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stills_of_a_new_season_download_a_few_at_a_time() {
    let (base, calls, peak) = start_slow_still_tmdb().await;
    let dir = TempDir::new().expect("temp dir");
    let season_dir = dir.path().join("Show").join("Season 01");
    fs::create_dir_all(&season_dir).expect("season dir");
    let episodes: Vec<(Uuid, i32, std::path::PathBuf)> = (1..=20)
        .map(|n| {
            let file = season_dir.join(format!("Show S01E{n:02}.mkv"));
            fs::write(&file, b"").expect("episode");
            (Uuid::new_v4(), n, file)
        })
        .collect();
    // The real pause between two TMDB calls (50 ms), not zero.
    let tmdb = TmdbClient::new(
        TmdbConfig::new("test-key")
            .with_base_url(format!("{base}/3"))
            .with_image_base_url(format!("{base}/t/p")),
    )
    .expect("tmdb client");
    let resolver = MetadataResolver::new(dir.path().join("cache"), Some(tmdb));

    let started = std::time::Instant::now();
    let stills = resolver.resolve_episode_stills(Some(1), 1, &episodes).await;
    let took = started.elapsed();
    println!(
        "20 stills in {} ms, at most {} at once",
        took.as_millis(),
        peak.load(Ordering::SeqCst)
    );

    assert_eq!(stills.len(), 20, "every episode gets its still");
    for (id, _, _) in &episodes {
        assert!(stills.iter().any(|(s, _)| s == id));
    }
    // One season request and one download per episode: no more TMDB calls than before.
    assert_eq!(calls.load(Ordering::SeqCst), 21);
    let at_once = peak.load(Ordering::SeqCst);
    assert!(at_once > 1, "downloads overlap");
    assert!(at_once <= 3, "at most 3 downloads at once, saw {at_once}");
}
