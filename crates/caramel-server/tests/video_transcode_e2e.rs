//! Fallback video transcoding through the HTTP API (CAR-18 step 2): a DVD rip (MPEG-2 in
//! Matroska) gets a `transcodeUrl`, and `?video=h264` serves playlists, `init.mp4` and segments
//! that `ffprobe` (test-only) reads as H.264.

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

#[tokio::test]
async fn a_dvd_rip_plays_through_the_h264_conversion() {
    let lib = TempDir::new().unwrap();
    let movie = lib.path().join("Old.Film.2001.DVD.mkv");
    let made = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=720x576:rate=25"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"])
        .args([
            "-t",
            "5",
            "-vf",
            "setsar=64/45",
            "-c:v",
            "mpeg2video",
            "-g",
            "12",
        ])
        .args(["-c:a", "ac3"])
        .arg(&movie)
        .output()
        .expect("ffmpeg must be installed for tests");
    if !made.status.success() {
        eprintln!("skipping: {}", String::from_utf8_lossy(&made.stderr));
        return;
    }

    let db = Database::connect_in_memory().await.unwrap();
    let data_dir = TempDir::new().unwrap();
    let app = build_router(AppState::for_tests_with_data_dir(
        db.clone(),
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
    let (_, body) = send(&app, Method::GET, "/api/v1/media", &token).await;
    let items: Value = serde_json::from_slice(&body).unwrap();
    let item = &items.as_array().unwrap()[0];
    let id = item["id"].as_str().unwrap();
    assert_eq!(item["specs"]["videoCodec"], json!("MPEG-2"));
    let transcode_url = format!("/api/v1/hls/{id}/master.m3u8?video=h264");
    assert_eq!(item["transcodeUrl"], json!(transcode_url));

    let (status, master) = send(&app, Method::GET, &transcode_url, &token).await;
    assert_eq!(status, StatusCode::OK);
    let master = String::from_utf8(master).unwrap();
    assert!(master.contains("CODECS=\"avc1.64"), "{master}");
    assert!(master.contains("RESOLUTION="), "{master}");
    assert!(
        master.contains("media.m3u8?video=h264"),
        "the mode follows the playlist: {master}"
    );

    let (status, media) = send(
        &app,
        Method::GET,
        &format!("/api/v1/hls/{id}/media.m3u8?video=h264"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let media = String::from_utf8(media).unwrap();
    assert!(media.contains("init.mp4?video=h264"), "{media}");
    assert!(media.contains("seg_0.m4s?video=h264"), "{media}");

    let (status, mut init) = send(
        &app,
        Method::GET,
        &format!("/api/v1/hls/{id}/init.mp4?video=h264"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, seg) = send(
        &app,
        Method::GET,
        &format!("/api/v1/hls/{id}/seg_0.m4s?video=h264"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    init.extend_from_slice(&seg);
    let joined = lib.path().join("seg0.mp4");
    fs::write(&joined, &init).unwrap();
    let probe = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v", "-show_entries"])
        .args(["stream=codec_name,width,height", "-of", "csv=p=0"])
        .arg(&joined)
        .output()
        .unwrap();
    let probed = String::from_utf8_lossy(&probe.stdout);
    let expected_width = if cfg!(any(target_arch = "x86_64", target_os = "macos")) {
        // 720p budget: a 576-line DVD is never upscaled, only made square (1024×576).
        "h264,1024,576"
    } else {
        "h264,854,480"
    };
    assert_eq!(probed.trim(), expected_width);

    // A track the server must not convert (Dolby Vision Profile 5 here; 4K on a NAS follows
    // the same rule) is refused by the route itself, not only hidden from `transcodeUrl`: a
    // hand-typed `?video=h264` or an old client must not start the conversion.
    let item_id = uuid::Uuid::parse_str(id).unwrap();
    let file = db
        .list_media_files_for_item(item_id)
        .await
        .unwrap()
        .remove(0);
    let mut tracks = db.list_media_tracks(file.id).await.unwrap();
    for track in &mut tracks {
        if track.kind == caramel_core::TrackKind::Video {
            track.dv_profile = Some(5);
        }
    }
    db.replace_media_tracks(file.id, &tracks).await.unwrap();
    let (_, body) = send(&app, Method::GET, "/api/v1/media", &token).await;
    let items: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(items[0]["transcodeUrl"], Value::Null);
    for name in ["master.m3u8", "media.m3u8", "init.mp4", "seg_0.m4s"] {
        let (status, body) = send(
            &app,
            Method::GET,
            &format!("/api/v1/hls/{id}/{name}?video=h264"),
            &token,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{name}: {}",
            String::from_utf8_lossy(&body)
        );
    }
    // The plain remux of the same file is untouched.
    let (status, _) = send(
        &app,
        Method::GET,
        &format!("/api/v1/hls/{id}/master.m3u8"),
        &token,
    )
    .await;
    assert_ne!(status, StatusCode::BAD_REQUEST);
}
