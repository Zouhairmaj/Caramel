//! TS recordings through the HTTP API (CAR-104): a scanned `.ts` file gets an `hlsUrl`, and
//! its playlists, `init.mp4` and segments are an fMP4 that `ffprobe` (test-only) reads with
//! the recording's video and sound.

use std::fs;
use std::process::Command;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

async fn send(app: &axum::Router, method: Method, uri: &str, token: &str) -> (StatusCode, Vec<u8>) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    (
        status,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

/// A library holding one 6 s TV recording (H.264 with B-frames and AAC in MPEG-TS), scanned,
/// with its admin token; `None` when `ffmpeg` cannot make the file.
async fn recording_library() -> Option<(TempDir, TempDir, axum::Router, String)> {
    let lib = TempDir::new().unwrap();
    let movie = lib.path().join("Night.News.2026.ts");
    let made = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=25:duration=6",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=6",
        ])
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-bf",
            "2",
            "-g",
            "25",
        ])
        .args(["-c:a", "aac", "-f", "mpegts"])
        .arg(&movie)
        .output()
        .expect("ffmpeg must be installed for tests");
    if !made.status.success() {
        eprintln!("skipping: {}", String::from_utf8_lossy(&made.stderr));
        return None;
    }

    let db = Database::connect_in_memory().await.unwrap();
    let data_dir = TempDir::new().unwrap();
    let app = build_router(AppState::for_tests_with_data_dir(
        db,
        data_dir.path().to_path_buf(),
    ));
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
                        "libraryName": "Films",
                        "libraryType": "movie",
                        "libraryPath": lib.path().to_string_lossy()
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
    let library_id = onboard["library"]["id"].as_str().unwrap().to_owned();
    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/api/v1/libraries/{library_id}/scan"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    Some((lib, data_dir, app, token))
}

#[tokio::test]
async fn a_tv_recording_plays_in_the_web_player_through_hls() {
    let Some((lib, _data_dir, app, token)) = recording_library().await else {
        return;
    };
    let (_, body) = send(&app, Method::GET, "/api/v1/media", &token).await;
    let items: Value = serde_json::from_slice(&body).unwrap();
    let item = &items.as_array().unwrap()[0];
    let id = item["id"].as_str().unwrap();
    assert_eq!(item["specs"]["container"], json!("TS"));
    let hls_url = format!("/api/v1/hls/{id}/master.m3u8");
    assert_eq!(item["hlsUrl"], json!(hls_url));

    let (status, master) = send(&app, Method::GET, &hls_url, &token).await;
    assert_eq!(status, StatusCode::OK);
    let master = String::from_utf8(master).unwrap();
    assert!(master.contains("CODECS=\"avc1."), "{master}");

    let (status, media) = send(
        &app,
        Method::GET,
        &format!("/api/v1/hls/{id}/media.m3u8"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let media = String::from_utf8(media).unwrap();
    let segments = media.lines().filter(|l| l.starts_with("seg_")).count();
    assert!(segments >= 1, "{media}");

    let (status, mut joined) = send(
        &app,
        Method::GET,
        &format!("/api/v1/hls/{id}/init.mp4"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for n in 0..segments {
        let (status, seg) = send(
            &app,
            Method::GET,
            &format!("/api/v1/hls/{id}/seg_{n}.m4s"),
            &token,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "seg_{n}");
        joined.extend_from_slice(&seg);
    }
    let path = lib.path().join("joined.mp4");
    fs::write(&path, &joined).unwrap();
    let probe = Command::new("ffprobe")
        .args(["-v", "error", "-count_frames", "-show_entries"])
        .args(["stream=codec_name,width,nb_read_frames", "-of", "csv=p=0"])
        .arg(&path)
        .output()
        .unwrap();
    let probed = String::from_utf8_lossy(&probe.stdout);
    let lines: Vec<&str> = probed.lines().collect();
    assert_eq!(lines.first().copied(), Some("h264,320,150"), "{probed}");
    assert!(
        lines.get(1).is_some_and(|l| l.starts_with("aac,")),
        "{probed}"
    );
}
