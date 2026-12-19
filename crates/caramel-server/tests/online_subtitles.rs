//! Subtitles found online (OpenSubtitles.com, SubDL) are saved next to the video and listed
//! as its subtitle tracks (CAR-169). Both services are fakes served on 127.0.0.1.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack, TrackKind, UserRole};
use caramel_db::Database;
use caramel_server::routes::online_subtitles::OnlineSubtitleServices;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn track(file_id: Uuid, index: i32, kind: TrackKind, codec: &str) -> MediaTrack {
    MediaTrack {
        id: Uuid::new_v4(),
        media_file_id: file_id,
        stream_index: index,
        kind,
        codec: codec.to_owned(),
        language: None,
        title: None,
        is_default: false,
        is_forced: false,
        width: None,
        height: None,
        hdr_format: None,
        dv_profile: None,
        channels: None,
        bitrate_bps: None,
        atmos: false,
        external_path: None,
    }
}

const SRT: &str = "1\r\n00:00:01,000 --> 00:00:02,000\r\nBonjour\r\n";

/// A fake of both services; returns its base URL.
async fn fake_services() -> String {
    use axum::Json;
    use axum::extract::Query;
    use axum::routing::{get, post};
    use std::collections::HashMap;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let link = format!("{base}/file/22.srt");
    let router = Router::new()
        .route(
            "/os/subtitles",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                // The hash of the 128 KiB test video, and its TMDB id.
                assert_eq!(q.get("tmdb_id").map(String::as_str), Some("27205"));
                assert_eq!(q.get("languages").map(String::as_str), Some("fr"));
                assert_eq!(q.get("moviehash").map(String::len), Some(16));
                Json(json!({"data": [{"attributes": {"language": "fr", "release": "Inception.2010.BluRay", "download_count": 9, "moviehash_match": true, "files": [{"file_id": 22, "file_name": "Inception.fr.srt"}]}}]}))
            }),
        )
        .route(
            "/os/download",
            post(move |Json(body): Json<Value>| {
                let link = link.clone();
                async move {
                    // File 99: the daily quota is spent (OpenSubtitles answers 406).
                    if body["file_id"] == 99 {
                        return (StatusCode::NOT_ACCEPTABLE, Json(json!({"message": "quota"})));
                    }
                    (StatusCode::OK, Json(json!({"link": link, "file_name": "Inception.fr.srt", "remaining": 4})))
                }
            }),
        )
        .route("/file/22.srt", get(|| async { SRT }))
        .route(
            "/sd/subtitles",
            get(|| async { Json(json!({"status": true, "subtitles": [{"release_name": "Inception.2010.WEB", "language": "FR", "url": "/subtitle/1-2.zip"}]})) }),
        );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

#[tokio::test]
async fn an_admin_finds_a_subtitle_online_and_it_is_saved_next_to_the_film() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let video = root.join("Inception.mkv");
    std::fs::write(&video, vec![7u8; 128 * 1024]).unwrap();

    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("owner", "Owner", "admin-password-1", UserRole::Admin)
        .await
        .unwrap();
    db.create_user("friend", "Friend", "member-password-1", UserRole::Member)
        .await
        .unwrap();
    let library = db
        .create_library("Films", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .unwrap();
    let now = Utc::now();
    let movie = MediaItem {
        id: Uuid::new_v4(),
        library_id: library.id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: "Inception".to_owned(),
        sort_title: "inception".to_owned(),
        original_title: None,
        year: Some(2010),
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: Some(600),
        rating: None,
        rating_votes: None,
        tmdb_id: Some(27205),
        imdb_id: None,
        poster_path: None,
        backdrop_path: None,
        logo_path: None,
        release_date: None,
        added_at: now,
        updated_at: now,
    };
    db.upsert_media_item(&movie).await.unwrap();
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: movie.id,
        path: video.to_string_lossy().into_owned(),
        size_bytes: 128 * 1024,
        container: "mkv".to_owned(),
        duration_seconds: Some(600.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.unwrap();
    db.replace_media_tracks(
        file.id,
        &[
            track(file.id, 0, TrackKind::Video, "h264"),
            track(file.id, 1, TrackKind::Audio, "aac"),
        ],
    )
    .await
    .unwrap();

    let base = fake_services().await;
    let services = OnlineSubtitleServices {
        opensubtitles_base_url: format!("{base}/os"),
        opensubtitles_key: Some("app-key".into()),
        subdl_base_url: format!("{base}/sd"),
        subdl_download_base_url: base.clone(),
        subdl_key: Some("sd-key".into()),
    };
    let app = build_router(AppState::for_tests(db).with_online_subtitles(services));
    let login = |user: &'static str, password: &'static str| {
        let app = app.clone();
        async move {
            let (status, body) = send(
                &app,
                Method::POST,
                "/api/v1/auth/login",
                None,
                Some(json!({ "username": user, "password": password })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body["token"].as_str().unwrap().to_owned()
        }
    };
    let admin = login("owner", "admin-password-1").await;
    let member = login("friend", "member-password-1").await;
    let search = format!("/api/v1/media/{}/online-subtitles?languages=fr", movie.id);

    // Members cannot ask the services or write in the library.
    let (status, _) = send(&app, Method::GET, &search, Some(&member), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, found) = send(&app, Method::GET, &search, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(
        found["providers"],
        json!({"openSubtitles": true, "subDl": true})
    );
    assert_eq!(found["errors"], json!([]));
    let candidates = found["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0]["provider"], "opensubtitles");
    assert_eq!(candidates[0]["hashMatch"], true);
    assert_eq!(candidates[1]["provider"], "subdl");
    assert_eq!(candidates[1]["language"], "fr");

    let download = format!("/api/v1/media/{}/online-subtitles", movie.id);
    let pick = json!({"provider": "opensubtitles", "downloadId": "22", "language": "fr"});
    let (status, _) = send(
        &app,
        Method::POST,
        &download,
        Some(&member),
        Some(pick.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, saved) = send(&app, Method::POST, &download, Some(&admin), Some(pick)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["fileName"], "Inception.fr.opensubtitles.srt");
    assert_eq!(saved["remaining"], 4);
    assert_eq!(
        std::fs::read_to_string(root.join("Inception.fr.opensubtitles.srt")).unwrap(),
        SRT
    );

    // The player lists it at once, in French, and reads its cues.
    let (status, media) = send(
        &app,
        Method::GET,
        &format!("/api/v1/media/{}", movie.id),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{media}");
    let subs = media["subtitleTracks"].as_array().unwrap();
    assert_eq!(subs.len(), 1, "{subs:?}");
    assert_eq!(subs[0]["id"], saved["trackId"]);
    assert_eq!(subs[0]["languageCode"], "fra");
    let (status, cues) = send(
        &app,
        Method::GET,
        &format!(
            "/api/v1/subtitles/{}?start_ms=0&end_ms=60000",
            saved["trackId"].as_str().unwrap()
        ),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cues}");
    assert_eq!(cues["cues"][0]["text"], "Bonjour");

    // A spent quota is its own answer, so the player can offer the other service.
    let (status, answer) = send(
        &app,
        Method::POST,
        &download,
        Some(&admin),
        Some(json!({"provider": "opensubtitles", "downloadId": "99", "language": "fr"})),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{answer}");
    assert_eq!(answer["code"], "download_limit");

    // Bad input never reaches a service.
    for body in [
        json!({"provider": "opensubtitles", "downloadId": "22", "language": "../x"}),
        json!({"provider": "subdl", "downloadId": "https://evil.example/a.zip", "language": "fr"}),
    ] {
        let (status, answer) = send(&app, Method::POST, &download, Some(&admin), Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    }
}

#[tokio::test]
async fn a_build_without_keys_asks_no_service() {
    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("owner", "Owner", "admin-password-1", UserRole::Admin)
        .await
        .unwrap();
    let app = build_router(AppState::for_tests(db));
    let (_, body) = send(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({ "username": "owner", "password": "admin-password-1" })),
    )
    .await;
    let token = body["token"].as_str().unwrap().to_owned();
    let (status, _) = send(
        &app,
        Method::GET,
        &format!("/api/v1/media/{}/online-subtitles", Uuid::new_v4()),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
