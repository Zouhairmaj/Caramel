//! Direct Play of a Dolby Vision Profile 7 film (`CAR-36`): `/Videos/{id}/stream` sends it as
//! Profile 8.1 at the same size, and `/Items/{id}/Download` sends the file as it is on disk.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{
    HdrFormat, LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack, TrackKind, UserRole,
};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use dolby_vision::rpu::ConversionMode;
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::generate::GenerateConfig;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

fn elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    let mut size = (payload.len() as u64).to_be_bytes();
    size[0] = 0x01;
    out.extend_from_slice(&size);
    out.extend_from_slice(payload);
    out
}

fn prefixed(nalus: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for n in nalus {
        out.extend_from_slice(&(n.len() as u32).to_be_bytes());
        out.extend_from_slice(n);
    }
    out
}

/// A one-frame Profile 7 Matroska file: slice, enhancement layer, Profile 7 RPU.
fn p7_mkv() -> Vec<u8> {
    let mut rpu = DoviRpu::profile81_config(&GenerateConfig::default()).unwrap();
    rpu.convert_with_mode(ConversionMode::ToMel).unwrap();
    let rpu = rpu.write_hevc_unspec62_nalu().unwrap();
    let mut el = vec![63 << 1, 0x01];
    el.extend([0x33; 100]);
    let sample = prefixed(&[&[0x26, 0x01, 0x11, 0x22, 0x33], &el, &rpu]);

    let mut record = vec![0u8; 24];
    record[0] = 1;
    record[2] = 7 << 1;
    record[3] = (6 << 3) | 0b111;
    record[4] = 6 << 4;
    let mut hvcc = vec![0u8; 23];
    hvcc[0] = 1;
    hvcc[21] = 0xFF;

    let mut mapping = elem(&[0x41, 0xE7], b"dvcC");
    mapping.extend(elem(&[0x41, 0xED], &record));
    let mut video = elem(&[0xD7], &[1]);
    video.extend(elem(&[0x83], &[1]));
    video.extend(elem(&[0x86], b"V_MPEGH/ISO/HEVC"));
    video.extend(elem(&[0x63, 0xA2], &hvcc));
    video.extend(elem(&[0x41, 0xE4], &mapping));
    let tracks = elem(&[0x16, 0x54, 0xAE, 0x6B], &elem(&[0xAE], &video));
    let info = elem(
        &[0x15, 0x49, 0xA9, 0x66],
        &elem(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes()),
    );
    let mut block = vec![0x81, 0, 0, 0x80];
    block.extend(sample);
    let mut cluster = elem(&[0xE7], &[0]);
    cluster.extend(elem(&[0xA3], &block));

    let mut segment = info;
    segment.extend(tracks);
    segment.extend(elem(&[0x1F, 0x43, 0xB6, 0x75], &cluster));
    let mut file = elem(&[0x1A, 0x45, 0xDF, 0xA3], &elem(&[0x42, 0x82], b"matroska"));
    file.extend(elem(&[0x18, 0x53, 0x80, 0x67], &segment));
    file
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, header::HeaderMap, Vec<u8>) {
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, bytes.to_vec())
}

#[tokio::test]
async fn streams_profile_7_as_profile_8_1_and_downloads_the_original() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::connect_in_memory().await.unwrap();
    db.create_user("owner", "Owner", "admin-password-1", UserRole::Admin)
        .await
        .unwrap();
    let library = db
        .create_library("Films", LibraryKind::Movies, tmp.path().to_str().unwrap())
        .await
        .unwrap();
    let path = tmp.path().join("Hail Mary.mkv");
    let original = p7_mkv();
    std::fs::write(&path, &original).unwrap();

    let now = Utc::now();
    let movie = MediaItem {
        id: Uuid::new_v4(),
        library_id: library.id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: "Hail Mary".to_owned(),
        sort_title: "hail mary".to_owned(),
        original_title: None,
        year: Some(2026),
        season_number: None,
        episode_number: None,
        overview: None,
        tagline: None,
        runtime_seconds: Some(1),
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
        path: path.to_string_lossy().into_owned(),
        size_bytes: original.len() as i64,
        container: "mkv".to_owned(),
        duration_seconds: Some(1.0),
        bitrate_bps: None,
        modified_at: now,
        created_at: now,
    };
    db.upsert_media_file(&file).await.unwrap();
    db.replace_media_tracks(
        file.id,
        &[MediaTrack {
            id: Uuid::new_v4(),
            media_file_id: file.id,
            stream_index: 0,
            kind: TrackKind::Video,
            codec: "hevc".to_owned(),
            language: None,
            title: None,
            is_default: true,
            is_forced: false,
            width: Some(3840),
            height: Some(2160),
            hdr_format: Some(HdrFormat::DolbyVision),
            dv_profile: Some(7),
            channels: None,
            bitrate_bps: None,
            atmos: false,
            external_path: None,
        }],
    )
    .await
    .unwrap();
    let app = build_router(AppState::for_tests(db));

    let client = r#"MediaBrowser Client="Test", Device="Test", DeviceId="t1", Version="1.0""#;
    let (status, _, auth) = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/Users/AuthenticateByName")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, client)
            .body(Body::from(
                json!({"Username": "owner", "Pw": "admin-password-1"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let auth: Value = serde_json::from_slice(&auth).unwrap();
    let token = auth["AccessToken"].as_str().unwrap().to_owned();
    let item = movie.id.simple().to_string();

    let (status, headers, streamed) = send(
        &app,
        Request::builder()
            .uri(format!("/Videos/{item}/stream?static=true&api_key={token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(streamed.len(), original.len());
    assert_ne!(streamed, original);
    assert!(streamed.windows(4).any(|w| w == b"dvvC"));
    assert!(!streamed.windows(4).any(|w| w == b"dvcC"));
    assert!(
        headers[header::ETAG].to_str().unwrap().ends_with("-dv81\""),
        "{headers:?}"
    );

    let (status, _, downloaded) = send(
        &app,
        Request::builder()
            .uri(format!("/Items/{item}/Download?api_key={token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(downloaded, original);
}
