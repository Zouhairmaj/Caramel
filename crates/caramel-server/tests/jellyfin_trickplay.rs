//! Preview thumbnails for the Jellyfin apps (CAR-226, CAR-277): a set is offered only once
//! every thumbnail of the film is ready, then served as Jellyfin tile sheets (10 × 10
//! thumbnails per JPEG) and as an HLS image playlist.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaFile, MediaItem, MediaKind, UserRole};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

const PASSWORD: &str = "admin-password-1";

fn has_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// 25 s of H.264: three 10 s slots (0, 10 and 20 s).
fn generate_mkv(out: &Path) {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=24:duration=25",
        ])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "24"])
        .arg(out)
        .output()
        .expect("run ffmpeg");
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Vec<u8>, header::HeaderMap) {
    let res = app.clone().oneshot(request).await.expect("response");
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.expect("body").to_bytes();
    (status, bytes.to_vec(), headers)
}

struct Fixture {
    app: Router,
    token: String,
    user_id: String,
    item: String,
    source: String,
    set_dir: std::path::PathBuf,
    _library: TempDir,
}

impl Fixture {
    async fn get(&self, uri: &str) -> (StatusCode, Vec<u8>, header::HeaderMap) {
        send(
            &self.app,
            Request::builder()
                .uri(uri)
                .header("X-Emby-Token", &self.token)
                .body(Body::empty())
                .expect("request"),
        )
        .await
    }

    async fn details(&self) -> Value {
        let (status, body, _) = self
            .get(&format!("/Users/{}/Items/{}", self.user_id, self.item))
            .await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        serde_json::from_slice(&body).expect("details json")
    }
}

async fn fixture() -> Fixture {
    let library_dir = TempDir::new().expect("library dir");
    let mkv = library_dir.path().join("Demo.mkv");
    generate_mkv(&mkv);

    let db = Database::connect_in_memory().await.expect("db");
    db.create_user("owner", "Owner", PASSWORD, UserRole::Admin)
        .await
        .expect("user");
    let library = db
        .create_library(
            "Films",
            LibraryKind::Movies,
            library_dir.path().to_str().expect("utf-8 path"),
        )
        .await
        .expect("library");
    let now = Utc::now();
    let item = MediaItem {
        id: Uuid::new_v4(),
        library_id: library.id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: "Demo".to_owned(),
        sort_title: "demo".to_owned(),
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
    db.upsert_media_item(&item).await.expect("item");
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: item.id,
        path: mkv.to_string_lossy().into_owned(),
        size_bytes: i64::try_from(std::fs::metadata(&mkv).expect("stat").len()).expect("size"),
        container: "matroska".to_owned(),
        duration_seconds: Some(25.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.expect("file");

    let state = AppState::for_tests(db);
    let set_dir = state
        .data_dir
        .join("cache/trickplay")
        .join(file.id.to_string());
    let app = build_router(state);
    let (status, body, _) = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/Users/AuthenticateByName")
            .header(header::CONTENT_TYPE, "application/json")
            .header(
                "X-Emby-Authorization",
                r#"MediaBrowser Client="Swiftfin", Device="iPhone", DeviceId="d1", Version="1.0""#,
            )
            .body(Body::from(
                json!({ "Username": "owner", "Pw": PASSWORD }).to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let auth: Value = serde_json::from_slice(&body).expect("auth json");
    Fixture {
        app,
        token: auth["AccessToken"].as_str().expect("token").to_owned(),
        user_id: auth["User"]["Id"].as_str().expect("user id").to_owned(),
        item: item.id.simple().to_string(),
        source: file.id.simple().to_string(),
        set_dir,
        _library: library_dir,
    }
}

/// Waits until the background warm-up has marked the set finished.
async fn wait_for_complete_set(set_dir: &Path) {
    for _ in 0..600 {
        let done = std::fs::read_dir(set_dir).ok().is_some_and(|sets| {
            sets.filter_map(Result::ok)
                .any(|set| set.path().join("complete").exists())
        });
        if done {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("thumbnail set never finished under {}", set_dir.display());
}

#[tokio::test]
async fn apps_get_tile_sheets_once_every_thumbnail_is_ready() {
    if !has_ffmpeg() {
        eprintln!("skipped: ffmpeg is not installed");
        return;
    }
    let fx = fixture().await;
    let item = fx.item.clone();

    // Not ready: asking for the playlist starts the preparation and answers 404.
    let (status, _, _) = fx
        .get(&format!("/Videos/{item}/Trickplay/320/tiles.m3u8"))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    wait_for_complete_set(&fx.set_dir).await;

    // The details now describe the set: 3 thumbnails of 320 px, 10 × 10 per sheet.
    let details = fx.details().await;
    let info = &details["Trickplay"][&fx.source]["320"];
    assert_eq!(info["Width"], 320, "{details}");
    assert_eq!(info["Height"], 180);
    assert_eq!(info["TileWidth"], 10);
    assert_eq!(info["TileHeight"], 10);
    assert_eq!(info["ThumbnailCount"], 3);
    assert_eq!(info["Interval"], 10_000);

    // HLS image playlist, with the token carried to the sheet it lists.
    let (status, body, headers) = fx
        .get(&format!(
            "/Videos/{item}/Trickplay/320/tiles.m3u8?api_key={}",
            fx.token
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers[header::CONTENT_TYPE],
        "application/vnd.apple.mpegurl"
    );
    let playlist = String::from_utf8(body).expect("utf-8 playlist");
    assert!(playlist.starts_with("#EXTM3U"), "{playlist}");
    assert!(playlist.contains("0.jpg"), "{playlist}");
    assert!(playlist.contains(&fx.token), "{playlist}");

    // Sheet 0: all three thumbnails, on a 10-column grid.
    let (status, sheet, headers) = fx.get(&format!("/Videos/{item}/Trickplay/320/0.jpg")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    let decoded = image::load_from_memory(&sheet).expect("sheet is a JPEG");
    assert_eq!(decoded.width(), 320 * 10, "10 columns");
    assert_eq!(decoded.height() % 180, 0, "whole rows of thumbnails");
    // Kept on disk: the second request gets the same bytes.
    let (status, again, _) = fx
        .get(&format!(
            "/Videos/{item}/Trickplay/320/0.jpg?MediaSourceId={}",
            fx.source
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again, sheet);
}

#[tokio::test]
async fn tile_requests_outside_the_set_are_not_found() {
    if !has_ffmpeg() {
        eprintln!("skipped: ffmpeg is not installed");
        return;
    }
    let fx = fixture().await;
    let item = fx.item.clone();
    // Start and finish the preparation.
    let _ = fx.get(&format!("/Videos/{item}/Trickplay/320/0.jpg")).await;
    wait_for_complete_set(&fx.set_dir).await;

    for uri in [
        // Three thumbnails fit in sheet 0: sheet 1 is past the end of the film.
        format!("/Videos/{item}/Trickplay/320/1.jpg"),
        format!("/Videos/{item}/Trickplay/640/0.jpg"),
        format!("/Videos/{item}/Trickplay/wide/0.jpg"),
        format!("/Videos/{item}/Trickplay/320/sheet.png"),
        format!("/Videos/{}/Trickplay/320/0.jpg", Uuid::new_v4().simple()),
    ] {
        let (status, body, _) = fx.get(&uri).await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "{uri}: {}",
            String::from_utf8_lossy(&body)
        );
    }

    // Without a token: refused.
    let (status, _, _) = send(
        &fx.app,
        Request::builder()
            .uri(format!("/Videos/{item}/Trickplay/320/0.jpg"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
