//! End-to-end HTTP tests for MKV embedded fonts, Blu-ray PGS (`.sup` & RGBA PNG cues),
//! and raw `.ass` subtitle serving (`/api/v1/media/{id}/fonts` & `/subtitles/...`).

use std::fs;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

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
const ID_VIDEO: u32 = 0xE0;
const ID_PIXEL_WIDTH: u32 = 0xB0;
const ID_PIXEL_HEIGHT: u32 = 0xBA;
const ID_ATTACHMENTS: u32 = 0x1941_A469;
const ID_ATTACHED_FILE: u32 = 0x61A7;
const ID_FILE_NAME: u32 = 0x466E;
const ID_FILE_MIME_TYPE: u32 = 0x4660;
const ID_FILE_DATA: u32 = 0x465C;
const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_CLUSTER_TIMESTAMP: u32 = 0xE7;
const ID_SIMPLE_BLOCK: u32 = 0xA3;
const ID_BLOCK_GROUP: u32 = 0xA0;
const ID_BLOCK: u32 = 0xA1;
const ID_BLOCK_DURATION: u32 = 0x9B;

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

fn make_block_payload(track_number: u8, rel_ts: i16, payload: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.push(track_number | 0x80);
    buf.extend_from_slice(&rel_ts.to_be_bytes());
    buf.push(0x00);
    buf.extend_from_slice(payload);
    buf
}

fn build_minimal_ttf(family: &str, subfamily: &str) -> Vec<u8> {
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&1u16.to_be_bytes());

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&1u16.to_be_bytes());

    let fam_utf16: Vec<u8> = family
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let sub_utf16: Vec<u8> = subfamily
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let mut name = Vec::new();
    let count: u16 = 2;
    let string_offset: u16 = 6 + count * 12;
    name.extend_from_slice(&0u16.to_be_bytes());
    name.extend_from_slice(&count.to_be_bytes());
    name.extend_from_slice(&string_offset.to_be_bytes());
    name.extend_from_slice(&3u16.to_be_bytes());
    name.extend_from_slice(&1u16.to_be_bytes());
    name.extend_from_slice(&0x0409u16.to_be_bytes());
    name.extend_from_slice(&1u16.to_be_bytes());
    name.extend_from_slice(&(fam_utf16.len() as u16).to_be_bytes());
    name.extend_from_slice(&0u16.to_be_bytes());
    name.extend_from_slice(&3u16.to_be_bytes());
    name.extend_from_slice(&1u16.to_be_bytes());
    name.extend_from_slice(&0x0409u16.to_be_bytes());
    name.extend_from_slice(&2u16.to_be_bytes());
    name.extend_from_slice(&(sub_utf16.len() as u16).to_be_bytes());
    name.extend_from_slice(&(fam_utf16.len() as u16).to_be_bytes());
    name.extend_from_slice(&fam_utf16);
    name.extend_from_slice(&sub_utf16);

    let tables: [([u8; 4], Vec<u8>); 4] = [
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"maxp", maxp),
        (*b"name", name),
    ];

    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&64u16.to_be_bytes());
    out.extend_from_slice(&2u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());

    let mut offset = 12usize + tables.len() * 16;
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    out
}

fn push_pgs_raw_seg(buf: &mut Vec<u8>, seg_type: u8, payload: &[u8]) {
    buf.push(seg_type);
    buf.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    buf.extend_from_slice(payload);
}

/// Raw MKV PGS display set: PCS (1920x1080, 1 object at 100,800) + PDS + ODS (2x2 white RLE) + END.
fn build_pgs_show_block() -> Vec<u8> {
    let mut out = Vec::new();

    // PCS (0x16): width(2), height(2), fps(1), comp_num(2), state(1=0x80), pal_update(1), pal_id(1), num_obj(1)
    // + object: id(2), win(1), cropped(1), x(2), y(2)
    let mut pcs = Vec::new();
    pcs.extend_from_slice(&1920u16.to_be_bytes());
    pcs.extend_from_slice(&1080u16.to_be_bytes());
    pcs.push(0x10);
    pcs.extend_from_slice(&0u16.to_be_bytes());
    pcs.push(0x80); // EpochStart
    pcs.push(0x00);
    pcs.push(0x00); // palette_id = 0
    pcs.push(1); // 1 object
    pcs.extend_from_slice(&0u16.to_be_bytes()); // object_id = 0
    pcs.push(0); // window_id = 0
    pcs.push(0); // not cropped
    pcs.extend_from_slice(&100u16.to_be_bytes()); // x = 100
    pcs.extend_from_slice(&800u16.to_be_bytes()); // y = 800
    push_pgs_raw_seg(&mut out, 0x16, &pcs);

    // PDS (0x14): id(1), version(1), entries[id, Y, Cr, Cb, Alpha]
    let pds = [0, 0, 1, 235, 128, 128, 255];
    push_pgs_raw_seg(&mut out, 0x14, &pds);

    // ODS (0x15): id(2), version(1), flag(0xC0=Complete), data_len(3), width(2), height(2), RLE
    // RLE for 2x2 filled with color 1: [1, 1, 0, 0, 1, 1, 0, 0]
    let rle = [1u8, 1, 0, 0, 1, 1, 0, 0];
    let data_len = (4 + rle.len()) as u32;
    let mut ods = Vec::new();
    ods.extend_from_slice(&0u16.to_be_bytes()); // id = 0
    ods.push(0); // version
    ods.push(0xC0); // Complete
    ods.push(((data_len >> 16) & 0xFF) as u8);
    ods.push(((data_len >> 8) & 0xFF) as u8);
    ods.push((data_len & 0xFF) as u8);
    ods.extend_from_slice(&2u16.to_be_bytes()); // width = 2
    ods.extend_from_slice(&2u16.to_be_bytes()); // height = 2
    ods.extend_from_slice(&rle);
    push_pgs_raw_seg(&mut out, 0x15, &ods);

    // END (0x80)
    push_pgs_raw_seg(&mut out, 0x80, &[]);
    out
}

fn build_pgs_clear_block() -> Vec<u8> {
    let mut out = Vec::new();
    let mut pcs = Vec::new();
    pcs.extend_from_slice(&1920u16.to_be_bytes());
    pcs.extend_from_slice(&1080u16.to_be_bytes());
    pcs.push(0x10);
    pcs.extend_from_slice(&1u16.to_be_bytes());
    pcs.push(0x00); // Normal
    pcs.push(0x00);
    pcs.push(0x00);
    pcs.push(0); // 0 objects (clear)
    push_pgs_raw_seg(&mut out, 0x16, &pcs);
    push_pgs_raw_seg(&mut out, 0x80, &[]);
    out
}

fn build_mkv_with_pgs_ass_and_font(ttf_bytes: &[u8]) -> Vec<u8> {
    let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));

    let mut info_payload = Vec::new();
    info_payload.extend_from_slice(&elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));
    info_payload.extend_from_slice(&elem(ID_DURATION, &10_000.0f64.to_be_bytes()));
    let info = elem(ID_INFO, &info_payload);

    let mut video_el = Vec::new();
    video_el.extend_from_slice(&elem_uint(ID_PIXEL_WIDTH, 1920));
    video_el.extend_from_slice(&elem_uint(ID_PIXEL_HEIGHT, 1080));
    let mut vtrack = Vec::new();
    vtrack.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 1));
    vtrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 1));
    vtrack.extend_from_slice(&elem(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
    vtrack.extend_from_slice(&elem(ID_VIDEO, &video_el));

    let mut pgs_track = Vec::new();
    pgs_track.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 2));
    pgs_track.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 17));
    pgs_track.extend_from_slice(&elem(ID_CODEC_ID, b"S_HDMV/PGS"));
    pgs_track.extend_from_slice(&elem(ID_LANGUAGE, b"fre"));

    let ass_header =
        "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nStyle: Default,Caramel Sans,48\n";
    let mut ass_track = Vec::new();
    ass_track.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 3));
    ass_track.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 17));
    ass_track.extend_from_slice(&elem(ID_CODEC_ID, b"S_TEXT/ASS"));
    ass_track.extend_from_slice(&elem(ID_CODEC_PRIVATE, ass_header.as_bytes()));
    ass_track.extend_from_slice(&elem(ID_LANGUAGE, b"eng"));

    let mut tracks_payload = Vec::new();
    tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &vtrack));
    tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &pgs_track));
    tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &ass_track));
    let tracks = elem(ID_TRACKS, &tracks_payload);

    let mut attached = Vec::new();
    attached.extend_from_slice(&elem(ID_FILE_NAME, b"CaramelSans-Bold.ttf"));
    attached.extend_from_slice(&elem(ID_FILE_MIME_TYPE, b"font/ttf"));
    attached.extend_from_slice(&elem(ID_FILE_DATA, ttf_bytes));
    let attachments = elem(ID_ATTACHMENTS, &elem(ID_ATTACHED_FILE, &attached));

    let mut ass_bg = Vec::new();
    ass_bg.extend_from_slice(&elem(
        ID_BLOCK,
        &make_block_payload(3, 2000, b"0,0,Default,,0,0,0,,Hello ASS"),
    ));
    ass_bg.extend_from_slice(&elem_uint(ID_BLOCK_DURATION, 1500));

    let mut cluster_payload = Vec::new();
    cluster_payload.extend_from_slice(&elem_uint(ID_CLUSTER_TIMESTAMP, 0));
    cluster_payload.extend_from_slice(&elem(
        ID_SIMPLE_BLOCK,
        &make_block_payload(2, 1500, &build_pgs_show_block()),
    ));
    cluster_payload.extend_from_slice(&elem(ID_BLOCK_GROUP, &ass_bg));
    cluster_payload.extend_from_slice(&elem(
        ID_SIMPLE_BLOCK,
        &make_block_payload(2, 4000, &build_pgs_clear_block()),
    ));
    let cluster = elem(ID_CLUSTER, &cluster_payload);

    let seg = elem(
        ID_SEGMENT,
        &[&info[..], &tracks[..], &attachments[..], &cluster[..]].concat(),
    );
    [&ebml[..], &seg[..]].concat()
}

async fn send_req(
    app: &axum::Router,
    method: Method,
    uri: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    // First-run setup is only accepted from a known home-network address.
    let mut builder =
        Request::builder()
            .method(method)
            .uri(uri)
            .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                40000,
            ))));
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    let req = if let Some(b) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, headers, bytes)
}

#[tokio::test]
async fn serves_embedded_fonts_pgs_and_ass_over_http() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("caramel.db");
    let media_dir = tmp.path().join("movies");
    let art_dir = tmp.path().join("artwork");
    fs::create_dir_all(&media_dir).unwrap();
    fs::create_dir_all(&art_dir).unwrap();

    let ttf_bytes = build_minimal_ttf("Caramel Sans", "Bold");
    let mkv_path = media_dir.join("Blade Runner (1982).mkv");
    fs::write(&mkv_path, build_mkv_with_pgs_ass_and_font(&ttf_bytes)).unwrap();

    let db_url = format!("sqlite://{}?mode=rwc", db_path.display());
    let db = Database::connect(&db_url).await.unwrap();
    let state = AppState::new(db, [0x42u8; 32], art_dir, None);
    let app = build_router(state);

    // 1. Onboard admin & get session cookie
    let (status, headers, _) = send_req(
        &app,
        Method::POST,
        "/api/v1/onboarding",
        None,
        Some(json!({ "username": "admin", "password": "secret-password-123" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let cookie = headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // 2. Create library & scan
    let (status, _, body) = send_req(
        &app,
        Method::POST,
        "/api/v1/libraries",
        Some(&cookie),
        Some(json!({
            "name": "Films",
            "kind": "movies",
            "root_path": media_dir.to_string_lossy(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let lib_id = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (status, _, _) = send_req(
        &app,
        Method::POST,
        &format!("/api/v1/libraries/{lib_id}/scan"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 3. Fetch media item & its subtitle track IDs
    let (status, _, body) = send_req(&app, Method::GET, "/api/v1/media", Some(&cookie), None).await;
    assert_eq!(status, StatusCode::OK);
    let list: Value = serde_json::from_slice(&body).unwrap();
    let media_id = list
        .as_array()
        .and_then(|arr| arr.first())
        .or_else(|| list["items"].as_array().and_then(|arr| arr.first()))
        .expect("scanned media item")["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (status, _, body) = send_req(
        &app,
        Method::GET,
        &format!("/api/v1/media/{media_id}"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail: Value = serde_json::from_slice(&body).unwrap();
    let tracks = detail["tracks"].as_array().unwrap();
    let pgs_track_id = tracks
        .iter()
        .find(|t| t["kind"] == "subtitle" && t["codec"] == "pgs")
        .or_else(|| {
            tracks
                .iter()
                .find(|t| t["kind"] == "subtitle" && t["language"] == "fre")
        })
        .expect("PGS track scanned")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let ass_track_id = tracks
        .iter()
        .find(|t| t["kind"] == "subtitle" && t["language"] == "eng")
        .expect("ASS track scanned")["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 4. GET /api/v1/media/{id}/fonts
    let (status, _, body) = send_req(
        &app,
        Method::GET,
        &format!("/api/v1/media/{media_id}/fonts"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let fonts: Value = serde_json::from_slice(&body).unwrap();
    let fonts_arr = fonts.as_array().unwrap();
    assert_eq!(fonts_arr.len(), 1);
    assert_eq!(fonts_arr[0]["index"], 0);
    assert_eq!(fonts_arr[0]["filename"], "CaramelSans-Bold.ttf");
    assert_eq!(fonts_arr[0]["mimeType"], "font/ttf");
    assert_eq!(fonts_arr[0]["family"], "Caramel Sans");
    assert_eq!(fonts_arr[0]["subfamily"], "Bold");
    assert_eq!(
        fonts_arr[0]["url"],
        format!("/api/v1/media/{media_id}/fonts/0")
    );

    // 5. GET /api/v1/media/{id}/fonts/0
    let (status, headers, body) = send_req(
        &app,
        Method::GET,
        &format!("/api/v1/media/{media_id}/fonts/0"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get(header::CONTENT_TYPE).unwrap(), "font/ttf");
    assert_eq!(
        headers.get(header::CACHE_CONTROL).unwrap(),
        "private, max-age=86400"
    );
    assert_eq!(body, ttf_bytes);

    // 6. GET /api/v1/media/{id}/subtitles/{pgs_track_id}.sup
    let (status, headers, body) = send_req(
        &app,
        Method::GET,
        &format!("/api/v1/media/{media_id}/subtitles/{pgs_track_id}.sup"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "application/octet-stream"
    );
    assert!(body.starts_with(b"PG"));

    // 7. GET /api/v1/media/{id}/subtitles/{pgs_track_id}/pgs
    let (status, _, body) = send_req(
        &app,
        Method::GET,
        &format!("/api/v1/media/{media_id}/subtitles/{pgs_track_id}/pgs"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cues: Value = serde_json::from_slice(&body).unwrap();
    let cues_arr = cues.as_array().unwrap();
    assert_eq!(cues_arr.len(), 1);
    assert_eq!(cues_arr[0]["startMs"], 1500);
    assert_eq!(cues_arr[0]["endMs"], 4000);
    assert_eq!(cues_arr[0]["canvasWidth"], 1920);
    assert_eq!(cues_arr[0]["canvasHeight"], 1080);
    assert_eq!(cues_arr[0]["x"], 100);
    assert_eq!(cues_arr[0]["y"], 800);
    assert_eq!(cues_arr[0]["width"], 2);
    assert_eq!(cues_arr[0]["height"], 2);
    let png_b64 = cues_arr[0]["pngBase64"].as_str().unwrap();
    let png_bytes = BASE64_STANDARD.decode(png_b64).unwrap();
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    // 8. GET /api/v1/media/{id}/subtitles/{ass_track_id}.ass
    let (status, headers, body) = send_req(
        &app,
        Method::GET,
        &format!("/api/v1/media/{media_id}/subtitles/{ass_track_id}.ass"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "text/x-ssa; charset=utf-8"
    );
    let ass_text = String::from_utf8(body).unwrap();
    assert!(ass_text.contains("[Script Info]"));
    assert!(ass_text.contains("Dialogue: 0,0:00:02.00,0:00:03.50,Default,,0,0,0,,Hello ASS"));

    // 9. Both whole tracks were kept on disk: the film is not read through again.
    let kept_dir = tmp.path().join("artwork").join("cache").join("subtitles");
    let kept: Vec<_> = fs::read_dir(&kept_dir)
        .expect("extractions are kept")
        .flatten()
        .map(|entry| entry.path())
        .collect();
    assert_eq!(kept.len(), 2, "kept: {kept:?}");
    let kept_ass = kept
        .iter()
        .find(|path| path.extension().is_some_and(|ext| ext == "ass"))
        .expect("the script");
    assert_eq!(fs::read_to_string(kept_ass).unwrap(), ass_text);
    // Proof that the next answer comes from the kept file, not from the film.
    fs::write(kept_ass, "kept on disk").unwrap();
    let ass_uri = format!("/api/v1/media/{media_id}/subtitles/{ass_track_id}.ass");
    let (status, _, body) = send_req(&app, Method::GET, &ass_uri, Some(&cookie), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"kept on disk");

    // 10. A player that already has the track is told so without any file being read.
    let etag = headers.get(header::ETAG).expect("an ETag").clone();
    let request = Request::builder()
        .uri(&ass_uri)
        .header(header::COOKIE, &cookie)
        .header(header::IF_NONE_MATCH, etag)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);

    // 11. A replaced film file (other size) never gets the old extraction.
    let mut replaced = fs::read(&mkv_path).unwrap();
    replaced.extend_from_slice(&[0xEC, 0x80]); // an empty EBML Void element
    fs::write(&mkv_path, replaced).unwrap();
    let (status, new_headers, body) =
        send_req(&app, Method::GET, &ass_uri, Some(&cookie), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(new_headers.get(header::ETAG), headers.get(header::ETAG));
    assert_eq!(String::from_utf8(body).unwrap(), ass_text);
}
