//! Writes sent by another website through the visitor's browser are refused (CAR-270).

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::UserRole;
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

async fn app_with_admin() -> (Router, String) {
    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("owner", "Owner", "owner-password", UserRole::Admin)
        .await
        .unwrap();
    let app = build_router(AppState::for_tests(db));

    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "username": "owner", "password": "owner-password" }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .expect("session cookie")
        .to_owned();
    (app, cookie)
}

/// A POST as a browser sends it: `headers` on top of `Host: nas.lan:8096`.
async fn post(app: &Router, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, Option<String>) {
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::HOST, "nas.lan:8096");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let res = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let set_cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let _ = res.into_body().collect().await;
    (status, set_cookie)
}

#[tokio::test]
async fn another_website_cannot_sign_the_visitor_out() {
    let (app, _cookie) = app_with_admin().await;

    // A form on another website: no cookie is needed to hit sign-out.
    let (status, set_cookie) = post(
        &app,
        "/api/v1/auth/logout",
        &[
            ("origin", "https://evil.example"),
            ("content-type", "application/x-www-form-urlencoded"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        set_cookie.is_none(),
        "no cookie may be cleared: {set_cookie:?}"
    );

    // Caramel's own page, and an app without a browser, still sign out.
    let (status, set_cookie) = post(
        &app,
        "/api/v1/auth/logout",
        &[
            ("origin", "http://nas.lan:8096"),
            ("content-type", "application/json"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(set_cookie.is_some());
    let (status, _) = post(&app, "/api/v1/auth/logout", &[]).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn another_service_of_the_same_machine_cannot_start_a_scan() {
    let (app, cookie) = app_with_admin().await;

    // Same site, other port: the browser attaches the admin's cookie to this bodyless form.
    for uri in [
        "/api/v1/libraries/scan",
        "/api/v1/libraries/00000000-0000-0000-0000-000000000000/scan",
    ] {
        let (status, _) = post(
            &app,
            uri,
            &[("origin", "http://nas.lan:5000"), ("cookie", &cookie)],
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
    }

    // The admin's own click starts the scan.
    let (status, _) = post(
        &app,
        "/api/v1/libraries/scan",
        &[
            ("origin", "http://nas.lan:8096"),
            ("content-type", "application/json"),
            ("cookie", &cookie),
        ],
    )
    .await;
    assert!(
        status == StatusCode::ACCEPTED || status == StatusCode::OK,
        "{status}"
    );
}
