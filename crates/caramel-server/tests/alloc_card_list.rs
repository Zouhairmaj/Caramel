//! Allocation budget of a list answer (CAR-361, after CAR-346).
//!
//! Counts, with `dhat`, the heap allocations made while the web app's list of titles (every
//! page asks for it: Home, Movies, Series) is answered from the catalog cache, which is how
//! nearly every list is served once the first one is built. The cached answer is the gzip
//! body itself, handed to the socket without a copy; what is left is the request (sign-in,
//! change counters, headers). The test fails when that answer starts copying or rebuilding
//! the list. Measured on 2026-12-14 (Linux, 2,000 films, gzip body of 94.6 kB): 173
//! allocations, 30.9 kB allocated, a peak of 18.3 kB, the same on every run. Copying the
//! body once before sending it (checked by hand) adds 1 allocation and 94.6 kB: the byte
//! budgets catch it.
//!
//! One test per file: `dhat` allows one profiler per process.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{LibraryKind, MediaItem, MediaKind, UserRole};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const PASSWORD: &str = "admin-password-1";
const CARDS: &str = "/api/v1/media?limit=5000&fields=card";
const FILMS: usize = 2_000;

/// Allocations made while answering from the cache: the request's own, whatever the list
/// (measured 173).
const MAX_ALLOCATIONS: u64 = 250;
/// Bytes allocated while answering from the cache: the request's own (measured 30.9 kB),
/// under one copy of the body (checked below), so a copy or a rebuild of the list goes over.
const MAX_TOTAL_BYTES: u64 = 64 << 10;
/// Most bytes alive at once (measured 18.3 kB): a copy of the body alone goes over.
const MAX_PEAK_BYTES: usize = 64 << 10;

fn film(library: Uuid, n: usize) -> MediaItem {
    let now = Utc::now();
    let title = format!("Film number {n}");
    MediaItem {
        id: Uuid::new_v4(),
        library_id: library,
        parent_id: None,
        kind: MediaKind::Movie,
        sort_title: title.to_lowercase(),
        title,
        original_title: None,
        year: Some(1950 + (n % 75) as i32),
        season_number: None,
        episode_number: None,
        overview: Some(format!(
            "What happens in film number {n}, in two short sentences."
        )),
        tagline: None,
        runtime_seconds: Some(5_400),
        rating: Some(7.1),
        rating_votes: Some(1_000),
        tmdb_id: Some(n as i64),
        imdb_id: None,
        poster_path: None,
        backdrop_path: None,
        logo_path: None,
        release_date: None,
        added_at: now,
        updated_at: now,
    }
}

async fn token(app: &Router) -> String {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "username": "owner", "password": PASSWORD }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(request).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    body["token"].as_str().unwrap().to_owned()
}

fn list_request(token: &str) -> Request<Body> {
    Request::builder()
        .uri(CARDS)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::ACCEPT_ENCODING, "gzip")
        .body(Body::empty())
        .unwrap()
}

#[test]
fn a_cached_list_answer_stays_within_its_allocation_budget() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let (body_len, stats) = runtime.block_on(async {
        let db = Database::connect_in_memory().await.expect("in-memory DB");
        db.create_user("owner", "Owner", PASSWORD, UserRole::Admin)
            .await
            .expect("admin");
        let films = db
            .create_library("Films", LibraryKind::Movies, "/nonexistent/films")
            .await
            .expect("library")
            .id;
        for n in 0..FILMS {
            db.upsert_media_item(&film(films, n)).await.expect("film");
        }
        let app = build_router(AppState::for_tests(db));
        let token = token(&app).await;

        // Two requests first: the first builds and caches the list, the second warms what
        // is created lazily on a cache hit (connections, statements).
        for _ in 0..2 {
            let res = app.clone().oneshot(list_request(&token)).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let _ = res.into_body().collect().await.unwrap();
        }

        let profiler = dhat::Profiler::builder().testing().build();
        let res = app.clone().oneshot(list_request(&token)).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers().get(header::CONTENT_ENCODING).unwrap(), "gzip");
        let mut body = res.into_body();
        let mut body_len = 0u64;
        // Read frame by frame, as a socket would, without gathering the body.
        while let Some(frame) = body.frame().await {
            if let Ok(data) = frame.unwrap().into_data() {
                body_len += data.len() as u64;
            }
        }
        let stats = dhat::HeapStats::get();
        drop(profiler);
        (body_len, stats)
    });

    eprintln!(
        "[CAR-361] cached list of {FILMS} films ({body_len} B gzip): {} allocations, {} B allocated, peak {} B",
        stats.total_blocks, stats.total_bytes, stats.max_bytes
    );
    // A copy of the body alone would go over the budgets.
    assert!(
        MAX_TOTAL_BYTES < body_len && (MAX_PEAK_BYTES as u64) < body_len,
        "budgets must stay under the body ({body_len} B) to catch a copy of it"
    );
    assert!(
        stats.total_blocks <= MAX_ALLOCATIONS,
        "{} allocations for one cached list, budget {MAX_ALLOCATIONS}",
        stats.total_blocks
    );
    assert!(
        stats.total_bytes <= MAX_TOTAL_BYTES,
        "{} B allocated for one cached list of {body_len} B, budget {MAX_TOTAL_BYTES}: is the list copied or rebuilt?",
        stats.total_bytes
    );
    assert!(
        stats.max_bytes <= MAX_PEAK_BYTES,
        "peak of {} B for one cached list, budget {MAX_PEAK_BYTES}",
        stats.max_bytes
    );
}
