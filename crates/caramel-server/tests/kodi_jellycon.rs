//! The Kodi add-on JellyCon plays a film from `/Videos/{source}/stream?static=True&
//! PlaySessionId=…&MediaSourceId=…` with no token (Jellyfin serves video streams without
//! sign-in). Caramel accepts the `PlaySessionId` that its own `PlaybackInfo` handed out, for
//! that item only (CAR-216).

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaFile, MediaItem, MediaKind, UserRole};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

async fn raw(app: &Router, request: Request<Body>) -> (StatusCode, Vec<u8>) {
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, bytes.to_vec())
}

fn get(uri: &str) -> Request<Body> {
    Request::builder().uri(uri).body(Body::empty()).unwrap()
}

async fn add_movie(
    db: &Database,
    library: Uuid,
    root: &std::path::Path,
    title: &str,
) -> (MediaItem, MediaFile) {
    let video = root.join(format!("{title}.mp4"));
    std::fs::write(&video, format!("bytes of {title}")).unwrap();
    let now = Utc::now();
    let movie = MediaItem {
        id: Uuid::new_v4(),
        library_id: library,
        parent_id: None,
        kind: MediaKind::Movie,
        title: title.to_owned(),
        sort_title: title.to_lowercase(),
        original_title: None,
        year: Some(2020),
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
        size_bytes: std::fs::metadata(&video).unwrap().len() as i64,
        container: "mp4".to_owned(),
        duration_seconds: Some(600.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.unwrap();
    (movie, file)
}

#[tokio::test]
async fn jellycon_streams_with_the_play_session_id_of_playback_info() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("zouhair", "Zouhair", "admin-password-1", UserRole::Admin)
        .await
        .unwrap();
    let library = db
        .create_library("Films", LibraryKind::Movies, root.to_str().unwrap())
        .await
        .unwrap();
    let (movie, file) = add_movie(&db, library.id, root, "Dune").await;
    let (other, other_file) = add_movie(&db, library.id, root, "Alien").await;
    let app = build_router(AppState::for_tests(db));

    let (status, auth) = raw(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/Users/AuthenticateByName")
            .header(header::CONTENT_TYPE, "application/json")
            .header(
                header::AUTHORIZATION,
                r#"MediaBrowser Client="Kodi JellyCon", Device="Kodi", DeviceId="k1", Version="1.0""#,
            )
            .body(Body::from(
                json!({"Username": "zouhair", "Pw": "admin-password-1"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let auth: Value = serde_json::from_slice(&auth).unwrap();
    let token = auth["AccessToken"].as_str().unwrap().to_owned();

    let item = movie.id.simple().to_string();
    let source = file.id.simple().to_string();
    let (status, info) = raw(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{item}/PlaybackInfo?MaxStreamingBitrate=140000000"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(
                header::AUTHORIZATION,
                format!(r#"MediaBrowser Client="Kodi JellyCon", Device="Kodi", DeviceId="k1", Version="1.0", Token="{token}""#),
            )
            .body(Body::from(json!({"AutoOpenLiveStream": true}).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&info).unwrap();
    let play_session = info["PlaySessionId"].as_str().unwrap().to_owned();
    // Same shape as Jellyfin's: 32 hex digits, so no app sees a change.
    assert_eq!(play_session.len(), 32, "{play_session}");
    assert!(play_session.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(info["MediaSources"][0]["Id"], source);

    // No token and no play session: still refused.
    let (status, _) = raw(
        &app,
        get(&format!(
            "/Videos/{source}/stream?static=True&MediaSourceId={source}"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // JellyCon's URL: the source id, the play session, no token.
    let url = format!(
        "/Videos/{source}/stream?static=True&PlaySessionId={play_session}&MediaSourceId={source}"
    );
    let (status, body) = raw(&app, get(&url)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"bytes of Dune");
    // The item id works too.
    let (status, body) = raw(
        &app,
        get(&format!(
            "/Videos/{item}/stream?static=true&PlaySessionId={play_session}"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"bytes of Dune");

    // The play session of one film does not open another one.
    let other_source = other_file.id.simple().to_string();
    let (status, _) = raw(
        &app,
        get(&format!("/Videos/{other_source}/stream?static=True&PlaySessionId={play_session}&MediaSourceId={other_source}")),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let other_item = other.id.simple().to_string();
    let (status, _) = raw(
        &app,
        get(&format!(
            "/Videos/{other_item}/stream?static=True&PlaySessionId={play_session}"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // An id Caramel never handed out is refused.
    let unknown = Uuid::new_v4().simple().to_string();
    let (status, _) = raw(
        &app,
        get(&format!(
            "/Videos/{source}/stream?static=True&PlaySessionId={unknown}"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
