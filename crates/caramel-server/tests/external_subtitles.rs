//! Subtitle files next to the video (`Movie.en.srt`) reach the web player.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack, TrackKind, UserRole};
use caramel_db::Database;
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

#[tokio::test]
async fn web_player_reads_a_srt_file_next_to_the_video() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let video = root.join("Movie.mp4");
    let srt = root.join("Movie.en.srt");
    std::fs::write(&video, b"not really a video").unwrap();
    std::fs::write(
        &srt,
        "1\r\n00:00:01,000 --> 00:00:02,500\r\nHello <b>there</b>\r\n\r\n2\r\n00:03:00,000 --> 00:03:01,000\r\nLater\r\n",
    )
    .unwrap();

    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("zouhair", "Zouhair", "admin-password-1", UserRole::Admin)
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
        title: "Movie".to_owned(),
        sort_title: "movie".to_owned(),
        original_title: None,
        year: Some(2016),
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: Some(600),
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
    db.upsert_media_item(&movie).await.unwrap();
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: movie.id,
        path: video.to_string_lossy().into_owned(),
        size_bytes: 18,
        container: "mp4".to_owned(),
        duration_seconds: Some(600.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.unwrap();
    let mut external = track(file.id, 10_000, TrackKind::Subtitle, "srt");
    external.language = Some("eng".to_owned());
    external.external_path = Some(srt.to_string_lossy().into_owned());
    db.replace_media_tracks(
        file.id,
        &[
            track(file.id, 0, TrackKind::Video, "h264"),
            track(file.id, 1, TrackKind::Audio, "aac"),
            external.clone(),
        ],
    )
    .await
    .unwrap();

    let app = build_router(AppState::for_tests(db));
    let (status, body) = send(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({ "username": "zouhair", "password": "admin-password-1" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["token"].as_str().unwrap().to_owned();

    let (status, media) = send(
        &app,
        Method::GET,
        &format!("/api/v1/media/{}", movie.id),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{media}");
    let subs = media["subtitleTracks"].as_array().unwrap();
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0]["id"], external.id.to_string());
    assert_eq!(subs[0]["format"], "SRT");
    assert_eq!(subs[0]["languageCode"], "eng");

    let (status, cues) = send(
        &app,
        Method::GET,
        &format!("/api/v1/subtitles/{}?start_ms=0&end_ms=120000", external.id),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cues}");
    assert_eq!(
        cues["cues"],
        json!([{ "startMs": 1000, "endMs": 2500, "text": "Hello <b>there</b>" }])
    );
}
