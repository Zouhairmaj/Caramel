//! Integration tests for the zero-copy HTTP Range Direct Play engine.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use caramel_core::CaramelError;
use caramel_streamer::{resolve_safe_media_path, stream_media_file, stream_media_file_in_library};
use http_body_util::BodyExt;
use tempfile::tempdir;
use tower::ServiceExt;

#[derive(Clone)]
struct TestState {
    file_path: Arc<PathBuf>,
}

async fn media_handler(
    State(state): State<TestState>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let is_head = method == Method::HEAD;
    stream_media_file(&state.file_path, &headers, is_head).await
}

fn test_router(file_path: PathBuf) -> Router {
    let state = TestState {
        file_path: Arc::new(file_path),
    };
    Router::new()
        .route("/stream", get(media_handler).head(media_handler))
        .with_state(state)
}

fn deterministic_payload(len: usize) -> Vec<u8> {
    (0..len).map(|i| ((i * 31 + 17) % 251) as u8).collect()
}

async fn collect_body(response: Response) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes()
        .to_vec()
}

#[tokio::test]
async fn full_get_returns_200_with_headers_and_exact_bytes() {
    let dir = tempdir().unwrap();
    let payload = deterministic_payload(1000);
    let file_path = dir.path().join("movie.mkv");
    fs::write(&file_path, &payload).unwrap();

    let app = test_router(file_path);
    let response = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::ACCEPT_RANGES).unwrap(),
        "bytes"
    );
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "video/x-matroska"
    );
    assert_eq!(
        response.headers().get(header::CONTENT_LENGTH).unwrap(),
        "1000"
    );
    let etag = response
        .headers()
        .get(header::ETAG)
        .expect("ETag present")
        .to_str()
        .unwrap();
    assert!(etag.starts_with("\"1000-") && etag.ends_with('"'));

    let body = collect_body(response).await;
    assert_eq!(body, payload);
}

#[tokio::test]
async fn head_returns_200_exact_content_length_and_empty_body() {
    let dir = tempdir().unwrap();
    let payload = deterministic_payload(1000);
    let file_path = dir.path().join("clip.mp4");
    fs::write(&file_path, &payload).unwrap();

    let app = test_router(file_path);
    let response = app
        .oneshot(
            Request::builder()
                .method(Method::HEAD)
                .uri("/stream")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::ACCEPT_RANGES).unwrap(),
        "bytes"
    );
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "video/mp4"
    );
    assert_eq!(
        response.headers().get(header::CONTENT_LENGTH).unwrap(),
        "1000"
    );
    assert!(response.headers().get(header::ETAG).is_some());

    let body = collect_body(response).await;
    assert!(body.is_empty());
}

#[tokio::test]
async fn range_requests_return_206_and_exact_slices() {
    let dir = tempdir().unwrap();
    let payload = deterministic_payload(1000);
    let file_path = dir.path().join("remux.mkv");
    fs::write(&file_path, &payload).unwrap();

    let cases = [
        ("bytes=0-15", 0usize, 15usize),
        ("bytes=100-199", 100, 199),
        ("bytes=500-", 500, 999),
        ("bytes=-32", 968, 999),
        ("bytes=900-999999", 900, 999),
    ];

    for (range_hdr, start, end) in cases {
        let app = test_router(file_path.clone());
        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/stream")
                    .header(header::RANGE, range_hdr)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        let expected_len = end - start + 1;
        assert_eq!(
            response.status(),
            StatusCode::PARTIAL_CONTENT,
            "range {range_hdr}"
        );
        assert_eq!(
            response.headers().get(header::CONTENT_RANGE).unwrap(),
            &format!("bytes {start}-{end}/1000"),
            "range {range_hdr}"
        );
        assert_eq!(
            response.headers().get(header::CONTENT_LENGTH).unwrap(),
            &expected_len.to_string(),
            "range {range_hdr}"
        );
        assert_eq!(
            response.headers().get(header::ACCEPT_RANGES).unwrap(),
            "bytes"
        );

        let body = collect_body(response).await;
        assert_eq!(body, &payload[start..=end], "payload for {range_hdr}");
    }
}

#[tokio::test]
async fn invalid_and_unsatisfiable_ranges_return_416() {
    let dir = tempdir().unwrap();
    let payload = deterministic_payload(1000);
    let file_path = dir.path().join("movie.mkv");
    fs::write(&file_path, &payload).unwrap();

    for bad_range in ["bytes=999999-", "bytes=50-10", "bytes=-0", "bytes=abc-def"] {
        let app = test_router(file_path.clone());
        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/stream")
                    .header(header::RANGE, bad_range)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            response.status(),
            StatusCode::RANGE_NOT_SATISFIABLE,
            "range {bad_range}"
        );
        assert_eq!(
            response.headers().get(header::CONTENT_RANGE).unwrap(),
            "bytes */1000",
            "range {bad_range}"
        );
        let body = collect_body(response).await;
        assert!(body.is_empty());
    }

    // Empty file must also return 416 with `bytes */0`.
    let empty_path = dir.path().join("empty.mkv");
    fs::write(&empty_path, b"").unwrap();
    let app = test_router(empty_path);
    let response = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .header(header::RANGE, "bytes=0-0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        response.headers().get(header::CONTENT_RANGE).unwrap(),
        "bytes */0"
    );
}

#[tokio::test]
async fn if_none_match_and_if_range_preconditions() {
    let dir = tempdir().unwrap();
    let payload = deterministic_payload(1000);
    let file_path = dir.path().join("movie.webm");
    fs::write(&file_path, &payload).unwrap();

    // 1. Fetch ETag from initial GET.
    let initial = test_router(file_path.clone())
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let etag = initial
        .headers()
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();

    // 2. If-None-Match matching ETag -> 304 Not Modified.
    let not_modified = test_router(file_path.clone())
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(not_modified.headers().get(header::ETAG).unwrap(), &etag);
    assert!(collect_body(not_modified).await.is_empty());

    // 3. If-Range matching strong ETag -> 206 Partial Content.
    let partial = test_router(file_path.clone())
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .header(header::RANGE, "bytes=10-19")
                .header(header::IF_RANGE, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(partial.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(collect_body(partial).await, &payload[10..=19]);

    // 4. If-Range mismatch -> 200 OK full content.
    let full = test_router(file_path)
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .header(header::RANGE, "bytes=10-19")
                .header(header::IF_RANGE, "\"stale-etag\"")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(full.status(), StatusCode::OK);
    assert_eq!(full.headers().get(header::CONTENT_LENGTH).unwrap(), "1000");
    assert_eq!(collect_body(full).await, payload);
}

#[tokio::test]
async fn multi_chunk_streaming_exceeds_64kib_buffer_cleanly() {
    let dir = tempdir().unwrap();
    let payload = deterministic_payload(200 * 1024 + 37);
    let file_path = dir.path().join("large.mkv");
    fs::write(&file_path, &payload).unwrap();

    let response = test_router(file_path)
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .header(header::RANGE, "bytes=65530-199999")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    let body = collect_body(response).await;
    assert_eq!(body, &payload[65530..=199999]);
}

#[tokio::test]
async fn path_traversal_and_symlink_escapes_are_rejected() {
    let base = tempdir().unwrap();
    let library = base.path().join("library");
    fs::create_dir(&library).unwrap();

    let outside_secret = base.path().join("secret.mkv");
    fs::write(&outside_secret, b"top-secret").unwrap();

    // 1. Direct `../secret.mkv` traversal.
    let err = resolve_safe_media_path(&library, std::path::Path::new("../secret.mkv")).unwrap_err();
    assert!(
        matches!(err, CaramelError::Validation(_)),
        "expected Validation error, got {err:?}"
    );

    // 2. Also rejected through `stream_media_file_in_library`.
    let err = stream_media_file_in_library(
        &library,
        std::path::Path::new("../secret.mkv"),
        &HeaderMap::new(),
        false,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CaramelError::Validation(_)));

    // 3. Symlink inside library pointing outside library root.
    #[cfg(unix)]
    {
        let escape_link = library.join("escape.mkv");
        std::os::unix::fs::symlink(&outside_secret, &escape_link).unwrap();

        let err =
            resolve_safe_media_path(&library, std::path::Path::new("escape.mkv")).unwrap_err();
        assert!(
            matches!(err, CaramelError::Validation(_)),
            "expected Validation error for symlink escape, got {err:?}"
        );
    }

    // 4. Legitimate file inside library works end-to-end.
    let valid_file = library.join("ok.mkv");
    fs::write(&valid_file, b"valid-media").unwrap();
    let response = stream_media_file_in_library(
        &library,
        std::path::Path::new("ok.mkv"),
        &HeaderMap::new(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(collect_body(response).await, b"valid-media");
}

#[tokio::test]
async fn ring_buffer_streams_large_full_partial_and_early_drop_cleanly() {
    use http_body_util::BodyExt;

    let dir = tempdir().unwrap();
    // 2.5 MiB > READAHEAD_MIN_RANGE_BYTES (2 MiB), so this exercises the read-ahead stream.
    let payload = deterministic_payload(2 * 1024 * 1024 + 512 * 1024 + 19);
    let file_path = dir.path().join("4k_remux.mkv");
    fs::write(&file_path, &payload).unwrap();

    // 1. Full 200 OK stream via bounded read-ahead ring buffer.
    let full = test_router(file_path.clone())
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(full.status(), StatusCode::OK);
    assert_eq!(collect_body(full).await, payload);

    // 2. Partial 206 Range >= 2 MiB via bounded read-ahead ring buffer.
    let start = 123_456usize;
    let end = payload.len() - 1;
    let partial = test_router(file_path.clone())
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .header(header::RANGE, format!("bytes={start}-{end}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(partial.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(collect_body(partial).await, &payload[start..=end]);

    // 2b. A range that goes through the read-ahead and ends before the end of the file, in
    // the middle of a read-ahead chunk: the body stops at the last byte asked for.
    let (start, end) = (100usize, 2_300_099usize);
    let inner = test_router(file_path.clone())
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .header(header::RANGE, format!("bytes={start}-{end}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(inner.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(collect_body(inner).await, &payload[start..=end]);

    // 3. Early client disconnect: read first frame then drop the body.
    let mut response = test_router(file_path)
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/stream")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let first_frame = response
        .body_mut()
        .frame()
        .await
        .expect("at least one frame")
        .expect("valid frame")
        .into_data()
        .expect("data frame");
    assert!(!first_frame.is_empty());
    assert_eq!(first_frame.as_ref(), &payload[..first_frame.len()]);
    drop(response);
    // Yield briefly so the background reader observes channel closure and exits cleanly.
    tokio::task::yield_now().await;
}
