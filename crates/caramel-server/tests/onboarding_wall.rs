//! First-run onboarding (CAR-150): welcome poster wall, folder video count, background scan.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Path as AxumPath;
use axum::http::{Method, Request, StatusCode, header};
use axum::routing::get;
use caramel_core::{LibraryKind, UserRole};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
) -> (StatusCode, Vec<u8>, Option<String>) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let res = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let content_type = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, bytes, content_type)
}

async fn get_json(app: &Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    let (status, bytes, _) = call(app, Method::GET, uri, token).await;
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Unauthenticated GET from a TCP peer (`None`: no connect info) with a given `Host`.
async fn get_local(
    app: &Router,
    uri: &str,
    peer: Option<&'static str>,
    host: &'static str,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header(header::HOST, host);
    if let Some(peer) = peer {
        builder = builder.extension(axum::extract::ConnectInfo(
            peer.parse::<std::net::SocketAddr>().unwrap(),
        ));
    }
    let res = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn token_for(app: &Router, username: &str, password: &str) -> String {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "username": username, "password": password }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    body["token"].as_str().unwrap().to_owned()
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Fake TMDB: 30 popular movies (one of them a fixed title), English posters for every
/// title except movie 1007, and 3-byte "images".
async fn fake_tmdb(hits: Arc<AtomicUsize>) -> String {
    let discover_hits = Arc::clone(&hits);
    let app = Router::new()
        .route(
            "/3/discover/movie",
            get(move || {
                let hits = Arc::clone(&discover_hits);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    let mut results: Vec<Value> = (1000..1015)
                        .map(|id| json!({ "id": id, "title": format!("Movie {id}"), "poster_path": "/p.jpg" }))
                        .collect();
                    // A fixed title in the year's list must not show twice.
                    results.insert(0, json!({ "id": 1_368_337, "title": "The Odyssey", "poster_path": "/o.jpg" }));
                    axum::Json(json!({ "results": results }))
                }
            }),
        )
        .route(
            "/3/{kind}/{id}/images",
            get(|AxumPath((_kind, id)): AxumPath<(String, i64)>| async move {
                if id == 1007 {
                    return axum::Json(json!({ "posters": [
                        { "file_path": "/textless.jpg", "iso_639_1": null, "vote_average": 9.0, "vote_count": 9 }
                    ] }));
                }
                axum::Json(json!({ "posters": [
                    { "file_path": "/fr.jpg", "iso_639_1": "fr", "vote_average": 9.0, "vote_count": 9 },
                    { "file_path": format!("/en-{id}.jpg"), "iso_639_1": "en", "vote_average": 5.5, "vote_count": 3 }
                ] }))
            }),
        )
        .route("/t/p/w500/{file}", get(|| async { vec![0xFFu8, 0xD8, 0xFF] }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test]
async fn poster_wall_is_fetched_once_cached_and_served() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join(".tmdb_api_key"), "test-key").unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let base = fake_tmdb(Arc::clone(&hits)).await;

    let db = Database::connect_in_memory().await.unwrap();
    let state = AppState::for_tests_with_data_dir(db.clone(), data.path().to_path_buf())
        .with_showcase_tmdb_urls(&format!("{base}/3"), &format!("{base}/t/p"));
    let app = build_router(state);

    let (status, body) = get_json(&app, "/api/v1/onboarding/posters", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let posters = body["posters"].as_array().unwrap();
    // 6 fixed + 14 of the year (15 movies, 1007 has no English poster), fixed first.
    assert_eq!(posters.len(), 20, "{body}");
    assert!(posters[..6].iter().all(|p| p["fixed"] == true));
    assert_eq!(posters[0]["title"], "Dune");
    assert!(posters[6..].iter().all(|p| p["fixed"] == false));
    assert!(!posters.iter().any(|p| p["title"] == "Movie 1007"));
    assert_eq!(
        posters
            .iter()
            .filter(|p| p["title"] == "The Odyssey")
            .count(),
        1
    );

    let url = posters[0]["url"].as_str().unwrap();
    assert_eq!(url, "/api/v1/onboarding/posters/movie-438631.jpg");
    let (status, bytes, content_type) = call(&app, Method::GET, url, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, [0xFF, 0xD8, 0xFF]);
    assert_eq!(content_type.as_deref(), Some("image/jpeg"));

    // Second visit: from the cache, TMDB not asked again.
    let calls = hits.load(Ordering::SeqCst);
    let (_, again) = get_json(&app, "/api/v1/onboarding/posters", None).await;
    assert_eq!(again["posters"].as_array().unwrap().len(), 20);
    assert_eq!(hits.load(Ordering::SeqCst), calls);

    // Only cached file names are served.
    let (status, _, _) = call(
        &app,
        Method::GET,
        "/api/v1/onboarding/posters/..%2Fx.jpg",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = call(
        &app,
        Method::GET,
        "/api/v1/onboarding/posters/wall.json",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn no_key_or_existing_account_means_no_tmdb_call() {
    let data = tempfile::tempdir().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let base = fake_tmdb(Arc::clone(&hits)).await;
    let db = Database::connect_in_memory().await.unwrap();
    let state = AppState::for_tests_with_data_dir(db.clone(), data.path().to_path_buf())
        .with_showcase_tmdb_urls(&format!("{base}/3"), &format!("{base}/t/p"));
    let app = build_router(state);

    // No key (no env key and no key built in): empty wall, the web app shows Caramel cards.
    if std::env::var_os("CARAMEL_TMDB_API_KEY").is_none()
        && std::env::var_os("TMDB_API_KEY").is_none()
        && !option_env!("CARAMEL_TMDB_DEFAULT_KEY").is_some_and(|key| !key.trim().is_empty())
    {
        let (status, body) = get_json(&app, "/api/v1/onboarding/posters", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["posters"].as_array().unwrap().len(), 0);
    }

    // Account exists: even with a key, nothing is fetched any more.
    std::fs::write(data.path().join(".tmdb_api_key"), "test-key").unwrap();
    db.create_user("admin", "Admin", "password123", UserRole::Admin)
        .await
        .unwrap();
    let (_, body) = get_json(&app, "/api/v1/onboarding/posters", None).await;
    assert_eq!(body["posters"].as_array().unwrap().len(), 0);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn video_count_and_background_scan() {
    let media = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(media.path().join("Heat (1995)")).unwrap();
    std::fs::write(
        media.path().join("Heat (1995)/Heat (1995).mkv"),
        b"not a real mkv",
    )
    .unwrap();
    std::fs::write(media.path().join("deadbeef12345678.mp4"), b"x").unwrap();
    std::fs::create_dir_all(media.path().join("@eaDir")).unwrap();
    std::fs::write(media.path().join("@eaDir/thumb.mkv"), b"x").unwrap();
    std::fs::write(media.path().join("notes.txt"), b"x").unwrap();

    let db = Database::connect_in_memory().await.unwrap();
    let app = build_router(AppState::for_tests(db.clone()));
    let count_uri = format!(
        "/api/v1/filesystem/video-count?path={}",
        url_encode(&media.path().to_string_lossy())
    );

    // First run, like the folder picker (CAR-152): only the browser on Caramel's own
    // computer may read folders; another device (NAS set up from a PC) gets 403 and the
    // onboarding screen just shows no count.
    let (status, _) = get_local(
        &app,
        &count_uri,
        Some("192.168.31.20:5000"),
        "192.168.31.70:8096",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = get_local(&app, &count_uri, None, "localhost:8096").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) =
        get_local(&app, &count_uri, Some("127.0.0.1:5000"), "localhost:8096").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["count"], 2);
    assert_eq!(body["truncated"], false);
    let (status, _) = get_local(
        &app,
        "/api/v1/filesystem/video-count?path=relative",
        Some("127.0.0.1:5000"),
        "localhost:8096",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    db.create_user("admin", "Admin", "password123", UserRole::Admin)
        .await
        .unwrap();
    db.create_user("kid", "Kid", "password123", UserRole::Member)
        .await
        .unwrap();
    let admin = token_for(&app, "admin", "password123").await;
    let kid = token_for(&app, "kid", "password123").await;

    // After the first account: admin only.
    let (status, _) = get_json(&app, &count_uri, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = get_json(&app, &count_uri, Some(&kid)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = get_json(&app, "/api/v1/libraries/scan", Some(&kid)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, idle) = get_json(&app, "/api/v1/libraries/scan", Some(&admin)).await;
    assert_eq!(idle["state"], "idle");

    db.create_library(
        "Movies",
        LibraryKind::Movies,
        &media.path().to_string_lossy(),
    )
    .await
    .unwrap();
    let (status, bytes, _) = call(&app, Method::POST, "/api/v1/libraries/scan", Some(&admin)).await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "{}",
        String::from_utf8_lossy(&bytes)
    );

    let mut last = Value::Null;
    for _ in 0..100 {
        let (_, body) = get_json(&app, "/api/v1/libraries/scan", Some(&admin)).await;
        last = body;
        if last["state"] == "done" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(last["state"], "done", "{last}");
    assert_eq!(last["totalFiles"], 2, "{last}");
    assert_eq!(last["processedFiles"], 2, "{last}");
    // One unreadable name, one file that is not really a video.
    assert_eq!(last["needsAttention"], 2, "{last}");
    assert_eq!(last["libraries"][0]["state"], "done");
    assert!(last["recent"].is_array());
}
