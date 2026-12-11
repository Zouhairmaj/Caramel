//! Quick Connect from the Caramel web app (CAR-228): a TV asks for a code through the
//! Jellyfin API, someone signed in to Caramel reads which device asked, then approves it.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::sync::LazyLock;
use tower::ServiceExt;
use uuid::Uuid;

/// Passwords made at run time: no credential written in the source.
static ADMIN_PASSWORD: LazyLock<String> = LazyLock::new(|| format!("admin-{}", Uuid::new_v4()));
static MEMBER_PASSWORD: LazyLock<String> = LazyLock::new(|| format!("member-{}", Uuid::new_v4()));
const TV_HEADER: &str = r#"MediaBrowser Client="Jellyfin Android TV", Device="Living Room TV", DeviceId="tv-qc-1", Version="0.18.2""#;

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

async fn tv(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("X-Emby-Authorization", TV_HEADER);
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

async fn token_for(app: &Router, username: &str, password: &str) -> String {
    let (status, body) = send(
        app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({ "username": username, "password": password })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sign-in failed: {body}");
    body["token"].as_str().unwrap().to_owned()
}

/// Router with an admin ("owner") and a member ("nora"); returns their ids.
async fn setup() -> (Router, String, String) {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let admin = db
        .create_user(
            "owner",
            "Owner",
            &ADMIN_PASSWORD,
            caramel_core::UserRole::Admin,
        )
        .await
        .expect("admin");
    let member = db
        .create_user(
            "nora",
            "Nora",
            &MEMBER_PASSWORD,
            caramel_core::UserRole::Member,
        )
        .await
        .expect("member");
    (
        build_router(AppState::for_tests(db)),
        admin.id.to_string(),
        member.id.to_string(),
    )
}

/// The TV asks for a code: `(code, secret)`.
async fn tv_code(app: &Router) -> (String, String) {
    let (status, body) = tv(app, Method::POST, "/QuickConnect/Initiate", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["Code"].as_str().unwrap().to_owned(),
        body["Secret"].as_str().unwrap().to_owned(),
    )
}

fn other_code(code: &str) -> &'static str {
    if code == "100000" { "100001" } else { "100000" }
}

#[tokio::test]
async fn web_shows_the_device_then_approves_it() {
    let (app, _, member_id) = setup().await;
    let admin = token_for(&app, "owner", &ADMIN_PASSWORD).await;
    let (code, secret) = tv_code(&app).await;

    // Signed-out visitors learn nothing.
    let (status, _) = send(
        &app,
        Method::GET,
        &format!("/api/v1/quick-connect/{code}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, device) = send(
        &app,
        Method::GET,
        &format!("/api/v1/quick-connect/{code}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{device}");
    assert_eq!(device["code"], code.as_str());
    assert_eq!(device["deviceName"], "Living Room TV");
    assert_eq!(device["appName"], "Jellyfin Android TV");
    assert_eq!(device["appVersion"], "0.18.2");
    assert_eq!(device["approved"], false);
    assert!(device["requestedAt"].as_str().is_some());

    // The admin signs the TV in as the member.
    let (status, body) = send(
        &app,
        Method::POST,
        &format!("/api/v1/quick-connect/{code}/approve"),
        Some(&admin),
        Some(json!({ "userId": member_id })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (_, device) = send(
        &app,
        Method::GET,
        &format!("/api/v1/quick-connect/{code}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(device["approved"], true);
    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/api/v1/quick-connect/{code}/approve"),
        Some(&admin),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "already approved");

    let (status, session) = tv(
        &app,
        Method::POST,
        "/Users/AuthenticateWithQuickConnect",
        Some(json!({ "Secret": secret })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{session}");
    assert_eq!(session["User"]["Name"], "Nora", "signed in as the member");
}

#[tokio::test]
async fn members_approve_only_for_themselves() {
    let (app, admin_id, _) = setup().await;
    let member = token_for(&app, "nora", &MEMBER_PASSWORD).await;
    let (code, secret) = tv_code(&app).await;

    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/api/v1/quick-connect/{code}/approve"),
        Some(&member),
        Some(json!({ "userId": admin_id })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/api/v1/quick-connect/{code}/approve"),
        Some(&member),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, session) = tv(
        &app,
        Method::POST,
        "/Users/AuthenticateWithQuickConnect",
        Some(json!({ "Secret": secret })),
    )
    .await;
    assert_eq!(session["User"]["Name"], "Nora", "signed in as the member");
}

#[tokio::test]
async fn unknown_codes_are_limited_across_lookup_and_approval() {
    let (app, _, _) = setup().await;
    let admin = token_for(&app, "owner", &ADMIN_PASSWORD).await;
    let (code, _) = tv_code(&app).await;
    let wrong = other_code(&code);

    for _ in 0..4 {
        let (status, body) = send(
            &app,
            Method::GET,
            &format!("/api/v1/quick-connect/{wrong}"),
            Some(&admin),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::GONE);
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("No device is waiting"),
            "{body}"
        );
    }
    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/api/v1/quick-connect/{wrong}/approve"),
        Some(&admin),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::GONE, "fifth wrong code");

    // Now even the right code waits.
    let (status, _) = send(
        &app,
        Method::GET,
        &format!("/api/v1/quick-connect/{code}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn approving_for_a_deleted_account_says_so() {
    let (app, _, member_id) = setup().await;
    let admin = token_for(&app, "owner", &ADMIN_PASSWORD).await;
    let (code, _) = tv_code(&app).await;
    let (status, _) = send(
        &app,
        Method::DELETE,
        &format!("/api/v1/users/{member_id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = send(
        &app,
        Method::POST,
        &format!("/api/v1/quick-connect/{code}/approve"),
        Some(&admin),
        Some(json!({ "userId": member_id })),
    )
    .await;
    assert_eq!(status, StatusCode::GONE, "{body}");
    assert_eq!(body["error"], "That account no longer exists.");
}

/// One `POST /QuickConnect/Authorize` carrying `headers`, as a browser or an app would send it.
async fn approve_with(app: &Router, code: &str, headers: &[(&str, String)]) -> StatusCode {
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri(format!("/QuickConnect/Authorize?code={code}"))
        .header(header::HOST, "nas.lan:8096");
    for (name, value) in headers {
        builder = builder.header(*name, value);
    }
    let request = builder.body(Body::empty()).unwrap();
    app.clone().oneshot(request).await.unwrap().status()
}

/// CAR-273: a page served by another service of the same machine posts a form to the
/// Jellyfin API. The browser attaches the web session cookie; it must not approve a code.
#[tokio::test]
async fn a_form_from_another_origin_cannot_approve_a_code_with_the_session_cookie() {
    let (app, _, _) = setup().await;
    let admin = token_for(&app, "owner", &ADMIN_PASSWORD).await;
    let cookie = format!("{}={admin}", caramel_server::auth::SESSION_COOKIE_NAME);
    let (code, secret) = tv_code(&app).await;

    let forged = [
        vec![
            ("cookie", cookie.clone()),
            ("origin", "http://nas.lan:5000".to_owned()),
            (
                "content-type",
                "application/x-www-form-urlencoded".to_owned(),
            ),
        ],
        vec![
            ("cookie", cookie.clone()),
            ("origin", "https://evil.example".to_owned()),
            ("sec-fetch-site", "cross-site".to_owned()),
        ],
    ];
    for headers in &forged {
        assert_eq!(
            approve_with(&app, &code, headers).await,
            StatusCode::UNAUTHORIZED,
            "{headers:?}"
        );
    }
    let (status, _) = tv(
        &app,
        Method::POST,
        "/Users/AuthenticateWithQuickConnect",
        Some(json!({ "Secret": secret })),
    )
    .await;
    assert_ne!(status, StatusCode::OK, "the code was never approved");

    // A Jellyfin web client hosted elsewhere sends its token in a header: still accepted.
    let hosted_client = [
        ("x-emby-token", admin.clone()),
        ("origin", "https://jellyfin-web.example".to_owned()),
        ("sec-fetch-site", "cross-site".to_owned()),
    ];
    assert_eq!(
        approve_with(&app, &code, &hosted_client).await,
        StatusCode::OK
    );
}

/// The same cookie sent from Caramel's own origin keeps working on the Jellyfin API.
#[tokio::test]
async fn the_session_cookie_still_approves_a_code_from_the_same_origin() {
    let (app, _, _) = setup().await;
    let admin = token_for(&app, "owner", &ADMIN_PASSWORD).await;
    let cookie = format!("{}={admin}", caramel_server::auth::SESSION_COOKIE_NAME);
    let (code, _) = tv_code(&app).await;
    let same_origin = [
        ("cookie", cookie),
        ("origin", "http://nas.lan:8096".to_owned()),
    ];
    assert_eq!(
        approve_with(&app, &code, &same_origin).await,
        StatusCode::OK
    );
}
