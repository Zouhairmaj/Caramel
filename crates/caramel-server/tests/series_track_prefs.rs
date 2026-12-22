//! Audio and subtitle languages remembered per series and per account (CAR-111): a choice
//! made in one episode carries to the next, in Jellyfin apps (`PlaybackInfo`) and in the web
//! player (`/api/v1/media/{id}/track-prefs`).

use std::fs;
use std::path::Path;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack, TrackKind, UserRole};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

const PASSWORD: &str = "super-secret-password";
const MEMBER_PASSWORD: &str = "member-password-1";

struct Fixture {
    app: Router,
    db: Database,
    _data_dir: TempDir,
    _library_dir: TempDir,
    movie: Uuid,
    /// Episode 3 has no embedded subtitles, only an external English `.srt`.
    episodes: [Uuid; 3],
    /// Per episode: tracks by stream index.
    tracks: [Vec<MediaTrack>; 3],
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
        overview: None,
        tagline: None,
        runtime_seconds: Some(1_000),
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
    }
}

fn track(
    file_id: Uuid,
    index: i32,
    kind: TrackKind,
    codec: &str,
    language: &str,
    default: bool,
    forced: bool,
) -> MediaTrack {
    MediaTrack {
        id: Uuid::new_v4(),
        media_file_id: file_id,
        stream_index: index,
        kind,
        codec: codec.to_owned(),
        language: Some(language.to_owned()),
        title: None,
        is_default: default,
        is_forced: forced,
        width: (kind == TrackKind::Video).then_some(1920),
        height: (kind == TrackKind::Video).then_some(1080),
        hdr_format: None,
        dv_profile: None,
        channels: (kind == TrackKind::Audio).then_some(2),
        bitrate_bps: None,
        atmos: false,
        external_path: None,
    }
}

/// One episode file: English audio by default, French audio, English and French subtitles,
/// and a forced French track. The second file writes French as `fra`, the first as `fre`.
async fn add_file(
    db: &Database,
    dir: &Path,
    item: &MediaItem,
    name: &str,
    fre: &str,
    embedded_subtitles: bool,
) -> Vec<MediaTrack> {
    let path = dir.join(name);
    fs::write(&path, vec![0xAB; 4096]).expect("write media file");
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: item.id,
        path: path.to_string_lossy().into_owned(),
        size_bytes: 4096,
        container: "mkv".to_owned(),
        duration_seconds: Some(1_000.0),
        bitrate_bps: Some(8_000_000),
        modified_at: Utc::now(),
        created_at: Utc::now(),
    };
    db.upsert_media_file(&file).await.expect("insert file");
    let mut tracks = vec![
        track(file.id, 0, TrackKind::Video, "h264", "und", true, false),
        track(file.id, 1, TrackKind::Audio, "aac", "eng", true, false),
        track(file.id, 2, TrackKind::Audio, "aac", fre, false, false),
    ];
    if embedded_subtitles {
        tracks.push(track(
            file.id,
            3,
            TrackKind::Subtitle,
            "srt",
            "eng",
            false,
            false,
        ));
        tracks.push(track(
            file.id,
            4,
            TrackKind::Subtitle,
            "srt",
            fre,
            false,
            false,
        ));
        tracks.push(track(
            file.id,
            5,
            TrackKind::Subtitle,
            "srt",
            fre,
            false,
            true,
        ));
    } else {
        let srt = dir.join(format!("{name}.en.srt"));
        fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();
        let mut external = track(
            file.id,
            10_000,
            TrackKind::Subtitle,
            "subrip",
            "eng",
            false,
            false,
        );
        external.external_path = Some(srt.to_string_lossy().into_owned());
        tracks.push(external);
    }
    db.replace_media_tracks(file.id, &tracks)
        .await
        .expect("insert tracks");
    tracks
}

async fn fixture() -> Fixture {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let data_dir = TempDir::new().expect("data dir");
    let library_dir = TempDir::new().expect("library dir");
    db.create_user("owner", "Owner", PASSWORD, UserRole::Admin)
        .await
        .expect("admin");
    db.create_user("nora", "Nora", MEMBER_PASSWORD, UserRole::Member)
        .await
        .expect("member");
    let root = library_dir.path().to_string_lossy().into_owned();
    let movies = db
        .create_library("Films", LibraryKind::Movies, &format!("{root}/movies"))
        .await
        .unwrap();
    let shows = db
        .create_library("Séries", LibraryKind::Shows, &format!("{root}/shows"))
        .await
        .unwrap();
    let movies_dir = library_dir.path().join("movies");
    let shows_dir = library_dir.path().join("shows");
    fs::create_dir_all(&movies_dir).unwrap();
    fs::create_dir_all(&shows_dir).unwrap();

    let movie = item(movies.id, None, MediaKind::Movie, "Dune");
    db.upsert_media_item(&movie).await.unwrap();
    add_file(&db, &movies_dir, &movie, "Dune.mkv", "fre", true).await;

    let series = item(shows.id, None, MediaKind::Series, "Hope");
    db.upsert_media_item(&series).await.unwrap();
    let mut season = item(shows.id, Some(series.id), MediaKind::Season, "Season 1");
    season.season_number = Some(1);
    db.upsert_media_item(&season).await.unwrap();
    let mut episodes = [Uuid::nil(); 3];
    let mut tracks: [Vec<MediaTrack>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for n in 0..3 {
        let mut ep = item(
            shows.id,
            Some(season.id),
            MediaKind::Episode,
            &format!("Episode {}", n + 1),
        );
        ep.season_number = Some(1);
        ep.episode_number = Some(i32::try_from(n).unwrap() + 1);
        db.upsert_media_item(&ep).await.unwrap();
        let fre = if n == 0 { "fre" } else { "fra" };
        tracks[n] = add_file(
            &db,
            &shows_dir,
            &ep,
            &format!("Hope.S01E0{}.mkv", n + 1),
            fre,
            n < 2,
        )
        .await;
        episodes[n] = ep.id;
    }

    let state = AppState::for_tests_with_data_dir(db.clone(), data_dir.path().to_path_buf());
    Fixture {
        app: build_router(state),
        db,
        _data_dir: data_dir,
        _library_dir: library_dir,
        movie: movie.id,
        episodes,
        tracks,
    }
}

fn jf(id: Uuid) -> String {
    id.simple().to_string()
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn jellyfin_sign_in(app: &Router, username: &str, password: &str) -> String {
    let (status, body) = send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri("/Users/AuthenticateByName")
            .header(header::CONTENT_TYPE, "application/json")
            .header(
                "X-Emby-Authorization",
                r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="tv1", Version="8.0""#,
            )
            .body(Body::from(
                json!({"Username": username, "Pw": password}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["AccessToken"].as_str().unwrap().to_owned()
}

async fn web_sign_in(app: &Router, username: &str, password: &str) -> String {
    let (status, body) = send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"username": username, "password": password}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn jf_post(app: &Router, uri: &str, token: &str, body: Value) -> (StatusCode, Value) {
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
}

async fn playback_info(app: &Router, token: &str, item: Uuid) -> Value {
    let (status, body) = jf_post(
        app,
        &format!("/Items/{}/PlaybackInfo", jf(item)),
        token,
        json!({"DeviceProfile": {"MaxStreamingBitrate": 120_000_000}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["MediaSources"][0].clone()
}

async fn stopped(app: &Router, token: &str, item: Uuid, audio: i64, subtitle: i64) {
    let (status, body) = jf_post(
        app,
        "/Sessions/Playing/Stopped",
        token,
        json!({
            "ItemId": jf(item),
            "PositionTicks": 600i64 * 10_000_000,
            "AudioStreamIndex": audio,
            "SubtitleStreamIndex": subtitle,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

async fn web(
    app: &Router,
    method: Method,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    let request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    send(app, request).await
}

#[tokio::test]
async fn jellyfin_apps_carry_languages_to_the_next_episode() {
    let fx = fixture().await;
    let token = jellyfin_sign_in(&fx.app, "owner", PASSWORD).await;

    // Nothing remembered: the file's own defaults.
    let source = playback_info(&fx.app, &token, fx.episodes[1]).await;
    assert_eq!(source["DefaultAudioStreamIndex"], 1);

    // French audio and English subtitles in episode 1…
    stopped(&fx.app, &token, fx.episodes[0], 2, 3).await;
    // …so episode 2 starts that way, although it writes French as `fra`.
    let source = playback_info(&fx.app, &token, fx.episodes[1]).await;
    assert_eq!(source["DefaultAudioStreamIndex"], 2);
    assert_eq!(source["DefaultSubtitleStreamIndex"], 3);

    // Episode 3 only has an external English `.srt`: Jellyfin apps get it too (CAR-210), so
    // the remembered English subtitles point at it, and picking it keeps English.
    let source = playback_info(&fx.app, &token, fx.episodes[2]).await;
    assert_eq!(source["DefaultAudioStreamIndex"], 2);
    assert_eq!(source["DefaultSubtitleStreamIndex"], 10_000);
    stopped(&fx.app, &token, fx.episodes[2], 2, 10_000).await;
    let source = playback_info(&fx.app, &token, fx.episodes[1]).await;
    assert_eq!(source["DefaultSubtitleStreamIndex"], 3);

    // Subtitles turned off: the forced French track stays, since French is the audio.
    stopped(&fx.app, &token, fx.episodes[0], 2, -1).await;
    let source = playback_info(&fx.app, &token, fx.episodes[1]).await;
    assert_eq!(source["DefaultAudioStreamIndex"], 2);
    assert_eq!(source["DefaultSubtitleStreamIndex"], 5);

    // A film is never touched.
    stopped(&fx.app, &token, fx.movie, 2, 4).await;
    let source = playback_info(&fx.app, &token, fx.movie).await;
    assert_eq!(source["DefaultAudioStreamIndex"], 1);

    // Another account keeps its own choice.
    let member = jellyfin_sign_in(&fx.app, "nora", MEMBER_PASSWORD).await;
    let source = playback_info(&fx.app, &member, fx.episodes[1]).await;
    assert_eq!(source["DefaultAudioStreamIndex"], 1);
}

/// A recording can hold several languages in one stream. Jellyfin apps are not told about the
/// other ones, so they must change neither what is remembered nor what is picked.
#[tokio::test]
async fn languages_hidden_from_jellyfin_apps_do_not_count() {
    let fx = fixture().await;
    let token = jellyfin_sign_in(&fx.app, "owner", PASSWORD).await;
    let dutch = |tracks: &[MediaTrack], index: i32| {
        let file_id = tracks[0].media_file_id;
        track(
            file_id,
            index,
            TrackKind::Subtitle,
            "dvb_teletext",
            "nld",
            false,
            false,
        )
    };
    let save = async |tracks: &[MediaTrack]| {
        fx.db
            .replace_media_tracks(tracks[0].media_file_id, tracks)
            .await
            .expect("save tracks");
    };
    // Episode 1 has a Dutch stream; in episode 2 Dutch shares the stream of the French ones.
    let mut first = fx.tracks[0].clone();
    first.push(dutch(&first, 6));
    save(&first).await;
    let mut second = fx.tracks[1].clone();
    second.push(dutch(&second, 5_000));
    save(&second).await;

    stopped(&fx.app, &token, fx.episodes[0], 1, 6).await;
    // The app shows nothing in episode 2, for want of Dutch: that turns nothing off.
    stopped(&fx.app, &token, fx.episodes[1], 1, -1).await;
    let source = playback_info(&fx.app, &token, fx.episodes[0]).await;
    assert_eq!(source["DefaultSubtitleStreamIndex"], 6);

    // With files next to the episode, the Dutch one is picked.
    for (index, language) in [(10_000, "fra"), (10_001, "nld")] {
        let mut file = dutch(&second, index);
        file.codec = "subrip".to_owned();
        file.language = Some(language.to_owned());
        file.external_path = Some(format!("/shows/Hope.S01E02.{language}.srt"));
        second.push(file);
    }
    save(&second).await;
    let source = playback_info(&fx.app, &token, fx.episodes[1]).await;
    assert_eq!(source["DefaultSubtitleStreamIndex"], 10_001);
}

#[tokio::test]
async fn web_player_reads_and_saves_languages_per_account() {
    let fx = fixture().await;
    let admin = web_sign_in(&fx.app, "owner", PASSWORD).await;
    let member = web_sign_in(&fx.app, "nora", MEMBER_PASSWORD).await;
    let ep1 = &fx.tracks[0];
    let ep2 = &fx.tracks[1];
    let uri = |id: Uuid| format!("/api/v1/media/{id}/track-prefs");

    let (status, body) = web(&fx.app, Method::GET, &uri(fx.episodes[1]), &admin, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"audioTrackId": null, "subtitleTrackId": null}));

    // French audio (as Night Mode) and French subtitles picked in episode 1.
    let (status, _) = web(
        &fx.app,
        Method::PUT,
        &uri(fx.episodes[0]),
        &admin,
        Some(json!({
            "audioTrackId": format!("{}:night", ep1[2].id),
            "subtitleTrackId": ep1[4].id.to_string(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = web(&fx.app, Method::GET, &uri(fx.episodes[1]), &admin, None).await;
    assert_eq!(body["audioTrackId"], ep2[2].id.to_string());
    assert_eq!(body["subtitleTrackId"], ep2[4].id.to_string());

    // Only the audio changes: the subtitle choice stays.
    let (status, _) = web(
        &fx.app,
        Method::PUT,
        &uri(fx.episodes[0]),
        &admin,
        Some(json!({"audioTrackId": ep1[1].id.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = web(&fx.app, Method::GET, &uri(fx.episodes[1]), &admin, None).await;
    assert_eq!(body["audioTrackId"], ep2[1].id.to_string());
    assert_eq!(body["subtitleTrackId"], ep2[4].id.to_string());

    // Subtitles off, with English audio: no forced French track to keep.
    let (status, _) = web(
        &fx.app,
        Method::PUT,
        &uri(fx.episodes[0]),
        &admin,
        Some(json!({"subtitleTrackId": "off"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = web(&fx.app, Method::GET, &uri(fx.episodes[1]), &admin, None).await;
    assert_eq!(body["subtitleTrackId"], "off");

    // The other account and films are untouched.
    let (_, body) = web(&fx.app, Method::GET, &uri(fx.episodes[1]), &member, None).await;
    assert_eq!(body, json!({"audioTrackId": null, "subtitleTrackId": null}));
    let (status, _) = web(
        &fx.app,
        Method::PUT,
        &uri(fx.movie),
        &admin,
        Some(json!({"audioTrackId": "off"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = web(&fx.app, Method::GET, &uri(fx.movie), &admin, None).await;
    assert_eq!(body, json!({"audioTrackId": null, "subtitleTrackId": null}));

    // Signed-out calls are refused, unknown items are 404.
    let (status, _) = send(
        &fx.app,
        Request::builder()
            .uri(uri(fx.episodes[1]))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = web(&fx.app, Method::GET, &uri(Uuid::new_v4()), &admin, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A Dolby Vision 7 episode for a TV that cannot play it goes through the HLS remux, which
/// carries one audio track: the one in the remembered language, named in the
/// `TranscodingUrl`, and announced as such (audit of 9/12 on CAR-111).
#[tokio::test]
async fn hls_remux_keeps_the_remembered_audio_language() {
    let fx = fixture().await;
    let token = jellyfin_sign_in(&fx.app, "owner", PASSWORD).await;
    let mut tracks = fx.tracks[1].clone();
    let file_id = tracks[0].media_file_id;
    tracks[0].codec = "hevc".to_owned();
    tracks[0].dv_profile = Some(7);
    fx.db.replace_media_tracks(file_id, &tracks).await.unwrap();

    let remux_info = |audio: Option<i64>| {
        let mut body = json!({"DeviceProfile": {"CodecProfiles": [{
            "Type": "Video",
            "Codec": "hevc",
            "Conditions": [{
                "Condition": "NotEquals",
                "Property": "VideoRangeType",
                "Value": "DOVIWithEL",
            }],
        }]}});
        if let Some(audio) = audio {
            body["AudioStreamIndex"] = json!(audio);
        }
        let app = fx.app.clone();
        let token = token.clone();
        let item = fx.episodes[1];
        async move {
            let (status, body) = jf_post(
                &app,
                &format!("/Items/{}/PlaybackInfo", jf(item)),
                &token,
                body,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body["MediaSources"][0].clone()
        }
    };

    // Nothing remembered: the file's default English track, no track forced in the URL.
    let source = remux_info(None).await;
    let url = source["TranscodingUrl"].as_str().expect("remuxed");
    assert!(!url.contains("audio_track="), "{url}");
    assert_eq!(source["DefaultAudioStreamIndex"], 1);

    // French chosen in episode 1: the remux of episode 2 carries the French track.
    stopped(&fx.app, &token, fx.episodes[0], 2, 3).await;
    let source = remux_info(None).await;
    let url = source["TranscodingUrl"].as_str().expect("remuxed");
    assert!(url.contains("&audio_track=2"), "{url}");
    assert_eq!(source["DefaultAudioStreamIndex"], 2);

    // A track the app asks for wins over the remembered language.
    let source = remux_info(Some(1)).await;
    let url = source["TranscodingUrl"].as_str().expect("remuxed");
    assert!(url.contains("&audio_track=1"), "{url}");
    assert_eq!(source["DefaultAudioStreamIndex"], 1);
}
