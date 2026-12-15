//! End-to-end integration tests for `caramel-server` covering:
//! onboarding, Argon2id + HMAC-SHA256 auth, library scanning + native MKV probing,
//! FTS5 search, media detail + Director-first credits, watch progress + home feed,
//! HTTP Range Direct Play streaming, and embedded SPA static serving.

use std::fs;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{CreditRole, PersonCredit};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

// -----------------------------------------------------------------------------
// Minimal synthetic Matroska (EBML) fixture builder (zero external deps)
// -----------------------------------------------------------------------------

const ID_EBML: u32 = 0x1A45_DFA3;
const ID_DOC_TYPE: u32 = 0x4282;
const ID_SEGMENT: u32 = 0x1853_8067;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const ID_DURATION: u32 = 0x4489;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_CODEC_ID: u32 = 0x86;
const ID_CODEC_PRIVATE: u32 = 0x63A2;
const ID_LANGUAGE: u32 = 0x22_B59C;
const ID_NAME: u32 = 0x536E;
const ID_FLAG_DEFAULT: u32 = 0x88;
const ID_VIDEO: u32 = 0xE0;
const ID_PIXEL_WIDTH: u32 = 0xB0;
const ID_PIXEL_HEIGHT: u32 = 0xBA;
const ID_COLOUR: u32 = 0x55B0;
const ID_TRANSFER_CHARACTERISTICS: u32 = 0x55BA;
const ID_PRIMARIES: u32 = 0x55BB;
const ID_AUDIO: u32 = 0xE1;
const ID_CHANNELS: u32 = 0x9F;
const ID_CLUSTER: u32 = 0x1F43_B675;

fn encode_id(id: u32) -> Vec<u8> {
    if id <= 0xFF {
        vec![id as u8]
    } else if id <= 0xFFFF {
        (id as u16).to_be_bytes().to_vec()
    } else if id <= 0xFF_FFFF {
        vec![
            ((id >> 16) & 0xFF) as u8,
            ((id >> 8) & 0xFF) as u8,
            (id & 0xFF) as u8,
        ]
    } else {
        id.to_be_bytes().to_vec()
    }
}

fn encode_vint_size(size: u64) -> Vec<u8> {
    if size < 0x7F {
        vec![(size as u8) | 0x80]
    } else if size < 0x3FFF {
        ((size as u16) | 0x4000).to_be_bytes().to_vec()
    } else {
        ((size as u32) | 0x1000_0000).to_be_bytes().to_vec()
    }
}

fn elem(id: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = encode_id(id);
    out.extend_from_slice(&encode_vint_size(payload.len() as u64));
    out.extend_from_slice(payload);
    out
}

fn elem_uint(id: u32, val: u64) -> Vec<u8> {
    let bytes = val.to_be_bytes();
    let first_nz = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    elem(id, &bytes[first_nz..])
}

fn build_synthetic_mkv(duration_ms: f64, width: u64, height: u64) -> Vec<u8> {
    let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));

    let mut info_payload = Vec::new();
    info_payload.extend_from_slice(&elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));
    info_payload.extend_from_slice(&elem(ID_DURATION, &duration_ms.to_be_bytes()));
    let info = elem(ID_INFO, &info_payload);

    let mut colour = Vec::new();
    colour.extend_from_slice(&elem_uint(ID_TRANSFER_CHARACTERISTICS, 16));
    colour.extend_from_slice(&elem_uint(ID_PRIMARIES, 9));

    let mut video_payload = Vec::new();
    video_payload.extend_from_slice(&elem_uint(ID_PIXEL_WIDTH, width));
    video_payload.extend_from_slice(&elem_uint(ID_PIXEL_HEIGHT, height));
    video_payload.extend_from_slice(&elem(ID_COLOUR, &colour));

    let mut vtrack = Vec::new();
    vtrack.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 1));
    vtrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 1));
    vtrack.extend_from_slice(&elem(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
    // Minimal 23-byte valid HEVC hvcC configuration (Main 10, level 5.0, 4-byte NAL length)
    let mut hvcc = [0u8; 23];
    hvcc[0] = 1;
    hvcc[1] = 2; // Main 10 profile_idc
    hvcc[12] = 150; // Level 5.0
    hvcc[21] = 0xFF; // lengthSizeMinusOne = 3 (4-byte NAL length)
    vtrack.extend_from_slice(&elem(ID_CODEC_PRIVATE, &hvcc));
    vtrack.extend_from_slice(&elem_uint(ID_FLAG_DEFAULT, 1));
    vtrack.extend_from_slice(&elem(ID_VIDEO, &video_payload));

    let mut atrack = Vec::new();
    atrack.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 2));
    atrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 2));
    atrack.extend_from_slice(&elem(ID_CODEC_ID, b"A_EAC3"));
    atrack.extend_from_slice(&elem(ID_LANGUAGE, b"eng"));
    atrack.extend_from_slice(&elem(ID_NAME, b"English EAC3 5.1"));
    atrack.extend_from_slice(&elem_uint(ID_FLAG_DEFAULT, 1));
    atrack.extend_from_slice(&elem(ID_AUDIO, &elem_uint(ID_CHANNELS, 6)));

    let mut tracks_payload = Vec::new();
    tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &vtrack));
    tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &atrack));
    let tracks = elem(ID_TRACKS, &tracks_payload);

    // Add a small cluster payload so the file is > 256 bytes for Range requests.
    let cluster = elem(ID_CLUSTER, &[0xAB; 256]);

    let mut segment_payload = Vec::new();
    segment_payload.extend_from_slice(&info);
    segment_payload.extend_from_slice(&tracks);
    segment_payload.extend_from_slice(&cluster);

    let mut mkv = ebml;
    mkv.extend_from_slice(&elem(ID_SEGMENT, &segment_payload));
    mkv
}

async fn read_json(body: Body) -> Value {
    let bytes = body.collect().await.expect("collect body").to_bytes();
    serde_json::from_slice(&bytes).expect("valid JSON body")
}

#[tokio::test]
async fn full_server_e2e_flow() {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let state = AppState::for_tests(db.clone());
    let app = build_router(state);

    // Prepare a temp media library containing a synthetic 4K HDR10 MKV movie.
    let tmp_lib = TempDir::new().expect("create temp library dir");
    let mkv_bytes = build_synthetic_mkv(9_960_000.0, 3840, 2160);
    let movie_path = tmp_lib
        .path()
        .join("Dune.Part.Two.2024.2160p.WEB-DL.HEVC.mkv");
    fs::write(&movie_path, &mkv_bytes).expect("write synthetic MKV");

    // 1. GET /api/v1/status -> onboarding_required: true, zero_telemetry: true
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let status_json = read_json(res.into_body()).await;
    assert_eq!(status_json["onboarding_required"], json!(true));
    assert_eq!(status_json["onboardingCompleted"], json!(false));
    assert_eq!(status_json["zero_telemetry"], json!(true));
    assert_eq!(status_json["telemetryEnabled"], json!(false));
    assert_eq!(status_json["direct_play"], json!(true));

    // 2. POST /api/v1/onboarding -> creates admin + initial library, returns token + sets cookie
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
                        "username": "owner",
                        "password": "super-secret-password",
                        "libraryName": "Cinema 4K",
                        "libraryType": "movie",
                        "libraryPath": tmp_lib.path().to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let set_cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .expect("Set-Cookie header present")
        .to_str()
        .unwrap()
        .to_owned();
    assert!(set_cookie.contains("caramel_session="));
    assert!(set_cookie.contains("HttpOnly"));

    let onboard_json = read_json(res.into_body()).await;
    let token = onboard_json["token"]
        .as_str()
        .expect("bearer token")
        .to_owned();
    let library_id = onboard_json["library"]["id"]
        .as_str()
        .expect("library id")
        .to_owned();
    assert_eq!(onboard_json["onboarding_required"], json!(false));
    assert_eq!(onboard_json["user"]["username"], json!("owner"));

    // Second onboarding attempt must be rejected with 409 Conflict.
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
                        "username": "attacker",
                        "password": "password123"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);

    // 3. POST /api/v1/libraries/{id}/scan -> scans folder via caramel-scanner + caramel-probe
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{library_id}/scan"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let scan_json = read_json(res.into_body()).await;
    assert_eq!(scan_json["scanned_files"], json!(1));
    assert_eq!(scan_json["added"], json!(1));
    assert_eq!(scan_json["itemCount"], json!(1));

    // 4. GET /api/v1/search?q=Dune -> finds scanned movie via FTS5
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/search?q=Dune")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let search_json = read_json(res.into_body()).await;
    let items = search_json.as_array().expect("search array");
    assert_eq!(items.len(), 1);
    let media_id_str = items[0]["id"].as_str().expect("media id").to_owned();
    let media_id = Uuid::parse_str(&media_id_str).unwrap();
    assert_eq!(items[0]["title"], json!("Dune Part Two"));
    assert_eq!(items[0]["year"], json!(2024));

    // Attach credits (Actor inserted with display_order 0, Director with display_order 10)
    // to verify Director-first ordering in /api/v1/media/{id}.
    db.replace_media_credits(
        media_id,
        &[
            PersonCredit {
                id: Uuid::new_v4(),
                media_item_id: media_id,
                person_name: "Timothee Chalamet".to_owned(),
                role: CreditRole::Actor,
                character_name: Some("Paul Atreides".to_owned()),
                profile_path: Some("/BE2sdjpgsa2rNTFa66f7upkaOP.jpg".to_owned()),
                display_order: 0,
            },
            PersonCredit {
                id: Uuid::new_v4(),
                media_item_id: media_id,
                person_name: "Denis Villeneuve".to_owned(),
                role: CreditRole::Director,
                character_name: None,
                profile_path: None,
                display_order: 10,
            },
        ],
    )
    .await
    .expect("seed credits");

    // 5. GET /api/v1/media/{id} -> returns movie with probed video/audio tracks & Director first
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/media/{media_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let detail_json = read_json(res.into_body()).await;
    assert_eq!(detail_json["specs"]["resolution"], json!("4K"));
    assert_eq!(detail_json["specs"]["hdr"], json!("HDR10"));
    assert_eq!(detail_json["specs"]["videoCodec"], json!("HEVC"));
    assert_eq!(detail_json["tracks"].as_array().unwrap().len(), 2);
    assert_eq!(
        detail_json["credits"][0]["person_name"],
        json!("Denis Villeneuve")
    );
    assert_eq!(detail_json["cast"][0]["role"], json!("Director"));
    // Credits with a TMDB profile path expose a cached photo URL; others don't.
    assert!(detail_json["cast"][0].get("photoUrl").is_none());
    assert_eq!(
        detail_json["cast"][1]["photoUrl"],
        json!("/api/v1/artwork/person_BE2sdjpgsa2rNTFa66f7upkaOP_jpg.jpg")
    );
    // Without a TMDB key the photo can't be fetched: 404, so the UI falls back to initials.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/artwork/person_BE2sdjpgsa2rNTFa66f7upkaOP_jpg.jpg")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // 6. PUT /api/v1/media/{id}/progress -> saves watch progress and appears in /api/v1/home
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/v1/media/{media_id}/progress"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "progressSeconds": 1800,
                        "durationSeconds": 9960
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let prog_json = read_json(res.into_body()).await;
    assert_eq!(prog_json["position_seconds"], json!(1800));
    assert_eq!(prog_json["completed"], json!(false));

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/home")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let home_json = read_json(res.into_body()).await;
    let cw = home_json["continue_watching"]
        .as_array()
        .expect("continue_watching array");
    assert_eq!(cw.len(), 1);
    assert_eq!(cw[0]["id"], json!(media_id_str));
    assert_eq!(cw[0]["watch_progress"]["position_seconds"], json!(1800));
    assert_eq!(cw[0]["watched"], json!(false));

    // 6b. Marking the movie as watched shows up as `watched: true` in the media list.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/v1/media/{media_id}/progress"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "progressSeconds": 9960, "completed": true }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let list_json = read_json(res.into_body()).await;
    let listed = list_json
        .as_array()
        .expect("media array")
        .iter()
        .find(|m| m["id"] == json!(media_id_str))
        .expect("movie listed");
    assert_eq!(listed["watched"], json!(true));

    // 7. GET /api/v1/stream/{id} with Range: bytes=0-63 -> 206 Partial Content with exact bytes
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{media_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::RANGE, "bytes=0-63")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers().get(header::ACCEPT_RANGES).unwrap(), "bytes");
    assert_eq!(
        res.headers().get(header::CONTENT_RANGE).unwrap(),
        &format!("bytes 0-63/{}", mkv_bytes.len())
    );
    let range_body = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(range_body.as_ref(), &mkv_bytes[0..64]);

    // HEAD /api/stream/{id} alias -> 200 OK with empty body and Content-Length
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::HEAD)
                .uri(format!("/api/stream/{media_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_LENGTH).unwrap(),
        &mkv_bytes.len().to_string()
    );
    let head_body = res.into_body().collect().await.unwrap().to_bytes();
    assert!(head_body.is_empty());

    // 8. GET / and GET /movies -> serves embedded SPA index.html (200 OK, text/html)
    for spa_path in ["/", "/movies", "/settings"] {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(spa_path)
                    .header(header::ACCEPT, "text/html,application/xhtml+xml,*/*;q=0.8")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "path {spa_path}");
        let ct = res
            .headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(ct.starts_with("text/html"), "path {spa_path} ct={ct}");
        let html = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec())
            .unwrap();
        assert!(html.contains("<!doctype html>") || html.contains("<!DOCTYPE html>"));
    }

    // Unknown /api/* path must return 404 JSON, never SPA HTML.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/nonexistent")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let err_json = read_json(res.into_body()).await;
    assert_eq!(err_json["code"], json!("not_found"));

    // 9. Auth endpoints: /auth/me (cookie), /account/password, /auth/login, /auth/logout
    let cookie_pair = set_cookie.split(';').next().unwrap().to_owned();
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let me_json = read_json(res.into_body()).await;
    assert_eq!(me_json["user"]["username"], json!("owner"));

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/account/password")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "currentPassword": "super-secret-password",
                        "nextPassword": "new-secure-password"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": "owner",
                        "password": "new-secure-password"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let login_json = read_json(res.into_body()).await;
    assert!(login_json["token"].as_str().is_some_and(|t| !t.is_empty()));

    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/logout")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
}

/// Minimal valid 1x1 RGBA PNG (70 bytes, pure static constant).
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, // PNG signature
    0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, // IHDR length + type
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, // 1x1
    0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, // 8-bit RGBA + CRC
    0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, // IDAT length + type
    0x78, 0x9C, 0x63, 0x38, 0xD9, 0xED, 0xFD, 0x1F, 0x00, 0x06, 0x5F, 0x02,
    0x9F, // zlib 1x1 RGBA
    0x3E, 0x92, 0xEA, 0xF8, // IDAT CRC
    0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, // IEND
    0xAE, 0x42, 0x60, 0x82, // IEND CRC
];

#[tokio::test]
async fn metadata_enrichment_artwork_collections_and_hls_e2e() {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let data_dir = TempDir::new().expect("temp data_dir");
    let db_handle = db.clone();
    let state = AppState::for_tests_with_data_dir(db, data_dir.path().to_path_buf());
    let app = build_router(state);

    let tmp_lib = TempDir::new().expect("create temp library dir");
    let mkv_bytes = build_synthetic_mkv(9_960_000.0, 3840, 2160);
    let movie_path = tmp_lib
        .path()
        .join("Dune.Part.Two.2024.2160p.WEB-DL.HEVC.mkv");
    fs::write(&movie_path, &mkv_bytes).expect("write synthetic MKV");

    // Local Kodi/Jellyfin .nfo + local poster.png sidecar next to the MKV.
    let nfo_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<movie>
  <title>Dune: Part Two</title>
  <tagline>Long live the fighters.</tagline>
  <plot>Follow the mythic journey of Paul Atreides as he unites with Chani and the Fremen.</plot>
  <year>2024</year>
  <rating>8.4</rating>
  <genre>Sci-Fi</genre>
  <genre>Adventure</genre>
  <uniqueid type="tmdb" default="true">693134</uniqueid>
  <uniqueid type="imdb">tt15239678</uniqueid>
  <set>
    <name>Dune Collection</name>
    <overview>Denis Villeneuve's epic adaptation of Frank Herbert's Dune.</overview>
  </set>
  <actor>
    <name>Timothee Chalamet</name>
    <role>Paul Atreides</role>
    <order>0</order>
  </actor>
  <director>Denis Villeneuve</director>
</movie>
"#;
    fs::write(
        tmp_lib
            .path()
            .join("Dune.Part.Two.2024.2160p.WEB-DL.HEVC.nfo"),
        nfo_xml,
    )
    .expect("write local .nfo");
    fs::write(tmp_lib.path().join("poster.png"), TINY_PNG).expect("write local poster.png");

    // Onboard admin + library.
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
                        "username": "owner",
                        "password": "super-secret-password",
                        "libraryName": "Cinema 4K",
                        "libraryType": "movie",
                        "libraryPath": tmp_lib.path().to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let onboard_json = read_json(res.into_body()).await;
    let token = onboard_json["token"].as_str().unwrap().to_owned();
    let library_id = onboard_json["library"]["id"].as_str().unwrap().to_owned();

    // Verify GET/PUT /api/v1/settings/metadata persists TMDB key cleanly without leaking it.
    // Account for host env vars (CARAMEL_TMDB_API_KEY / TMDB_API_KEY) so the test stays isolated.
    // Release builds also carry the Caramel key built in at compile time (CARAMEL_TMDB_DEFAULT_KEY).
    let env_has_tmdb = ["CARAMEL_TMDB_API_KEY", "TMDB_API_KEY"]
        .iter()
        .any(|var| std::env::var(var).is_ok_and(|val| !val.trim().is_empty()))
        || option_env!("CARAMEL_TMDB_DEFAULT_KEY").is_some_and(|key| !key.trim().is_empty());
    let key_file = data_dir.path().join(".tmdb_api_key");
    assert!(!key_file.exists());

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/settings/metadata")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let meta_settings = read_json(res.into_body()).await;
    assert_eq!(meta_settings["tmdbConfigured"], json!(env_has_tmdb));

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/metadata")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "tmdbApiKey": "test-secret-tmdb-key-123" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let saved_body =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(!saved_body.contains("test-secret-tmdb-key-123"));
    let saved_json: Value = serde_json::from_str(&saved_body).unwrap();
    assert_eq!(saved_json["tmdbConfigured"], json!(true));
    assert_eq!(saved_json["tmdbKeySource"], json!("own"));
    assert!(key_file.is_file());

    // Clear the test TMDB key before scanning so the scan runs offline from local .nfo + poster.png.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/metadata")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "tmdbApiKey": "" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cleared_json = read_json(res.into_body()).await;
    assert_eq!(cleared_json["tmdbConfigured"], json!(env_has_tmdb));
    assert!(!key_file.exists());

    // Scan library -> automatically enriches from local .nfo + poster.png.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{library_id}/scan"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Inspect media list & detail.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let media_list = read_json(res.into_body()).await;
    let items = media_list.as_array().unwrap();
    assert_eq!(items.len(), 1);

    let item = &items[0];
    let media_id = item["id"].as_str().unwrap();
    assert_eq!(item["title"], json!("Dune: Part Two"));
    assert_eq!(item["tagline"], json!("Long live the fighters."));
    assert_eq!(
        item["hlsUrl"],
        json!(format!("/api/v1/hls/{media_id}/master.m3u8"))
    );

    let poster_url = item["posterUrl"]
        .as_str()
        .expect("posterUrl should be populated from local poster.png");
    assert!(poster_url.starts_with("/api/v1/artwork/"));
    assert!(poster_url.ends_with("_poster.jpg"));

    // Genres from the .nfo, under the names shared by movies and series.
    assert_eq!(item["genres"], json!(["Science Fiction", "Adventure"]));

    // Director-first credits populated from .nfo.
    assert_eq!(item["cast"][0]["name"], json!("Denis Villeneuve"));
    assert_eq!(item["cast"][0]["role"], json!("Director"));
    assert_eq!(item["cast"][1]["name"], json!("Timothee Chalamet"));
    assert_eq!(item["cast"][1]["role"], json!("Actor"));

    // Cached poster served with 200 OK as a JPEG.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(poster_url)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/jpeg"
    );
    assert_eq!(
        res.headers().get(header::CACHE_CONTROL).unwrap(),
        "public, max-age=31536000, immutable"
    );
    let poster_bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(poster_bytes[..3], [0xFF, 0xD8, 0xFF]);

    // Path traversal / non-artwork filename must be rejected.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/artwork/..%2F.session_secret")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Collections populated from .nfo <set>. With a single film the collection
    // stays hidden from /collections and /home.
    let collections = get_json(&app, "/api/v1/collections", &token).await;
    assert_eq!(collections, json!([]));
    let home_json = get_json(&app, "/api/v1/home", &token).await;
    assert_eq!(home_json["collections"], json!([]));

    // A second film in the same saga makes it appear, with no rescan needed.
    let now = chrono::Utc::now();
    let part_one = caramel_core::MediaItem {
        id: Uuid::new_v4(),
        library_id: Uuid::parse_str(&library_id).unwrap(),
        parent_id: None,
        kind: caramel_core::MediaKind::Movie,
        title: "Dune".to_owned(),
        sort_title: "dune".to_owned(),
        original_title: None,
        year: Some(2021),
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: None,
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
    db_handle
        .upsert_media_item(&part_one)
        .await
        .expect("insert second film");
    let saga = db_handle
        .upsert_collection("Dune Collection", None, None)
        .await
        .expect("find existing collection");
    db_handle
        .add_item_to_collection(saga.id, part_one.id, 0)
        .await
        .expect("link second film");

    let collections_json = get_json(&app, "/api/v1/collections", &token).await;
    let collections = collections_json.as_array().unwrap();
    assert_eq!(collections.len(), 1);
    assert_eq!(collections[0]["title"], json!("Dune Collection"));
    let item_ids = collections[0]["itemIds"].as_array().unwrap();
    assert_eq!(item_ids.len(), 2);
    assert!(item_ids.contains(&json!(media_id)));
    assert!(item_ids.contains(&json!(part_one.id.to_string())));
    assert!(
        collections[0]["updatedAt"].is_string(),
        "collections expose updatedAt for the Recently Updated sort"
    );

    let home_json = get_json(&app, "/api/v1/home", &token).await;
    assert_eq!(
        home_json["collections"][0]["title"],
        json!("Dune Collection")
    );

    // Home hero carousel: a film the user already finished never gets a slide.
    let hero_film = |title: &str| caramel_core::MediaItem {
        id: Uuid::new_v4(),
        title: title.to_owned(),
        sort_title: title.to_lowercase(),
        backdrop_path: Some(format!("/art/{title}.jpg")),
        ..part_one.clone()
    };
    let seen = hero_film("Seen");
    let unseen = hero_film("Unseen");
    for film in [&seen, &unseen] {
        db_handle
            .upsert_media_item(film)
            .await
            .expect("insert hero film");
    }
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/v1/media/{}/progress", seen.id))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "progressSeconds": 7000, "durationSeconds": 7200, "completed": true })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let featured_json = get_json(&app, "/api/v1/home/featured", &token).await;
    let featured_ids: Vec<String> = featured_json
        .as_array()
        .expect("featured array")
        .iter()
        .map(|slide| slide["id"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert!(featured_ids.contains(&unseen.id.to_string()));
    assert!(
        !featured_ids.contains(&seen.id.to_string()),
        "a film already watched must not be in the hero"
    );

    // Home « Discover »: whole library, best rated first, without titles already watched.
    let top = caramel_core::MediaItem {
        rating: Some(9.1),
        ..hero_film("Zz Top Rated")
    };
    db_handle
        .upsert_media_item(&top)
        .await
        .expect("insert top rated film");
    let seen_top = caramel_core::MediaItem {
        id: seen.id,
        rating: Some(9.9),
        ..seen.clone()
    };
    db_handle
        .upsert_media_item(&seen_top)
        .await
        .expect("rate the watched film");
    let discover_json = get_json(&app, "/api/v1/home/discover", &token).await;
    let discover_ids: Vec<String> = discover_json
        .as_array()
        .expect("discover array")
        .iter()
        .map(|item| item["id"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(
        discover_ids.first(),
        Some(&top.id.to_string()),
        "best rated unwatched title comes first"
    );
    assert!(
        !discover_ids.contains(&seen.id.to_string()),
        "a film already watched must not be in Discover"
    );

    // Pure-Rust MKV -> fMP4/HLS master & media playlists + init.mp4 return 200 OK.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/hls/{media_id}/master.m3u8"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/vnd.apple.mpegurl"
    );
    let master_m3u8 =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(master_m3u8.starts_with("#EXTM3U"));
    // Opened with the item id, the variant names the file chosen now (CAR-31): the rest of
    // the playback stays on that file even if a rescan changes the preferred version.
    let variant = master_m3u8
        .lines()
        .find(|l| l.contains("media.m3u8") && !l.starts_with('#'))
        .expect("variant line")
        .to_owned();
    let file_part = variant
        .strip_prefix("../")
        .and_then(|rest| rest.strip_suffix("/media.m3u8"))
        .expect("variant points to ../<file id>/media.m3u8");
    let file_id = Uuid::parse_str(file_part).expect("file id");
    assert_ne!(
        file_id.to_string(),
        media_id,
        "the variant names the file, not the item"
    );
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/hls/{file_id}/media.m3u8"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/hls/{media_id}/media.m3u8"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let media_m3u8 =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(media_m3u8.starts_with("#EXTM3U"));
    assert!(media_m3u8.contains("init.mp4"));

    let res = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/hls/{media_id}/init.mp4"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_TYPE).unwrap(),
        "video/mp4"
    );
}

/// `GET` an authenticated JSON endpoint and assert a 200 OK.
async fn get_json(app: &axum::Router, uri: &str, token: &str) -> Value {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "GET {uri}");
    read_json(res.into_body()).await
}

async fn get_status_and_text(
    app: &axum::Router,
    uri: &str,
    token: Option<&str>,
) -> (StatusCode, String) {
    let mut request = Request::builder().uri(uri);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let res = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn system_logs_are_served_to_admins_only() {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let admin = db
        .create_user(
            "admin",
            "Admin",
            "admin-password",
            caramel_core::UserRole::Admin,
        )
        .await
        .expect("admin");
    let member = db
        .create_user(
            "kid",
            "Kid",
            "member-password",
            caramel_core::UserRole::Member,
        )
        .await
        .expect("member");

    let dir = TempDir::new().expect("log dir");
    let log_path = dir.path().join("caramel.log");
    fs::write(&log_path, "line 1\nline 2\nline 3\n").expect("write log");

    let state = AppState::for_tests(db.clone()).with_log_file(Some(log_path));
    let admin_token =
        caramel_server::auth::sign_session_token(&admin, 0, &state.secret).expect("admin token");
    let member_token =
        caramel_server::auth::sign_session_token(&member, 0, &state.secret).expect("member token");
    let app = build_router(state);

    let (status, _) = get_status_and_text(&app, "/api/v1/system/logs", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) =
        get_status_and_text(&app, "/api/v1/system/logs", Some(&member_token)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(!body.contains("line 1"));

    let (status, body) = get_status_and_text(&app, "/api/v1/system/logs", Some(&admin_token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "line 1\nline 2\nline 3\n");
    let (status, body) =
        get_status_and_text(&app, "/api/v1/system/logs?lines=2", Some(&admin_token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "line 2\nline 3\n");

    // A server started without a log file says so instead of failing.
    let state = AppState::for_tests(db);
    let admin_token =
        caramel_server::auth::sign_session_token(&admin, 0, &state.secret).expect("admin token");
    let app = build_router(state);
    let (status, body) = get_status_and_text(&app, "/api/v1/system/logs", Some(&admin_token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("not_found"));
}

/// A series has no file of its own: its page must describe its episodes' files, not defaults.
#[tokio::test]
async fn series_page_describes_its_episode_files() {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let app = build_router(AppState::for_tests(db));

    let tmp_lib = TempDir::new().expect("create temp library dir");
    let season = tmp_lib.path().join("House of the Dragon").join("Season 3");
    fs::create_dir_all(&season).expect("season dir");
    let ep1 = build_synthetic_mkv(3_600_000.0, 3840, 2160);
    let ep2 = build_synthetic_mkv(3_600_000.0, 1920, 1080);
    // Episode 1 also has a 1080p version listed first: the series must describe the 4K file.
    let ep1_hd = build_synthetic_mkv(3_600_000.0, 1920, 1080);
    let total_bytes = (ep1.len() + ep1_hd.len() + ep2.len()) as f64;
    fs::write(season.join("House.of.the.Dragon.S03E01.1080p.mkv"), &ep1_hd).expect("ep1 hd");
    fs::write(season.join("House.of.the.Dragon.S03E01.2160p.mkv"), &ep1).expect("ep1");
    fs::write(season.join("House.of.the.Dragon.S03E02.1080p.mkv"), &ep2).expect("ep2");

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
                        "username": "owner",
                        "password": "super-secret-password",
                        "libraryName": "TV Shows",
                        "libraryType": "shows",
                        "libraryPath": tmp_lib.path().to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let onboard = read_json(res.into_body()).await;
    let token = onboard["token"].as_str().expect("token").to_owned();
    let library_id = onboard["library"]["id"]
        .as_str()
        .expect("library")
        .to_owned();

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{library_id}/scan"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // The web search lists films and series only: typing "season" must not list every
    // season of every series (CAR-348).
    let seasons = get_json(&app, "/api/v1/search?q=season", &token).await;
    assert_eq!(seasons, json!([]), "seasons found by the web search");

    let found = get_json(&app, "/api/v1/search?q=Dragon", &token).await;
    let series = found
        .as_array()
        .expect("search array")
        .iter()
        .find(|i| i["kind"] == json!("series"))
        .expect("series in search")
        .clone();
    // The list/search card gets the same rollup as the page.
    assert_eq!(series["specs"]["resolution"], json!("4K"));
    assert_eq!(series["seasonCount"], json!(1));
    assert_eq!(series["episodeCount"], json!(2));

    let id = series["id"].as_str().expect("series id");
    let detail = get_json(&app, &format!("/api/v1/media/{id}"), &token).await;
    assert_eq!(detail["specs"]["resolution"], json!("4K"));
    assert_eq!(detail["specs"]["width"], json!(3840));
    assert_eq!(detail["specs"]["resolutionRange"], json!("1080p–4K"));
    assert_eq!(detail["specs"]["hdr"], json!("HDR10"));
    assert_eq!(detail["specs"]["bitrateMbps"], json!(0.0));
    let gb = (total_bytes / 1_073_741_824.0 * 100.0).round() / 100.0;
    assert_eq!(detail["specs"]["fileSizeGb"], json!(gb));
    assert_eq!(detail["seasonCount"], json!(1));
    assert_eq!(detail["episodeCount"], json!(2));
    assert_eq!(detail["audioTracks"][0]["channels"], json!("5.1"));
    let episodes = detail["episodes"].as_array().expect("episodes");
    assert_eq!(episodes[0]["seasonNumber"], json!(3));
    assert_eq!(episodes[0]["resolution"], json!("4K"));
    assert_eq!(episodes[1]["resolution"], json!("1080p"));
}

/// CAR-190: a library scan started from the web page must finish (files and metadata) even when
/// the page goes away before the answer comes back. The scan used to run inside the request, so
/// a reload dropped it halfway and the remaining titles kept no poster and no real title.
#[tokio::test]
async fn library_scan_finishes_when_the_client_goes_away() {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    let data_dir = TempDir::new().expect("temp data_dir");
    let db_handle = db.clone();
    let state = AppState::for_tests_with_data_dir(db, data_dir.path().to_path_buf());
    let app = build_router(state);

    let tmp_lib = TempDir::new().expect("create temp library dir");
    let stem = "Lady.Snowblood.1973.REMASTERED.1080p.BluRay.x264";
    fs::write(
        tmp_lib.path().join(format!("{stem}.mkv")),
        build_synthetic_mkv(5_820_000.0, 1920, 1080),
    )
    .expect("write synthetic MKV");
    fs::write(
        tmp_lib.path().join(format!("{stem}.nfo")),
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<movie>
  <title>Lady Snowblood</title>
  <plot>A woman trained from birth seeks revenge.</plot>
  <year>1973</year>
</movie>
"#,
    )
    .expect("write local .nfo");

    // Onboarding creates the library without scanning it.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/onboarding")
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    40000,
                ))))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": "owner",
                        "password": "super-secret-password",
                        "libraryName": "Torrent NAS",
                        "libraryType": "movie",
                        "libraryPath": tmp_lib.path().to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let onboard_json = read_json(res.into_body()).await;
    let token = onboard_json["token"].as_str().unwrap().to_owned();
    let library_id: Uuid = onboard_json["library"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // Hold the library's scan lock so the scan is still waiting when the client leaves.
    let lock = caramel_scanner::library_scan_lock(library_id);
    let guard = lock.lock().await;
    let request = app.clone().oneshot(
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/libraries/{library_id}/scan"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    );
    // The client goes away: the request future is dropped before it answers.
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(200), request)
            .await
            .is_err(),
        "the scan cannot answer while the lock is held"
    );
    drop(guard);

    // The scan and the metadata step still run to the end.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let items = db_handle
            .list_library_top_level_items(library_id)
            .await
            .expect("list items");
        if let Some(item) = items.first()
            && item.overview.is_some()
        {
            assert_eq!(item.title, "Lady Snowblood");
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the scan stopped when the client went away"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}
