//! Friends & family accounts (CAR-20): admin-only user management, separate watch history
//! per account in the web API and in Jellyfin clients, sign-in required everywhere,
//! sessions ended by a password change or account deletion, and brute-force protection.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaItem, MediaKind};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN_PASSWORD: &str = "admin-password-1";
const MEMBER_PASSWORD: &str = "nora-password-1";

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
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

async fn login(app: &Router, username: &str, password: &str) -> (StatusCode, Value) {
    send(
        app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({ "username": username, "password": password })),
    )
    .await
}

async fn token_for(app: &Router, username: &str, password: &str) -> String {
    let (status, body) = login(app, username, password).await;
    assert_eq!(status, StatusCode::OK, "login {username}: {body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn jellyfin_sign_in(app: &Router, username: &str, password: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/Users/AuthenticateByName")
        .header(header::CONTENT_TYPE, "application/json")
        .header(
            "X-Emby-Authorization",
            r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="tv1", Version="8.0""#,
        )
        .body(Body::from(
            json!({ "Username": username, "Pw": password }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn jellyfin_get(app: &Router, uri: &str, token: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(uri)
        .header("X-Emby-Token", token)
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn setup() -> (Router, Uuid) {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    db.create_user(
        "owner",
        "Owner",
        ADMIN_PASSWORD,
        caramel_core::UserRole::Admin,
    )
    .await
    .expect("admin");
    let library = db
        .create_library("Films", LibraryKind::Movies, "/nonexistent/films")
        .await
        .expect("library");
    let now = Utc::now();
    let movie = MediaItem {
        id: Uuid::new_v4(),
        library_id: library.id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: "Dune".to_owned(),
        sort_title: "dune".to_owned(),
        original_title: None,
        year: Some(2021),
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: Some(9_000),
        rating: Some(8.0),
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
    db.upsert_media_item(&movie).await.expect("movie");
    (build_router(AppState::for_tests(db)), movie.id)
}

#[tokio::test]
async fn admin_manages_accounts_and_members_cannot() {
    let (app, _) = setup().await;
    let admin = token_for(&app, "owner", ADMIN_PASSWORD).await;

    // Create a member (default role), display name kept.
    let (status, body) = send(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(&admin),
        Some(json!({ "username": "nora", "displayName": "Nora", "password": MEMBER_PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["role"], "member");
    assert_eq!(body["display_name"], "Nora");
    assert!(body.get("password_hash").is_none());
    let member_id = body["id"].as_str().unwrap().to_owned();

    // Validation: duplicate (case-insensitive), short password, odd username.
    let (status, _) = send(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(&admin),
        Some(json!({ "username": "NORA", "password": MEMBER_PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = send(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(&admin),
        Some(json!({ "username": "leo", "password": "short" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(&admin),
        Some(json!({ "username": "pa pa", "password": MEMBER_PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, list) = send(&app, Method::GET, "/api/v1/users", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["username"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["owner", "nora"]);

    // A member can browse but not administer.
    let member = token_for(&app, "nora", MEMBER_PASSWORD).await;
    let (status, _) = send(&app, Method::GET, "/api/v1/media", Some(&member), None).await;
    assert_eq!(status, StatusCode::OK);
    for (method, uri, body) in [
        (Method::GET, "/api/v1/users", None),
        (
            Method::POST,
            "/api/v1/users",
            Some(json!({ "username": "x", "password": MEMBER_PASSWORD })),
        ),
        (
            Method::POST,
            "/api/v1/libraries",
            Some(json!({ "name": "X", "type": "movie", "path": "/tmp" })),
        ),
        (Method::GET, "/api/v1/settings/metadata", None),
        (Method::GET, "/api/v1/settings/hardware", None),
        (
            Method::PUT,
            "/api/v1/settings/hardware",
            Some(json!({ "videoChipEnabled": true })),
        ),
        (Method::GET, "/api/v1/settings/list-cache", None),
        (
            Method::PUT,
            "/api/v1/settings/list-cache",
            Some(json!({ "limitMb": 256 })),
        ),
        (Method::POST, "/api/v1/settings/list-cache/clear", None),
        (Method::GET, "/api/v1/settings/auto-subtitles", None),
        (
            Method::PUT,
            "/api/v1/settings/auto-subtitles",
            Some(json!({ "enabled": true, "languages": ["fr"] })),
        ),
    ] {
        let (status, _) = send(&app, method, uri, Some(&member), body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
    }

    // The status endpoint describes the signed-in user, and nobody to strangers.
    let (_, status_json) = send(&app, Method::GET, "/api/v1/status", Some(&member), None).await;
    assert_eq!(status_json["account"]["username"], "nora");
    assert_eq!(status_json["account"]["role"], "Member");
    let (_, status_json) = send(&app, Method::GET, "/api/v1/status", None, None).await;
    assert_eq!(status_json["account"]["username"], "");
    assert_eq!(status_json["onboardingCompleted"], true);

    // Admin cannot delete themselves; can delete the member, whose session then dies.
    let (_, me) = send(&app, Method::GET, "/api/v1/auth/me", Some(&admin), None).await;
    let admin_id = me["user"]["id"].as_str().unwrap().to_owned();
    let (status, _) = send(
        &app,
        Method::DELETE,
        &format!("/api/v1/users/{admin_id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(
        &app,
        Method::DELETE,
        &format!("/api/v1/users/{member_id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(&app, Method::GET, "/api/v1/media", Some(&member), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = send(
        &app,
        Method::DELETE,
        &format!("/api/v1/users/{member_id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn admin_sees_the_hardware_and_turns_the_video_chip_on_and_off() {
    let (app, _) = setup().await;
    let admin = token_for(&app, "owner", ADMIN_PASSWORD).await;

    let (status, body) = send(
        &app,
        Method::GET,
        "/api/v1/settings/hardware",
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["processor"]["threads"].as_u64().unwrap() >= 1);
    assert!(body["memory"]["guarded"].is_boolean());
    let chip = &body["videoChip"];
    assert!(chip["enabled"].is_boolean());
    // A machine without a chip says why, a machine with one names it.
    assert!(
        chip["backend"].is_string() || chip["problem"].is_string(),
        "{chip}"
    );

    if std::env::var_os("CARAMEL_TRANSCODE_HW").is_some() {
        // The variable decides: Settings may not change it.
        return;
    }
    for enabled in [true, false] {
        let (status, body) = send(
            &app,
            Method::PUT,
            "/api/v1/settings/hardware",
            Some(&admin),
            Some(json!({ "videoChipEnabled": enabled })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["videoChip"]["setByEnvironment"], false);
        // Without a chip, the switch only matters once one is found; with one, it follows.
        if body["videoChip"]["backend"].is_string() {
            assert_eq!(body["videoChip"]["enabled"], enabled);
        }
    }
    caramel_streamer::remux::video_transcode::set_video_chip_preference(None);
}

#[tokio::test]
async fn admin_chooses_the_memory_of_the_tv_app_lists_and_clears_it() {
    let (app, _) = setup().await;
    let admin = token_for(&app, "owner", ADMIN_PASSWORD).await;
    let uri = "/api/v1/settings/list-cache";

    let (status, body) = send(&app, Method::GET, uri, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["usedBytes"], 0, "nothing asked yet");
    let auto = body["autoBytes"].as_u64().unwrap();
    assert!((15..=120).contains(&(auto / (1024 * 1024))), "{body}");
    if std::env::var_os("CARAMEL_LIST_CACHE_MB").is_some() {
        assert_eq!(body["source"], "environment");
        let (status, _) = send(
            &app,
            Method::PUT,
            uri,
            Some(&admin),
            Some(json!({ "limitMb": 256 })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "the variable decides");
        return;
    }
    assert_eq!(body["source"], "auto");
    assert_eq!(body["limitBytes"], auto);

    let (status, body) = send(
        &app,
        Method::PUT,
        uri,
        Some(&admin),
        Some(json!({ "limitMb": 256 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["source"], "chosen");
    assert_eq!(body["limitBytes"], 256 * 1024 * 1024);

    for wrong in [json!({ "limitMb": 0 }), json!({ "limitMb": 2048 })] {
        let (status, _) = send(&app, Method::PUT, uri, Some(&admin), Some(wrong)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    // A TV app asks for the movies: the list is kept, and Clear lets it go.
    let (_, signed) = jellyfin_sign_in(&app, "owner", ADMIN_PASSWORD).await;
    let tv = signed["AccessToken"].as_str().unwrap().to_owned();
    let (status, _) = jellyfin_get(&app, "/Items?IncludeItemTypes=Movie&Recursive=true", &tv).await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = send(&app, Method::GET, uri, Some(&admin), None).await;
    assert!(body["usedBytes"].as_u64().unwrap() > 0, "{body}");
    let (status, body) = send(
        &app,
        Method::POST,
        &format!("{uri}/clear"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["usedBytes"], 0);

    let (status, body) = send(
        &app,
        Method::PUT,
        uri,
        Some(&admin),
        Some(json!({ "limitMb": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["source"], "auto");
    assert_eq!(body["limitBytes"], auto);
}

#[tokio::test]
async fn library_is_private_without_a_session() {
    let (app, movie) = setup().await;
    for uri in [
        "/api/v1/media".to_owned(),
        format!("/api/v1/media/{movie}"),
        "/api/v1/home".to_owned(),
        "/api/v1/home/featured".to_owned(),
        "/api/v1/home/discover".to_owned(),
        "/api/v1/search?q=dune".to_owned(),
        "/api/v1/collections".to_owned(),
        "/api/v1/libraries".to_owned(),
        "/api/v1/users".to_owned(),
        format!("/api/v1/stream/{movie}"),
        format!("/api/stream/{movie}"),
        format!("/api/v1/hls/{movie}/master.m3u8"),
        format!("/api/v1/subtitles/{}", Uuid::new_v4()),
        "/api/v1/artwork/poster.webp".to_owned(),
    ] {
        let (status, body) = send(&app, Method::GET, &uri, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}: {body}");
        // A forged or garbage token is no better.
        let (status, _) = send(&app, Method::GET, &uri, Some("e30.AAAA"), None).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{uri} with a forged token"
        );
    }
    let (status, _) = send(&app, Method::GET, "/api/v1/health", None, None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn each_account_has_its_own_progress_in_web_and_jellyfin() {
    let (app, movie) = setup().await;
    let admin = token_for(&app, "owner", ADMIN_PASSWORD).await;
    let (status, _) = send(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(&admin),
        Some(json!({ "username": "nora", "password": MEMBER_PASSWORD })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let member = token_for(&app, "nora", MEMBER_PASSWORD).await;

    // The member watches half the film in the web player.
    let (status, _) = send(
        &app,
        Method::PUT,
        &format!("/api/v1/media/{movie}/progress"),
        Some(&member),
        Some(json!({ "progressSeconds": 4500, "durationSeconds": 9000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, home) = send(&app, Method::GET, "/api/v1/home", Some(&member), None).await;
    assert_eq!(home["continue_watching"].as_array().map(Vec::len), Some(1));
    let (_, home) = send(&app, Method::GET, "/api/v1/home", Some(&admin), None).await;
    assert_eq!(home["continue_watching"].as_array().map(Vec::len), Some(0));

    // Infuse: the member signs in as a non-admin and sees the same resume point;
    // the admin's Infuse session does not.
    let (status, signed) = jellyfin_sign_in(&app, "nora", MEMBER_PASSWORD).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(signed["User"]["Policy"]["IsAdministrator"], false);
    let member_jf = signed["AccessToken"].as_str().unwrap().to_owned();
    let (_, admin_signed) = jellyfin_sign_in(&app, "owner", ADMIN_PASSWORD).await;
    let admin_jf = admin_signed["AccessToken"].as_str().unwrap().to_owned();

    let item = movie.simple();
    let (status, detail) = jellyfin_get(&app, &format!("/Items/{item}"), &member_jf).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        detail["UserData"]["PlaybackPositionTicks"],
        json!(4500_i64 * 10_000_000)
    );
    let (_, detail) = jellyfin_get(&app, &format!("/Items/{item}"), &admin_jf).await;
    assert_eq!(detail["UserData"]["PlaybackPositionTicks"], json!(0));

    // /Users lists only the caller, never the other accounts.
    let (_, users) = jellyfin_get(&app, "/Users", &member_jf).await;
    assert_eq!(users.as_array().map(Vec::len), Some(1));
    assert_eq!(users[0]["Name"], "nora");
}

#[tokio::test]
async fn password_changes_end_old_sessions() {
    let (app, _) = setup().await;
    let admin = token_for(&app, "owner", ADMIN_PASSWORD).await;
    let (_, created) = send(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(&admin),
        Some(json!({ "username": "nora", "password": MEMBER_PASSWORD })),
    )
    .await;
    let member_id = created["id"].as_str().unwrap().to_owned();
    let web = token_for(&app, "nora", MEMBER_PASSWORD).await;
    let (_, signed) = jellyfin_sign_in(&app, "nora", MEMBER_PASSWORD).await;
    let tv = signed["AccessToken"].as_str().unwrap().to_owned();

    // Admin resets the forgotten password: the web and TV sessions both end.
    let (status, _) = send(
        &app,
        Method::PUT,
        &format!("/api/v1/users/{member_id}/password"),
        Some(&admin),
        Some(json!({ "password": "new-nora-password" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(&app, Method::GET, "/api/v1/media", Some(&web), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = jellyfin_get(&app, "/Users/Me", &tv).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = login(&app, "nora", MEMBER_PASSWORD).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let web = token_for(&app, "nora", "new-nora-password").await;

    // Changing one's own password keeps this browser signed in (new cookie), ends the rest.
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/account/password")
        .header(header::AUTHORIZATION, format!("Bearer {web}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "currentPassword": "new-nora-password", "nextPassword": "third-password" })
                .to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(request).await.unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .expect("fresh session cookie")
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let (status, _) = send(&app, Method::GET, "/api/v1/media", Some(&web), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let request = Request::builder()
        .uri("/api/v1/media")
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn repeated_wrong_passwords_are_slowed_down() {
    let (app, _) = setup().await;
    for _ in 0..caramel_server::login_limit::MAX_FAILURES {
        let (status, _) = login(&app, "owner", "wrong-password").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    // Even the right password is refused for a while, on the web and on Jellyfin.
    let (status, body) = login(&app, "owner", ADMIN_PASSWORD).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    let (status, _) = jellyfin_sign_in(&app, "Owner", ADMIN_PASSWORD).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    // Other accounts are unaffected (requests in tests have no client IP).
    let (status, _) = login(&app, "someone", "whatever-password").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn sign_ins_get_a_quick_503_when_password_checks_are_saturated() {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    db.create_user(
        "owner",
        "Owner",
        ADMIN_PASSWORD,
        caramel_core::UserRole::Admin,
    )
    .await
    .expect("admin");
    let state = AppState::for_tests(db);

    // A closed semaphore stands for "no slot will free up in time".
    let mut busy = state.clone();
    busy.password_checks = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    busy.password_checks.close();
    let busy_app = build_router(busy);
    for _ in 0..caramel_server::login_limit::MAX_FAILURES * 2 {
        let (status, body) = login(&busy_app, "owner", "wrong-password").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        let (status, _) = jellyfin_sign_in(&busy_app, "owner", "wrong-password").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }

    // Refused attempts were never checked, so they do not count toward the lock
    // (the limiter is shared between both states).
    let (status, body) = login(&build_router(state), "owner", ADMIN_PASSWORD).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_dropped_sign_in_keeps_its_slot_until_the_hash_finishes() {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let mut state = AppState::for_tests(db);
    state.password_checks = std::sync::Arc::new(tokio::sync::Semaphore::new(1));

    // A client that hangs up mid-check: its future is dropped while Argon2 runs (unoptimised
    // Argon2 takes far longer than the 20 ms we leave it to get going).
    {
        let attempt =
            caramel_server::auth::password_sign_in(&state, "ghost", "some-password", None);
        let started = async {
            while state.password_checks.available_permits() > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        };
        tokio::select! {
            _ = attempt => panic!("the password check finished before the client hung up"),
            () = started => {}
        }
    }
    assert_eq!(
        state.password_checks.available_permits(),
        0,
        "the slot stays taken while the abandoned Argon2 check still runs"
    );

    let freed = async {
        while state.password_checks.available_permits() == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(30), freed)
        .await
        .expect("the slot comes back once the hash is done");
}
