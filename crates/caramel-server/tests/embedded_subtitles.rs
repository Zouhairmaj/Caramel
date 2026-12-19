//! Subtitles stored inside the film file reach the web player (CAR-277): text cues by
//! window, the whole ASS script with its cache and `ETag`, and the refusals the player
//! relies on (wrong kind of track, track of another film, bad window).
//!
//! The MKV is made by `ffmpeg` (skipped when it is not installed, like the other media
//! tests).

use std::path::Path;
use std::process::Command;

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

fn has_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

const SRT: &str = "1\n00:00:00,500 --> 00:00:01,500\nFirst line\n\n2\n00:00:02,000 --> 00:00:02,800\nSecond line\n";

const ASS: &str = "[Script Info]\nScriptType: v4.00+\nPlayResX: 640\nPlayResY: 360\n\n\
[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,1,0,2,10,10,10,1\n\n\
[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Styled {\\i1}line{\\i0}\n";

/// A 3-second MKV: one video stream, an SRT track, then an ASS track.
fn make_mkv(dir: &Path) -> std::path::PathBuf {
    let srt = dir.join("in.srt");
    let ass = dir.join("in.ass");
    std::fs::write(&srt, SRT).expect("write srt");
    std::fs::write(&ass, ASS).expect("write ass");
    let out = dir.join("Film.mkv");
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "color=c=black:s=64x48:r=5:d=3"])
        .arg("-i")
        .arg(&srt)
        .arg("-i")
        .arg(&ass)
        .args(["-map", "0:v", "-map", "1", "-map", "2"])
        .args(["-c:v", "libx264", "-c:s:0", "srt", "-c:s:1", "ass"])
        .arg(&out)
        .output()
        .expect("run ffmpeg");
    assert!(
        status.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    out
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

fn movie(library_id: Uuid, title: &str) -> MediaItem {
    let now = Utc::now();
    MediaItem {
        id: Uuid::new_v4(),
        library_id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: title.to_owned(),
        sort_title: title.to_lowercase(),
        original_title: None,
        year: None,
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: Some(3),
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

fn file_of(item: &MediaItem, path: &Path) -> MediaFile {
    let now = Utc::now();
    MediaFile {
        id: Uuid::new_v4(),
        media_item_id: item.id,
        path: path.to_string_lossy().into_owned(),
        size_bytes: std::fs::metadata(path).map_or(0, |m| m.len() as i64),
        container: "mkv".to_owned(),
        duration_seconds: Some(3.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    }
}

struct Fixture {
    app: Router,
    token: String,
    data_dir: std::path::PathBuf,
    _library: TempDir,
    film_path: std::path::PathBuf,
    film: MediaItem,
    video: MediaTrack,
    srt: MediaTrack,
    ass: MediaTrack,
    external: MediaTrack,
    external_ass: MediaTrack,
    other_film: MediaItem,
}

/// A styled script stored next to the film, in UTF-16 as some subtitle tools write it.
const EXTERNAL_ASS: &str = "[Script Info]\nScriptType: v4.00+\n\n[Events]\n\
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\an8}Été, {\\i1}là-haut{\\i0}\n";

async fn fixture() -> Fixture {
    let library_dir = TempDir::new().expect("library dir");
    let film_path = make_mkv(library_dir.path());
    let external_path = library_dir.path().join("Film.en.srt");
    std::fs::write(&external_path, SRT).expect("write external srt");
    let external_ass_path = library_dir.path().join("Film.fr.ass");
    let utf16: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(EXTERNAL_ASS.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    std::fs::write(&external_ass_path, utf16).expect("write external ass");

    let db = Database::connect_in_memory().await.expect("db");
    db.create_user("owner", "Owner", "admin-password-1", UserRole::Admin)
        .await
        .expect("user");
    let library = db
        .create_library(
            "Films",
            LibraryKind::Movies,
            library_dir.path().to_str().expect("utf-8 path"),
        )
        .await
        .expect("library");
    let film = movie(library.id, "Film");
    db.upsert_media_item(&film).await.expect("film");
    let file = file_of(&film, &film_path);
    db.upsert_media_file(&file).await.expect("file");
    let video = track(file.id, 0, TrackKind::Video, "h264");
    let srt = track(file.id, 1, TrackKind::Subtitle, "subrip");
    let ass = track(file.id, 2, TrackKind::Subtitle, "ass");
    let mut external = track(file.id, 10_000, TrackKind::Subtitle, "srt");
    external.external_path = Some(external_path.to_string_lossy().into_owned());
    let mut external_ass = track(file.id, 10_001, TrackKind::Subtitle, "ass");
    external_ass.external_path = Some(external_ass_path.to_string_lossy().into_owned());
    db.replace_media_tracks(
        file.id,
        &[
            video.clone(),
            srt.clone(),
            ass.clone(),
            external.clone(),
            external_ass.clone(),
        ],
    )
    .await
    .expect("tracks");

    // A second film in the same library, to ask for a track through the wrong film.
    let other_film = movie(library.id, "Other");
    db.upsert_media_item(&other_film).await.expect("other film");

    let state = AppState::for_tests(db);
    let data_dir = state.data_dir.clone();
    let app = build_router(state);
    let (status, body) = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "username": "owner", "password": "admin-password-1" }).to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body: Value = serde_json::from_slice(&body).expect("login json");
    let token = body["token"].as_str().expect("token").to_owned();
    Fixture {
        app,
        token,
        data_dir,
        _library: library_dir,
        film_path,
        film,
        video,
        srt,
        ass,
        external,
        external_ass,
        other_film,
    }
}

#[tokio::test]
async fn an_ass_file_next_to_the_film_is_served_whole_and_as_text_cues() {
    if !has_ffmpeg() {
        eprintln!("skipped: ffmpeg is not installed");
        return;
    }
    let fx = fixture().await;
    let uri = format!(
        "/api/v1/media/{}/subtitles/{}.ass",
        fx.film.id, fx.external_ass.id
    );
    let res = fx
        .app
        .clone()
        .oneshot(fx.get(&uri).body(Body::empty()).expect("req"))
        .await
        .expect("response");
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()[header::CONTENT_TYPE],
        "text/x-ssa; charset=utf-8"
    );
    let etag = res.headers()[header::ETAG]
        .to_str()
        .expect("etag")
        .to_owned();
    let script = res.into_body().collect().await.expect("body").to_bytes();
    // UTF-16 on disk, UTF-8 for the player, styling untouched.
    assert_eq!(String::from_utf8_lossy(&script), EXTERNAL_ASS);
    // Read as it is: nothing kept in the extraction cache.
    assert!(!fx.data_dir.join("cache/subtitles").exists());

    let (status, body) = send(
        &fx.app,
        fx.get(&uri)
            .header(header::IF_NONE_MATCH, etag)
            .body(Body::empty())
            .expect("req"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());

    // The plain text cues, for players that cannot draw the styled script.
    let (status, body) = send(
        &fx.app,
        fx.get(&format!(
            "/api/v1/subtitles/{}?start_ms=0&end_ms=60000",
            fx.external_ass.id
        ))
        .body(Body::empty())
        .expect("req"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cues: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(
        cues["cues"],
        json!([{ "startMs": 1000, "endMs": 2000, "text": "Été, <i>là-haut</i>" }])
    );
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Vec<u8>) {
    let res = app.clone().oneshot(request).await.expect("response");
    let status = res.status();
    let bytes = res.into_body().collect().await.expect("body").to_bytes();
    (status, bytes.to_vec())
}

impl Fixture {
    fn get(&self, uri: &str) -> axum::http::request::Builder {
        Request::builder()
            .method(Method::GET)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
    }

    async fn json(&self, uri: &str) -> (StatusCode, Value) {
        let (status, body) = send(&self.app, self.get(uri).body(Body::empty()).expect("req")).await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }
}

#[tokio::test]
async fn web_player_reads_an_embedded_srt_track_by_window() {
    if !has_ffmpeg() {
        eprintln!("skipped: ffmpeg is not installed");
        return;
    }
    let fx = fixture().await;
    let uri = format!("/api/v1/subtitles/{}?start_ms=0&end_ms=3000", fx.srt.id);

    let (status, body) = fx.json(&uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["cues"],
        json!([
            { "startMs": 500, "endMs": 1500, "text": "First line" },
            { "startMs": 2000, "endMs": 2800, "text": "Second line" },
        ])
    );
    // Same window again: served from the window cache, same answer.
    let (status, again) = fx.json(&uri).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again, body);

    // A window that only holds the second line.
    let (status, later) = fx
        .json(&format!(
            "/api/v1/subtitles/{}?start_ms=1800&end_ms=3000",
            fx.srt.id
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(later["cues"].as_array().map(Vec::len), Some(1), "{later}");
    assert_eq!(later["cues"][0]["text"], "Second line");
}

#[tokio::test]
async fn subtitle_cues_refuse_bad_windows_and_non_subtitle_tracks() {
    if !has_ffmpeg() {
        eprintln!("skipped: ffmpeg is not installed");
        return;
    }
    let fx = fixture().await;

    let (status, _) = fx
        .json(&format!(
            "/api/v1/subtitles/{}?start_ms=5000&end_ms=4000",
            fx.srt.id
        ))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = fx
        .json(&format!("/api/v1/subtitles/{}?start_ms=0", fx.video.id))
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a video track is not a subtitle"
    );

    let (status, _) = fx
        .json(&format!("/api/v1/subtitles/{}?start_ms=0", Uuid::new_v4()))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The film left the disk: no crash, a clear error.
    std::fs::remove_file(&fx.film_path).expect("remove film");
    let (status, _) = fx
        .json(&format!("/api/v1/subtitles/{}?start_ms=0", fx.srt.id))
        .await;
    assert_ne!(status, StatusCode::OK);
}

#[tokio::test]
async fn ass_script_is_extracted_once_and_revalidated_by_etag() {
    if !has_ffmpeg() {
        eprintln!("skipped: ffmpeg is not installed");
        return;
    }
    let fx = fixture().await;
    let uri = format!("/api/v1/media/{}/subtitles/{}.ass", fx.film.id, fx.ass.id);

    let res = fx
        .app
        .clone()
        .oneshot(fx.get(&uri).body(Body::empty()).expect("req"))
        .await
        .expect("response");
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()[header::CONTENT_TYPE],
        "text/x-ssa; charset=utf-8"
    );
    let etag = res.headers()[header::ETAG]
        .to_str()
        .expect("etag")
        .to_owned();
    let script = res.into_body().collect().await.expect("body").to_bytes();
    let script = String::from_utf8_lossy(&script);
    assert!(script.contains("[Events]"), "{script}");
    assert!(script.contains("Styled {\\i1}line{\\i0}"), "{script}");

    // Kept on disk for the next time the track is picked.
    let kept: Vec<_> = std::fs::read_dir(fx.data_dir.join("cache/subtitles"))
        .expect("subtitle cache folder")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(format!("\"{}\"", kept[0]), etag);

    // Served again from the kept extraction…
    let bytes_before = script.into_owned();
    let (status, again) = send(&fx.app, fx.get(&uri).body(Body::empty()).expect("req")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(String::from_utf8_lossy(&again), bytes_before);

    // …and a browser that already has it gets a 304 without a body.
    let (status, body) = send(
        &fx.app,
        fx.get(&uri)
            .header(header::IF_NONE_MATCH, format!("W/{etag}, \"other\""))
            .body(Body::empty())
            .expect("req"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
}

#[tokio::test]
async fn whole_track_files_refuse_the_wrong_kind_of_track() {
    if !has_ffmpeg() {
        eprintln!("skipped: ffmpeg is not installed");
        return;
    }
    let fx = fixture().await;
    let film = fx.film.id;

    let cases = [
        // An SRT track is neither ASS nor PGS.
        (
            format!("/api/v1/media/{film}/subtitles/{}.ass", fx.srt.id),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            format!("/api/v1/media/{film}/subtitles/{}.sup", fx.srt.id),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            format!(
                "/api/v1/media/{film}/subtitles/{}/pgs?start_ms=0",
                fx.ass.id
            ),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        // Only .ass and .sup are served.
        (
            format!("/api/v1/media/{film}/subtitles/{}.srt", fx.srt.id),
            StatusCode::NOT_FOUND,
        ),
        (
            format!("/api/v1/media/{film}/subtitles/not-a-uuid.ass"),
            StatusCode::BAD_REQUEST,
        ),
        // An SRT file next to the film is not an ASS script, nor inside the film.
        (
            format!("/api/v1/media/{film}/subtitles/{}.ass", fx.external.id),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            format!("/api/v1/media/{film}/subtitles/{}.sup", fx.external.id),
            StatusCode::BAD_REQUEST,
        ),
        (
            format!(
                "/api/v1/media/{film}/subtitles/{}/pgs?start_ms=0",
                fx.external_ass.id
            ),
            StatusCode::BAD_REQUEST,
        ),
        // A track asked through another film.
        (
            format!(
                "/api/v1/media/{}/subtitles/{}.ass",
                fx.other_film.id, fx.ass.id
            ),
            StatusCode::NOT_FOUND,
        ),
        (
            format!("/api/v1/media/{film}/subtitles/{}.ass", fx.video.id),
            StatusCode::NOT_FOUND,
        ),
        (
            format!(
                "/api/v1/media/{film}/subtitles/{}/pgs?start_ms=9&end_ms=3",
                fx.ass.id
            ),
            StatusCode::BAD_REQUEST,
        ),
    ];
    for (uri, expected) in cases {
        let (status, body) = send(&fx.app, fx.get(&uri).body(Body::empty()).expect("req")).await;
        assert_eq!(
            status,
            expected,
            "{uri}: {}",
            String::from_utf8_lossy(&body)
        );
    }

    // The film left the disk: the whole-track route says so.
    std::fs::remove_file(&fx.film_path).expect("remove film");
    let (status, _) = send(
        &fx.app,
        fx.get(&format!("/api/v1/media/{film}/subtitles/{}.ass", fx.ass.id))
            .body(Body::empty())
            .expect("req"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
