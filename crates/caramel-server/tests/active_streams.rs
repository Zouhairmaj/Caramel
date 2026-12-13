//! Settings › Active Streams (`CAR-114`), through the real router: a Jellyfin app plays a
//! film, the admin sees it with its app, network and bytes, reads its log, stops it with a
//! message, and the next request of that stream gets the message instead of the film.

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaFile, MediaItem, MediaKind, UserRole};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const TV: ([u8; 4], u16) = ([192, 168, 31, 161], 51000);
const WHOLPHIN: &str =
    r#"MediaBrowser Client="Wholphin", Device="Chambre", DeviceId="tv-1", Version="1.1.2""#;

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Vec<u8>) {
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, bytes.to_vec())
}

fn from(addr: ([u8; 4], u16)) -> ConnectInfo<SocketAddr> {
    ConnectInfo(SocketAddr::from(addr))
}

async fn sign_in(app: &Router, user: &str, password: &str) -> String {
    let (status, body) = send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri("/Users/AuthenticateByName")
            .extension(from(TV))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, WHOLPHIN)
            .body(Body::from(
                json!({"Username": user, "Pw": password}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body: Value = serde_json::from_slice(&body).unwrap();
    body["AccessToken"].as_str().unwrap().to_owned()
}

fn api(method: Method, uri: &str, token: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .extension(from(([127, 0, 0, 1], 40000)))
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

#[tokio::test]
async fn admin_sees_a_jellyfin_stream_reads_its_log_and_stops_it() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("owner", "Owner", "admin-password-1", UserRole::Admin)
        .await
        .unwrap();
    db.create_user("friend", "Friend", "friend-password-1", UserRole::Member)
        .await
        .unwrap();
    let library = db
        .create_library("Films", LibraryKind::Movies, tmp.path().to_str().unwrap())
        .await
        .unwrap();
    let path = tmp.path().join("Hail Mary.mp4");
    let film = vec![7u8; 256 * 1024];
    std::fs::write(&path, &film).unwrap();
    let now = Utc::now();
    let movie = MediaItem {
        id: Uuid::new_v4(),
        library_id: library.id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: "Hail Mary".to_owned(),
        sort_title: "hail mary".to_owned(),
        original_title: None,
        year: Some(2026),
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: Some(9000),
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
    db.upsert_media_file(&MediaFile {
        id: Uuid::new_v4(),
        media_item_id: movie.id,
        path: path.to_string_lossy().into_owned(),
        size_bytes: film.len() as i64,
        container: "mp4".to_owned(),
        duration_seconds: Some(9000.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    })
    .await
    .unwrap();
    let app = build_router(AppState::for_tests(db));

    let friend = sign_in(&app, "friend", "friend-password-1").await;
    let owner = sign_in(&app, "owner", "admin-password-1").await;
    let item = movie.id.simple().to_string();
    let play = || {
        Request::builder()
            .uri(format!(
                "/Videos/{item}/stream?static=true&api_key={friend}"
            ))
            .extension(from(TV))
            .header(header::AUTHORIZATION, WHOLPHIN)
            .body(Body::empty())
            .unwrap()
    };

    // Nothing plays yet.
    let (status, body) = send(&app, api(Method::GET, "/api/v1/streams", &owner, None)).await;
    assert_eq!(status, StatusCode::OK);
    let list: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(list["streams"].as_array().unwrap().len(), 0);

    // The friend's TV plays the film.
    let (status, bytes) = send(&app, play()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes.len(), film.len());
    let (status, _) = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Sessions/Playing/Progress?api_key={friend}"))
            .extension(from(TV))
            .header(header::AUTHORIZATION, WHOLPHIN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"ItemId": item, "PositionTicks": 600_000_000i64, "IsPaused": false})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // A member may not look at other people's streams.
    let (status, _) = send(&app, api(Method::GET, "/api/v1/streams", &friend, None)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The bitrate needs a second of history.
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    let (status, body) = send(&app, api(Method::GET, "/api/v1/streams", &owner, None)).await;
    assert_eq!(status, StatusCode::OK);
    let list: Value = serde_json::from_slice(&body).unwrap();
    let streams = list["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 1, "{list}");
    let stream = &streams[0];
    assert_eq!(stream["userName"], "friend");
    assert_eq!(stream["title"], "Hail Mary");
    assert_eq!(stream["client"]["app"], "Wholphin");
    assert_eq!(stream["client"]["device"], "Chambre");
    assert_eq!(stream["client"]["os"], "Android TV");
    assert_eq!(stream["network"], "local");
    assert_eq!(stream["delivery"]["mode"], "direct");
    // The position moves on with the clock between two reports.
    let position = stream["positionSecs"].as_f64().unwrap();
    assert!((61.0..66.0).contains(&position), "{position}");
    assert_eq!(stream["durationSecs"], 9000.0);
    assert!(stream["bitrateMbps"].as_f64().unwrap() > 0.0, "{stream}");
    let id = stream["id"].as_str().unwrap().to_owned();

    // Its log says how it started.
    let (status, body) = send(
        &app,
        api(
            Method::GET,
            &format!("/api/v1/streams/{id}/logs"),
            &owner,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let logs: Value = serde_json::from_slice(&body).unwrap();
    let texts: Vec<&str> = logs["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert!(texts.iter().any(|t| t.contains("Wholphin")), "{texts:?}");
    let (status, body) = send(
        &app,
        api(
            Method::GET,
            &format!("/api/v1/streams/{id}/graph"),
            &owner,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let graph: Value = serde_json::from_slice(&body).unwrap();
    assert!(!graph["samples"].as_array().unwrap().is_empty(), "{graph}");
    assert_eq!(graph["server"]["otherStreams"], 0);

    // Only an admin can stop it.
    let stop = |token: &str| {
        api(
            Method::POST,
            &format!("/api/v1/streams/{id}/stop"),
            token,
            Some(json!({"message": "Bedtime, finish tomorrow"})),
        )
    };
    let (status, _) = send(&app, stop(&friend)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&app, stop(&owner)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The TV's next request gets the message, not the film.
    let (status, body) = send(&app, play()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let error: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(error["code"], "stream_stopped");
    assert_eq!(error["error"], "Bedtime, finish tomorrow");
    let (status, body) = send(&app, api(Method::GET, "/api/v1/streams", &owner, None)).await;
    assert_eq!(status, StatusCode::OK);
    let list: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(list["streams"].as_array().unwrap().len(), 0);

    // Per-account limit: saved, and bounded.
    let (status, _) = send(
        &app,
        api(
            Method::PUT,
            "/api/v1/settings/streams",
            &owner,
            Some(json!({"streamsPerAccount": 99})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = send(
        &app,
        api(
            Method::PUT,
            "/api/v1/settings/streams",
            &owner,
            Some(json!({"streamsPerAccount": 2})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
}
