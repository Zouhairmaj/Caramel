//! TS recordings through the HTTP API (CAR-104): a scanned `.ts` file gets an `hlsUrl`, and
//! its playlists, `init.mp4` and segments are an fMP4 that `ffprobe` (test-only) reads with
//! the recording's video and sound.

use std::fs;
use std::path::Path;
use std::process::Command;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

async fn send(app: &axum::Router, method: Method, uri: &str, token: &str) -> (StatusCode, Vec<u8>) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    (
        status,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

/// Runs FFmpeg; `false` when it cannot do what is asked.
fn ffmpeg(args: &[&str]) -> bool {
    let made = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .expect("ffmpeg must be installed for tests");
    if !made.status.success() {
        eprintln!("skipping: {}", String::from_utf8_lossy(&made.stderr));
    }
    made.status.success()
}

const PICTURE: &str = "testsrc2=size=320x240:rate=25:duration=6";
const SOUND: &str = "sine=frequency=440:sample_rate=48000:duration=6";

/// A library holding one 6 s TV recording (H.264 with B-frames and AAC in MPEG-TS), scanned,
/// with its admin token; `None` when `ffmpeg` cannot make the file.
async fn recording_library() -> Option<(TempDir, TempDir, axum::Router, String)> {
    let lib = TempDir::new().unwrap();
    let movie = lib.path().join("Night.News.2026.ts");
    #[rustfmt::skip]
    let made = ffmpeg(&[
        "-f", "lavfi", "-i", PICTURE, "-f", "lavfi", "-i", SOUND,
        "-c:v", "libx264", "-preset", "ultrafast", "-bf", "2", "-g", "25",
        "-c:a", "aac", "-f", "mpegts", movie.to_str().unwrap(),
    ]);
    if !made {
        return None;
    }
    Some(scanned(lib).await)
}

/// Sets Caramel up on the films of `lib` and scans them.
async fn scanned(lib: TempDir) -> (TempDir, TempDir, axum::Router, String) {
    let db = Database::connect_in_memory().await.unwrap();
    let data_dir = TempDir::new().unwrap();
    let app = build_router(AppState::for_tests_with_data_dir(
        db,
        data_dir.path().to_path_buf(),
    ));
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/onboarding")
                // First-run setup is only accepted from a known home-network address.
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    40000,
                ))))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": "admin",
                        "password": "super-secret-password",
                        "libraryName": "Films",
                        "libraryType": "movie",
                        "libraryPath": lib.path().to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let onboard: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let token = onboard["token"].as_str().unwrap().to_owned();
    let library_id = onboard["library"]["id"].as_str().unwrap().to_owned();
    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/api/v1/libraries/{library_id}/scan"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    (lib, data_dir, app, token)
}

#[tokio::test]
async fn a_tv_recording_plays_in_the_web_player_through_hls() {
    let Some((lib, _data_dir, app, token)) = recording_library().await else {
        return;
    };
    let (_, body) = send(&app, Method::GET, "/api/v1/media", &token).await;
    let items: Value = serde_json::from_slice(&body).unwrap();
    let item = &items.as_array().unwrap()[0];
    let id = item["id"].as_str().unwrap();
    assert_eq!(item["specs"]["container"], json!("TS"));
    let hls_url = format!("/api/v1/hls/{id}/master.m3u8");
    assert_eq!(item["hlsUrl"], json!(hls_url));

    let (status, master) = send(&app, Method::GET, &hls_url, &token).await;
    assert_eq!(status, StatusCode::OK);
    let master = String::from_utf8(master).unwrap();
    assert!(master.contains("CODECS=\"avc1."), "{master}");

    let (status, media) = send(
        &app,
        Method::GET,
        &format!("/api/v1/hls/{id}/media.m3u8"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let media = String::from_utf8(media).unwrap();
    let segments = media.lines().filter(|l| l.starts_with("seg_")).count();
    assert!(segments >= 1, "{media}");

    let (status, mut joined) = send(
        &app,
        Method::GET,
        &format!("/api/v1/hls/{id}/init.mp4"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for n in 0..segments {
        let (status, seg) = send(
            &app,
            Method::GET,
            &format!("/api/v1/hls/{id}/seg_{n}.m4s"),
            &token,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "seg_{n}");
        joined.extend_from_slice(&seg);
    }
    let path = lib.path().join("joined.mp4");
    fs::write(&path, &joined).unwrap();
    let probe = Command::new("ffprobe")
        .args(["-v", "error", "-count_frames", "-show_entries"])
        .args(["stream=codec_name,width,nb_read_frames", "-of", "csv=p=0"])
        .arg(&path)
        .output()
        .unwrap();
    let probed = String::from_utf8_lossy(&probe.stdout);
    let lines: Vec<&str> = probed.lines().collect();
    assert_eq!(lines.first().copied(), Some("h264,320,150"), "{probed}");
    assert!(
        lines.get(1).is_some_and(|l| l.starts_with("aac,")),
        "{probed}"
    );
}

/// `POST /Items/{id}/PlaybackInfo` of an app that only decodes H.264.
async fn h264_app_source(app: &axum::Router, token: &str, id: &str, asked: Value) -> Value {
    let mut body = json!({ "DeviceProfile": {
        "DirectPlayProfiles": [
            { "Type": "Video", "Container": "ts,mkv,mp4", "VideoCodec": "h264" }
        ],
        "TranscodingProfiles": [
            { "Type": "Video", "Protocol": "hls", "VideoCodec": "h264", "AudioCodec": "aac,ac3" }
        ],
    }});
    if !asked.is_null() {
        body["AudioStreamIndex"] = asked;
    }
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/Items/{id}/PlaybackInfo"))
                .header(
                    header::AUTHORIZATION,
                    format!(r#"MediaBrowser Token="{token}""#),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let info: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    info["MediaSources"][0].clone()
}

#[tokio::test]
async fn a_jellyfin_app_is_told_the_sound_that_plays() {
    // An MPEG-2 channel, converted for this app, with `sounds` in the order given; then what
    // the app asks, what it is told, and the codec of the playlist.
    type Asked<'a> = (Value, i64, &'a str);
    let cases: [([&str; 2], &[Asked<'_>]); 2] = [
        (
            ["latm", "ac3"],
            &[
                (Value::Null, 1, "mp4a.40.2"),
                (json!(1), 1, "mp4a.40.2"),
                (json!(2), 2, "ac-3"),
            ],
        ),
        // Nothing to copy: converted to AAC, the one this app knows, not Opus.
        (
            ["mp2", "mp3"],
            &[(Value::Null, 1, "mp4a.40.2"), (json!(2), 2, "mp4a.40.2")],
        ),
    ];
    for (sounds, expected) in cases {
        let lib = TempDir::new().unwrap();
        let source = lib.path().join("source.mkv");
        let movie = lib.path().join("Night.News.2026.ts");
        let codec = |sound: &str| match sound {
            "latm" => "aac",
            "mp3" => "libmp3lame",
            "ac3" => "ac3",
            _ => "mp2",
        };
        let (first, second) = (codec(sounds[0]), codec(sounds[1]));
        // LATM only comes out right from AAC that is already encoded, hence the two steps.
        #[rustfmt::skip]
        let made = ffmpeg(&[
            "-f", "lavfi", "-i", PICTURE, "-f", "lavfi", "-i", SOUND,
            "-map", "0:v", "-map", "1:a", "-map", "1:a", "-c:v", "mpeg2video", "-g", "12",
            "-c:a:0", first, "-c:a:1", second, "-ac", "2", source.to_str().unwrap(),
        ]) && ffmpeg(&[
            "-i", source.to_str().unwrap(), "-map", "0", "-c", "copy",
            "-mpegts_flags", if sounds[0] == "latm" { "+latm" } else { "+resend_headers" },
            movie.to_str().unwrap(),
        ]);
        if !made {
            return;
        }
        fs::remove_file(&source).unwrap();
        let (_lib, _data_dir, app, token) = scanned(lib).await;
        let (_, body) = send(&app, Method::GET, "/api/v1/media", &token).await;
        let items: Value = serde_json::from_slice(&body).unwrap();
        let id = items[0]["id"].as_str().unwrap().replace('-', "");

        for (asked, told, played) in expected {
            let source = h264_app_source(&app, &token, &id, asked.clone()).await;
            let case = format!("{sounds:?}, asked {asked}: {source}");
            assert_eq!(source["DefaultAudioStreamIndex"], json!(told), "{case}");
            let url = source["TranscodingUrl"].as_str().expect(&case);
            assert!(url.contains(&format!("&audio_track={told}")), "{case}");
            let (status, master) = send(&app, Method::GET, url, &token).await;
            assert_eq!(status, StatusCode::OK, "{case}");
            let master = String::from_utf8(master).unwrap();
            assert!(master.contains(played), "{case}\n{master}");
        }
    }
}

/// A `.sup` file: a white picture of 8x2 pixels at 100, 200, shown from 1 s to 3 s.
fn sup() -> Vec<u8> {
    let mut out = Vec::new();
    let mut segment = |at_ms: u32, kind: u8, body: &[u8]| {
        out.extend(b"PG");
        out.extend((at_ms * 90).to_be_bytes());
        out.extend([0; 4]);
        out.push(kind);
        out.extend(u16::try_from(body.len()).unwrap().to_be_bytes());
        out.extend(body);
    };
    // 720x576; a new epoch holding object 0, then a composition without any.
    let composition = |number: u8, state: u8, objects: u8| {
        [
            0x02, 0xD0, 0x02, 0x40, 0x10, 0, number, state, 0, 0, objects,
        ]
    };
    let place = [0, 0, 0, 0, 0, 100, 0, 200];
    let window = [1, 0, 0, 100, 0, 200, 0, 8, 0, 2];
    segment(
        1_000,
        0x16,
        &[&composition(0, 0x80, 1)[..], &place].concat(),
    );
    segment(1_000, 0x17, &window);
    segment(1_000, 0x14, &[0, 0, 1, 235, 128, 128, 255]);
    let line = [0, 0x88, 1, 0, 0];
    let object = [&[0, 0, 0, 0xC0, 0, 0, 14, 0, 8, 0, 2][..], &line, &line].concat();
    segment(1_000, 0x15, &object);
    segment(1_000, 0x80, &[]);
    segment(3_000, 0x16, &composition(1, 0, 0));
    segment(3_000, 0x17, &window);
    segment(3_000, 0x80, &[]);
    out
}

#[tokio::test]
async fn the_subtitles_inside_a_recording_are_offered_and_served() {
    let lib = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let source = data.path().join("source.sup");
    fs::write(&source, sup()).unwrap();
    let movie = lib.path().join("Night.News.2026.m2ts");
    #[rustfmt::skip]
    let made = ffmpeg(&[
        "-copyts", "-f", "lavfi", "-i", PICTURE,
        "-fix_sub_duration", "-i", source.to_str().unwrap(),
        "-map", "0:v", "-map", "1:s", "-map", "1:s",
        "-c:v", "libx264", "-preset", "ultrafast", "-bf", "0", "-g", "25",
        "-c:s:0", "dvbsub", "-c:s:1", "copy",
        "-metadata:s:s:0", "language=fra",
        // FFmpeg numbers no DVB track by itself in a Blu-ray stream.
        "-streamid", "1:4864", movie.to_str().unwrap(),
    ]);
    assert!(made, "FFmpeg must write DVB and PGS subtitles");
    let (_lib, _data_dir, app, token) = scanned(lib).await;
    let (_, body) = send(&app, Method::GET, "/api/v1/media", &token).await;
    let items: Value = serde_json::from_slice(&body).unwrap();
    let id = items[0]["id"].as_str().unwrap();
    let (_, body) = send(&app, Method::GET, &format!("/api/v1/media/{id}"), &token).await;
    let item: Value = serde_json::from_slice(&body).unwrap();
    let tracks = item["subtitleTracks"].as_array().unwrap();
    let formats: Vec<_> = tracks.iter().map(|t| &t["format"]).collect();
    assert_eq!(formats, ["DVB_SUBTITLE", "PGS"], "{item}");
    assert_eq!(tracks[0]["languageCode"], "fra");

    for track in tracks {
        let track = track["id"].as_str().unwrap();
        let uri = format!("/api/v1/media/{id}/subtitles/{track}/pgs?start_ms=0");
        let (status, body) = send(&app, Method::GET, &uri, &token).await;
        assert_eq!(status, StatusCode::OK);
        let cues: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(cues.as_array().unwrap().len(), 1, "{cues}");
        let cue = &cues[0];
        let near = |field: &str, ms: u64| cue[field].as_u64().unwrap().abs_diff(ms) <= 45;
        assert!(near("startMs", 1_000) && near("endMs", 3_000), "{cue}");
        assert_eq!((&cue["x"], &cue["y"]), (&json!(100), &json!(200)));
        assert_eq!(cue["canvasWidth"], 720);

        // A picture is not text.
        let uri = format!("/api/v1/subtitles/{track}?start_ms=0");
        let (status, _) = send(&app, Method::GET, &uri, &token).await;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
}

#[path = "../../caramel-probe/tests/support/bluray_disc.rs"]
mod disc;
#[path = "../../caramel-probe/tests/support/udf_image.rs"]
mod image;

/// A film cut over three stream files (`CAR-380`): one title, whose HLS stream and Direct Play
/// bytes hold the three parts end to end.
#[tokio::test]
async fn a_blu_ray_film_cut_over_several_files_plays_whole() {
    let lib = TempDir::new().unwrap();
    let bdmv = disc::split_film(&lib.path().join("Cut Film (2020)"));
    cut_film_plays_whole(lib, &bdmv).await;
}

/// The same disc as an image (`CAR-106`), in small extents.
#[tokio::test]
async fn a_blu_ray_film_in_a_disc_image_plays_whole() {
    let staged = TempDir::new().unwrap();
    let bdmv = disc::split_film(staged.path());
    let layout = image::Layout {
        extent_blocks: 7,
        ..image::BLU_RAY
    };
    let lib = TempDir::new().unwrap();
    let iso = lib.path().join("Cut Film (2020).iso");
    fs::write(iso, image::udf(staged.path(), layout)).unwrap();
    cut_film_plays_whole(lib, &bdmv).await;
}

/// `lib` holds the disc of `disc::split_film`, whose files are also in `bdmv`.
async fn cut_film_plays_whole(lib: TempDir, bdmv: &Path) {
    let (lib, _data_dir, app, token) = scanned(lib).await;
    let (_, body) = send(&app, Method::GET, "/api/v1/media", &token).await;
    let items: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(items.as_array().unwrap().len(), 1);
    let item = &items[0];
    assert_eq!(item["title"], json!("Cut Film"));
    let id = item["id"].as_str().unwrap();

    // HLS: every picture and the whole sound.
    let base = format!("/api/v1/hls/{id}");
    let (status, media) = send(&app, Method::GET, &format!("{base}/media.m3u8"), &token).await;
    assert_eq!(status, StatusCode::OK);
    let pieces = String::from_utf8(media).unwrap().matches("#EXTINF").count();
    let (_, mut stream) = send(&app, Method::GET, &format!("{base}/init.mp4"), &token).await;
    for n in 0..pieces {
        let (status, piece) = send(&app, Method::GET, &format!("{base}/seg_{n}.m4s"), &token).await;
        assert_eq!(status, StatusCode::OK, "piece {n}");
        stream.extend(piece);
    }
    let out = lib.path().join("served.mp4");
    fs::write(&out, stream).unwrap();
    let read = |stream: &str, entries: &str| {
        let output = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", stream, "-count_frames"])
            .args(["-show_entries", entries, "-of", "csv=p=0"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(output.stderr.is_empty(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(read("v:0", "stream=nb_read_frames").trim(), "288");
    let mut times: Vec<f64> = read("v:0", "packet=pts_time")
        .split_whitespace()
        .map(|t| t.trim_matches(',').parse().unwrap())
        .collect();
    times.sort_by(f64::total_cmp);
    for pair in times.windows(2) {
        assert!((pair[1] - pair[0] - 1.0 / 24.0).abs() < 0.001, "{pair:?}");
    }
    let sound: f64 = read("a:0", "packet=duration_time")
        .split_whitespace()
        .map(|t| t.trim_matches(',').parse::<f64>().unwrap())
        .sum();
    assert!((sound - 12.0).abs() < 0.2, "{sound}");

    // Direct Play: the size of the three files, and any range of them.
    let sizes: usize = disc::SPLIT_CLIPS
        .iter()
        .map(|c| fs::metadata(bdmv.join(format!("STREAM/{}.m2ts", c.0))).unwrap())
        .map(|m| usize::try_from(m.len()).unwrap())
        .sum();
    let stream_url = item["streamUrl"].as_str().unwrap();
    let (status, whole) = send(&app, Method::GET, stream_url, &token).await;
    assert_eq!((status, whole.len()), (StatusCode::OK, sizes));
    let middle = sizes / 2;
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(stream_url)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::RANGE, format!("bytes={middle}-{}", middle + 99))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "video/mp2t");
    let part = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(part[..], whole[middle..middle + 100]);
}
