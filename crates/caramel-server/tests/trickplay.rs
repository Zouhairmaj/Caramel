//! Integration tests for `GET /api/v1/media/{id}/thumbnail?t={seconds}&w={width}` (`CAR-71`).

use std::path::Path;
use std::process::Command;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{MediaFile, MediaItem, MediaKind};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

fn has_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

fn generate_h264_mkv(out_path: &Path) {
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=24:duration=25",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "24",
        ])
        .arg(out_path)
        .output()
        .expect("ffmpeg must be installed for trickplay HTTP test");
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn media_thumbnail_endpoint_serves_cached_jpeg_and_enforces_auth() {
    if !has_ffmpeg() {
        return;
    }

    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let state = AppState::for_tests(db.clone());
    let data_dir = state.data_dir.clone();
    let app = build_router(state);

    let tmp_lib = TempDir::new().expect("create temp library dir");
    let mkv_path = tmp_lib.path().join("demo.mkv");
    generate_h264_mkv(&mkv_path);
    let file_size = std::fs::metadata(&mkv_path).expect("stat mkv").len() as i64;

    // Onboard admin and library.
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

    let libraries = db.list_libraries().await.expect("list libraries");
    let library_id = libraries[0].id;

    let now = Utc::now();
    let item_id = Uuid::new_v4();
    let file_id = Uuid::new_v4();
    let item = MediaItem {
        id: item_id,
        library_id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: "Demo Film".into(),
        sort_title: "demo film".into(),
        original_title: None,
        year: Some(2026),
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: Some(25),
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
        id: file_id,
        media_item_id: item_id,
        path: mkv_path.to_string_lossy().into_owned(),
        size_bytes: file_size,
        container: "matroska".into(),
        duration_seconds: Some(25.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.expect("insert file");

    // 1. Unauthenticated request is rejected with 401.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/media/{item_id}/thumbnail?t=0&w=320"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // 2. Authenticated request returns 200 OK with valid JPEG bytes and Cache-Control.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/media/{item_id}/thumbnail?t=0&w=320"))
                .header(header::AUTHORIZATION, &auth_header)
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
        Some("image/jpeg")
    );
    assert_eq!(
        res.headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("private, max-age=86400")
    );
    let body1 = res.into_body().collect().await.unwrap().to_bytes();
    assert!(
        body1.len() > 256 && body1[0] == 0xFF && body1[1] == 0xD8,
        "expected valid JPEG bytes, got len={}",
        body1.len()
    );

    // 2b. The thumbnail is kept on disk, and the rest of the film is prepared in the
    // background (one image per 10 s: slots 0, 1 and 2 for a 25 s video).
    let set_dir = data_dir
        .join("cache")
        .join("trickplay")
        .join(file_id.to_string());
    let mut ready = 0;
    for _ in 0..200 {
        ready = std::fs::read_dir(&set_dir)
            .ok()
            .and_then(|mut sets| sets.next())
            .and_then(Result::ok)
            .and_then(|set| std::fs::read_dir(set.path()).ok())
            .map_or(0, |files| {
                files
                    .filter_map(Result::ok)
                    .filter(|f| f.file_name().to_string_lossy().ends_with(".jpg"))
                    .count()
            });
        if ready == 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        ready,
        3,
        "expected 3 prepared thumbnails under {}",
        set_dir.display()
    );

    // 3. Second request hits the in-memory LRU cache and returns identical bytes,
    // even for another time inside the same 10 s slot.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/media/{file_id}/thumbnail?t=7.5&w=320"))
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body2 = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body1, body2);

    // 3b. A time past the end of the film reuses the last slot instead of adding files.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/media/{item_id}/thumbnail?t=99999&w=320"))
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let jpg_count: usize = std::fs::read_dir(&set_dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|set| {
            std::fs::read_dir(set.path())
                .unwrap()
                .filter_map(Result::ok)
                .filter(|f| f.file_name().to_string_lossy().ends_with(".jpg"))
                .count()
        })
        .sum();
    assert_eq!(
        jpg_count, 3,
        "no thumbnail may be written past the end of the film"
    );

    // 4. Negative timestamp is rejected with 400 Bad Request.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/media/{item_id}/thumbnail?t=-5&w=320"))
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}
