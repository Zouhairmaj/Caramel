//! End-to-end tests for the Jellyfin API compatibility layer: discovery, sign-in with
//! every token format, library browsing, images, `PlaybackInfo`, Direct Play streaming
//! and progress reporting, as Infuse / Swiftfin would call them.

use std::fs;
use std::path::Path;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{
    HdrFormat, LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack, TrackKind, UserRole,
};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

const PASSWORD: &str = "super-secret-password";

struct Fixture {
    app: Router,
    db: Database,
    blur_hashes: std::sync::Arc<caramel_server::blurhash::BlurHashes>,
    data_dir: TempDir,
    _library_dir: TempDir,
    movies_library: Uuid,
    shows_library: Uuid,
    movie: Uuid,
    movie_file: Uuid,
    series: Uuid,
    season: Uuid,
    episodes: [Uuid; 2],
}

fn item(library_id: Uuid, parent_id: Option<Uuid>, kind: MediaKind, title: &str) -> MediaItem {
    let now = Utc::now();
    MediaItem {
        id: Uuid::new_v4(),
        library_id,
        parent_id,
        kind,
        title: title.to_owned(),
        sort_title: title.to_lowercase(),
        original_title: None,
        year: Some(2024),
        season_number: None,
        episode_number: None,
        overview: Some(format!("{title} overview")),
        tagline: None,
        runtime_seconds: Some(1_000),
        rating: Some(8.0),
        rating_votes: None,
        tmdb_id: Some(42),
        imdb_id: None,
        poster_path: None,
        backdrop_path: None,
        logo_path: None,
        release_date: None,
        added_at: now,
        updated_at: now,
    }
}

fn track(file_id: Uuid, index: i32, kind: TrackKind, codec: &str) -> MediaTrack {
    MediaTrack {
        id: Uuid::new_v4(),
        media_file_id: file_id,
        stream_index: index,
        kind,
        codec: codec.to_owned(),
        language: Some("fre".to_owned()),
        title: None,
        is_default: true,
        is_forced: false,
        width: (kind == TrackKind::Video).then_some(3840),
        height: (kind == TrackKind::Video).then_some(2160),
        hdr_format: (kind == TrackKind::Video).then_some(HdrFormat::DolbyVision),
        dv_profile: (kind == TrackKind::Video).then_some(8),
        channels: (kind == TrackKind::Audio).then_some(6),
        bitrate_bps: None,
        atmos: false,
        external_path: None,
    }
}

async fn add_file(db: &Database, dir: &Path, item: &MediaItem, name: &str) -> Uuid {
    let path = dir.join(name);
    fs::write(&path, vec![0xAB; 4096]).expect("write media file");
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: item.id,
        path: path.to_string_lossy().into_owned(),
        size_bytes: 4096,
        container: "mkv".to_owned(),
        duration_seconds: Some(1_000.0),
        bitrate_bps: Some(20_000_000),
        modified_at: Utc::now(),
        created_at: Utc::now(),
    };
    db.upsert_media_file(&file).await.expect("insert file");
    db.replace_media_tracks(
        file.id,
        &[
            track(file.id, 0, TrackKind::Video, "hevc"),
            track(file.id, 1, TrackKind::Audio, "eac3"),
            track(file.id, 2, TrackKind::Subtitle, "srt"),
        ],
    )
    .await
    .expect("insert tracks");
    file.id
}

async fn fixture() -> Fixture {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let data_dir = TempDir::new().expect("data dir");
    let library_dir = TempDir::new().expect("library dir");

    db.create_user("owner", "Owner", PASSWORD, UserRole::Admin)
        .await
        .expect("create user");
    let root = library_dir.path().to_string_lossy().into_owned();
    let movies = db
        .create_library("Films", LibraryKind::Movies, &format!("{root}/movies"))
        .await
        .expect("movies library");
    let shows = db
        .create_library("Séries", LibraryKind::Shows, &format!("{root}/shows"))
        .await
        .expect("shows library");
    fs::create_dir_all(library_dir.path().join("movies")).unwrap();
    fs::create_dir_all(library_dir.path().join("shows")).unwrap();

    let artwork_dir = data_dir.path().join("cache").join("artwork");
    fs::create_dir_all(&artwork_dir).unwrap();
    // A photograph cached today (JPEG) and one an older version cached (WebP).
    fs::write(artwork_dir.join("dune_poster.jpg"), b"\xFF\xD8\xFF0000").unwrap();
    fs::write(artwork_dir.join("show_poster.webp"), b"RIFF1111WEBPVP8 ").unwrap();

    let mut movie = item(movies.id, None, MediaKind::Movie, "Dune Part Two");
    movie.poster_path = Some("/api/v1/artwork/dune_poster.jpg".to_owned());
    db.upsert_media_item(&movie).await.unwrap();
    let movie_file = add_file(&db, &library_dir.path().join("movies"), &movie, "Dune.mkv").await;

    let mut series = item(shows.id, None, MediaKind::Series, "Hope");
    series.poster_path = Some("/api/v1/artwork/show_poster.webp".to_owned());
    db.upsert_media_item(&series).await.unwrap();
    let mut season = item(shows.id, Some(series.id), MediaKind::Season, "Season 1");
    season.season_number = Some(1);
    db.upsert_media_item(&season).await.unwrap();
    let shows_dir = library_dir.path().join("shows");
    let mut episodes = [Uuid::nil(); 2];
    for (n, slot) in episodes.iter_mut().enumerate() {
        let mut ep = item(
            shows.id,
            Some(season.id),
            MediaKind::Episode,
            &format!("Episode {}", n + 1),
        );
        ep.season_number = Some(1);
        ep.episode_number = Some(i32::try_from(n).unwrap() + 1);
        db.upsert_media_item(&ep).await.unwrap();
        add_file(&db, &shows_dir, &ep, &format!("Hope.S01E0{}.mkv", n + 1)).await;
        *slot = ep.id;
    }

    let state = AppState::for_tests_with_data_dir(db.clone(), data_dir.path().to_path_buf());
    let blur_hashes = std::sync::Arc::clone(&state.blur_hashes);
    Fixture {
        app: build_router(state),
        db,
        blur_hashes,
        data_dir,
        _library_dir: library_dir,
        movies_library: movies.id,
        shows_library: shows.id,
        movie: movie.id,
        movie_file,
        series: series.id,
        season: season.id,
        episodes,
    }
}

fn jf(id: Uuid) -> String {
    id.simple().to_string()
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Vec<u8>) {
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, bytes)
}

async fn get_json(app: &Router, uri: &str, token: &str) -> Value {
    let (status, body) = send(
        app,
        Request::builder()
            .uri(uri)
            .header("X-Emby-Token", token)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "GET {uri}: {}",
        String::from_utf8_lossy(&body)
    );
    serde_json::from_slice(&body).expect("JSON body")
}

async fn post_json(app: &Router, uri: &str, token: &str, body: Value) -> StatusCode {
    send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header("X-Emby-Token", token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
    .0
}

async fn sign_in(app: &Router) -> (String, String) {
    let (status, body) = send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri("/Users/AuthenticateByName")
            .header(header::CONTENT_TYPE, "application/json")
            .header(
                "X-Emby-Authorization",
                r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="abc", Version="8.0""#,
            )
            .body(Body::from(
                json!({"Username": "owner", "Pw": PASSWORD}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["SessionInfo"]["Client"], "Infuse");
    assert_eq!(json["User"]["Policy"]["IsAdministrator"], true);
    (
        json["AccessToken"].as_str().unwrap().to_owned(),
        json["User"]["Id"].as_str().unwrap().to_owned(),
    )
}

#[tokio::test]
async fn discovery_and_sign_in() {
    let fx = fixture().await;

    // Public info, with any casing of the path.
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .uri("/system/info/PUBLIC")
            .header(header::HOST, "192.168.1.70:8098")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(info["ProductName"], "Jellyfin Server");
    assert_eq!(info["LocalAddress"], "http://192.168.1.70:8098");
    assert_eq!(info["Id"].as_str().unwrap().len(), 32);

    // Wrong password is refused.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/Users/AuthenticateByName")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"Username": "owner", "Pw": "nope"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Emby-style clients send the legacy SHA-1 `Password` next to `Pw`: `Pw` wins,
    // and the username is matched without case.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/users/authenticatebyname")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "Username": "Owner",
                    "Password": "da39a3ee5e6b4b0d3255bfef95601890afd80709",
                    "Pw": PASSWORD,
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (token, user_id) = sign_in(&fx.app).await;

    // Authenticated calls without a token are refused.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri("/Users/Me")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Every token format is accepted.
    for request in [
        Request::builder().uri("/Users/Me").header(
            header::AUTHORIZATION,
            format!(r#"MediaBrowser Client="Swiftfin", Token="{token}""#),
        ),
        Request::builder().uri(format!("/Users/Me?api_key={token}")),
        Request::builder()
            .uri("/Users/Me")
            .header("X-Emby-Token", &token),
    ] {
        let (status, body) = send(&fx.app, request.body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        let me: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(me["Id"], user_id.as_str());
        assert_eq!(me["Name"], "Owner");
    }

    let user = get_json(&fx.app, &format!("/Users/{user_id}"), &token).await;
    assert_eq!(user["Id"], user_id.as_str());

    // The web UI keeps working next to the Jellyfin routes.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri("/api/v1/status")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn browse_libraries_and_shows() {
    let fx = fixture().await;
    let (token, user_id) = sign_in(&fx.app).await;

    let views = get_json(&fx.app, &format!("/Users/{user_id}/Views"), &token).await;
    assert_eq!(views["TotalRecordCount"], 2);
    let kinds: Vec<&str> = views["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["CollectionType"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"movies") && kinds.contains(&"tvshows"));

    // Movies of a library, Swiftfin style.
    let movies = get_json(
        &fx.app,
        &format!(
            "/Users/{user_id}/Items?ParentId={}&IncludeItemTypes=Movie&Recursive=true&SortBy=SortName&SortOrder=Ascending&StartIndex=0&Limit=50",
            jf(fx.movies_library)
        ),
        &token,
    )
    .await;
    assert_eq!(movies["TotalRecordCount"], 1);
    let movie = &movies["Items"][0];
    assert_eq!(movie["Id"], jf(fx.movie));
    assert_eq!(movie["Type"], "Movie");
    assert_eq!(movie["RunTimeTicks"], 1_000i64 * 10_000_000);
    let poster_tag = movie["ImageTags"]["Primary"].as_str().unwrap().to_owned();
    assert!(poster_tag.starts_with("dune_poster-"), "{poster_tag}");
    assert_eq!(movie["UserData"]["Played"], false);

    // Series of the TV library, then seasons and episodes.
    let shows = get_json(
        &fx.app,
        &format!(
            "/Items?parentId={}&includeItemTypes=Series&recursive=true",
            jf(fx.shows_library)
        ),
        &token,
    )
    .await;
    assert_eq!(shows["Items"][0]["Id"], jf(fx.series));
    assert_eq!(shows["Items"][0]["ChildCount"], 1);
    assert_eq!(shows["Items"][0]["UserData"]["UnplayedItemCount"], 2);

    let seasons = get_json(
        &fx.app,
        &format!("/Shows/{}/Seasons", jf(fx.series)),
        &token,
    )
    .await;
    assert_eq!(seasons["Items"][0]["Id"], jf(fx.season));
    assert_eq!(seasons["Items"][0]["IndexNumber"], 1);
    // Season without its own poster shows the series one.
    assert!(
        seasons["Items"][0]["ImageTags"]["Primary"]
            .as_str()
            .unwrap()
            .starts_with("show_poster-")
    );

    let episodes = get_json(
        &fx.app,
        &format!(
            "/Shows/{}/Episodes?SeasonId={}&Fields=MediaSources",
            jf(fx.series),
            jf(fx.season)
        ),
        &token,
    )
    .await;
    assert_eq!(episodes["TotalRecordCount"], 2);
    let ep = &episodes["Items"][0];
    assert_eq!(ep["Id"], jf(fx.episodes[0]));
    assert_eq!(ep["SeriesId"], jf(fx.series));
    assert_eq!(ep["SeasonId"], jf(fx.season));
    assert_eq!(ep["ParentIndexNumber"], 1);
    assert_eq!(ep["IndexNumber"], 1);
    assert!(
        ep["SeriesPrimaryImageTag"]
            .as_str()
            .unwrap()
            .starts_with("show_poster-")
    );
    assert_eq!(ep["MediaSources"][0]["SupportsDirectPlay"], true);

    // Item detail with sources, streams and people.
    let detail = get_json(
        &fx.app,
        &format!("/Users/{user_id}/Items/{}", jf(fx.movie)),
        &token,
    )
    .await;
    let source = &detail["MediaSources"][0];
    assert_eq!(source["Id"], jf(fx.movie_file));
    assert_eq!(source["Container"], "mkv");
    assert_eq!(source["SupportsTranscoding"], false);
    let streams = source["MediaStreams"].as_array().unwrap();
    assert_eq!(streams[0]["Type"], "Video");
    assert_eq!(streams[0]["VideoRange"], "HDR");
    assert_eq!(streams[0]["VideoRangeType"], "DOVIWithHDR10");
    assert_eq!(streams[1]["Type"], "Audio");
    assert_eq!(streams[1]["Codec"], "eac3");
    assert_eq!(streams[1]["Channels"], 6);
    assert_eq!(streams[2]["Codec"], "subrip");
    assert_eq!(streams[2]["IsTextSubtitleStream"], true);

    // Search.
    let found = get_json(&fx.app, "/Items?SearchTerm=Dune&Recursive=true", &token).await;
    assert_eq!(found["Items"][0]["Id"], jf(fx.movie));
    let scoped = get_json(
        &fx.app,
        &format!(
            "/Items?SearchTerm=Dune&Recursive=true&ParentId={}",
            jf(fx.shows_library)
        ),
        &token,
    )
    .await;
    assert_eq!(scoped["TotalRecordCount"], 0);
    let in_movies = get_json(
        &fx.app,
        &format!(
            "/Items?SearchTerm=Dune&Recursive=true&ParentId={}",
            jf(fx.movies_library)
        ),
        &token,
    )
    .await;
    assert_eq!(in_movies["Items"][0]["Id"], jf(fx.movie));
    // Under a series, only its own seasons and episodes match.
    let in_series = get_json(
        &fx.app,
        &format!(
            "/Items?SearchTerm=Episode&Recursive=true&IncludeItemTypes=Episode&ParentId={}",
            jf(fx.series)
        ),
        &token,
    )
    .await;
    assert_eq!(in_series["TotalRecordCount"], 2);
    let under_movie = get_json(
        &fx.app,
        &format!(
            "/Items?SearchTerm=Episode&Recursive=true&ParentId={}",
            jf(fx.movie)
        ),
        &token,
    )
    .await;
    assert_eq!(under_movie["TotalRecordCount"], 0);
    let typed = get_json(
        &fx.app,
        "/Items?SearchTerm=Hope&Recursive=true&IncludeItemTypes=Series",
        &token,
    )
    .await;
    assert_eq!(typed["Items"][0]["Id"], jf(fx.series));

    // Latest is a plain array.
    let latest = get_json(
        &fx.app,
        &format!(
            "/Users/{user_id}/Items/Latest?ParentId={}&Limit=16",
            jf(fx.movies_library)
        ),
        &token,
    )
    .await;
    assert_eq!(latest.as_array().unwrap().len(), 1);

    // Unsupported filters return nothing instead of everything.
    let favs = get_json(&fx.app, "/Items?Filters=IsFavorite&Recursive=true", &token).await;
    assert_eq!(favs["TotalRecordCount"], 0);

    // Images: own poster, series fallback for an episode, 404 when none.
    let res = fx
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/Items/{}/Images/Primary?fillWidth=300&tag={poster_tag}",
                    jf(fx.movie)
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    assert_eq!(res.headers()[header::CONTENT_TYPE], "image/jpeg");
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert!(body.starts_with(b"\xFF\xD8\xFF0000"));
    // Without the current tag the image must be revalidated.
    let res = fx
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/Items/{}/Images/Primary?tag=stale", jf(fx.movie)))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-cache");
    // ...and the ETag lets the client revalidate without downloading it again.
    let etag = res.headers()[header::ETAG].to_str().unwrap().to_owned();
    assert_eq!(etag, format!("\"{poster_tag}\""));
    let res = fx
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/Items/{}/Images/Primary", jf(fx.movie)))
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .uri(format!("/Items/{}/Images/Primary/0", jf(fx.episodes[0])))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.starts_with(b"RIFF1111"));
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(format!("/Items/{}/Images/Backdrop", jf(fx.movie)))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn hashed_pictures_come_with_their_blurhash_like_in_jellyfin() {
    let fx = fixture().await;
    let (token, user_id) = sign_in(&fx.app).await;
    let artwork_dir = fx.data_dir.path().join("cache").join("artwork");
    // The movie's poster is a real picture; the series' one cannot be decoded.
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        60,
        90,
        image::Rgb([200, 40, 20]),
    ))
    .save_with_format(
        artwork_dir.join("dune_poster.jpg"),
        image::ImageFormat::Jpeg,
    )
    .unwrap();
    let report = fx.blur_hashes.refresh(&fx.db, &artwork_dir).await;
    assert_eq!((report.computed, report.failed), (1, 1));

    let movie = get_json(
        &fx.app,
        &format!("/Users/{user_id}/Items/{}", jf(fx.movie)),
        &token,
    )
    .await;
    let tag = movie["ImageTags"]["Primary"].as_str().unwrap();
    let hash = movie["ImageBlurHashes"]["Primary"][tag].as_str().unwrap();
    assert!(
        hash.starts_with('T'),
        "portrait poster, 3 by 4 waves: {hash}"
    );

    // A picture without a hash is left out, so the app shows its usual placeholder.
    let series = get_json(
        &fx.app,
        &format!("/Users/{user_id}/Items/{}", jf(fx.series)),
        &token,
    )
    .await;
    assert!(series["ImageTags"]["Primary"].is_string());
    assert_eq!(series["ImageBlurHashes"], json!({}));
}

#[tokio::test]
async fn playback_stream_and_progress() {
    let fx = fixture().await;
    let (token, user_id) = sign_in(&fx.app).await;

    // PlaybackInfo (POST with a device profile body, as Infuse/Swiftfin do).
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!(
                "/Items/{}/PlaybackInfo?UserId={user_id}",
                jf(fx.movie)
            ))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"DeviceProfile": {"MaxStreamingBitrate": 120_000_000}}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    let source = &info["MediaSources"][0];
    assert_eq!(source["Id"], jf(fx.movie_file));
    // Jellyfin 10.11 no longer sends `DirectStreamUrl`: clients build the URL themselves.
    assert!(source.get("DirectStreamUrl").is_none());
    assert_eq!(source["Container"], "mkv");
    let stream_url = format!(
        "/Videos/{}/stream.mkv?Static=true&MediaSourceId={}",
        jf(fx.movie),
        jf(fx.movie_file)
    );

    // Direct Play with a Range request and the token in the query string.
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .uri(format!("{stream_url}&api_key={token}"))
            .header(header::RANGE, "bytes=0-99")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body.len(), 100);

    // Streams require a token.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(stream_url.as_str())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Like Jellyfin's default (MinResumePct), a film stopped under 5 % of its length
    // is not offered for resuming: 20 s of 1000 s stays out of Resume.
    let status = post_json(
        &fx.app,
        "/Sessions/Playing/Stopped",
        &token,
        json!({"ItemId": jf(fx.movie), "PositionTicks": 20i64 * 10_000_000}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let resume = get_json(&fx.app, "/UserItems/Resume?MediaTypes=Video", &token).await;
    assert_eq!(resume["TotalRecordCount"], 0);
    let detail = get_json(&fx.app, &format!("/Items/{}", jf(fx.movie)), &token).await;
    assert_eq!(detail["UserData"]["PlaybackPositionTicks"], 0);

    // Progress at 40 % shows up in Resume.
    let status = post_json(
        &fx.app,
        "/Sessions/Playing/Progress",
        &token,
        json!({"ItemId": jf(fx.movie), "PositionTicks": 400i64 * 10_000_000, "IsPaused": false}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let resume = get_json(
        &fx.app,
        &format!("/Users/{user_id}/Items/Resume?MediaTypes=Video"),
        &token,
    )
    .await;
    assert_eq!(resume["Items"][0]["Id"], jf(fx.movie));
    assert_eq!(
        resume["Items"][0]["UserData"]["PlaybackPositionTicks"],
        400i64 * 10_000_000
    );

    // Starting again announces position 0 before the client seeks: the 40 % stays.
    let status = post_json(
        &fx.app,
        "/Sessions/Playing",
        &token,
        json!({"ItemId": jf(fx.movie), "PositionTicks": 0}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let detail = get_json(&fx.app, &format!("/Items/{}", jf(fx.movie)), &token).await;
    assert_eq!(
        detail["UserData"]["PlaybackPositionTicks"],
        400i64 * 10_000_000
    );
    // The web home row reads the same progress.
    let (status, home) = send(
        &fx.app,
        Request::builder()
            .uri("/api/v1/home")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let home: Value = serde_json::from_slice(&home).unwrap();
    assert_eq!(home["continue_watching"].as_array().map(Vec::len), Some(1));

    // Stopping past 90 % marks it played and removes it from Resume.
    let status = post_json(
        &fx.app,
        "/Sessions/Playing/Stopped",
        &token,
        json!({"ItemId": jf(fx.movie), "PositionTicks": 950i64 * 10_000_000}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let detail = get_json(&fx.app, &format!("/Items/{}", jf(fx.movie)), &token).await;
    assert_eq!(detail["UserData"]["Played"], true);
    let resume = get_json(&fx.app, "/UserItems/Resume", &token).await;
    assert_eq!(resume["TotalRecordCount"], 0);

    // A quick look at the start of a played film leaves it played.
    post_json(
        &fx.app,
        "/Sessions/Playing/Stopped",
        &token,
        json!({"ItemId": jf(fx.movie), "PositionTicks": 20i64 * 10_000_000}),
    )
    .await;
    let detail = get_json(&fx.app, &format!("/Items/{}", jf(fx.movie)), &token).await;
    assert_eq!(detail["UserData"]["Played"], true);

    // Marking episode 1 played puts episode 2 in Next Up.
    let status = post_json(
        &fx.app,
        &format!("/UserPlayedItems/{}", jf(fx.episodes[0])),
        &token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let next = get_json(
        &fx.app,
        &format!("/Shows/NextUp?SeriesId={}", jf(fx.series)),
        &token,
    )
    .await;
    assert_eq!(next["Items"][0]["Id"], jf(fx.episodes[1]));

    // Mark the whole series played, then unplayed.
    let status = post_json(
        &fx.app,
        &format!("/Users/{user_id}/PlayedItems/{}", jf(fx.series)),
        &token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let series = get_json(&fx.app, &format!("/Items/{}", jf(fx.series)), &token).await;
    assert_eq!(series["UserData"]["UnplayedItemCount"], 0);
    assert_eq!(series["UserData"]["Played"], true);
    // Filters agree with the derived played state of a series.
    let played = get_json(
        &fx.app,
        "/Items?IncludeItemTypes=Series&Recursive=true&IsPlayed=true",
        &token,
    )
    .await;
    assert_eq!(played["Items"][0]["Id"], jf(fx.series));
    let unplayed = get_json(
        &fx.app,
        "/Items?IncludeItemTypes=Series&Recursive=true&IsPlayed=false",
        &token,
    )
    .await;
    assert_eq!(unplayed["TotalRecordCount"], 0);
    let played_eps = get_json(
        &fx.app,
        &format!("/Shows/{}/Episodes?IsPlayed=true", jf(fx.series)),
        &token,
    )
    .await;
    assert_eq!(played_eps["TotalRecordCount"], 2);

    // Unplay one episode, then the whole series.
    let unplay = |uri: String| {
        Request::builder()
            .method(Method::DELETE)
            .uri(uri)
            .header("X-Emby-Token", &token)
            .body(Body::empty())
            .unwrap()
    };
    let (status, _) = send(
        &fx.app,
        unplay(format!("/UserPlayedItems/{}", jf(fx.episodes[1]))),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let episode = get_json(&fx.app, &format!("/Items/{}", jf(fx.episodes[1])), &token).await;
    assert_eq!(episode["UserData"]["Played"], false);

    let (status, _) = send(
        &fx.app,
        unplay(format!("/Users/{user_id}/PlayedItems/{}", jf(fx.series))),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for ep in fx.episodes {
        let episode = get_json(&fx.app, &format!("/Items/{}", jf(ep)), &token).await;
        assert_eq!(episode["UserData"]["Played"], false);
    }
    let series = get_json(&fx.app, &format!("/Items/{}", jf(fx.series)), &token).await;
    assert_eq!(series["UserData"]["Played"], false);
    assert_eq!(series["UserData"]["UnplayedItemCount"], 2);
}

#[tokio::test]
async fn empty_seasons_and_tied_episodes() {
    let fx = fixture().await;
    let (token, _) = sign_in(&fx.app).await;

    // A show whose only season has no episode yet is not played.
    let empty_show = item(fx.shows_library, None, MediaKind::Series, "Zebra");
    fx.db.upsert_media_item(&empty_show).await.unwrap();
    let mut empty_season = item(
        fx.shows_library,
        Some(empty_show.id),
        MediaKind::Season,
        "Season 1",
    );
    empty_season.season_number = Some(1);
    fx.db.upsert_media_item(&empty_season).await.unwrap();
    let dto = get_json(&fx.app, &format!("/Items/{}", jf(empty_show.id)), &token).await;
    assert_eq!(dto["UserData"]["Played"], false);
    let unplayed = get_json(
        &fx.app,
        "/Items?IncludeItemTypes=Series&Recursive=true&IsPlayed=false&SortBy=SortName",
        &token,
    )
    .await;
    let ids: Vec<&Value> = unplayed["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["Id"])
        .collect();
    assert!(ids.contains(&&json!(jf(empty_show.id))), "{unplayed}");

    // Episodes with identical numbers and titles keep a stable order (by id).
    let mut tied = Vec::new();
    for _ in 0..2 {
        let mut ep = item(
            fx.shows_library,
            Some(empty_season.id),
            MediaKind::Episode,
            "Same",
        );
        ep.season_number = Some(1);
        ep.episode_number = Some(1);
        fx.db.upsert_media_item(&ep).await.unwrap();
        tied.push(ep.id);
    }
    tied.sort();
    for _ in 0..3 {
        let eps = get_json(
            &fx.app,
            &format!("/Shows/{}/Episodes", jf(empty_show.id)),
            &token,
        )
        .await;
        assert_eq!(eps["Items"][0]["Id"], jf(tied[0]));
        assert_eq!(eps["Items"][1]["Id"], jf(tied[1]));
    }
}

/// A call that matches no route gets a JSON 404, never the web page: only a browser
/// opening a page (`Accept: text/html`) is served `index.html`.
#[tokio::test]
async fn unknown_routes_answer_json_not_the_web_page() {
    let fx = fixture().await;
    let (token, _) = sign_in(&fx.app).await;

    let request = |method: Method, uri: &str, accept: Option<&str>| {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("X-Emby-Token", &token);
        if let Some(accept) = accept {
            builder = builder.header(header::ACCEPT, accept);
        }
        builder.body(Body::empty()).unwrap()
    };

    for (method, uri) in [
        (Method::GET, "/Unknown/Route"),
        (Method::GET, "/Items/Unknown/Deeper/Path"),
        (Method::GET, "/LiveTv/Unknown"),
        (Method::GET, "/Playlists/abc"),
        (Method::POST, "/SyncPlay/New"),
        (Method::POST, "/movies"),
        (Method::GET, "/socket"),
        (Method::GET, "/emby/Unknown"),
    ] {
        for accept in [None, Some("application/json"), Some("*/*")] {
            let res = fx
                .app
                .clone()
                .oneshot(request(method.clone(), uri, accept))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method} {uri}");
            let content_type = res.headers()[header::CONTENT_TYPE].to_str().unwrap();
            assert!(
                content_type.starts_with("application/json"),
                "{method} {uri}: {content_type}"
            );
        }
    }

    // A browser opening a page of the web app still gets it.
    for uri in ["/movies", "/shows", "/media/abc", "/settings"] {
        let res = fx
            .app
            .clone()
            .oneshot(request(Method::GET, uri, Some("text/html,*/*;q=0.8")))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "{uri}");
        let content_type = res.headers()[header::CONTENT_TYPE].to_str().unwrap();
        assert!(
            content_type.starts_with("text/html"),
            "{uri}: {content_type}"
        );
    }
}

/// Old clients prefix every call with `/emby` (or `/mediabrowser`); Jellyfin accepts it.
#[tokio::test]
async fn legacy_base_paths_and_extra_endpoints() {
    let fx = fixture().await;
    let (token, _) = sign_in(&fx.app).await;

    let public = get_json(&fx.app, "/emby/System/Info/Public", "").await;
    assert_eq!(public["ProductName"], "Jellyfin Server");
    let views = get_json(&fx.app, "/mediabrowser/UserViews", &token).await;
    assert_eq!(views["TotalRecordCount"], 2);

    // A plain `/Items` lists the libraries, like `/UserViews`.
    let root = get_json(&fx.app, "/Items", &token).await;
    assert_eq!(root["TotalRecordCount"], 2);
    assert_eq!(root["Items"][0]["Type"], "CollectionFolder");

    // Called by every open-source client around playback.
    let segments = get_json(&fx.app, &format!("/MediaSegments/{}", jf(fx.movie)), &token).await;
    assert_eq!(
        segments,
        json!({"Items": [], "TotalRecordCount": 0, "StartIndex": 0})
    );

    let filters = get_json(&fx.app, "/Items/Filters?IncludeItemTypes=Movie", &token).await;
    assert_eq!(filters["Years"], json!([2024]));
    let counts = get_json(&fx.app, "/Items/Counts", &token).await;
    assert_eq!(counts["MovieCount"], 1);
    assert_eq!(counts["EpisodeCount"], 2);

    // Malformed ids are a 400, unknown ones a 404, as on Jellyfin.
    for (uri, expected) in [
        ("/Items/not-an-id", StatusCode::BAD_REQUEST),
        (
            "/Items/11111111222233334444555555555555",
            StatusCode::NOT_FOUND,
        ),
        (
            "/Shows/11111111222233334444555555555555/Seasons",
            StatusCode::NOT_FOUND,
        ),
        (
            "/Items?ParentId=11111111222233334444555555555555",
            StatusCode::BAD_REQUEST,
        ),
        ("/Playback/BitrateTest?size=0", StatusCode::BAD_REQUEST),
    ] {
        let (status, _) = send(
            &fx.app,
            Request::builder()
                .uri(uri)
                .header("X-Emby-Token", &token)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, expected, "{uri}");
    }

    let (status, body) = send(
        &fx.app,
        Request::builder()
            .uri("/Playback/BitrateTest?size=70000")
            .header("X-Emby-Token", &token)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.len(), 70_000);

    // Nothing watched: Next Up for one series starts at its first episode.
    let next = get_json(
        &fx.app,
        &format!("/Shows/NextUp?SeriesId={}", jf(fx.series)),
        &token,
    )
    .await;
    assert_eq!(next["Items"][0]["Id"], jf(fx.episodes[0]));
    let next = get_json(&fx.app, "/Shows/NextUp", &token).await;
    assert_eq!(next["TotalRecordCount"], 0);
}

/// Infuse 8.5.11 stops with "An error occurred" when `/UserViews/GroupingOptions` is a
/// 404 (seen in the NAS request log, beta.10). Reading routes for things Caramel has
/// none of answer a valid, empty body instead of a 404, as a real Jellyfin does.
#[tokio::test]
async fn reading_routes_without_content_answer_empty_not_404() {
    let fx = fixture().await;
    let (token, _) = sign_in(&fx.app).await;

    let options = get_json(&fx.app, "/UserViews/GroupingOptions", &token).await;
    let options = options.as_array().expect("array of libraries");
    assert_eq!(options.len(), 2);
    let ids: Vec<&str> = options.iter().filter_map(|o| o["Id"].as_str()).collect();
    assert!(ids.contains(&jf(fx.movies_library).as_str()));
    assert!(ids.contains(&jf(fx.shows_library).as_str()));
    assert!(options.iter().all(|o| o["Name"].is_string()));

    let empty = json!({"Items": [], "TotalRecordCount": 0, "StartIndex": 0});
    for uri in [
        "/Years",
        "/Trailers",
        "/MusicGenres",
        "/Artists/AlbumArtists",
        "/Channels/Items/Latest",
        "/LiveTv/Programs",
        "/LiveTv/Timers",
        "/LiveTv/SeriesTimers",
        "/LiveTv/Recordings/Series",
        "/MusicGenres/rock/InstantMix",
        "/Items/11111111222233334444555555555555/CriticReviews",
    ] {
        assert_eq!(get_json(&fx.app, uri, &token).await, empty, "{uri}");
    }
    let mix = get_json(
        &fx.app,
        &format!("/Items/{}/InstantMix", jf(fx.movie)),
        &token,
    )
    .await;
    assert_eq!(mix, empty);
    for uri in [
        "/SyncPlay/List",
        "/Channels/Features",
        "/FallbackFont/Fonts",
    ] {
        assert_eq!(get_json(&fx.app, uri, &token).await, json!([]), "{uri}");
    }

    let live = get_json(&fx.app, "/LiveTv/Info", &token).await;
    assert_eq!(live["IsEnabled"], false);
    let genre = get_json(&fx.app, "/Genres/drama", &token).await;
    assert_eq!(genre["Type"], "Genre");
    assert_eq!(genre["ChildCount"], 0);
    let root = get_json(&fx.app, "/Items/Root", &token).await;
    assert_eq!(root["Type"], "UserRootFolder");
    assert_eq!(root["ChildCount"], 2);

    let data = get_json(
        &fx.app,
        &format!("/UserItems/{}/UserData", jf(fx.movie)),
        &token,
    )
    .await;
    assert_eq!(data["ItemId"], jf(fx.movie));
    assert_eq!(data["Played"], false);

    // The root's id works where an item id does: it lists the libraries.
    let root_id = root["Id"].as_str().expect("root id");
    let again = get_json(&fx.app, &format!("/Items/{root_id}"), &token).await;
    assert_eq!(again["Type"], "UserRootFolder");
    let below = get_json(&fx.app, &format!("/Items?ParentId={root_id}"), &token).await;
    assert_eq!(below["TotalRecordCount"], 2);
    assert_eq!(below["Items"][0]["Type"], "CollectionFolder");

    let hints = get_json(&fx.app, "/Search/Hints?searchTerm=Dune", &token).await;
    assert_eq!(hints["TotalRecordCount"], 1);
    assert_eq!(hints["SearchHints"][0]["Id"], jf(fx.movie));
    assert_eq!(hints["SearchHints"][0]["Type"], "Movie");
    let hints = get_json(
        &fx.app,
        "/Search/Hints?searchTerm=Episode&IncludeItemTypes=Episode",
        &token,
    )
    .await;
    assert_eq!(hints["TotalRecordCount"], 2);
    let hint = &hints["SearchHints"][0];
    assert_eq!(hint["Type"], "Episode");
    assert_eq!(hint["ParentIndexNumber"], 1);
    assert!(hint["Series"].is_string(), "{hint}");

    let hints = get_json(&fx.app, "/Search/Hints?searchTerm=zzzzzz", &token).await;
    assert_eq!(hints, json!({"SearchHints": [], "TotalRecordCount": 0}));

    // Same statuses as Jellyfin on bad input.
    for (uri, expected) in [
        ("/Search/Hints", StatusCode::BAD_REQUEST),
        ("/Artists/InstantMix", StatusCode::BAD_REQUEST),
        (
            "/UserItems/11111111222233334444555555555555/UserData",
            StatusCode::NOT_FOUND,
        ),
        (
            "/Items/11111111222233334444555555555555/InstantMix",
            StatusCode::NOT_FOUND,
        ),
        (
            "/Playlists/11111111222233334444555555555555/Items",
            StatusCode::NOT_FOUND,
        ),
    ] {
        let (status, _) = send(
            &fx.app,
            Request::builder()
                .uri(uri)
                .header("X-Emby-Token", &token)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, expected, "{uri}");
    }

    // Still behind sign-in.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri("/UserViews/GroupingOptions")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn android_tv_and_wholphin_stream_via_playback_info_etag_and_display_prefs_post() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    // 1. Authenticated PlaybackInfo returns a signed ETag per MediaSource.
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    let etag = info["MediaSources"][0]["ETag"]
        .as_str()
        .expect("PlaybackInfo MediaSources[0].ETag")
        .to_owned();
    assert!(!etag.is_empty());

    // 2. ExoPlayer (Android TV / Wholphin) requests /Videos/{id}/stream?static=true&tag=<ETag>
    // WITHOUT any Authorization / X-Emby-Token / api_key header -> allowed (200 / 206).
    let (status, stream_body) = send(
        &fx.app,
        Request::builder()
            .uri(format!(
                "/Videos/{}/stream?static=true&tag={etag}",
                jf(fx.movie)
            ))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!stream_body.is_empty());

    // HEAD also succeeds with the signed tag.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .method(Method::HEAD)
            .uri(format!(
                "/Videos/{}/stream?static=true&tag={etag}",
                jf(fx.movie)
            ))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 3. Without auth header and without tag -> 401 Unauthorized.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(format!("/Videos/{}/stream?static=true", jf(fx.movie)))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 4. Forged tag -> 401 Unauthorized.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(format!(
                "/Videos/{}/stream?static=true&tag=forged.ticket",
                jf(fx.movie)
            ))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 5. Valid tag for movie CANNOT be replayed for a different item (episode) -> 401.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(format!(
                "/Videos/{}/stream?static=true&tag={etag}",
                jf(fx.episodes[0])
            ))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 6. Stream ticket CANNOT be used as a regular session token on /Users/Me -> 401.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri("/Users/Me")
            .header("X-Emby-Token", &etag)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 7. POST /DisplayPreferences/usersettings returns 204 No Content (was 405 on Android TV).
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/DisplayPreferences/usersettings?client=androidtv")
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn multi_client_compat_filters_routes_direct_stream_and_https_proto() {
    let fx = fixture().await;
    let (token, user_id) = sign_in(&fx.app).await;

    // 1. SupportsDirectStream is false (no TranscodingUrl -> prevents Android TV/Wholphin crash).
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(info["MediaSources"][0]["SupportsDirectPlay"], true);
    assert_eq!(info["MediaSources"][0]["SupportsDirectStream"], false);

    // 2. X-Forwarded-Proto: https is honored in System/Info/Public LocalAddress.
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .uri("/System/Info/Public")
            .header(header::HOST, "caramel.tailnet.ts.net")
            .header("X-Forwarded-Proto", "https")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let pub_info: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(pub_info["LocalAddress"], "https://caramel.tailnet.ts.net");

    // 3. Query filters: Years, NameStartsWith, NameStartsWithOrGreater, ExcludeItemIds.
    let by_year = get_json(
        &fx.app,
        "/Items?Recursive=true&IncludeItemTypes=Movie&Years=2024",
        &token,
    )
    .await;
    assert_eq!(by_year["TotalRecordCount"], 1);
    let wrong_year = get_json(
        &fx.app,
        "/Items?Recursive=true&IncludeItemTypes=Movie&Years=1999",
        &token,
    )
    .await;
    assert_eq!(wrong_year["TotalRecordCount"], 0);

    let starts_d = get_json(
        &fx.app,
        "/Items?Recursive=true&IncludeItemTypes=Movie&NameStartsWith=d",
        &token,
    )
    .await;
    assert_eq!(starts_d["TotalRecordCount"], 1);
    let starts_z = get_json(
        &fx.app,
        "/Items?Recursive=true&IncludeItemTypes=Movie&NameStartsWith=z",
        &token,
    )
    .await;
    assert_eq!(starts_z["TotalRecordCount"], 0);

    let ge_d = get_json(
        &fx.app,
        "/Items?Recursive=true&IncludeItemTypes=Movie&NameStartsWithOrGreater=d",
        &token,
    )
    .await;
    assert_eq!(ge_d["TotalRecordCount"], 1);
    let ge_e = get_json(
        &fx.app,
        "/Items?Recursive=true&IncludeItemTypes=Movie&NameStartsWithOrGreater=e",
        &token,
    )
    .await;
    assert_eq!(ge_e["TotalRecordCount"], 0);

    let excluded = get_json(
        &fx.app,
        &format!(
            "/Items?Recursive=true&IncludeItemTypes=Movie&ExcludeItemIds={}",
            jf(fx.movie)
        ),
        &token,
    )
    .await;
    assert_eq!(excluded["TotalRecordCount"], 0);

    // 4. Multi-client missing routes: Favorites, Users/Configuration, System/Configuration, Kodi user routes.
    for (method, uri, expected) in [
        (
            Method::POST,
            format!("/UserFavoriteItems/{}", jf(fx.movie)),
            StatusCode::OK,
        ),
        (
            Method::DELETE,
            format!("/Users/{user_id}/FavoriteItems/{}", jf(fx.movie)),
            StatusCode::OK,
        ),
        (
            Method::POST,
            "/Users/Configuration".to_owned(),
            StatusCode::NO_CONTENT,
        ),
        (
            Method::POST,
            format!("/Users/{user_id}/Configuration"),
            StatusCode::NO_CONTENT,
        ),
        (
            Method::GET,
            format!("/Users/{user_id}/Items/Root"),
            StatusCode::OK,
        ),
        (
            Method::GET,
            format!("/Users/{user_id}/Suggestions"),
            StatusCode::OK,
        ),
        (
            Method::GET,
            format!("/Users/{user_id}/GroupingOptions"),
            StatusCode::OK,
        ),
        (
            Method::GET,
            "/System/Configuration".to_owned(),
            StatusCode::OK,
        ),
        (
            Method::GET,
            "/System/Configuration/encoding".to_owned(),
            StatusCode::OK,
        ),
    ] {
        let (status, _) = send(
            &fx.app,
            Request::builder()
                .method(method)
                .uri(&uri)
                .header("X-Emby-Token", &token)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, expected, "{uri}");
    }
}

#[tokio::test]
async fn dv_profile_7_mkv_switches_to_hls_remux_when_device_profile_excludes_el() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    // Mark the fixture movie's video track as Dolby Vision Profile 7.
    let mut tracks = fx.db.list_media_tracks(fx.movie_file).await.unwrap();
    for t in &mut tracks {
        if t.kind == TrackKind::Video {
            t.hdr_format = Some(HdrFormat::DolbyVision);
            t.dv_profile = Some(7);
        }
    }
    fx.db
        .replace_media_tracks(fx.movie_file, &tracks)
        .await
        .unwrap();

    // 1. No DeviceProfile (e.g. Infuse) -> stays Direct Play and reports VideoRangeType=DOVIWithEL.
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    let src = &info["MediaSources"][0];
    assert_eq!(src["SupportsDirectPlay"], true);
    assert_eq!(src["SupportsDirectStream"], false);
    assert!(src.get("TranscodingUrl").is_none());
    assert_eq!(src["MediaStreams"][0]["VideoRangeType"], "DOVIWithEL");

    // 2. Android TV / Wholphin DeviceProfile excluding DOVIWithEL -> switches to DV P7->8.1 HLS remux!
    let android_tv_profile = json!({
        "DeviceProfile": {
            "CodecProfiles": [
                {
                    "Type": "Video",
                    "Codec": "hevc",
                    "Conditions": [
                        {
                            "Condition": "NotEquals",
                            "Property": "VideoRangeType",
                            "Value": "DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus"
                        }
                    ]
                }
            ]
        }
    });
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(android_tv_profile.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    let src = &info["MediaSources"][0];
    // Same three flags as Jellyfin 10.11 for an HLS stream. `SupportsDirectStream: true`
    // with an HLS URL made Jellyfin for Android TV restart playback in a loop.
    assert_eq!(src["SupportsDirectPlay"], false);
    assert_eq!(src["SupportsDirectStream"], false);
    assert_eq!(src["SupportsTranscoding"], true);
    // The one audio track the HLS stream carries.
    assert_eq!(src["DefaultAudioStreamIndex"], 1);
    assert_eq!(src["TranscodingSubProtocol"], "hls");
    assert_eq!(src["TranscodingContainer"], "mp4");
    let transcoding_url = src["TranscodingUrl"]
        .as_str()
        .expect("TranscodingUrl for DV P7->8.1 HLS");
    assert!(
        transcoding_url.starts_with(&format!("/Videos/{}/hls/master.m3u8?tag=", jf(fx.movie))),
        "{transcoding_url}"
    );

    // 3. EqualsAny allow-list omitting DOVIWithEL also triggers HLS remux.
    let allowlist_profile = json!({
        "DeviceProfile": {
            "CodecProfiles": [
                {
                    "Type": "Video",
                    "Codec": "hevc",
                    "Conditions": [
                        {
                            "Condition": "EqualsAny",
                            "Property": "VideoRangeType",
                            "Value": "SDR|HDR10|HLG|DOVIWithHDR10"
                        }
                    ]
                }
            ]
        }
    });
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(allowlist_profile.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(info["MediaSources"][0]["SupportsDirectPlay"], false);
    assert_eq!(info["MediaSources"][0]["SupportsDirectStream"], false);
    assert_eq!(info["MediaSources"][0]["SupportsTranscoding"], true);

    // 4. Unauthenticated /Videos/{id}/hls/master.m3u8 without tag is refused (401).
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(format!("/Videos/{}/hls/master.m3u8", jf(fx.movie)))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 5. A 4K Blu-ray remux: TrueHD by default, then its AC-3 companion. The HLS stream
    //    carries the AC-3 track, and the answer names that track.
    let mut tracks = fx.db.list_media_tracks(fx.movie_file).await.unwrap();
    for t in &mut tracks {
        if t.kind == TrackKind::Audio {
            t.codec = "truehd".to_owned();
            t.is_default = true;
        }
        if t.kind == TrackKind::Subtitle {
            t.stream_index = 3;
        }
    }
    let mut ac3 = track(fx.movie_file, 2, TrackKind::Audio, "ac3");
    ac3.is_default = false;
    tracks.push(ac3);
    fx.db
        .replace_media_tracks(fx.movie_file, &tracks)
        .await
        .unwrap();
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(android_tv_profile.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    let src = &info["MediaSources"][0];
    assert_eq!(src["SupportsTranscoding"], true);
    assert_eq!(src["DefaultAudioStreamIndex"], 2);

    // 6. Only audio the remux cannot copy (TrueHD alone): the HLS stream would be silent,
    //    so the file stays on Direct Play.
    tracks.retain(|t| t.codec != "ac3");
    fx.db
        .replace_media_tracks(fx.movie_file, &tracks)
        .await
        .unwrap();
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(android_tv_profile.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    let src = &info["MediaSources"][0];
    assert_eq!(src["SupportsDirectPlay"], true);
    assert_eq!(src["SupportsTranscoding"], false);
    assert!(src.get("TranscodingUrl").is_none());
}

/// Wholphin's `DeviceProfile` (1.1.2, `DeviceProfileUtils.kt`) on a TV that decodes Dolby Vision
/// Profile 8 but not 7: it plays the MKV straight from the disk, as the Profile 8.1 file Direct
/// Play makes of it (`CAR-298`), instead of the HLS remux whose segments a small NAS cannot
/// prepare in time.
fn wholphin_profile(audio_codecs: &str) -> Value {
    json!({
        "DeviceProfile": {
            "DirectPlayProfiles": [
                {
                    "Type": "Video",
                    "Container": "asf,hls,m4v,mkv,mov,mp4,ts,webm",
                    "VideoCodec": "av1,h264,hevc,mpeg2video,vp9",
                    "AudioCodec": audio_codecs
                },
                { "Type": "Audio", "AudioCodec": audio_codecs }
            ],
            "CodecProfiles": [
                {
                    "Type": "Video",
                    "Codec": "hevc",
                    "Conditions": [{
                        "Condition": "NotEquals",
                        "Property": "VideoRangeType",
                        "Value": "DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus"
                    }],
                    "ApplyConditions": [{
                        "Condition": "EqualsAny",
                        "Property": "VideoRangeType",
                        "Value": "DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus"
                    }]
                }
            ]
        }
    })
}

#[tokio::test]
async fn dv_profile_7_mkv_plays_directly_as_profile_8_1_when_the_app_takes_the_file() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    // Project Hail Mary: Dolby Vision Profile 7, TrueHD 7.1 by default, then AC-3 5.1.
    let mut tracks = fx.db.list_media_tracks(fx.movie_file).await.unwrap();
    for t in &mut tracks {
        if t.kind == TrackKind::Video {
            t.hdr_format = Some(HdrFormat::DolbyVision);
            t.dv_profile = Some(7);
        }
        if t.kind == TrackKind::Audio {
            t.codec = "truehd".to_owned();
            t.is_default = true;
        }
        if t.kind == TrackKind::Subtitle {
            t.stream_index = 3;
        }
    }
    let mut ac3 = track(fx.movie_file, 2, TrackKind::Audio, "ac3");
    ac3.is_default = false;
    tracks.push(ac3);
    fx.db
        .replace_media_tracks(fx.movie_file, &tracks)
        .await
        .unwrap();

    let playback_info = |profile: Value, audio_index: Option<i32>| {
        let mut body = profile;
        if let Some(index) = audio_index {
            body["AudioStreamIndex"] = json!(index);
        }
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };

    // 1. The app takes MKV, HEVC and TrueHD: Direct Play, the video shown as Profile 8.1.
    let (status, body) = send(
        &fx.app,
        playback_info(wholphin_profile("aac,ac3,eac3,dts,truehd,opus,flac"), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    let src = &info["MediaSources"][0];
    assert_eq!(src["SupportsDirectPlay"], true, "{src}");
    assert_eq!(src["SupportsTranscoding"], false);
    assert!(src.get("TranscodingUrl").is_none());
    assert_eq!(src["MediaStreams"][0]["VideoRangeType"], "DOVIWithHDR10");
    assert_eq!(src["MediaStreams"][0]["DvProfile"], 8);

    // 2. An app that does not take TrueHD (the default sound) keeps the HLS remux.
    let (status, body) = send(
        &fx.app,
        playback_info(wholphin_profile("aac,ac3,eac3,opus"), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    let src = &info["MediaSources"][0];
    assert_eq!(src["SupportsDirectPlay"], false);
    assert_eq!(src["SupportsTranscoding"], true);
    assert_eq!(src["MediaStreams"][0]["VideoRangeType"], "DOVIWithEL");

    // 3. ...unless it picks the AC-3 track itself, which it does take.
    let (status, body) = send(
        &fx.app,
        playback_info(wholphin_profile("aac,ac3,eac3,opus"), Some(2)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(info["MediaSources"][0]["SupportsDirectPlay"], true);

    // 4. A screen that refuses Profile 8.1 too keeps the HLS remux.
    let mut no_dv = wholphin_profile("aac,ac3,eac3,dts,truehd,opus,flac");
    no_dv["DeviceProfile"]["CodecProfiles"][0]["Conditions"][0]["Value"] =
        json!("DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus|DOVI|DOVIWithHDR10");
    no_dv["DeviceProfile"]["CodecProfiles"][0]["ApplyConditions"][0]["Value"] =
        json!("DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus|DOVI|DOVIWithHDR10");
    let (status, body) = send(&fx.app, playback_info(no_dv, None)).await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(info["MediaSources"][0]["SupportsDirectPlay"], false);
}

#[tokio::test]
async fn genres_are_listed_filtered_and_shown_on_items() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;
    let genres = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    fx.db
        .replace_media_genres(fx.movie, &genres(&["Science Fiction", "Adventure"]))
        .await
        .unwrap();
    fx.db
        .replace_media_genres(fx.series, &genres(&["Drama", "Adventure"]))
        .await
        .unwrap();

    // An item carries its genres, with the id of each genre's by-name item.
    let movie = get_json(&fx.app, &format!("/Items/{}", fx.movie), &token).await;
    assert_eq!(movie["Genres"], json!(["Science Fiction", "Adventure"]));
    let adventure = get_json(&fx.app, "/Genres/Adventure", &token).await;
    assert_eq!(movie["GenreItems"][1]["Name"], "Adventure");
    assert_eq!(movie["GenreItems"][1]["Id"], adventure["Id"]);
    // Episodes have no genres of their own.
    let episode = get_json(&fx.app, &format!("/Items/{}", fx.episodes[0]), &token).await;
    assert_eq!(episode["Genres"], json!([]));

    // `/Genres`: every genre by name; a library or a type narrows the list.
    let names = |list: &Value| -> Vec<String> {
        list["Items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["Name"].as_str().unwrap().to_owned())
            .collect()
    };
    let all = get_json(&fx.app, "/Genres", &token).await;
    assert_eq!(names(&all), ["Adventure", "Drama", "Science Fiction"]);
    assert_eq!(all["TotalRecordCount"], 3);
    assert_eq!(all["Items"][0]["Type"], "Genre");
    let movies_only = get_json(
        &fx.app,
        &format!("/Genres?ParentId={}", fx.movies_library),
        &token,
    )
    .await;
    assert_eq!(names(&movies_only), ["Adventure", "Science Fiction"]);
    let series_only = get_json(&fx.app, "/Genres?IncludeItemTypes=Series", &token).await;
    assert_eq!(names(&series_only), ["Adventure", "Drama"]);
    let paged = get_json(&fx.app, "/Genres?StartIndex=1&Limit=1", &token).await;
    assert_eq!(names(&paged), ["Drama"]);
    assert_eq!(paged["TotalRecordCount"], 3);

    // `/Items/Filters` and `/Items/Filters2` offer the same genres.
    let legacy = get_json(
        &fx.app,
        &format!("/Items/Filters?ParentId={}", fx.shows_library),
        &token,
    )
    .await;
    assert_eq!(legacy["Genres"], json!(["Adventure", "Drama"]));
    let filters = get_json(&fx.app, "/Items/Filters2", &token).await;
    assert_eq!(filters["Genres"][0]["Name"], "Adventure");
    assert_eq!(filters["Genres"][0]["Id"], adventure["Id"]);

    // Filtering items: by name (any of the names, any letter case) or by genre id.
    let titles = |list: &Value| -> Vec<String> {
        let mut out: Vec<String> = list["Items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["Name"].as_str().unwrap().to_owned())
            .collect();
        out.sort();
        out
    };
    let base = "/Items?Recursive=true&IncludeItemTypes=Movie,Series";
    let drama = get_json(&fx.app, &format!("{base}&Genres=drama"), &token).await;
    assert_eq!(drama["TotalRecordCount"], 1);
    assert_eq!(drama["Items"][0]["Id"], movie_id_of(&fx.series));
    let either = get_json(
        &fx.app,
        &format!("{base}&Genres=Drama%7CScience%20Fiction"),
        &token,
    )
    .await;
    assert_eq!(titles(&either).len(), 2);
    let by_id = get_json(
        &fx.app,
        &format!("{base}&GenreIds={}", adventure["Id"].as_str().unwrap()),
        &token,
    )
    .await;
    assert_eq!(titles(&by_id).len(), 2);
    let none = get_json(&fx.app, &format!("{base}&Genres=Western"), &token).await;
    assert_eq!(none["TotalRecordCount"], 0);
}

/// Jellyfin form of an item id (32 hex digits, no dashes).
fn movie_id_of(id: &Uuid) -> String {
    id.simple().to_string()
}

/// An HDR10+ film goes out as Dolby Vision 8.1 (HLS remux) only for a client whose screen
/// decodes Dolby Vision and not HDR10+; every other client keeps Direct Play.
#[tokio::test]
async fn hdr10plus_film_is_offered_as_dolby_vision_to_dolby_vision_only_screens() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    let mut tracks = fx.db.list_media_tracks(fx.movie_file).await.unwrap();
    for t in &mut tracks {
        if t.kind == TrackKind::Video {
            t.codec = "hevc".to_owned();
            t.hdr_format = Some(HdrFormat::Hdr10Plus);
            t.dv_profile = None;
        }
    }
    fx.db
        .replace_media_tracks(fx.movie_file, &tracks)
        .await
        .unwrap();

    let profile = |condition: &str, value: &str| {
        json!({
            "DeviceProfile": {
                "CodecProfiles": [{
                    "Type": "Video",
                    "Codec": "hevc",
                    "Conditions": [{
                        "Condition": condition,
                        "Property": "VideoRangeType",
                        "Value": value
                    }]
                }]
            }
        })
        .to_string()
    };

    for (client, body, converted) in [
        ("no DeviceProfile (Infuse)", "{}".to_owned(), false),
        (
            "Android TV, Dolby Vision without HDR10+ (Sony)",
            profile(
                "NotEquals",
                "DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus|HDR10Plus",
            ),
            true,
        ),
        (
            "Android TV with HDR10+",
            profile("NotEquals", "DOVIInvalid|DOVIWithEL"),
            false,
        ),
        (
            "Android TV without Dolby Vision nor HDR10+",
            profile(
                "NotEquals",
                "DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus|DOVI|DOVIWithHDR10Plus|HDR10Plus",
            ),
            false,
        ),
        (
            "allow-list with Dolby Vision, without HDR10+",
            profile("EqualsAny", "SDR|HDR10|HLG|DOVI|DOVIWithHDR10"),
            true,
        ),
        (
            "Jellyfin web / LG webOS (always names HDR10Plus)",
            profile(
                "EqualsAny",
                "SDR|HDR10|HDR10Plus|HLG|DOVIWithHDR10|DOVIWithHLG|DOVIWithSDR|DOVIWithHDR10Plus",
            ),
            false,
        ),
    ] {
        let (status, bytes) = send(
            &fx.app,
            Request::builder()
                .method(Method::POST)
                .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
                .header("X-Emby-Token", &token)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{client}");
        let info: Value = serde_json::from_slice(&bytes).unwrap();
        let src = &info["MediaSources"][0];
        if converted {
            assert_eq!(src["SupportsDirectPlay"], false, "{client}");
            assert_eq!(src["SupportsDirectStream"], false, "{client}");
            assert_eq!(src["SupportsTranscoding"], true, "{client}");
            assert_eq!(src["TranscodingSubProtocol"], "hls", "{client}");
            let url = src["TranscodingUrl"].as_str().expect("TranscodingUrl");
            assert!(
                url.starts_with(&format!("/Videos/{}/hls/master.m3u8?tag=", jf(fx.movie)))
                    && url.ends_with("&dv=hdr10plus"),
                "{client}: {url}"
            );
        } else {
            assert_eq!(src["SupportsDirectPlay"], true, "{client}");
            assert!(src.get("TranscodingUrl").is_none(), "{client}");
        }
    }
}

/// Dolby Vision films with an HDR10 base layer (Profile 7 `DOVIWithEL` and Profile 8.1
/// `DOVIWithHDR10`) automatically route to clean HDR10 HLS (`&dv=hdr10`) when the client's
/// `DeviceProfile` declares HDR10 support without any `DOVI*` range (`CAR-87`).
#[tokio::test]
async fn dv_hdr10_fallback_routes_hdr10_only_clients_to_clean_hdr10_hls() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    let set_dv_profile = |dv_profile: Option<i32>| {
        let db = fx.db.clone();
        let file_id = fx.movie_file;
        async move {
            let mut tracks = db.list_media_tracks(file_id).await.unwrap();
            for t in &mut tracks {
                if t.kind == TrackKind::Video {
                    t.codec = "hevc".to_owned();
                    t.hdr_format = Some(HdrFormat::DolbyVision);
                    t.dv_profile = dv_profile;
                }
            }
            db.replace_media_tracks(file_id, &tracks).await.unwrap();
        }
    };

    let profile = |condition: &str, value: &str| {
        json!({
            "DeviceProfile": {
                "CodecProfiles": [{
                    "Type": "Video",
                    "Codec": "hevc",
                    "Conditions": [{
                        "Condition": condition,
                        "Property": "VideoRangeType",
                        "Value": value
                    }]
                }]
            }
        })
        .to_string()
    };

    // 1. Profile 8.1 (DOVIWithHDR10): HDR10-only clients get `&dv=hdr10`, DV-capable & Infuse keep Direct Play.
    set_dv_profile(Some(8)).await;
    for (client, body, expect_hdr10_hls) in [
        ("no DeviceProfile (Infuse)", "{}".to_owned(), false),
        (
            "DV-capable allow-list",
            profile("EqualsAny", "SDR|HDR10|HLG|DOVIWithHDR10"),
            false,
        ),
        (
            "Android TV with DV 8.1 (rejects only P7)",
            profile("NotEquals", "DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus"),
            false,
        ),
        ("SDR-only allow-list", profile("EqualsAny", "SDR"), false),
        (
            "HDR10-only allow-list (Samsung / HDR10 TV)",
            profile("EqualsAny", "SDR|HDR10|HLG"),
            true,
        ),
        (
            "Android TV rejecting all Dolby Vision and HDR10+ (HDR10 supported)",
            profile(
                "NotEquals",
                "DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus|DOVI|DOVIWithHDR10|HDR10Plus",
            ),
            true,
        ),
    ] {
        let (status, bytes) = send(
            &fx.app,
            Request::builder()
                .method(Method::POST)
                .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
                .header("X-Emby-Token", &token)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{client}");
        let info: Value = serde_json::from_slice(&bytes).unwrap();
        let src = &info["MediaSources"][0];
        if expect_hdr10_hls {
            assert_eq!(src["SupportsDirectPlay"], false, "{client}");
            assert_eq!(src["SupportsDirectStream"], false, "{client}");
            assert_eq!(src["SupportsTranscoding"], true, "{client}");
            assert_eq!(src["TranscodingSubProtocol"], "hls", "{client}");
            let url = src["TranscodingUrl"].as_str().expect("TranscodingUrl");
            assert!(
                url.starts_with(&format!("/Videos/{}/hls/master.m3u8?tag=", jf(fx.movie)))
                    && url.ends_with("&dv=hdr10"),
                "{client}: {url}"
            );
        } else {
            assert_eq!(src["SupportsDirectPlay"], true, "{client}");
            assert!(src.get("TranscodingUrl").is_none(), "{client}");
        }
    }

    // 2. Profile 7 (DOVIWithEL): HDR10-only client gets `&dv=hdr10` (takes priority over P7->8.1),
    //    while DV 8.1-capable client still gets P7->8.1 (without `&dv=hdr10`).
    set_dv_profile(Some(7)).await;
    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(profile("EqualsAny", "SDR|HDR10|HLG")))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&bytes).unwrap();
    let url = info["MediaSources"][0]["TranscodingUrl"]
        .as_str()
        .expect("TranscodingUrl");
    assert!(url.ends_with("&dv=hdr10"), "P7 on HDR10-only TV: {url}");

    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(profile(
                "EqualsAny",
                "SDR|HDR10|HLG|DOVIWithHDR10",
            )))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&bytes).unwrap();
    let url = info["MediaSources"][0]["TranscodingUrl"]
        .as_str()
        .expect("TranscodingUrl");
    assert!(
        !url.contains("&dv=hdr10"),
        "P7 on DV 8.1 TV must stay P7->8.1: {url}"
    );

    // 3. Profile 5 (no HDR10 base layer): HDR10-only client must NOT strip to HDR10.
    set_dv_profile(Some(5)).await;
    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(profile("EqualsAny", "SDR|HDR10|HLG")))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(info["MediaSources"][0]["SupportsDirectPlay"], true);
    assert!(info["MediaSources"][0].get("TranscodingUrl").is_none());
}

/// Dolby Vision films with an HDR10 base layer are served as HDR10+ (`&dv=dv2hdr10plus`,
/// `CAR-91`) to screens that read HDR10+ but not Dolby Vision: a `DeviceProfile` that accepts
/// HDR10+ and no Dolby Vision, or a Samsung TV (Tizen). The Jellyfin web client on Tizen lists
/// `DOVIWithHDR10` only because the TV can show the HDR10 base layer (checked in
/// jellyfin-web `browserDeviceProfile.js`): the same list from another browser (LG webOS
/// without Dolby Vision) keeps Direct Play.
#[tokio::test]
async fn dv_films_become_hdr10plus_for_hdr10plus_screens_without_dolby_vision() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    let set_video = |hdr_format: HdrFormat, dv_profile: Option<i32>| {
        let db = fx.db.clone();
        let file_id = fx.movie_file;
        async move {
            let mut tracks = db.list_media_tracks(file_id).await.unwrap();
            for t in &mut tracks {
                if t.kind == TrackKind::Video {
                    t.codec = "hevc".to_owned();
                    t.hdr_format = Some(hdr_format);
                    t.dv_profile = dv_profile;
                }
            }
            db.replace_media_tracks(file_id, &tracks).await.unwrap();
        }
    };
    let profile = |condition: &str, value: &str| {
        json!({
            "DeviceProfile": {
                "CodecProfiles": [{
                    "Type": "Video",
                    "Codec": "hevc",
                    "Conditions": [{
                        "Condition": condition,
                        "Property": "VideoRangeType",
                        "Value": value
                    }]
                }]
            }
        })
        .to_string()
    };
    // What jellyfin-web sends from a Samsung TV (Tizen 3+) or an LG TV without Dolby Vision.
    let web_tv_profile = profile(
        "EqualsAny",
        "SDR|DOVIWithSDR|HDR10|HDR10Plus|DOVIWithHDR10|DOVIWithHDR10Plus|DOVIWithEL|DOVIWithELHDR10Plus|DOVIInvalid|HLG|DOVIWithHLG",
    );
    const TIZEN: &str = "Mozilla/5.0 (SMART-TV; Linux; Tizen 6.5) AppleWebKit/537.36 (KHTML, like Gecko) 85.0.4183.93/6.5 TV Safari/537.36";
    const WEBOS: &str = "Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/79.0.3945.79 Safari/537.36 WebAppManager";

    let playback = |body: String, user_agent: Option<&'static str>| {
        let app = fx.app.clone();
        let token = token.clone();
        let movie = fx.movie;
        async move {
            let mut req = Request::builder()
                .method(Method::POST)
                .uri(format!("/Items/{}/PlaybackInfo", jf(movie)))
                .header("X-Emby-Token", &token)
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(ua) = user_agent {
                req = req.header(header::USER_AGENT, ua);
            }
            let (status, bytes) = send(&app, req.body(Body::from(body)).unwrap()).await;
            assert_eq!(status, StatusCode::OK);
            let info: Value = serde_json::from_slice(&bytes).unwrap();
            info["MediaSources"][0].clone()
        }
    };

    for dv_profile in [7, 8] {
        set_video(HdrFormat::DolbyVision, Some(dv_profile)).await;
        for (client, body, user_agent, expected) in [
            (
                "Samsung TV (Tizen)",
                web_tv_profile.clone(),
                Some(TIZEN),
                Some("&dv=dv2hdr10plus"),
            ),
            (
                "LG TV without Dolby Vision",
                web_tv_profile.clone(),
                Some(WEBOS),
                None,
            ),
            (
                "same list, no User-Agent",
                web_tv_profile.clone(),
                None,
                None,
            ),
            (
                "HDR10+ screen without Dolby Vision",
                profile("EqualsAny", "SDR|HDR10|HDR10Plus|HLG"),
                None,
                Some("&dv=dv2hdr10plus"),
            ),
            (
                "Android TV with HDR10+ but no Dolby Vision",
                profile(
                    "NotEquals",
                    "DOVIInvalid|DOVIWithEL|DOVIWithELHDR10Plus|DOVI|DOVIWithHDR10",
                ),
                None,
                Some("&dv=dv2hdr10plus"),
            ),
            (
                "HDR10-only screen",
                profile("EqualsAny", "SDR|HDR10|HLG"),
                None,
                Some("&dv=hdr10"),
            ),
            (
                "Tizen without HDR10 at all",
                profile("EqualsAny", "SDR"),
                Some(TIZEN),
                None,
            ),
        ] {
            let src = playback(body, user_agent).await;
            let url = src["TranscodingUrl"].as_str();
            match expected {
                Some(query) => {
                    assert_eq!(src["SupportsDirectPlay"], false, "P{dv_profile} {client}");
                    assert_eq!(
                        src["TranscodingSubProtocol"], "hls",
                        "P{dv_profile} {client}"
                    );
                    let url = url.unwrap_or_default();
                    assert!(url.ends_with(query), "P{dv_profile} {client}: {url}");
                }
                None => {
                    // No HDR10+; a Profile 7 film still follows the usual P7 rules.
                    assert!(
                        !url.unwrap_or_default().contains("dv2hdr10plus"),
                        "P{dv_profile} {client}: {url:?}"
                    );
                    if dv_profile == 8 {
                        assert_eq!(src["SupportsDirectPlay"], true, "P8 {client}: {url:?}");
                    }
                }
            }
        }
    }

    // Profile 5 has no HDR10 picture, and an HDR10+ film needs nothing: Direct Play on Tizen.
    for (hdr_format, dv_profile) in [
        (HdrFormat::DolbyVision, Some(5)),
        (HdrFormat::Hdr10Plus, None),
        (HdrFormat::Hdr10, None),
    ] {
        set_video(hdr_format, dv_profile).await;
        let src = playback(web_tv_profile.clone(), Some(TIZEN)).await;
        assert_eq!(
            src["SupportsDirectPlay"], true,
            "{hdr_format:?} {dv_profile:?}"
        );
        assert!(
            src.get("TranscodingUrl").is_none(),
            "{hdr_format:?} {dv_profile:?}"
        );
    }
}

/// DTS-HD MA / DTS:X MKV films automatically route to pure-Rust HLS with `&dts_core=1` (0 % CPU
/// EXSS stripping) when the client's `DeviceProfile.DirectPlayProfiles` lists `dts` WITHOUT
/// `dtshd`/`dts-hd`/`dca-hd`, while clients supporting `dtshd` or sending no restricting profile
/// keep Direct Play intact (`CAR-88`).
#[tokio::test]
async fn dts_hd_mkv_routes_dts_only_clients_to_dts_core_hls_and_keeps_direct_play_for_dtshd() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    let set_audio_codec = |codec: &str| {
        let db = fx.db.clone();
        let file_id = fx.movie_file;
        let codec = codec.to_owned();
        async move {
            let mut tracks = db.list_media_tracks(file_id).await.unwrap();
            for t in &mut tracks {
                if t.kind == TrackKind::Audio {
                    t.codec.clone_from(&codec);
                    t.is_default = true;
                    t.channels = Some(8);
                }
            }
            db.replace_media_tracks(file_id, &tracks).await.unwrap();
        }
    };

    let dp_body = |audio_codec: Option<&str>| {
        let mut entry = json!({
            "Type": "Video",
            "Container": "mkv,mp4",
            "VideoCodec": "hevc,h264"
        });
        if let Some(ac) = audio_codec {
            entry["AudioCodec"] = json!(ac);
        }
        json!({
            "DeviceProfile": {
                "DirectPlayProfiles": [entry]
            }
        })
        .to_string()
    };

    for probed_codec in ["dts", "dts-hd", "dtshd", "dts:x"] {
        set_audio_codec(probed_codec).await;

        for (client, body, expect_dts_core_hls) in [
            ("no DeviceProfile (Infuse)", "{}".to_owned(), false),
            ("unrestricted AudioCodec", dp_body(None), false),
            (
                "Shield Pro / Kodi (supports dtshd)",
                dp_body(Some("aac,ac3,eac3,dts,dtshd,truehd")),
                false,
            ),
            (
                "client listing dts-hd",
                dp_body(Some("aac,ac3,eac3,dts,dts-hd")),
                false,
            ),
            (
                "browser / Apple TV (no dts at all)",
                dp_body(Some("aac,ac3,eac3")),
                false,
            ),
            (
                "ARC / optical TV (dts without dtshd)",
                dp_body(Some("aac,ac3,eac3,dts")),
                true,
            ),
        ] {
            let (status, bytes) = send(
                &fx.app,
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
                    .header("X-Emby-Token", &token)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{probed_codec} / {client}");
            let info: Value = serde_json::from_slice(&bytes).unwrap();
            let src = &info["MediaSources"][0];
            if expect_dts_core_hls {
                assert_eq!(
                    src["SupportsDirectPlay"], false,
                    "{probed_codec} / {client}"
                );
                assert_eq!(
                    src["SupportsDirectStream"], false,
                    "{probed_codec} / {client}"
                );
                assert_eq!(
                    src["SupportsTranscoding"], true,
                    "{probed_codec} / {client}"
                );
                assert_eq!(
                    src["TranscodingSubProtocol"], "hls",
                    "{probed_codec} / {client}"
                );
                let url = src["TranscodingUrl"].as_str().expect("TranscodingUrl");
                assert!(
                    url.starts_with(&format!("/Videos/{}/hls/master.m3u8?tag=", jf(fx.movie)))
                        && url.ends_with("&dts_core=1"),
                    "{probed_codec} / {client}: {url}"
                );
            } else {
                assert_eq!(src["SupportsDirectPlay"], true, "{probed_codec} / {client}");
                assert!(
                    src.get("TranscodingUrl").is_none(),
                    "{probed_codec} / {client}"
                );
            }
        }
    }
}

#[tokio::test]
async fn night_mode_virtual_audio_track_in_jellyfin_and_user_preference() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    // 1. Default user has `show_night_mode_tracks = true`: Jellyfin `PlaybackInfo` exposes the
    //    virtual Night Mode sibling for the 5.1 E-AC-3 track (stream_index 1 → virtual 1001).
    let info = get_json(
        &fx.app,
        &format!("/Items/{}/PlaybackInfo", jf(fx.movie)),
        &token,
    )
    .await;
    let streams = info["MediaSources"][0]["MediaStreams"].as_array().unwrap();
    let virtual_stream = streams
        .iter()
        .find(|s| s["Index"] == 1001)
        .expect("virtual Night Mode audio stream must be present");
    assert_eq!(virtual_stream["Type"], "Audio");
    assert_eq!(virtual_stream["Codec"], "opus");
    assert_eq!(virtual_stream["Channels"], 2);
    assert_eq!(virtual_stream["ChannelLayout"], "stereo");
    assert_eq!(virtual_stream["IsDefault"], false);
    assert_eq!(virtual_stream["DisplayTitle"], "FRE — Mode Nuit (2.0)");

    // 2. Selecting the virtual Night Mode track (`AudioStreamIndex: 1001`) disables DirectPlay
    //    and routes to pure-Rust HLS with `&audio_track=1&night=1`.
    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.movie)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "AudioStreamIndex": 1001 }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let night_info: Value = serde_json::from_slice(&bytes).unwrap();
    let src = &night_info["MediaSources"][0];
    assert_eq!(src["SupportsDirectPlay"], false);
    assert_eq!(src["SupportsDirectStream"], false);
    assert_eq!(src["SupportsTranscoding"], true);
    assert_eq!(src["TranscodingSubProtocol"], "hls");
    assert_eq!(src["DefaultAudioStreamIndex"], 1001);
    let url = src["TranscodingUrl"].as_str().expect("TranscodingUrl");
    assert!(
        url.contains("&audio_track=1&night=1"),
        "expected &audio_track=1&night=1 in TranscodingUrl: {url}"
    );

    // 3. Web REST `/api/v1/media/{id}` also exposes the virtual Night Mode track.
    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/media/{}", fx.movie))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let web_detail: Value = serde_json::from_slice(&bytes).unwrap();
    let web_audio = web_detail["audioTracks"].as_array().unwrap();
    let web_night = web_audio
        .iter()
        .find(|t| t["nightMode"] == true)
        .expect("virtual Night Mode track in Web REST");
    assert!(web_night["id"].as_str().unwrap().ends_with(":night"));
    assert_eq!(web_night["codec"], "opus");
    assert_eq!(web_night["channels"], "2.0");
    assert_eq!(web_night["title"], "FRE — Mode Nuit (2.0)");

    // 4. Disabling `show_night_mode_tracks` via `PATCH /api/v1/users/me` hides it everywhere.
    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::PATCH)
            .uri("/api/v1/users/me")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "show_night_mode_tracks": false }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let updated_user: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(updated_user["show_night_mode_tracks"], false);

    let hidden_jf = get_json(
        &fx.app,
        &format!("/Items/{}/PlaybackInfo", jf(fx.movie)),
        &token,
    )
    .await;
    let hidden_streams = hidden_jf["MediaSources"][0]["MediaStreams"]
        .as_array()
        .unwrap();
    assert!(
        hidden_streams
            .iter()
            .all(|s| s["Index"].as_i64().unwrap() < 1000),
        "virtual Night Mode track must be hidden when user disabled preference"
    );

    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/media/{}", fx.movie))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let hidden_web: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        hidden_web["audioTracks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["nightMode"] != true),
        "virtual Night Mode track must be hidden in Web REST when user disabled preference"
    );
}

#[tokio::test]
async fn aac_movie_exposes_virtual_night_mode_track_and_routes_to_hls() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    // Seed a movie with H.264 + AAC 2.0 (not AC-3/E-AC-3) to verify multi-codec Night Mode.
    let now = Utc::now();
    let movie_id = Uuid::new_v4();
    fx.db
        .upsert_media_item(&MediaItem {
            id: movie_id,
            library_id: fx.movies_library,
            kind: MediaKind::Movie,
            title: "AAC Night Mode Film".into(),
            sort_title: "aac night mode film".into(),
            original_title: None,
            year: Some(2025),
            overview: None,
            tagline: None,
            runtime_seconds: Some(5400),
            rating: None,
            rating_votes: None,
            release_date: None,
            tmdb_id: None,
            imdb_id: None,
            poster_path: None,
            backdrop_path: None,
            logo_path: None,
            parent_id: None,
            season_number: None,
            episode_number: None,
            added_at: now,
            updated_at: now,
        })
        .await
        .unwrap();

    let file_id = Uuid::new_v4();
    fx.db
        .upsert_media_file(&MediaFile {
            id: file_id,
            media_item_id: movie_id,
            path: "/media/aac_night.mkv".into(),
            size_bytes: 2_000_000_000,
            container: "mkv".into(),
            duration_seconds: Some(5400.0),
            bitrate_bps: Some(3_000_000),
            modified_at: now,
            created_at: now,
        })
        .await
        .unwrap();

    fx.db
        .replace_media_tracks(
            file_id,
            &[
                MediaTrack {
                    id: Uuid::new_v4(),
                    media_file_id: file_id,
                    stream_index: 0,
                    kind: TrackKind::Video,
                    codec: "h264".into(),
                    language: None,
                    title: None,
                    is_default: true,
                    is_forced: false,
                    width: Some(1920),
                    height: Some(1080),
                    hdr_format: None,
                    dv_profile: None,
                    channels: None,
                    bitrate_bps: Some(2_500_000),
                    atmos: false,
                    external_path: None,
                },
                MediaTrack {
                    id: Uuid::new_v4(),
                    media_file_id: file_id,
                    stream_index: 1,
                    kind: TrackKind::Audio,
                    codec: "aac".into(),
                    language: Some("eng".into()),
                    title: Some("English AAC 2.0".into()),
                    is_default: true,
                    is_forced: false,
                    width: None,
                    height: None,
                    hdr_format: None,
                    dv_profile: None,
                    channels: Some(2),
                    bitrate_bps: Some(192_000),
                    atmos: false,
                    external_path: None,
                },
            ],
        )
        .await
        .unwrap();

    // 1. PlaybackInfo exposes the virtual Night Mode track (`Index: 1001`) for the AAC track.
    let info = get_json(
        &fx.app,
        &format!("/Items/{}/PlaybackInfo", jf(movie_id)),
        &token,
    )
    .await;
    let streams = info["MediaSources"][0]["MediaStreams"].as_array().unwrap();
    let virtual_stream = streams
        .iter()
        .find(|s| s["Index"] == 1001)
        .expect("AAC movie must expose virtual Night Mode track 1001");
    assert_eq!(virtual_stream["Codec"], "opus");
    assert_eq!(virtual_stream["Channels"], 2);
    assert_eq!(virtual_stream["DisplayTitle"], "ENG — Mode Nuit (2.0)");

    // 2. Selecting `AudioStreamIndex: 1001` routes to HLS with `&audio_track=1&night=1`.
    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(movie_id)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "AudioStreamIndex": 1001 }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let night_info: Value = serde_json::from_slice(&bytes).unwrap();
    let src = &night_info["MediaSources"][0];
    assert_eq!(src["SupportsDirectPlay"], false);
    assert_eq!(src["SupportsTranscoding"], true);
    assert_eq!(src["TranscodingSubProtocol"], "hls");
    let url = src["TranscodingUrl"].as_str().expect("TranscodingUrl");
    assert!(
        url.contains("&audio_track=1&night=1"),
        "expected &audio_track=1&night=1 in TranscodingUrl: {url}"
    );
}

/// Jellyfin 12 behaviour Caramel announces with `12.4.0` (CAR-101), each checked on a real
/// Jellyfin 12.4: language filters, the collections of an item, the new stream fields,
/// `Chapters` everywhere, `PlayedPercentage` of a series, 400 for a series' PlaybackInfo.
#[tokio::test]
async fn jellyfin_12_language_filters_collections_and_new_fields() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;
    let info = get_json(&fx.app, "/System/Info/Public", &token).await;
    assert_eq!(info["Version"], "12.4.0");

    // The movie gets an English audio track; the episodes keep French audio and subtitles.
    let mut eng = track(fx.movie_file, 1, TrackKind::Audio, "eac3");
    eng.language = Some("eng".to_owned());
    // A second audio track without a language: Jellyfin 12.4 lists it as `und`.
    let mut untagged = track(fx.movie_file, 3, TrackKind::Audio, "aac");
    untagged.language = None;
    fx.db
        .replace_media_tracks(
            fx.movie_file,
            &[
                track(fx.movie_file, 0, TrackKind::Video, "hevc"),
                eng,
                track(fx.movie_file, 2, TrackKind::Subtitle, "srt"),
                untagged,
            ],
        )
        .await
        .unwrap();

    let ids = |list: &Value| -> Vec<String> {
        let mut out: Vec<String> = list["Items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["Id"].as_str().unwrap().to_owned())
            .collect();
        out.sort();
        out
    };
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    let base = "/Items?Recursive=true&IncludeItemTypes=Movie,Series,Episode";
    let english = get_json(&fx.app, &format!("{base}&audioLanguages=eng"), &token).await;
    assert_eq!(ids(&english), [jf(fx.movie)]);
    // A series matches through its episodes.
    let french = get_json(&fx.app, &format!("{base}&audioLanguages=fre"), &token).await;
    assert_eq!(
        ids(&french),
        sorted(vec![jf(fx.series), jf(fx.episodes[0]), jf(fx.episodes[1])])
    );
    // Codes are compared as stored: `fra` is not `fre` (as in Jellyfin 12.4).
    let fra = get_json(&fx.app, &format!("{base}&subtitleLanguages=fra"), &token).await;
    assert_eq!(fra["TotalRecordCount"], 0);
    let either = get_json(&fx.app, &format!("{base}&audioLanguages=fre,eng"), &token).await;
    assert_eq!(either["TotalRecordCount"], 4);

    // Filters2 lists the languages of the types asked for, none without a type.
    let filters = get_json(&fx.app, "/Items/Filters2?IncludeItemTypes=Movie", &token).await;
    assert_eq!(
        filters["AudioLanguages"],
        json!([
            { "Name": "English (eng)", "Value": "eng" },
            { "Name": "Undetermined (und)", "Value": "und" }
        ])
    );
    let und = get_json(&fx.app, &format!("{base}&audioLanguages=und"), &token).await;
    assert_eq!(ids(&und), [jf(fx.movie)]);
    // Under a series: the languages of its episodes.
    let under_series = get_json(
        &fx.app,
        &format!(
            "/Items/Filters2?IncludeItemTypes=Episode&ParentId={}",
            jf(fx.series)
        ),
        &token,
    )
    .await;
    assert_eq!(
        under_series["AudioLanguages"],
        json!([{ "Name": "French (fre)", "Value": "fre" }])
    );
    // `MediaTypes` alone does not open the lists.
    let media_types = get_json(&fx.app, "/Items/Filters2?MediaTypes=Video", &token).await;
    assert_eq!(media_types["AudioLanguages"], json!([]));
    assert_eq!(
        filters["SubtitleLanguages"],
        json!([{ "Name": "French (fre)", "Value": "fre" }])
    );
    let series = get_json(&fx.app, "/Items/Filters2?IncludeItemTypes=Series", &token).await;
    assert_eq!(series["AudioLanguages"][0]["Value"], "fre");
    let untyped = get_json(&fx.app, "/Items/Filters2", &token).await;
    assert_eq!(untyped["AudioLanguages"], json!([]));

    // Collections of an item: empty, paging echoed; unknown item 404.
    let collections = get_json(
        &fx.app,
        &format!("/Items/{}/Collections?startIndex=1", jf(fx.movie)),
        &token,
    )
    .await;
    assert_eq!(
        collections,
        json!({ "Items": [], "TotalRecordCount": 0, "StartIndex": 1 })
    );
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(format!("/Items/{}/Collections", jf(Uuid::new_v4())))
            .header("X-Emby-Token", &token)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // New stream fields and `Chapters` on every item.
    let movie = get_json(&fx.app, &format!("/Items/{}", jf(fx.movie)), &token).await;
    let streams = movie["MediaStreams"].as_array().unwrap();
    assert_eq!(streams[1]["LocalizedLanguage"], "English");
    assert_eq!(streams[1]["LocalizedOriginal"], "Original");
    assert_eq!(streams[1]["IsOriginal"], false);
    assert_eq!(streams[2]["LocalizedLanguage"], "French");
    assert!(streams[2].get("LocalizedOriginal").is_none());
    assert!(streams[0].get("LocalizedLanguage").is_none());
    let show = get_json(&fx.app, &format!("/Items/{}", jf(fx.series)), &token).await;
    assert_eq!(show["Chapters"], json!([]));
    let genre = get_json(&fx.app, "/Genres/Drama", &token).await;
    assert_eq!(genre["Chapters"], json!([]));

    // A series: PlaybackInfo is a 400, marking it played reports 100 %.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(format!("/Items/{}/PlaybackInfo", jf(fx.series)))
            .header("X-Emby-Token", &token)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/UserPlayedItems/{}", jf(fx.series)))
            .header("X-Emby-Token", &token)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let played: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(played["PlayedPercentage"], 100.0);

    // Legacy ways Jellyfin 12 refuses keep working in Caramel, for older apps.
    let legacy = get_json(&fx.app, "/emby/System/Info/Public", &token).await;
    assert_eq!(legacy["Version"], "12.4.0");
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(format!("/Users/Me?api_key={token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn aac_51_night_mode_and_tv_device_profile_routes_to_aac_hls() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    // Seed a movie with H.264 + AAC 5.1 (6 channels) — unlocked by rusty_aac.
    let now = Utc::now();
    let movie_id = Uuid::new_v4();
    fx.db
        .upsert_media_item(&MediaItem {
            id: movie_id,
            library_id: fx.movies_library,
            kind: MediaKind::Movie,
            title: "AAC 5.1 Night Mode Film".into(),
            sort_title: "aac 5.1 night mode film".into(),
            original_title: None,
            year: Some(2026),
            overview: None,
            tagline: None,
            runtime_seconds: Some(6000),
            rating: None,
            rating_votes: None,
            release_date: None,
            tmdb_id: None,
            imdb_id: None,
            poster_path: None,
            backdrop_path: None,
            logo_path: None,
            parent_id: None,
            season_number: None,
            episode_number: None,
            added_at: now,
            updated_at: now,
        })
        .await
        .unwrap();

    let file_id = Uuid::new_v4();
    fx.db
        .upsert_media_file(&MediaFile {
            id: file_id,
            media_item_id: movie_id,
            path: "/media/aac51_night.mkv".into(),
            size_bytes: 3_000_000_000,
            container: "mkv".into(),
            duration_seconds: Some(6000.0),
            bitrate_bps: Some(4_000_000),
            modified_at: now,
            created_at: now,
        })
        .await
        .unwrap();

    fx.db
        .replace_media_tracks(
            file_id,
            &[
                MediaTrack {
                    id: Uuid::new_v4(),
                    media_file_id: file_id,
                    stream_index: 0,
                    kind: TrackKind::Video,
                    codec: "h264".into(),
                    language: None,
                    title: None,
                    is_default: true,
                    is_forced: false,
                    width: Some(1920),
                    height: Some(1080),
                    hdr_format: None,
                    dv_profile: None,
                    channels: None,
                    bitrate_bps: Some(3_500_000),
                    atmos: false,
                    external_path: None,
                },
                MediaTrack {
                    id: Uuid::new_v4(),
                    media_file_id: file_id,
                    stream_index: 1,
                    kind: TrackKind::Audio,
                    codec: "aac".into(),
                    language: Some("fre".into()),
                    title: Some("French AAC 5.1".into()),
                    is_default: true,
                    is_forced: false,
                    width: None,
                    height: None,
                    hdr_format: None,
                    dv_profile: None,
                    channels: Some(6),
                    bitrate_bps: Some(384_000),
                    atmos: false,
                    external_path: None,
                },
            ],
        )
        .await
        .unwrap();

    // 1. AAC 5.1 movie now exposes the virtual Night Mode track (`Index: 1001`).
    let info = get_json(
        &fx.app,
        &format!("/Items/{}/PlaybackInfo", jf(movie_id)),
        &token,
    )
    .await;
    let streams = info["MediaSources"][0]["MediaStreams"].as_array().unwrap();
    let virtual_stream = streams
        .iter()
        .find(|s| s["Index"] == 1001)
        .expect("AAC 5.1 movie must expose virtual Night Mode track 1001");
    assert_eq!(virtual_stream["Channels"], 2);
    assert_eq!(virtual_stream["DisplayTitle"], "FRE — Mode Nuit (2.0)");

    // 2. A TV client (Apple TV / Safari / Tizen / webOS) whose DeviceProfile lists `aac` without
    //    `opus` automatically receives `&audio_codec=aac` on Night Mode HLS.
    let tv_profile = json!({
        "AudioStreamIndex": 1001,
        "DeviceProfile": {
            "TranscodingProfiles": [
                {
                    "Type": "Video",
                    "Protocol": "hls",
                    "Container": "mp4",
                    "VideoCodec": "hevc,h264",
                    "AudioCodec": "aac,ac3,eac3"
                }
            ]
        }
    });
    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(movie_id)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(tv_profile.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tv_info: Value = serde_json::from_slice(&bytes).unwrap();
    let tv_url = tv_info["MediaSources"][0]["TranscodingUrl"]
        .as_str()
        .expect("TranscodingUrl");
    assert!(
        tv_url.contains("&audio_track=1&night=1&audio_codec=aac"),
        "expected &audio_codec=aac for AAC-only TV profile: {tv_url}"
    );

    // 3. A client whose DeviceProfile supports both `aac` and `opus` keeps the default Opus output.
    let opus_profile = json!({
        "AudioStreamIndex": 1001,
        "DeviceProfile": {
            "TranscodingProfiles": [
                {
                    "Type": "Video",
                    "Protocol": "hls",
                    "Container": "mp4",
                    "VideoCodec": "hevc,h264",
                    "AudioCodec": "opus,aac"
                }
            ]
        }
    });
    let (status, bytes) = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/Items/{}/PlaybackInfo", jf(movie_id)))
            .header("X-Emby-Token", &token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(opus_profile.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let opus_info: Value = serde_json::from_slice(&bytes).unwrap();
    let opus_url = opus_info["MediaSources"][0]["TranscodingUrl"]
        .as_str()
        .expect("TranscodingUrl");
    assert!(
        opus_url.contains("&audio_track=1&night=1") && !opus_url.contains("audio_codec=aac"),
        "expected default Opus (no audio_codec=aac) when client supports opus: {opus_url}"
    );
}

/// CAR-63: a search with more than 200 matches gives the exact total, and every page
/// (including the last ones) is filled, in `/Items` and in `/Search/Hints`.
#[tokio::test]
async fn search_counts_and_pages_past_200_matches() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;
    for n in 0..230 {
        let movie = item(
            fx.movies_library,
            None,
            MediaKind::Movie,
            &format!("Zebra {n:03}"),
        );
        fx.db.upsert_media_item(&movie).await.unwrap();
    }

    let first = get_json(
        &fx.app,
        "/Items?SearchTerm=Zebra&Recursive=true&Limit=20",
        &token,
    )
    .await;
    assert_eq!(first["TotalRecordCount"], 230);
    assert_eq!(first["Items"].as_array().unwrap().len(), 20);
    let last = get_json(
        &fx.app,
        "/Items?SearchTerm=Zebra&Recursive=true&StartIndex=220&Limit=20",
        &token,
    )
    .await;
    assert_eq!(last["TotalRecordCount"], 230);
    assert_eq!(last["Items"].as_array().unwrap().len(), 10);

    let mut seen = std::collections::HashSet::new();
    for start in (0..230).step_by(50) {
        let page = get_json(
            &fx.app,
            &format!("/Search/Hints?searchTerm=Zebra&StartIndex={start}&Limit=50"),
            &token,
        )
        .await;
        assert_eq!(page["TotalRecordCount"], 230, "start {start}");
        let hints = page["SearchHints"].as_array().unwrap();
        assert_eq!(hints.len(), (230 - start).min(50), "start {start}");
        for hint in hints {
            assert!(seen.insert(hint["Id"].as_str().unwrap().to_owned()));
        }
    }
    assert_eq!(seen.len(), 230, "the pages cover every match once");

    let all = get_json(&fx.app, "/Search/Hints?searchTerm=Zebra", &token).await;
    assert_eq!(all["SearchHints"].as_array().unwrap().len(), 230);
}

/// A video the app cannot decode, by its `DeviceProfile`, reaches it as the H.264 conversion
/// (`&video=h264` on the HLS `TranscodingUrl`), instead of a file it would fail on; an app that
/// decodes it, or sends no profile (Infuse), keeps Direct Play (`CAR-173`).
#[tokio::test]
async fn playback_info_offers_h264_conversion_to_apps_that_cannot_decode_the_video() {
    let fx = fixture().await;
    let (token, _user_id) = sign_in(&fx.app).await;

    let set_video = |codec: &str, hdr_format: Option<HdrFormat>, dv_profile: Option<i32>| {
        let db = fx.db.clone();
        let file_id = fx.movie_file;
        let codec = codec.to_owned();
        async move {
            let mut tracks = db.list_media_tracks(file_id).await.unwrap();
            for t in &mut tracks {
                if t.kind == TrackKind::Video {
                    t.codec.clone_from(&codec);
                    t.hdr_format = hdr_format;
                    t.dv_profile = dv_profile;
                    t.width = Some(1920);
                    t.height = Some(1080);
                }
            }
            db.replace_media_tracks(file_id, &tracks).await.unwrap();
        }
    };
    let playback = |body: Value| {
        let app = fx.app.clone();
        let token = token.clone();
        let movie = fx.movie;
        async move {
            let (status, bytes) = send(
                &app,
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/Items/{}/PlaybackInfo", jf(movie)))
                    .header("X-Emby-Token", &token)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            let info: Value = serde_json::from_slice(&bytes).unwrap();
            info["MediaSources"][0].clone()
        }
    };
    let h264_only = json!({ "DeviceProfile": {
        "DirectPlayProfiles": [{ "Type": "Video", "Container": "mkv,mp4", "VideoCodec": "h264" }]
    }});
    // Jellyfin for Android TV on a device without HEVC: every codec listed, HEVC refused by
    // `VideoProfile equals none`; HDR10 refused in its range list.
    let android_tv_without_hevc = json!({ "DeviceProfile": {
        "DirectPlayProfiles": [{ "Type": "Video", "Container": "mkv,mp4",
                                 "VideoCodec": "av1,h264,hevc,vp9" }],
        "CodecProfiles": [
            { "Type": "Video", "Codec": "hevc", "Conditions": [
                { "Condition": "Equals", "Property": "VideoProfile", "Value": "none" }] },
            { "Type": "Video", "Codec": "hevc", "Conditions": [
                { "Condition": "NotEquals", "Property": "VideoRangeType",
                  "Value": "DOVIWithEL|DOVI|DOVIWithHDR10|HDR10Plus|HDR10" }],
              "ApplyConditions": [
                { "Condition": "EqualsAny", "Property": "VideoRangeType",
                  "Value": "DOVIWithEL|DOVI|DOVIWithHDR10|HDR10Plus|HDR10" }] }
        ]
    }});
    let converted = |src: &Value, case: &str| {
        assert_eq!(src["SupportsDirectPlay"], false, "{case}");
        assert_eq!(src["SupportsDirectStream"], false, "{case}");
        assert_eq!(src["SupportsTranscoding"], true, "{case}");
        assert_eq!(src["TranscodingSubProtocol"], "hls", "{case}");
        let url = src["TranscodingUrl"].as_str().expect("TranscodingUrl");
        assert!(
            url.starts_with(&format!("/Videos/{}/hls/master.m3u8?tag=", jf(fx.movie)))
                && url.contains("&video=h264")
                && !url.contains("&dv="),
            "{case}: {url}"
        );
        url.to_owned()
    };
    let direct = |src: &Value, case: &str| {
        assert_eq!(src["SupportsDirectPlay"], true, "{case}");
        assert!(src.get("TranscodingUrl").is_none(), "{case}");
    };

    set_video("hevc", None, None).await;
    converted(&playback(h264_only.clone()).await, "HEVC, H.264-only app");
    converted(
        &playback(android_tv_without_hevc.clone()).await,
        "HEVC, Android TV without HEVC",
    );
    direct(
        &playback(json!({})).await,
        "HEVC, no DeviceProfile (Infuse)",
    );

    set_video("h264", None, None).await;
    direct(&playback(h264_only.clone()).await, "H.264, H.264-only app");
    direct(
        &playback(android_tv_without_hevc.clone()).await,
        "H.264, Android TV",
    );

    // The conversion wins over the Dolby Vision remux: an app without HEVC gets H.264 (SDR),
    // not Profile 8.1, which it could not decode either.
    set_video("hevc", Some(HdrFormat::DolbyVision), Some(7)).await;
    converted(
        &playback(android_tv_without_hevc.clone()).await,
        "DV P7, Android TV without HEVC",
    );

    // Dolby Vision Profile 5 cannot be converted (wrong colours): the file is sent as before.
    set_video("hevc", Some(HdrFormat::DolbyVision), Some(5)).await;
    direct(
        &playback(android_tv_without_hevc.clone()).await,
        "DV P5, Android TV without HEVC",
    );

    // The sound must survive the conversion: TrueHD alone is converted with the picture (the
    // streamer turns it into Opus), a track HLS cannot carry at all keeps Direct Play rather
    // than a silent film.
    let set_audio = |codec: &str| {
        let db = fx.db.clone();
        let file_id = fx.movie_file;
        let codec = codec.to_owned();
        async move {
            let mut tracks = db.list_media_tracks(file_id).await.unwrap();
            for t in &mut tracks {
                if t.kind == TrackKind::Audio {
                    t.codec.clone_from(&codec);
                }
            }
            db.replace_media_tracks(file_id, &tracks).await.unwrap();
        }
    };
    set_video("hevc", None, None).await;
    set_audio("truehd").await;
    let truehd = playback(h264_only.clone()).await;
    converted(&truehd, "HEVC + TrueHD only, H.264-only app");
    assert_eq!(
        truehd["DefaultAudioStreamIndex"], 1,
        "the converted track is named"
    );
    set_audio("vorbis").await;
    converted(
        &playback(h264_only.clone()).await,
        "HEVC + Vorbis only, H.264-only app",
    );
    // An app that takes AAC and not Opus gets the converted sound in AAC, whatever it was.
    let mut aac_only = h264_only.clone();
    aac_only["DeviceProfile"]["TranscodingProfiles"] = json!([{
        "Type": "Video", "Protocol": "hls", "Container": "mp4",
        "VideoCodec": "h264", "AudioCodec": "aac"
    }]);
    for codec in [
        "truehd",
        "dts",
        "flac",
        "mp2",
        "mp3",
        "opus",
        "vorbis",
        "pcm",
        "pcm_s24be",
        "alac",
    ] {
        set_audio(codec).await;
        let case = format!("HEVC + {codec} only, app without Opus");
        let url = converted(&playback(aac_only.clone()).await, &case);
        assert!(url.contains("&audio_codec=aac"), "{case}: {url}");
    }
    // A second track picked in the app is the one converted, alone or next to a copied sound.
    let one_track = fx.db.list_media_tracks(fx.movie_file).await.unwrap();
    for default_codec in ["flac", "aac"] {
        let mut tracks = one_track.clone();
        let first = tracks
            .iter_mut()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap();
        first.codec = default_codec.into();
        let mut second = first.clone();
        second.id = Uuid::new_v4();
        second.stream_index = 9;
        second.is_default = false;
        second.codec = "vorbis".into();
        tracks.push(second);
        fx.db
            .replace_media_tracks(fx.movie_file, &tracks)
            .await
            .unwrap();
        let mut picked = h264_only.clone();
        picked["AudioStreamIndex"] = json!(9);
        let source = playback(picked).await;
        let url = converted(&source, default_codec);
        assert!(url.contains("&audio_track=9"), "{default_codec}: {url}");
        assert_eq!(source["DefaultAudioStreamIndex"], 9, "{default_codec}");
    }
    fx.db
        .replace_media_tracks(fx.movie_file, &one_track)
        .await
        .unwrap();
    set_audio("aac").await;
    let url = converted(&playback(aac_only.clone()).await, "HEVC + AAC, copied");
    assert!(!url.contains("&audio_codec="), "a copied sound: {url}");
    set_audio("wmav2").await;
    direct(
        &playback(h264_only.clone()).await,
        "HEVC + WMA only, H.264-only app",
    );
    set_audio("eac3").await;

    // The stream itself is checked end to end in `video_transcode_e2e.rs`.
    set_video("hevc", None, None).await;
    converted(&playback(h264_only).await, "HEVC, H.264-only app");
}
