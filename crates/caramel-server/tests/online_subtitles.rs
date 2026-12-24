//! Subtitles found online (OpenSubtitles.com, SubDL) are saved next to the video and listed
//! as its subtitle tracks (CAR-169). Both services are fakes served on 127.0.0.1.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack, TrackKind, UserRole};
use caramel_db::Database;
use caramel_server::auto_subtitles::{AutoSubtitles, PassReport};
use caramel_server::routes::online_subtitles::OnlineSubtitleServices;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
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

const ASS: &str = "[Script Info]\nScriptType: v4.00+\n\n[Events]\nFormat: Layer, Start, End, Style, Text\nDialogue: 0,0:00:01.00,0:00:02.00,Default,Bonjour\n";

/// What the fake OpenSubtitles saw: sign-ins, and the `Authorization` of each download.
#[derive(Clone, Default)]
struct Seen {
    /// Searches asked to OpenSubtitles.
    searches: Arc<AtomicUsize>,
    /// The file its search offers, 22 when 0.
    offer: Arc<AtomicU64>,
    /// SubDL has nothing for the film.
    subdl_empty: Arc<AtomicBool>,
    /// A file the next search takes out of the library, as a scan running meanwhile does.
    remove_file: Arc<Mutex<Option<(Database, String)>>>,
    logins: Arc<Mutex<Vec<String>>>,
    downloads: Arc<Mutex<Vec<Option<String>>>>,
}

/// A fake of both services; returns its base URL.
async fn fake_services(seen: Seen) -> String {
    use axum::Json;
    use axum::extract::Query;
    use axum::routing::{get, post};
    use std::collections::HashMap;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let files = format!("{base}/file");
    // Two downloads that get the same refusal at the same time (file 56).
    let together = Arc::new(tokio::sync::Barrier::new(2));
    let Seen {
        searches,
        offer,
        subdl_empty,
        remove_file,
        ..
    } = seen.clone();
    let router = Router::new()
        .route(
            "/os/subtitles",
            get(move |Query(q): Query<HashMap<String, String>>| async move {
                searches.fetch_add(1, Ordering::SeqCst);
                let removed = remove_file.lock().unwrap().take();
                if let Some((db, path)) = removed {
                    assert!(db.delete_media_file_by_path(&path).await.unwrap());
                }
                // The hash of the 128 KiB test video, and its TMDB id.
                assert_eq!(q.get("tmdb_id").map(String::as_str), Some("27205"));
                assert_eq!(q.get("languages").map(String::as_str), Some("fr"));
                assert_eq!(q.get("moviehash").map(String::len), Some(16));
                let file = match offer.load(Ordering::SeqCst) {
                    0 => 22,
                    id => id,
                };
                // 97: as 98, after a while.
                if file == 97 {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                // 98: too many searches today for Caramel's key.
                if file == 97 || file == 98 {
                    return Err(StatusCode::TOO_MANY_REQUESTS);
                }
                Ok(Json(json!({"data": [
                    // Only the foreign-language parts: listed for a person, never picked alone.
                    {"attributes": {"language": "fr", "release": "Inception.2010.FORCED", "download_count": 99, "moviehash_match": true, "foreign_parts_only": true, "files": [{"file_id": 77, "file_name": "Inception.forced.srt"}]}},
                    {"attributes": {"language": "fr", "release": "Inception.2010.BluRay", "download_count": 9, "moviehash_match": true, "files": [{"file_id": file, "file_name": "Inception.fr.srt"}]}}
                ]})))
            }),
        )
        .route(
            "/os/login",
            post(move |Json(body): Json<Value>| {
                let logins = Arc::clone(&seen.logins);
                async move {
                    // Each sign-in gives another token: `jwt-1`, `jwt-2`…
                    let count = {
                        let mut logins = logins.lock().unwrap();
                        logins.push(body["username"].as_str().unwrap().to_owned());
                        logins.len()
                    };
                    if body["password"] != "os-password" {
                        return (StatusCode::UNAUTHORIZED, Json(json!({"message": "no"})));
                    }
                    (StatusCode::OK, Json(json!({"token": format!("jwt-{count}"), "user": {"allowed_downloads": 10}})))
                }
            }),
        )
        .route(
            "/os/download",
            post(move |headers: HeaderMap, Json(body): Json<Value>| {
                let files = files.clone();
                let together = Arc::clone(&together);
                let downloads = Arc::clone(&seen.downloads);
                async move {
                    let bearer = headers
                        .get(header::AUTHORIZATION)
                        .map(|v| v.to_str().unwrap().to_owned());
                    downloads.lock().unwrap().push(bearer.clone());
                    // File 55: the service has forgotten the first token.
                    if body["file_id"] == 55 && bearer.as_deref() == Some("Bearer jwt-1") {
                        return (StatusCode::UNAUTHORIZED, Json(json!({"message": "expired"})));
                    }
                    if body["file_id"] == 56 && bearer.as_deref() == Some("Bearer jwt-1") {
                        together.wait().await;
                        return (StatusCode::UNAUTHORIZED, Json(json!({"message": "expired"})));
                    }
                    let (link, name) = match body["file_id"].as_u64() {
                        Some(33) => (format!("{files}/33.ass"), "Inception.fr.ass"),
                        Some(44) => (format!("{files}/44.srt"), "Inception.fr.srt"),
                        _ => (format!("{files}/22.srt"), "Inception.fr.srt"),
                    };
                    // File 77: the service is down.
                    if body["file_id"] == 77 {
                        return (StatusCode::BAD_GATEWAY, Json(json!({"message": "down"})));
                    }
                    // File 99: the daily quota is spent (OpenSubtitles answers 406).
                    if body["file_id"] == 99 {
                        return (StatusCode::NOT_ACCEPTABLE, Json(json!({"message": "quota"})));
                    }
                    (StatusCode::OK, Json(json!({"link": link, "file_name": name, "remaining": 4})))
                }
            }),
        )
        .route("/file/22.srt", get(|| async { SRT }))
        .route("/file/33.ass", get(|| async { ASS }))
        // The file link itself is refused, after the download was counted.
        .route("/file/44.srt", get(|| async { StatusCode::UNAUTHORIZED }))
        .route(
            "/sd/subtitles",
            get(move || async move {
                if subdl_empty.load(Ordering::SeqCst) {
                    return Json(json!({"status": true, "subtitles": []}));
                }
                Json(json!({"status": true, "subtitles": [{"release_name": "Inception.2010.WEB", "language": "FR", "url": "/subtitle/1-2.zip"}]}))
            }),
        );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

/// A server with one film in `root`, both fake services, an admin and a member.
struct Fixture {
    state: AppState,
    app: Router,
    movie: Uuid,
    admin: String,
    member: String,
}

async fn fixture(root: &Path, data_dir: &Path, seen: Seen) -> Fixture {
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

    let base = fake_services(seen).await;
    let services = OnlineSubtitleServices {
        opensubtitles_base_url: format!("{base}/os"),
        opensubtitles_key: Some("app-key".into()),
        subdl_base_url: format!("{base}/sd"),
        subdl_download_base_url: base.clone(),
        subdl_key: Some("sd-key".into()),
        ..OnlineSubtitleServices::offline()
    };
    let mut state = AppState::for_tests(db).with_online_subtitles(services);
    state.data_dir = data_dir.to_owned();
    let app = build_router(state.clone());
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
    Fixture {
        state,
        app,
        movie: movie.id,
        admin,
        member,
    }
}

#[tokio::test]
async fn an_admin_finds_a_subtitle_online_and_it_is_saved_next_to_the_film() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let Fixture {
        app,
        movie,
        admin,
        member,
        ..
    } = fixture(root, data.path(), Seen::default()).await;
    let search = format!("/api/v1/media/{}/online-subtitles?languages=fr", movie);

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
    assert_eq!(candidates.len(), 3);
    assert_eq!(candidates[0]["foreignPartsOnly"], true);
    assert_eq!(candidates[1]["provider"], "opensubtitles");
    assert_eq!(candidates[1]["hashMatch"], true);
    assert_eq!(candidates[2]["provider"], "subdl");
    assert_eq!(candidates[2]["language"], "fr");

    let download = format!("/api/v1/media/{}/online-subtitles", movie);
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
        &format!("/api/v1/media/{}", movie),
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

    // A service that fails is not Caramel failing: 424, never 503.
    let (status, answer) = send(
        &app,
        Method::POST,
        &download,
        Some(&admin),
        Some(json!({"provider": "opensubtitles", "downloadId": "77", "language": "fr"})),
    )
    .await;
    assert_eq!(status, StatusCode::FAILED_DEPENDENCY, "{answer}");
    assert_eq!(answer["code"], "provider_failed");
    assert_eq!(
        answer["error"],
        "OpenSubtitles answered HTTP 502 Bad Gateway"
    );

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

#[tokio::test]
async fn a_service_that_fails_is_named_and_the_other_still_answers() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let f = fixture(tmp.path(), data.path(), Seen::default()).await;
    // The fake OpenSubtitles only knows French: anything else makes it fail.
    let uri = format!("/api/v1/media/{}/online-subtitles?languages=en", f.movie);
    let (status, found) = send(&f.app, Method::GET, &uri, Some(&f.admin), None).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["candidates"].as_array().unwrap().len(), 1);
    let errors = found["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["provider"], "opensubtitles");
    let message = errors[0]["message"].as_str().unwrap();
    assert!(
        message.starts_with("OpenSubtitles request failed"),
        "{message}"
    );
}

const ACCOUNT: &str = "/api/v1/settings/opensubtitles-account";

#[tokio::test]
async fn an_admin_adds_an_opensubtitles_account_and_downloads_use_it() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    let file = data.path().join(".opensubtitles_account");
    let download = format!("/api/v1/media/{}/online-subtitles", f.movie);
    let pick =
        |id: &str| Some(json!({"provider": "opensubtitles", "downloadId": id, "language": "fr"}));
    let account = |password: &str| Some(json!({"username": " owner ", "password": password}));

    let (status, body) = send(&f.app, Method::GET, ACCOUNT, Some(&f.admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"available": true, "username": null, "refused": false, "allowedDownloads": null})
    );
    for method in [Method::GET, Method::PUT, Method::DELETE] {
        let (status, _) = send(
            &f.app,
            method,
            ACCOUNT,
            Some(&f.member),
            account("os-password"),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    // A wrong password is not kept, and is not a 401 (the web app would sign the admin out).
    let (status, body) = send(
        &f.app,
        Method::PUT,
        ACCOUNT,
        Some(&f.admin),
        account("nope"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "account_refused");
    assert!(!file.exists());

    let (status, body) = send(
        &f.app,
        Method::PUT,
        ACCOUNT,
        Some(&f.admin),
        account("os-password"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"available": true, "username": "owner", "refused": false, "allowedDownloads": 10})
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "mode {mode:o}");
    }

    // The sign-in above is reused: no new one for each download.
    seen.logins.lock().unwrap().clear();
    let (status, body) = send(&f.app, Method::POST, &download, Some(&f.admin), pick("22")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(seen.logins.lock().unwrap().is_empty());
    assert_eq!(
        seen.downloads.lock().unwrap().last().unwrap().as_deref(),
        Some("Bearer jwt-2")
    );

    // Removed: the next download is anonymous again. A copy left by a save that was cut
    // short (Caramel stopped in the middle) goes too.
    let leftover = data.path().join(".opensubtitles_account.tmp");
    std::fs::write(&leftover, "{}").unwrap();
    let (status, body) = send(&f.app, Method::DELETE, ACCOUNT, Some(&f.admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["username"], Value::Null);
    assert!(!file.exists());
    assert!(!leftover.exists());
    let (status, _) = send(&f.app, Method::POST, &download, Some(&f.admin), pick("22")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen.downloads.lock().unwrap().last().unwrap(), &None);
}

#[tokio::test]
async fn a_forgotten_token_is_renewed_once_and_a_refused_account_is_not_tried_again() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    // As after a restart: the account is on disk, no token in memory.
    let file = data.path().join(".opensubtitles_account");
    std::fs::write(&file, r#"{"username":"owner","password":"os-password"}"#).unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    let download = format!("/api/v1/media/{}/online-subtitles", f.movie);
    let pick =
        |id: &str| Some(json!({"provider": "opensubtitles", "downloadId": id, "language": "fr"}));

    let (status, body) = send(&f.app, Method::POST, &download, Some(&f.admin), pick("55")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        *seen.downloads.lock().unwrap(),
        [
            Some("Bearer jwt-1".to_owned()),
            Some("Bearer jwt-2".to_owned())
        ]
    );

    // The password was changed on opensubtitles.com, then Caramel restarted.
    std::fs::write(&file, r#"{"username":"owner","password":"old"}"#).unwrap();
    let seen = Seen::default();
    let other = tempfile::tempdir().unwrap();
    let f = fixture(other.path(), data.path(), seen.clone()).await;
    let download = format!("/api/v1/media/{}/online-subtitles", f.movie);
    for _ in 0..2 {
        let (status, body) =
            send(&f.app, Method::POST, &download, Some(&f.admin), pick("22")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    assert_eq!(
        seen.logins.lock().unwrap().len(),
        1,
        "refused once, not asked again"
    );
    assert_eq!(*seen.downloads.lock().unwrap(), [None, None]);
    let (_, body) = send(&f.app, Method::GET, ACCOUNT, Some(&f.admin), None).await;
    assert_eq!(body["refused"], true, "{body}");
    assert_eq!(body["username"], "owner");
}

#[tokio::test]
async fn a_styled_subtitle_is_saved_as_ass_and_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let f = fixture(tmp.path(), data.path(), Seen::default()).await;
    let (status, saved) = send(
        &f.app,
        Method::POST,
        &format!("/api/v1/media/{}/online-subtitles", f.movie),
        Some(&f.admin),
        Some(json!({"provider": "opensubtitles", "downloadId": "33", "language": "fr"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["fileName"], "Inception.fr.opensubtitles.ass");
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("Inception.fr.opensubtitles.ass")).unwrap(),
        ASS
    );
    let uri = format!("/api/v1/media/{}", f.movie);
    let (_, media) = send(&f.app, Method::GET, &uri, Some(&f.admin), None).await;
    let subs = media["subtitleTracks"].as_array().unwrap();
    assert_eq!(subs.len(), 1, "{subs:?}");
    assert_eq!(subs[0]["id"], saved["trackId"]);
    assert_eq!(subs[0]["format"], "ASS");
}

#[tokio::test]
async fn a_refused_file_link_does_not_spend_a_second_download() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let file = data.path().join(".opensubtitles_account");
    std::fs::write(&file, r#"{"username":"owner","password":"os-password"}"#).unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    let (status, body) = send(
        &f.app,
        Method::POST,
        &format!("/api/v1/media/{}/online-subtitles", f.movie),
        Some(&f.admin),
        Some(json!({"provider": "opensubtitles", "downloadId": "44", "language": "fr"})),
    )
    .await;
    assert_eq!(status, StatusCode::FAILED_DEPENDENCY, "{body}");
    assert_eq!(
        body["error"],
        "OpenSubtitles answered HTTP 401 Unauthorized"
    );
    assert_eq!(seen.downloads.lock().unwrap().len(), 1);
    assert_eq!(seen.logins.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn two_downloads_refused_together_renew_the_sign_in_once() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let file = data.path().join(".opensubtitles_account");
    std::fs::write(&file, r#"{"username":"owner","password":"os-password"}"#).unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    let uri = format!("/api/v1/media/{}/online-subtitles", f.movie);
    let pick = || {
        let body = json!({"provider": "opensubtitles", "downloadId": "56", "language": "fr"});
        send(&f.app, Method::POST, &uri, Some(&f.admin), Some(body))
    };
    let (first, second) = tokio::join!(pick(), pick());
    assert_eq!(first.0, StatusCode::OK, "{}", first.1);
    assert_eq!(second.0, StatusCode::OK, "{}", second.1);
    assert_eq!(
        seen.logins.lock().unwrap().len(),
        2,
        "one sign-in, then one renewal for both"
    );
}

const AUTO: &str = "/api/v1/settings/auto-subtitles";

/// Turns the automatic downloads on for French.
async fn turn_on(f: &Fixture) {
    let body = json!({"enabled": true, "languages": ["fr"]});
    let (status, answer) = send(&f.app, Method::PUT, AUTO, Some(&f.admin), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

/// Adds a file of the film to the library, as a scan does, with these subtitle languages
/// inside it (`(language, forced)`).
async fn add_file(f: &Fixture, root: &Path, name: &str, inside: &[(&str, bool)]) -> Uuid {
    let video = root.join(name);
    std::fs::write(&video, vec![7u8; 128 * 1024]).unwrap();
    let now = Utc::now();
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: f.movie,
        path: video.to_string_lossy().into_owned(),
        size_bytes: 128 * 1024,
        container: "mkv".to_owned(),
        duration_seconds: Some(600.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    };
    f.state.db.upsert_media_file(&file).await.unwrap();
    let mut tracks = vec![track(file.id, 0, TrackKind::Video, "h264")];
    for (index, (language, forced)) in (1..).zip(inside) {
        let mut subtitle = track(file.id, index, TrackKind::Subtitle, "subrip");
        subtitle.language = Some((*language).to_owned());
        subtitle.is_forced = *forced;
        tracks.push(subtitle);
    }
    f.state
        .db
        .replace_media_tracks(file.id, &tracks)
        .await
        .unwrap();
    file.id
}

#[tokio::test]
async fn automatic_subtitles_are_off_until_an_admin_chooses_languages() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    let (status, body) = send(&f.app, Method::GET, AUTO, Some(&f.admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"providers": {"openSubtitles": true, "subDl": true}, "enabled": false, "languages": []})
    );

    add_file(&f, tmp.path(), "New.mkv", &[]).await;
    let report = AutoSubtitles::default()
        .run_pass(&f.state, Utc::now())
        .await
        .unwrap();
    assert_eq!(report, PassReport::default());
    assert_eq!(seen.searches.load(Ordering::SeqCst), 0);

    for bad in [
        json!({"enabled": true, "languages": []}),
        json!({"enabled": true, "languages": ["french"]}),
    ] {
        let (status, _) = send(&f.app, Method::PUT, AUTO, Some(&f.admin), Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    turn_on(&f).await;
    // Turned off, the languages are kept for the next time.
    let off = json!({"enabled": false, "languages": ["fr"]});
    send(&f.app, Method::PUT, AUTO, Some(&f.admin), Some(off)).await;
    let (_, body) = send(&f.app, Method::GET, AUTO, Some(&f.admin), None).await;
    assert_eq!(
        body,
        json!({"providers": {"openSubtitles": true, "subDl": true}, "enabled": false, "languages": ["fr"]})
    );
}

#[tokio::test]
async fn a_new_file_gets_the_subtitles_it_lacks_once() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    turn_on(&f).await;
    let new = add_file(&f, tmp.path(), "New.mkv", &[("eng", false), ("fre", true)]).await;
    // French is there already, whatever way its language is written.
    add_file(&f, tmp.path(), "Complete.mkv", &[("fre", false)]).await;

    let mut job = AutoSubtitles::default();
    let report = job.run_pass(&f.state, Utc::now()).await.unwrap();
    assert_eq!(
        report,
        PassReport {
            searched: 1,
            saved: 1
        }
    );
    let saved = tmp.path().join("New.fr.opensubtitles.srt");
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), SRT);
    // The film that was there before the option was turned on is left alone.
    assert!(!tmp.path().join("Inception.fr.opensubtitles.srt").exists());
    let tracks = f.state.db.list_media_tracks(new).await.unwrap();
    let external: Vec<_> = tracks
        .iter()
        .filter(|t| t.external_path.is_some())
        .collect();
    assert_eq!(external.len(), 1, "{external:?}");
    assert_eq!(external[0].language.as_deref(), Some("fra"));

    // Deleted by the owner: it does not come back.
    std::fs::remove_file(&saved).unwrap();
    f.state
        .db
        .replace_external_subtitle_tracks(new, Vec::new())
        .await
        .unwrap();
    assert_eq!(
        job.run_pass(&f.state, Utc::now()).await.unwrap(),
        PassReport::default()
    );
    assert!(!saved.exists());
}

#[tokio::test]
async fn a_spent_daily_quota_stops_the_automatic_downloads_for_a_while() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let mut f = fixture(tmp.path(), data.path(), seen.clone()).await;
    let services = OnlineSubtitleServices {
        subdl_key: None,
        ..(*f.state.online_subtitles).clone()
    };
    f.state = f.state.clone().with_online_subtitles(services);
    turn_on(&f).await;
    add_file(&f, tmp.path(), "One.mkv", &[]).await;
    add_file(&f, tmp.path(), "Two.mkv", &[]).await;

    seen.offer.store(99, Ordering::SeqCst);
    let mut job = AutoSubtitles::default();
    for _ in 0..2 {
        assert_eq!(job.run_pass(&f.state, Utc::now()).await.unwrap().saved, 0);
        // Neither the second film nor the second pass asks a service that said no.
        assert_eq!(seen.searches.load(Ordering::SeqCst), 1);
        assert_eq!(seen.downloads.lock().unwrap().len(), 1);
    }

    // Some hours later, both films are still waiting for theirs.
    seen.offer.store(22, Ordering::SeqCst);
    let later = Utc::now() + chrono::Duration::hours(7);
    let report = job.run_pass(&f.state, later).await.unwrap();
    assert_eq!(report.saved, 2);
}

#[tokio::test]
async fn a_service_rests_six_hours_from_its_refusal_not_from_the_start_of_the_pass() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let mut f = fixture(tmp.path(), data.path(), seen.clone()).await;
    let services = OnlineSubtitleServices {
        subdl_key: None,
        ..(*f.state.online_subtitles).clone()
    };
    f.state = f.state.clone().with_online_subtitles(services);
    turn_on(&f).await;
    add_file(&f, tmp.path(), "One.mkv", &[]).await;

    // The refusal comes one second after the pass started.
    seen.offer.store(97, Ordering::SeqCst);
    let mut job = AutoSubtitles::default();
    let start = Utc::now();
    job.run_pass(&f.state, start).await.unwrap();
    assert_eq!(seen.searches.load(Ordering::SeqCst), 1);

    seen.offer.store(22, Ordering::SeqCst);
    let too_soon = start + chrono::Duration::hours(6) + chrono::Duration::milliseconds(500);
    let report = job.run_pass(&f.state, too_soon).await.unwrap();
    assert_eq!(report, PassReport::default(), "still resting");
    let rested = start + chrono::Duration::hours(6) + chrono::Duration::minutes(5);
    assert_eq!(job.run_pass(&f.state, rested).await.unwrap().saved, 1);
}

#[tokio::test]
async fn a_title_only_one_service_was_asked_for_is_not_given_up() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    turn_on(&f).await;
    add_file(&f, tmp.path(), "One.mkv", &[]).await;
    add_file(&f, tmp.path(), "Two.mkv", &[]).await;
    // OpenSubtitles is at its limit every time, and SubDL has neither film.
    seen.offer.store(99, Ordering::SeqCst);
    seen.subdl_empty.store(true, Ordering::SeqCst);
    let mut job = AutoSubtitles::default();
    let start = Utc::now();
    for day in [0, 2, 6, 14, 30] {
        let now = start + chrono::Duration::days(day);
        assert_eq!(job.run_pass(&f.state, now).await.unwrap().saved, 0);
    }
    // SubDL is not asked again at every pass for the film it does not have.
    let soon = start + chrono::Duration::days(30);
    assert!(job.run_pass(&f.state, soon).await.unwrap().searched <= 1);

    seen.offer.store(22, Ordering::SeqCst);
    let later = start + chrono::Duration::days(60);
    assert_eq!(job.run_pass(&f.state, later).await.unwrap().saved, 2);
}

#[tokio::test]
async fn a_search_refused_for_its_quota_does_not_give_the_title_up() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    turn_on(&f).await;
    add_file(&f, tmp.path(), "One.mkv", &[]).await;
    add_file(&f, tmp.path(), "Two.mkv", &[]).await;
    seen.offer.store(98, Ordering::SeqCst);
    seen.subdl_empty.store(true, Ordering::SeqCst);
    let mut job = AutoSubtitles::default();
    let start = Utc::now();
    job.run_pass(&f.state, start).await.unwrap();
    // The quota is Caramel's, not the title's: the second film does not ask again.
    assert_eq!(seen.searches.load(Ordering::SeqCst), 1);
    for day in [2, 6, 14, 30] {
        let now = start + chrono::Duration::days(day);
        assert_eq!(job.run_pass(&f.state, now).await.unwrap().saved, 0);
    }
    seen.offer.store(22, Ordering::SeqCst);
    let later = start + chrono::Duration::days(60);
    assert_eq!(job.run_pass(&f.state, later).await.unwrap().saved, 2);
}

#[tokio::test]
async fn a_file_removed_during_a_pass_does_not_stop_it() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    turn_on(&f).await;
    add_file(&f, tmp.path(), "Older.mkv", &[]).await;
    add_file(&f, tmp.path(), "Newer.mkv", &[]).await;
    let gone = tmp.path().join("Newer.mkv").to_string_lossy().into_owned();
    *seen.remove_file.lock().unwrap() = Some((f.state.db.clone(), gone));
    let report = AutoSubtitles::default()
        .run_pass(&f.state, Utc::now())
        .await
        .unwrap();
    assert_eq!(report.saved, 1);
    assert!(tmp.path().join("Older.fr.opensubtitles.srt").exists());
}

#[tokio::test]
async fn a_film_waits_for_its_details_before_a_lookup() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    turn_on(&f).await;
    add_file(&f, tmp.path(), "New.mkv", &[]).await;
    let known = f.state.db.get_media_item(f.movie).await.unwrap().unwrap();
    let unknown = MediaItem {
        tmdb_id: None,
        ..known.clone()
    };
    f.state.db.upsert_media_item(&unknown).await.unwrap();
    let mut job = AutoSubtitles::default();
    let report = job.run_pass(&f.state, Utc::now()).await.unwrap();
    assert_eq!(report, PassReport::default());

    // Matched a moment later: looked for at once, not a day later.
    f.state.db.upsert_media_item(&known).await.unwrap();
    let report = job.run_pass(&f.state, Utc::now()).await.unwrap();
    assert_eq!(report.saved, 1);
}

#[tokio::test]
async fn a_failed_lookup_is_not_repeated_at_every_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    turn_on(&f).await;
    add_file(&f, tmp.path(), "New.mkv", &[]).await;
    seen.offer.store(77, Ordering::SeqCst);
    let mut job = AutoSubtitles::default();
    let once = PassReport {
        searched: 1,
        saved: 0,
    };
    assert_eq!(job.run_pass(&f.state, Utc::now()).await.unwrap(), once);
    assert_eq!(
        job.run_pass(&f.state, Utc::now()).await.unwrap(),
        PassReport::default()
    );

    // The next day, it is asked again.
    let tomorrow = Utc::now() + chrono::Duration::hours(25);
    assert_eq!(job.run_pass(&f.state, tomorrow).await.unwrap(), once);
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_caramel_cannot_write_in_spends_no_download() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let f = fixture(tmp.path(), data.path(), seen.clone()).await;
    std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    // The system administrator writes everywhere: nothing to check then.
    if std::fs::write(tmp.path().join("probe"), b"").is_ok() {
        return;
    }
    let (status, answer) = send(
        &f.app,
        Method::POST,
        &format!("/api/v1/media/{}/online-subtitles", f.movie),
        Some(&f.admin),
        Some(json!({"provider": "opensubtitles", "downloadId": "22", "language": "fr"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert!(seen.downloads.lock().unwrap().is_empty());
}
