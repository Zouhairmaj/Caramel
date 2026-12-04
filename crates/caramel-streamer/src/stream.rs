//! Zero-copy constant-memory HTTP Range Direct Play streaming engine.

use std::io::{ErrorKind, SeekFrom};
use std::path::Path;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::CaramelResult;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::headers::{
    compute_etag, content_type_for_path, if_none_match_matches, if_range_allows_range,
};
use crate::path::resolve_safe_media_path;
use crate::range::parse_byte_range;

/// Fixed chunk buffer size (64 KiB) for O(1) memory streaming even on 80 GB 4K REMUX files.
pub const STREAM_CHUNK_SIZE: usize = 64 * 1024;

/// Resolves `path` safely inside `library_root` and streams the media file with
/// full HTTP Range, ETag, `If-None-Match`, `If-Range`, and `HEAD` support.
pub async fn stream_media_file_in_library(
    library_root: &Path,
    path: &Path,
    headers: &HeaderMap,
    is_head: bool,
) -> CaramelResult<Response> {
    let safe_path = resolve_safe_media_path(library_root, path)?;
    Ok(stream_media_file(&safe_path, headers, is_head).await)
}

/// Streams a local media file at `path` using a constant-memory 64 KiB chunked
/// async stream (`tokio::fs::File` + `ReaderStream`).
///
/// Supports:
/// - `200 OK` (full content)
/// - `206 Partial Content` (single RFC 9110 byte range)
/// - `304 Not Modified` (`If-None-Match`)
/// - `416 Range Not Satisfiable` (invalid or out-of-bounds range)
/// - `HEAD` requests (exact headers, empty body)
pub async fn stream_media_file(path: &Path, headers: &HeaderMap, is_head: bool) -> Response {
    let mut file = match File::open(path).await {
        Ok(file) => file,
        Err(err) => return map_io_error_response(&err),
    };

    let metadata = match file.metadata().await {
        Ok(meta) => meta,
        Err(err) => return map_io_error_response(&err),
    };

    if !metadata.is_file() {
        return StatusCode::NOT_FOUND.into_response();
    }

    let file_size = metadata.len();
    let content_type = content_type_for_path(path);
    let etag = compute_etag(&metadata);

    if if_none_match_matches(headers, &etag) {
        return build_not_modified_response(&etag);
    }

    if let Some(range_header) = headers.get(header::RANGE)
        && if_range_allows_range(headers, &etag)
    {
        let parsed = range_header
            .to_str()
            .ok()
            .and_then(|raw| parse_byte_range(raw, file_size).ok());

        let Some(byte_range) = parsed else {
            return build_range_not_satisfiable_response(file_size, &etag);
        };

        let content_length = byte_range.len();
        let body = if is_head {
            Body::empty()
        } else {
            if byte_range.start > 0
                && let Err(err) = file.seek(SeekFrom::Start(byte_range.start)).await
            {
                return map_io_error_response(&err);
            }
            let limited = file.take(content_length);
            let stream = ReaderStream::with_capacity(limited, STREAM_CHUNK_SIZE);
            Body::from_stream(stream)
        };

        return build_partial_content_response(
            body,
            content_type,
            &etag,
            &byte_range.content_range_header(file_size),
            content_length,
        );
    }

    let body = if is_head || file_size == 0 {
        Body::empty()
    } else {
        let stream = ReaderStream::with_capacity(file, STREAM_CHUNK_SIZE);
        Body::from_stream(stream)
    };

    build_full_content_response(body, content_type, &etag, file_size)
}

fn map_io_error_response(err: &std::io::Error) -> Response {
    match err.kind() {
        ErrorKind::NotFound => StatusCode::NOT_FOUND.into_response(),
        ErrorKind::PermissionDenied => StatusCode::FORBIDDEN.into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn build_not_modified_response(etag: &str) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NOT_MODIFIED;
    let headers = response.headers_mut();
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(etag_val) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, etag_val);
    }
    response
}

fn build_range_not_satisfiable_response(file_size: u64, etag: &str) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
    let headers = response.headers_mut();
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(cr_val) = HeaderValue::from_str(&format!("bytes */{file_size}")) {
        headers.insert(header::CONTENT_RANGE, cr_val);
    }
    if let Ok(etag_val) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, etag_val);
    }
    response
}

fn build_partial_content_response(
    body: Body,
    content_type: &'static str,
    etag: &str,
    content_range: &str,
    content_length: u64,
) -> Response {
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(etag_val) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, etag_val);
    }
    if let Ok(cr_val) = HeaderValue::from_str(content_range) {
        headers.insert(header::CONTENT_RANGE, cr_val);
    }
    if let Ok(len_val) = HeaderValue::from_str(&content_length.to_string()) {
        headers.insert(header::CONTENT_LENGTH, len_val);
    }
    response
}

fn build_full_content_response(
    body: Body,
    content_type: &'static str,
    etag: &str,
    file_size: u64,
) -> Response {
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(etag_val) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, etag_val);
    }
    if let Ok(len_val) = HeaderValue::from_str(&file_size.to_string()) {
        headers.insert(header::CONTENT_LENGTH, len_val);
    }
    response
}
