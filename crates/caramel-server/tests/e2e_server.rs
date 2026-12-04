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
const ID_TRACK_TYPE: u32 = 0x83;
const ID_CODEC_ID: u32 = 0x86;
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
    vtrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 1));
    vtrack.extend_from_slice(&elem(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
    vtrack.extend_from_slice(&elem_uint(ID_FLAG_DEFAULT, 1));
    vtrack.extend_from_slice(&elem(ID_VIDEO, &video_payload));

    let mut atrack = Vec::new();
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
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": "zouhair",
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
    assert_eq!(onboard_json["user"]["username"], json!("zouhair"));

    // Second onboarding attempt must be rejected with 409 Conflict.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/onboarding")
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
                profile_path: None,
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

    // 7. GET /api/v1/stream/{id} with Range: bytes=0-63 -> 206 Partial Content with exact bytes
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{media_id}"))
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
    assert_eq!(me_json["user"]["username"], json!("zouhair"));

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
                        "username": "zouhair",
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
