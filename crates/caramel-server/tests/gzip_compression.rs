//! Integration tests verifying HTTP gzip compression on JSON API & embedded SPA assets,
//! while skipping already-compressed WebP artwork and video streams.

use std::fs;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaFile, MediaItem, MediaKind};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

#[tokio::test]
async fn gzip_compresses_json_and_spa_but_skips_artwork_and_video_streams() {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let state = AppState::for_tests(db.clone());
    let artwork_dir = state.artwork_dir();
    let app = build_router(state);

    // 1. JSON API (`GET /api/v1/status`) is gzipped when Accept-Encoding: gzip is sent.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/status")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()
            .get(header::CONTENT_ENCODING)
            .and_then(|v| v.to_str().ok()),
        Some("gzip")
    );
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert!(
        body.len() >= 2 && body[0] == 0x1f && body[1] == 0x8b,
        "expected gzip magic bytes on JSON response"
    );

    // 2. Embedded SPA (`GET /`) is gzipped when Accept-Encoding: gzip is sent.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/")
                .header(header::ACCEPT, "text/html")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()
            .get(header::CONTENT_ENCODING)
            .and_then(|v| v.to_str().ok()),
        Some("gzip")
    );
    let spa_body = res.into_body().collect().await.unwrap().to_bytes();
    assert!(
        spa_body.len() >= 2 && spa_body[0] == 0x1f && spa_body[1] == 0x8b,
        "expected gzip magic bytes on SPA HTML response"
    );

    // Onboard an admin so we can access authenticated artwork & streaming routes.
    let tmp_lib = TempDir::new().expect("create temp library dir");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/onboarding")
                // First-run setup is only accepted from a known home-network address.
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    40000,
                ))))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": "admin",
                        "password": "super-secret-password",
                        "libraryName": "Movies",
                        "libraryType": "movie",
                        "libraryPath": tmp_lib.path().to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let onboard: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let token = onboard["token"].as_str().unwrap().to_owned();
    let auth_header = format!("Bearer {token}");

    // 3. Cached WebP artwork (`/api/v1/artwork/{filename}`) must NOT be gzipped.
    fs::create_dir_all(&artwork_dir).expect("create artwork cache dir");
    let fake_webp = b"RIFF".repeat(256); // >32 bytes, compressible if predicate failed
    let artwork_file = "test_poster_gzip.webp";
    fs::write(artwork_dir.join(artwork_file), &fake_webp).expect("write webp fixture");

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/artwork/{artwork_file}"))
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("image/webp")
    );
    assert!(
        res.headers().get(header::CONTENT_ENCODING).is_none(),
        "WebP artwork must not be gzip-compressed"
    );
    let returned_webp = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(returned_webp.as_ref(), fake_webp.as_slice());

    // 4. Video stream (`/api/v1/stream/{id}`) must NOT be gzipped (full 200 and Range 206).
    let libraries = db.list_libraries().await.expect("list libraries");
    let lib_id = libraries
        .iter()
        .find(|l| l.kind == LibraryKind::Movies)
        .expect("movies library")
        .id;

    let video_path = tmp_lib.path().join("sample_movie.mkv");
    let video_bytes = vec![0x42u8; 4096]; // highly compressible payload to prove predicate skipped it
    fs::write(&video_path, &video_bytes).expect("write video fixture");

    let now = Utc::now();
    let item_id = Uuid::new_v4();
    let item = MediaItem {
        id: item_id,
        library_id: lib_id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: "Sample Movie".to_owned(),
        sort_title: "sample movie".to_owned(),
        original_title: None,
        year: Some(2024),
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: Some(3600),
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
    };
    db.upsert_media_item(&item).await.expect("insert item");

    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: item_id,
        path: video_path.to_string_lossy().into_owned(),
        size_bytes: video_bytes.len() as i64,
        container: "matroska".to_owned(),
        duration_seconds: Some(3600.0),
        bitrate_bps: Some(1_000_000),
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.expect("insert file");

    // 4a. Full 200 stream
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{item_id}"))
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers().get(header::CONTENT_ENCODING).is_none(),
        "full video stream must not be gzip-compressed"
    );
    let streamed = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(streamed.as_ref(), video_bytes.as_slice());

    // 4b. Range 206 stream
    let res = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{item_id}"))
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::ACCEPT_ENCODING, "gzip")
                .header(header::RANGE, "bytes=0-1023")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert!(
        res.headers().get(header::CONTENT_ENCODING).is_none(),
        "range video stream must not be gzip-compressed"
    );
    let partial = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(partial.len(), 1024);
}
