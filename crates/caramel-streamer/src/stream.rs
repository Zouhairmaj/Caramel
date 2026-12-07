//! Zero-copy constant-memory HTTP Range Direct Play streaming engine.

use std::io::{ErrorKind, SeekFrom};
use std::path::Path;
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::CaramelResult;
use tokio::fs::File;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, ReadBuf};
use tokio::sync::mpsc;
use tokio_util::io::ReaderStream;

use crate::headers::{
    compute_etag, content_type_for_path, if_none_match_matches, if_range_allows_range,
};
use crate::path::resolve_safe_media_path;
use crate::range::parse_byte_range;

/// Fixed chunk buffer size (64 KiB) for small Range / probe requests.
pub const STREAM_CHUNK_SIZE: usize = 64 * 1024;

/// Chunk size (256 KiB) read sequentially by the bounded read-ahead ring buffer.
pub const READAHEAD_CHUNK_SIZE: usize = 256 * 1024;

/// Default bounded read-ahead ring buffer size (4 MiB) to smooth 4K 150 Mbps bitrate spikes.
pub const DEFAULT_READAHEAD_BYTES: usize = 4 * 1024 * 1024;

/// Hard upper bound (16 MiB) on the per-stream read-ahead ring buffer so 1 GB RAM NAS
/// devices stay well within budget even with multiple concurrent streams.
pub const MAX_READAHEAD_BYTES: usize = 16 * 1024 * 1024;

/// Minimum remaining byte range (2 MiB) required to activate the read-ahead ring buffer.
/// Tiny header/probe Range requests bypass the ring buffer for instant response and ~0 RAM.
pub const READAHEAD_MIN_RANGE_BYTES: u64 = 2 * 1024 * 1024;

/// Environment variable overriding the per-stream read-ahead ring buffer size in bytes.
/// Set to `0` to disable read-ahead; values above [`MAX_READAHEAD_BYTES`] are clamped.
pub const ENV_STREAM_READAHEAD_BYTES: &str = "CARAMEL_STREAM_READAHEAD_BYTES";

fn parse_readahead_bytes(raw: Option<&str>) -> usize {
    match raw.and_then(|s| s.trim().parse::<usize>().ok()) {
        Some(0) => 0,
        Some(v) => v.min(MAX_READAHEAD_BYTES),
        None => DEFAULT_READAHEAD_BYTES,
    }
}

fn configured_readahead_bytes() -> usize {
    static BYTES: OnceLock<usize> = OnceLock::new();
    *BYTES.get_or_init(|| {
        let raw = std::env::var(ENV_STREAM_READAHEAD_BYTES).ok();
        parse_readahead_bytes(raw.as_deref())
    })
}

/// Bounded sequential read-ahead reader backed by a background Tokio task and an `mpsc` channel.
///
/// Dropping this reader drops the channel receiver, causing the background reader task to
/// exit immediately with zero leaked tasks or memory.
struct RingBufferReader {
    rx: mpsc::Receiver<std::io::Result<Vec<u8>>>,
    current: Vec<u8>,
    offset: usize,
}

impl RingBufferReader {
    fn spawn(mut file: File, mut remaining: u64, readahead_bytes: usize) -> Self {
        let slots = (readahead_bytes / READAHEAD_CHUNK_SIZE).max(1);
        let (tx, rx) = mpsc::channel(slots);

        tokio::spawn(async move {
            while remaining > 0 {
                let target = usize::try_from(remaining.min(READAHEAD_CHUNK_SIZE as u64))
                    .unwrap_or(READAHEAD_CHUNK_SIZE);
                let mut buf = vec![0u8; target];
                let mut filled = 0usize;

                while filled < target {
                    match file.read(&mut buf[filled..]).await {
                        Ok(0) => break,
                        Ok(n) => filled += n,
                        Err(err) => {
                            let _ = tx.send(Err(err)).await;
                            return;
                        }
                    }
                }

                if filled == 0 {
                    break;
                }
                buf.truncate(filled);
                remaining = remaining.saturating_sub(filled as u64);

                if tx.send(Ok(buf)).await.is_err() {
                    // Client disconnected and dropped the response stream: exit immediately.
                    return;
                }
            }
        });

        Self {
            rx,
            current: Vec::new(),
            offset: 0,
        }
    }
}

impl AsyncRead for RingBufferReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        dst: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.offset < self.current.len() {
            let available = &self.current[self.offset..];
            let to_copy = available.len().min(dst.remaining());
            dst.put_slice(&available[..to_copy]);
            self.offset += to_copy;
            if self.offset >= self.current.len() {
                self.current.clear();
                self.offset = 0;
            }
            return Poll::Ready(Ok(()));
        }

        match self.rx.poll_recv(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(None) => Poll::Ready(Ok(())),
            Poll::Ready(Some(Err(err))) => Poll::Ready(Err(err)),
            Poll::Ready(Some(Ok(chunk))) => {
                let to_copy = chunk.len().min(dst.remaining());
                dst.put_slice(&chunk[..to_copy]);
                if to_copy < chunk.len() {
                    self.current = chunk;
                    self.offset = to_copy;
                }
                Poll::Ready(Ok(()))
            }
        }
    }
}

fn build_stream_body(file: File, remaining: u64, readahead_bytes: usize) -> Body {
    if readahead_bytes > 0 && remaining >= READAHEAD_MIN_RANGE_BYTES {
        let reader = RingBufferReader::spawn(file, remaining, readahead_bytes);
        let stream = ReaderStream::with_capacity(reader, READAHEAD_CHUNK_SIZE);
        Body::from_stream(stream)
    } else {
        let limited = file.take(remaining);
        let stream = ReaderStream::with_capacity(limited, STREAM_CHUNK_SIZE);
        Body::from_stream(stream)
    }
}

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
            build_stream_body(file, content_length, configured_readahead_bytes())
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
        build_stream_body(file, file_size, configured_readahead_bytes())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_clamps_readahead_bytes_env() {
        assert_eq!(parse_readahead_bytes(None), DEFAULT_READAHEAD_BYTES);
        assert_eq!(
            parse_readahead_bytes(Some("invalid")),
            DEFAULT_READAHEAD_BYTES
        );
        assert_eq!(parse_readahead_bytes(Some("0")), 0);
        assert_eq!(parse_readahead_bytes(Some("2097152")), 2 * 1024 * 1024);
        assert_eq!(
            parse_readahead_bytes(Some("1073741824")),
            MAX_READAHEAD_BYTES
        );
    }
}
