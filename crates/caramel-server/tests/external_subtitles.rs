//! Subtitle files next to the video (`Movie.en.srt`) reach the web player and the apps that
//! use the Jellyfin API (CAR-210).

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
        "1\r\n00:00:01,000 --> 00:00:02,500\r\nHello <b>there</b>\r\n\r\n2\r\n00:03:00,000 --> 00:03:01,000\r\nTom & Jerry\r\n",
    )
    .unwrap();

    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("owner", "Owner", "admin-password-1", UserRole::Admin)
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
        Some(json!({ "username": "owner", "password": "admin-password-1" })),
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

    // Jellyfin apps (Infuse, Swiftfin…): the file is an external stream of the source…
    let (status, auth) = raw(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/Users/AuthenticateByName")
            .header(header::CONTENT_TYPE, "application/json")
            .header(
                "X-Emby-Authorization",
                r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="tv1", Version="8.0""#,
            )
            .body(Body::from(
                json!({"Username": "owner", "Pw": "admin-password-1"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{auth}");
    let auth: Value = serde_json::from_str(&auth).unwrap();
    let jf_token = auth["AccessToken"].as_str().unwrap().to_owned();
    let item = movie.id.simple().to_string();
    let source_id = file.id.simple().to_string();
    let (status, info) = raw(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{item}/PlaybackInfo"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("X-Emby-Token", &jf_token)
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    let info: Value = serde_json::from_str(&info).unwrap();
    let source = &info["MediaSources"][0];
    // Jellyfin's "Default" subtitle mode turns a file next to the video on.
    assert_eq!(source["DefaultSubtitleStreamIndex"], 10_000);
    let subs: Vec<&Value> = source["MediaStreams"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["Type"] == "Subtitle")
        .collect();
    assert_eq!(subs.len(), 1);
    let sub = subs[0];
    assert_eq!(sub["Index"], 10_000);
    assert_eq!(sub["Codec"], "subrip");
    assert_eq!(sub["Language"], "eng");
    assert_eq!(sub["IsExternal"], true);
    assert_eq!(sub["SupportsExternalStream"], true);
    assert_eq!(sub["IsTextSubtitleStream"], true);
    assert_eq!(sub["DeliveryMethod"], "External");
    assert_eq!(sub["IsExternalUrl"], false);
    let url = sub["DeliveryUrl"].as_str().unwrap().to_owned();
    assert!(
        url.starts_with(&format!(
            "/Videos/{item}/{source_id}/Subtitles/10000/0/Stream.srt?tag="
        )),
        "{url}"
    );

    // An app that takes only WebVTT files gets the `.srt` as `vtt`.
    let (status, info) = raw(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{item}/PlaybackInfo"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("X-Emby-Token", &jf_token)
            .body(Body::from(
                json!({"DeviceProfile": {"SubtitleProfiles": [
                    {"Format": "vtt", "Method": "External"},
                    {"Format": "srt", "Method": "Embed"}
                ]}})
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    let info: Value = serde_json::from_str(&info).unwrap();
    let vtt_url = info["MediaSources"][0]["MediaStreams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["IsExternal"] == true)
        .and_then(|s| s["DeliveryUrl"].as_str())
        .unwrap()
        .to_owned();
    assert!(
        vtt_url.contains("/Subtitles/10000/0/Stream.vtt?tag="),
        "{vtt_url}"
    );

    // …downloaded with the link alone (the app adds no header), re-encoded in UTF-8…
    let get = |uri: String| Request::builder().uri(uri).body(Body::empty()).unwrap();
    let (status, text) = raw(&app, get(url.clone())).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(
        text,
        "1\n00:00:01,000 --> 00:00:02,500\nHello <b>there</b>\n\n2\n00:03:00,000 --> 00:03:01,000\nTom & Jerry\n\n"
    );
    let vtt = url.replace("Stream.srt", "Stream.vtt");
    let (status, text) = raw(&app, get(vtt)).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert!(
        text.starts_with("WEBVTT\n\n00:00:01.000 --> 00:00:02.500\nHello <b>there</b>\n")
            && text.contains("\nTom &amp; Jerry\n"),
        "{text}"
    );

    // …or with the item id as media source and the session token, as apps build it.
    let (status, text) = raw(
        &app,
        Request::builder()
            .uri(format!(
                "/videos/{item}/{item}/subtitles/10000/stream.subrip"
            ))
            .header("X-Emby-Token", &jf_token)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert!(text.starts_with("1\n00:00:01,000"), "{text}");

    // Never without a token or a ticket; no other stream or format.
    let bare = format!("/Videos/{item}/{source_id}/Subtitles/10000/Stream.srt");
    let (status, _) = raw(&app, get(bare)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for wrong in [
        url.replace("/10000/", "/10001/"),
        url.replace("/10000/", "/1/"),
        url.replace("Stream.srt", "Stream.ass"),
    ] {
        let (status, _) = raw(&app, get(wrong.clone())).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{wrong}");
    }
}

#[tokio::test]
async fn jellyfin_apps_get_an_ass_file_next_to_the_video_as_plain_text() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let video = root.join("Movie.mp4");
    let srt = root.join("Movie.fr.ass");
    std::fs::write(&video, b"not really a video").unwrap();
    std::fs::write(
        &srt,
        "[Script Info]\r\nScriptType: v4.00+\r\n\r\n[Events]\r\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\nDialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,{\\i1}Bonjour{\\i0}, toi\r\n",
    )
    .unwrap();

    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("owner", "Owner", "admin-password-1", UserRole::Admin)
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
    let mut external = track(file.id, 10_000, TrackKind::Subtitle, "ass");
    external.language = Some("fre".to_owned());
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

    let (status, auth) = raw(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/Users/AuthenticateByName")
            .header(header::CONTENT_TYPE, "application/json")
            .header(
                "X-Emby-Authorization",
                r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="tv1", Version="8.0""#,
            )
            .body(Body::from(
                json!({"Username": "owner", "Pw": "admin-password-1"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{auth}");
    let auth: Value = serde_json::from_str(&auth).unwrap();
    let jf_token = auth["AccessToken"].as_str().unwrap().to_owned();
    let item = movie.id.simple().to_string();
    let (status, info) = raw(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{item}/PlaybackInfo"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("X-Emby-Token", &jf_token)
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    let info: Value = serde_json::from_str(&info).unwrap();
    let sub = info["MediaSources"][0]["MediaStreams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["IsExternal"] == true)
        .unwrap()
        .clone();
    assert_eq!(sub["Index"], 10_000);
    assert_eq!(sub["IsTextSubtitleStream"], true);
    assert_eq!(sub["DeliveryMethod"], "External");
    // The script is handed over as plain SubRip: styles are dropped, italics stay.
    let url = sub["DeliveryUrl"].as_str().unwrap().to_owned();
    assert!(url.contains("/Subtitles/10000/0/Stream.srt?tag="), "{url}");
    let get = |uri: String| Request::builder().uri(uri).body(Body::empty()).unwrap();
    let (status, text) = raw(&app, get(url)).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(
        text,
        "1\n00:00:01,000 --> 00:00:02,500\n<i>Bonjour</i>, toi\n\n"
    );
}

async fn raw(app: &Router, request: Request<Body>) -> (StatusCode, String) {
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}
