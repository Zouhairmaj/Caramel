//! AVI films through the HTTP API (CAR-105): a scan adds them, a Jellyfin app gets the file as
//! it is, under its real container and codecs, and the web API offers no stream a browser could
//! not play.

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

/// Runs FFmpeg; `false` when it cannot do what is asked.
fn ffmpeg(args: &[&str]) -> bool {
    let made = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .expect("ffmpeg must be installed for tests");
    if !made.status.success() {
        eprintln!("skipping: {}", String::from_utf8_lossy(&made.stderr));
    }
    made.status.success()
}

/// Sets Caramel up on the films of `lib` and scans them.
async fn scanned(lib: TempDir) -> (TempDir, TempDir, axum::Router, String) {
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
    (lib, data_dir, app, token)
}

/// `POST /Items/{id}/PlaybackInfo` of an app that says it decodes `video`.
async fn app_source(app: &axum::Router, token: &str, id: &str, video: &str) -> Value {
    let body = json!({ "DeviceProfile": {
        "DirectPlayProfiles": [
            { "Type": "Video", "Container": "avi,mkv,mp4", "VideoCodec": video }
        ],
        "TranscodingProfiles": [
            { "Type": "Video", "Protocol": "hls", "VideoCodec": "h264", "AudioCodec": "aac,ac3" }
        ],
    }});
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/Items/{id}/PlaybackInfo"))
                .header(
                    header::AUTHORIZATION,
                    format!(r#"MediaBrowser Token="{token}""#),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let info: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    info["MediaSources"][0].clone()
}

#[tokio::test]
async fn avi_films_are_added_and_sent_to_apps_as_they_are() {
    let lib = TempDir::new().unwrap();
    let whole = lib.path().join("Old.Film.2003.DVDRip.XviD.avi");
    #[rustfmt::skip]
    let made = ffmpeg(&[
        "-f", "lavfi", "-i", "testsrc2=size=640x352:rate=25:duration=6",
        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=6",
        "-c:v", "mpeg4", "-vtag", "XVID", "-c:a", "ac3", "-ac", "6", whole.to_str().unwrap(),
    ]);
    if !made {
        return;
    }
    fs::write(
        whole.with_extension("srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nHello\n",
    )
    .unwrap();
    let bytes = fs::read(&whole).unwrap();
    // An unfinished download, without the index at the end, stays in the library too.
    let cut = lib.path().join("Cut.Film.2004.divx");
    fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let (_lib, _data_dir, app, token) = scanned(lib).await;

    let (_, body) = send(&app, Method::GET, "/api/v1/media", &token).await;
    let items: Value = serde_json::from_slice(&body).unwrap();
    let items = items.as_array().unwrap();
    assert_eq!(items.len(), 2, "{items:?}");
    let film = |year: i64| items.iter().find(|i| i["year"] == json!(year)).unwrap();
    assert_eq!(film(2004)["specs"]["container"], json!("AVI"));
    let item = film(2003);
    assert_eq!(item["specs"]["container"], json!("AVI"));
    assert_eq!(item["specs"]["videoCodec"], json!("MPEG4"));
    assert_eq!(item["specs"]["width"], json!(640));
    assert_eq!(item["specs"]["directPlay"], json!(false));
    assert_eq!(item["durationSeconds"], json!(6));
    assert_eq!(item["subtitleTracks"].as_array().unwrap().len(), 1);
    for url in ["hlsUrl", "transcodeUrl"] {
        assert!(item.get(url).is_none_or(Value::is_null), "{url}");
    }

    // The app gets the file whether it says it decodes MPEG-4 or not: nothing here converts it,
    // so no conversion is announced.
    let id = item["id"].as_str().unwrap();
    for video in ["mpeg4,h264", "h264"] {
        let source = app_source(&app, &token, id, video).await;
        assert_eq!(source["Container"], json!("avi"));
        assert_eq!(source["SupportsDirectPlay"], json!(true));
        assert!(source.get("TranscodingUrl").is_none_or(Value::is_null));
        let streams = source["MediaStreams"].as_array().unwrap();
        assert_eq!(streams[0]["Codec"], json!("mpeg4"));
        assert_eq!(streams[1]["Codec"], json!("ac3"));
        assert_eq!(streams[1]["Channels"], json!(6));
        assert_eq!(streams[1]["Index"], json!(1));
    }

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/Videos/{id}/stream.avi?static=true"))
                .header("X-Emby-Token", &token)
                .header(header::RANGE, "bytes=100-199")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "video/x-msvideo");
    let part = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(part[..], bytes[100..200]);

    // A stream address typed by hand gives an error, not a broken film.
    let (status, _) = send(
        &app,
        Method::GET,
        &format!("/api/v1/hls/{id}/master.m3u8"),
        &token,
    )
    .await;
    assert!(!status.is_success(), "{status}");
}
