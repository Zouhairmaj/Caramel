//! Folder picker (CAR-146): who may list the server's folders, and what is listed.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::UserRole;
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn get(app: &Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(Method::GET).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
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

/// Unauthenticated GET from a given TCP peer (`None`: no connect info) and `Host`.
async fn get_from(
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

fn uri_for(path: &std::path::Path) -> String {
    let encoded: String = url_encode(&path.to_string_lossy());
    format!("/api/v1/filesystem/directories?path={encoded}")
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

#[tokio::test]
async fn local_only_during_onboarding_then_admin_only() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Films")).unwrap();
    std::fs::create_dir(dir.path().join("Séries")).unwrap();
    std::fs::create_dir(dir.path().join("@eaDir")).unwrap();
    std::fs::write(dir.path().join("secret.txt"), b"never listed").unwrap();

    let db = Database::connect_in_memory().await.unwrap();
    let app = build_router(AppState::for_tests(db.clone()));

    // First run, no account yet: another device on the network (or a proxy) may NOT browse
    // (CAR-152), whatever the Host header says.
    for (peer, host) in [
        (None, "localhost:8096"),
        (Some("192.168.1.20:5000"), "192.168.1.10:8096"),
        (Some("192.168.1.20:5000"), "localhost:8096"),
        (Some("127.0.0.1:5000"), "zounas.tail1234.ts.net"),
    ] {
        let (status, _) = get_from(&app, &uri_for(dir.path()), peer, host).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{peer:?} {host}");
    }

    // ...but the browser on the computer running Caramel may.
    let (status, body) = get_from(
        &app,
        "/api/v1/filesystem/directories",
        Some("127.0.0.1:5000"),
        "localhost:8096",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["path"].is_null());
    assert!(!body["directories"].as_array().unwrap().is_empty());

    let (status, body) = get_from(
        &app,
        &uri_for(dir.path()),
        Some("127.0.0.1:5000"),
        "127.0.0.1:8096",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let names: Vec<&str> = body["directories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Films", "Séries"]);
    assert!(!body.to_string().contains("secret.txt"));

    // Once accounts exist: anonymous 401, member 403, admin 200.
    db.create_user("admin", "Admin", "admin-password-1", UserRole::Admin)
        .await
        .unwrap();
    db.create_user("maman", "Maman", "maman-password-1", UserRole::Member)
        .await
        .unwrap();
    let (status, _) = get(&app, &uri_for(dir.path()), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let member = token_for(&app, "maman", "maman-password-1").await;
    let (status, _) = get(&app, &uri_for(dir.path()), Some(&member)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let admin = token_for(&app, "admin", "admin-password-1").await;
    let (status, body) = get(&app, &uri_for(dir.path()), Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["directories"].as_array().unwrap().len(), 2);

    // Missing or relative folders are a 400 (the web client reads 404 as "API missing").
    let (status, _) = get(&app, &uri_for(&dir.path().join("nope")), Some(&admin)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = get(
        &app,
        "/api/v1/filesystem/directories?path=relative",
        Some(&admin),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// Native Finder/Explorer dialog (CAR-149): never for a request that is not from this computer.
#[tokio::test]
async fn native_dialog_only_for_this_computer() {
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;

    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("admin", "Admin", "admin-password-1", UserRole::Admin)
        .await
        .unwrap();
    let app = build_router(AppState::for_tests(db));
    let admin = token_for(&app, "admin", "admin-password-1").await;

    let call = |method: Method, peer: &'static str, host: &'static str, token: Option<String>| {
        let app = app.clone();
        async move {
            let mut builder = Request::builder()
                .method(method)
                .uri("/api/v1/filesystem/native-picker")
                .header(header::HOST, host)
                .extension(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
            if let Some(token) = token {
                builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
            }
            let res = app
                .oneshot(builder.body(Body::empty()).unwrap())
                .await
                .unwrap();
            let status = res.status();
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };

    // Anonymous once an account exists.
    let (status, _) = call(Method::GET, "127.0.0.1:5000", "localhost:8096", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Admin from another device on the LAN, or through a proxy with a public host name.
    for (peer, host) in [
        ("192.168.1.20:5000", "192.168.1.10:8096"),
        ("127.0.0.1:5000", "zounas.tail1234.ts.net"),
    ] {
        let (status, body) = call(Method::GET, peer, host, Some(admin.clone())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["available"], false, "{peer} {host}");
        let (status, _) = call(Method::POST, peer, host, Some(admin.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{peer} {host}");
    }
}

/// First-time setup (CAR-153): whoever completes it becomes admin, so never from the Internet.
#[tokio::test]
async fn onboarding_only_from_home_network() {
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;

    let db = Database::connect_in_memory().await.unwrap();
    let app = build_router(AppState::for_tests(db));
    let body = json!({ "username": "zouhair", "password": "admin-password-1" }).to_string();
    let post = |peer: &'static str, forwarded: bool| {
        let app = app.clone();
        let body = body.clone();
        async move {
            let mut builder = Request::builder()
                .method(Method::POST)
                .uri("/api/v1/onboarding")
                .header(header::CONTENT_TYPE, "application/json")
                .extension(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
            if forwarded {
                builder = builder.header("x-forwarded-for", "203.0.113.9");
            }
            app.oneshot(builder.body(Body::from(body)).unwrap())
                .await
                .unwrap()
                .status()
        }
    };

    assert_eq!(post("203.0.113.9:5000", false).await, StatusCode::FORBIDDEN);
    // Tailscale Funnel / reverse proxy: loopback peer carrying a remote visitor.
    assert_eq!(post("127.0.0.1:5000", true).await, StatusCode::FORBIDDEN);
    // A phone or PC at home.
    assert_eq!(post("192.168.31.20:5000", false).await, StatusCode::CREATED);
}
