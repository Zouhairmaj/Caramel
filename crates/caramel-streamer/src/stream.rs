//! Zero-copy constant-memory HTTP Range Direct Play streaming engine.

use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::{CaramelError, CaramelResult, TrackedReader};
use caramel_probe::disc_film::{self, DiscReader, MediaReader};
use futures_core::Stream;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::mpsc;
use tokio_util::bytes::{BufMut, BytesMut};
use tokio_util::io::ReaderStream;

use crate::headers::{
    compute_etag, compute_etag_of, content_type_for_path, if_none_match_matches,
    if_range_allows_range,
};
use crate::path::resolve_safe_media_path;
use crate::range::parse_byte_range;
use crate::remux::{DvDirectPlan, DvDirectReader};

/// Fixed chunk buffer size (64 KiB) for small Range / probe requests.
pub const STREAM_CHUNK_SIZE: usize = 64 * 1024;

/// Chunk size (256 KiB) read sequentially by the bounded read-ahead.
pub const READAHEAD_CHUNK_SIZE: usize = 256 * 1024;

/// Default bounded read-ahead size (4 MiB) to smooth 4K 150 Mbps bitrate spikes.
pub const DEFAULT_READAHEAD_BYTES: usize = 4 * 1024 * 1024;

/// Hard upper bound (16 MiB) on the per-stream read-ahead so 1 GB RAM NAS
/// devices stay well within budget even with multiple concurrent streams.
pub const MAX_READAHEAD_BYTES: usize = 16 * 1024 * 1024;

/// Minimum remaining byte range (2 MiB) required to activate the read-ahead.
/// Tiny header/probe Range requests bypass it for instant response and ~0 RAM.
pub const READAHEAD_MIN_RANGE_BYTES: u64 = 2 * 1024 * 1024;

/// Environment variable overriding the per-stream read-ahead size in bytes.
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

/// Bounded sequential read-ahead backed by a background Tokio task and an `mpsc` channel.
///
/// The task reads the file in chunks of [`READAHEAD_CHUNK_SIZE`] and the response body hands
/// each chunk to the HTTP layer as it is: the bytes are not copied again on the way.
///
/// Dropping this stream drops the channel receiver: the background reader task ends at its
/// next chunk (at most one more read of [`READAHEAD_CHUNK_SIZE`]) and closes the file.
struct ReadAheadStream {
    rx: mpsc::Receiver<std::io::Result<Bytes>>,
}

impl ReadAheadStream {
    fn spawn(mut file: File, mut remaining: u64, readahead_bytes: usize) -> Self {
        let slots = (readahead_bytes / READAHEAD_CHUNK_SIZE).max(1);
        let (tx, rx) = mpsc::channel(slots);

        tokio::spawn(async move {
            while remaining > 0 {
                let target = usize::try_from(remaining.min(READAHEAD_CHUNK_SIZE as u64))
                    .unwrap_or(READAHEAD_CHUNK_SIZE);
                // Not zeroed first: `read_buf` only ever exposes the bytes it has written.
                let mut buf = BytesMut::with_capacity(target);

                while buf.len() < target {
                    // Never past `target`: the body must end exactly where the range ends.
                    let room = target - buf.len();
                    let mut window = (&mut buf).limit(room);
                    match file.read_buf(&mut window).await {
                        Ok(0) => break,
                        Ok(_) => {}
                        Err(err) => {
                            let _ = tx.send(Err(err)).await;
                            return;
                        }
                    }
                }

                if buf.is_empty() {
                    break;
                }
                remaining = remaining.saturating_sub(buf.len() as u64);
                // A film is being watched: background work slows down (CAR-224).
                caramel_core::load_guard::note_playback();

                if tx.send(Ok(buf.freeze())).await.is_err() {
                    // Client disconnected and dropped the response stream: exit immediately.
                    return;
                }
            }
        });

        Self { rx }
    }
}

impl Stream for ReadAheadStream {
    type Item = std::io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx)
    }
}

fn build_stream_body(file: File, remaining: u64, readahead_bytes: usize) -> Body {
    caramel_core::load_guard::note_playback();
    if readahead_bytes > 0 && remaining >= READAHEAD_MIN_RANGE_BYTES {
        Body::from_stream(ReadAheadStream::spawn(file, remaining, readahead_bytes))
    } else {
        let limited = file.take(remaining);
        let stream = ReaderStream::with_capacity(limited, STREAM_CHUNK_SIZE);
        Body::from_stream(NotePlayback(stream))
    }
}

/// Reports each chunk of a direct-play body as playback (`CAR-224`), so a long range read
/// without read-ahead still counts as a film being watched for as long as it flows.
struct NotePlayback<S>(S);

impl<S: Stream + Unpin> Stream for NotePlayback<S> {
    type Item = S::Item;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let polled = Pin::new(&mut self.0).poll_next(cx);
        if matches!(polled, Poll::Ready(Some(_))) {
            caramel_core::load_guard::note_playback();
        }
        polled
    }
}

/// How the bytes of a Direct Play response are produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DirectPlayBytes {
    /// The file exactly as it is on disk.
    #[default]
    AsOnDisk,
    /// A Dolby Vision Profile 7 Matroska file served as Profile 8.1, at the same size
    /// (`CAR-36`, [`DvDirectReader`]). A file that turns out not to need it is sent as it is.
    DolbyVisionP7To81,
}

/// Resolves `path` safely inside `library_root` and streams the media file with
/// full HTTP Range, ETag, `If-None-Match`, `If-Range`, and `HEAD` support.
pub async fn stream_media_file_in_library(
    library_root: &Path,
    path: &Path,
    headers: &HeaderMap,
    is_head: bool,
) -> CaramelResult<Response> {
    stream_media_file_in_library_as(
        library_root,
        path,
        headers,
        is_head,
        DirectPlayBytes::AsOnDisk,
    )
    .await
}

/// Like [`stream_media_file_in_library`], with the bytes produced as `bytes` says.
pub async fn stream_media_file_in_library_as(
    library_root: &Path,
    path: &Path,
    headers: &HeaderMap,
    is_head: bool,
    bytes: DirectPlayBytes,
) -> CaramelResult<Response> {
    // `canonicalize` and `metadata` are blocking calls, made at every range request (start and
    // each seek): on a NAS whose disk is waking up they can take long, so not on the async
    // worker that serves the other requests (`CAR-309`).
    let (root, candidate) = (library_root.to_path_buf(), path.to_path_buf());
    let safe_path = tokio::task::spawn_blocking(move || resolve_safe_media_path(&root, &candidate))
        .await
        .map_err(|err| CaramelError::Internal(format!("path check task failed: {err}")))??;
    Ok(stream_media_file_as(&safe_path, headers, is_head, bytes).await)
}

/// The `ETag` of the converted bytes: not the one of the file, so that no cache or `If-Range`
/// ever mixes bytes of the two versions.
fn converted_etag(etag: &str) -> String {
    match etag.strip_suffix('"') {
        Some(open) => format!("{open}-dv81\""),
        None => format!("{etag}-dv81"),
    }
}

/// Plans of the Profile 7 files played lately: a player sends a new range request at each
/// seek, and reading the header and `Cues` of an 80 GB file again each time would be wasted.
const DV_PLAN_CACHE_SIZE: usize = 4;

type PlanKey = (PathBuf, u64, Option<std::time::SystemTime>);
type PlanCache = Mutex<Vec<(PlanKey, Option<Arc<DvDirectPlan>>)>>;

fn dv_plan_cache() -> &'static PlanCache {
    static CACHE: OnceLock<PlanCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

/// The plan of the file open as `file` (at `path`), read once per version of the file. `None`
/// when the file has nothing to convert or cannot be read as Matroska: it is then sent as it
/// is, and that answer is kept, since it holds for this version of the file. A read error is
/// returned and not kept: the next request plans again, so one failed read never decides which
/// bytes go out under the converted `ETag`.
fn cached_dv_plan(
    file: &std::fs::File,
    path: &Path,
    metadata: &std::fs::Metadata,
) -> std::io::Result<Option<Arc<DvDirectPlan>>> {
    let key: PlanKey = (path.to_path_buf(), metadata.len(), metadata.modified().ok());
    if let Ok(cache) = dv_plan_cache().lock()
        && let Some((_, plan)) = cache.iter().find(|(k, _)| *k == key)
    {
        return Ok(plan.as_ref().map(Arc::clone));
    }
    let plan = match DvDirectPlan::from_file(file, metadata.len()) {
        Ok(plan) => plan.map(Arc::new),
        Err(CaramelError::Io(err)) => return Err(err),
        Err(_) => None,
    };
    if let Ok(mut cache) = dv_plan_cache().lock() {
        cache.retain(|(k, _)| k.0 != key.0);
        if cache.len() >= DV_PLAN_CACHE_SIZE {
            cache.remove(0);
        }
        cache.push((key, plan.as_ref().map(Arc::clone)));
    }
    Ok(plan)
}

/// Sends `remaining` bytes of `reader` as chunks of [`READAHEAD_CHUNK_SIZE`].
fn pump<R: Read>(mut reader: R, mut remaining: u64, tx: &mpsc::Sender<std::io::Result<Bytes>>) {
    while remaining > 0 {
        let target = usize::try_from(remaining.min(READAHEAD_CHUNK_SIZE as u64))
            .unwrap_or(READAHEAD_CHUNK_SIZE);
        let mut buf = vec![0u8; target];
        let mut filled = 0;
        while filled < target {
            match reader.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) => {
                    let _ = tx.blocking_send(Err(err));
                    return;
                }
            }
        }
        if filled == 0 {
            return;
        }
        buf.truncate(filled);
        remaining = remaining.saturating_sub(filled as u64);
        caramel_core::load_guard::note_playback();
        if tx.blocking_send(Ok(Bytes::from(buf))).is_err() {
            return;
        }
    }
}

/// The body of a Profile 7 file served as Profile 8.1: read and converted on a blocking
/// thread, handed over through the same bounded channel as the read-ahead. `file` is the handle
/// the response headers were computed from: a file replaced at the same path meanwhile is not
/// read.
fn build_dv_body(
    mut file: std::fs::File,
    plan: Option<Arc<DvDirectPlan>>,
    start: u64,
    remaining: u64,
) -> Body {
    caramel_core::load_guard::note_playback();
    let slots = (configured_readahead_bytes() / READAHEAD_CHUNK_SIZE).max(2);
    let (tx, rx) = mpsc::channel(slots);
    tokio::task::spawn_blocking(move || match plan {
        Some(plan) => {
            // The plan was read from this handle, which is no longer at byte 0, where
            // `TrackedReader` (no system call to know where it is) must start.
            if let Err(err) = std::io::Seek::seek(&mut file, SeekFrom::Start(0)) {
                let _ = tx.blocking_send(Err(err));
                return;
            }
            let inner = TrackedReader::with_capacity(READAHEAD_CHUNK_SIZE, file);
            let mut reader = DvDirectReader::new(inner, plan);
            if let Err(err) = reader.seek(SeekFrom::Start(start)) {
                let _ = tx.blocking_send(Err(err));
                return;
            }
            pump(reader, remaining, &tx);
        }
        None => {
            if let Err(err) = std::io::Seek::seek(&mut file, SeekFrom::Start(start)) {
                let _ = tx.blocking_send(Err(err));
                return;
            }
            pump(file, remaining, &tx);
        }
    });
    Body::from_stream(ReadAheadStream { rx })
}

/// The body of a film cut over several stream files: read on a blocking thread like
/// [`build_dv_body`].
fn build_disc_body(mut disc: DiscReader, start: u64, remaining: u64) -> Body {
    caramel_core::load_guard::note_playback();
    let slots = (configured_readahead_bytes() / READAHEAD_CHUNK_SIZE).max(2);
    let (tx, rx) = mpsc::channel(slots);
    tokio::task::spawn_blocking(move || match disc.seek(SeekFrom::Start(start)) {
        Ok(_) => pump(disc, remaining, &tx),
        Err(err) => {
            let _ = tx.blocking_send(Err(err));
        }
    });
    Body::from_stream(ReadAheadStream { rx })
}

/// Size and date of the media file at `path` (see [`disc_film::media_stat`]).
///
/// # Errors
/// Fails when the file cannot be read.
pub async fn media_stat(path: &Path) -> std::io::Result<(u64, Option<std::time::SystemTime>)> {
    if disc_film::is_disc_film(path) {
        let owned = path.to_path_buf();
        return tokio::task::spawn_blocking(move || disc_film::media_stat(&owned))
            .await
            .map_err(std::io::Error::other)?;
    }
    let meta = tokio::fs::metadata(path).await?;
    Ok((meta.len(), meta.modified().ok()))
}

/// Where the body of a response comes from.
enum BodySource {
    /// `HEAD`: no body.
    Empty,
    /// The file as it is on disk.
    Disk(File),
    /// The file converted to Dolby Vision Profile 8.1 when `plan` says how.
    Converted(std::fs::File, Option<Arc<DvDirectPlan>>),
    /// The stream files of a Blu-ray film cut over several, as one file (`CAR-380`).
    Disc(DiscReader),
}

impl BodySource {
    async fn into_body(self, start: u64, remaining: u64) -> Result<Body, std::io::Error> {
        match self {
            Self::Empty => Ok(Body::empty()),
            Self::Disk(mut file) => {
                if start > 0 {
                    file.seek(SeekFrom::Start(start)).await?;
                }
                Ok(build_stream_body(
                    file,
                    remaining,
                    configured_readahead_bytes(),
                ))
            }
            Self::Converted(file, plan) => Ok(build_dv_body(file, plan, start, remaining)),
            Self::Disc(disc) => Ok(build_disc_body(disc, start, remaining)),
        }
    }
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
    stream_media_file_as(path, headers, is_head, DirectPlayBytes::AsOnDisk).await
}

/// Like [`stream_media_file`], with the bytes produced as `bytes` says. The converted bytes
/// keep the size of the file, so ranges, `Content-Length` and `HEAD` are the same.
pub async fn stream_media_file_as(
    path: &Path,
    headers: &HeaderMap,
    is_head: bool,
    bytes: DirectPlayBytes,
) -> Response {
    if disc_film::is_disc_film(path) {
        let owned = path.to_path_buf();
        return match tokio::task::spawn_blocking(move || MediaReader::open(&owned)).await {
            Ok(Ok(MediaReader::Disc(disc))) => {
                let film = disc.film();
                let etag = compute_etag_of(film.size(), film.modified());
                if if_none_match_matches(headers, &etag) {
                    return build_not_modified_response(&etag);
                }
                let size = film.size();
                let source = if is_head {
                    BodySource::Empty
                } else {
                    BodySource::Disc(disc)
                };
                respond(source, headers, size, &etag, content_type_for_path(path)).await
            }
            Ok(Ok(MediaReader::File(_))) | Err(_) => {
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
            Ok(Err(err)) => map_io_error_response(&err),
        };
    }

    let file = match File::open(path).await {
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
    let converts = bytes == DirectPlayBytes::DolbyVisionP7To81;
    let etag = if converts {
        converted_etag(&compute_etag(&metadata))
    } else {
        compute_etag(&metadata)
    };

    if if_none_match_matches(headers, &etag) {
        return build_not_modified_response(&etag);
    }

    // The plan and the body read the handle the headers above came from.
    let source = if is_head {
        BodySource::Empty
    } else if converts {
        let std_file = file.into_std().await;
        let owned = path.to_path_buf();
        let meta = metadata.clone();
        let planned = tokio::task::spawn_blocking(move || {
            let plan = cached_dv_plan(&std_file, &owned, &meta);
            (std_file, plan)
        })
        .await;
        match planned {
            Ok((std_file, Ok(plan))) => BodySource::Converted(std_file, plan),
            Ok((_, Err(err))) => return map_io_error_response(&err),
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    } else {
        BodySource::Disk(file)
    };
    respond(source, headers, file_size, &etag, content_type).await
}

/// The full or partial answer of a file of `file_size` bytes whose bytes come from `source`.
async fn respond(
    source: BodySource,
    headers: &HeaderMap,
    file_size: u64,
    etag: &str,
    content_type: &'static str,
) -> Response {
    if let Some(range_header) = headers.get(header::RANGE)
        && if_range_allows_range(headers, etag)
    {
        let parsed = range_header
            .to_str()
            .ok()
            .and_then(|raw| parse_byte_range(raw, file_size).ok());

        let Some(byte_range) = parsed else {
            return build_range_not_satisfiable_response(file_size, etag);
        };

        let content_length = byte_range.len();
        let body = match source.into_body(byte_range.start, content_length).await {
            Ok(body) => body,
            Err(err) => return map_io_error_response(&err),
        };

        return build_partial_content_response(
            body,
            content_type,
            etag,
            &byte_range.content_range_header(file_size),
            content_length,
        );
    }

    let body = if file_size == 0 {
        Body::empty()
    } else {
        match source.into_body(0, file_size).await {
            Ok(body) => body,
            Err(err) => return map_io_error_response(&err),
        }
    };

    build_full_content_response(body, content_type, etag, file_size)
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

    /// Reads a body to its end: the chunks as they come.
    async fn chunks_of(body: Body) -> Vec<Bytes> {
        use http_body_util::BodyExt;

        let mut body = body;
        let mut chunks = Vec::new();
        while let Some(frame) = body.frame().await {
            if let Ok(data) = frame.expect("frame").into_data() {
                chunks.push(data);
            }
        }
        chunks
    }

    fn payload(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    #[tokio::test]
    async fn read_ahead_hands_over_whole_chunks_and_stops_at_the_range() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        let bytes = payload(3 * 1024 * 1024 + 77);
        std::fs::write(&path, &bytes).unwrap();

        // 2.5 chunks short of the end of the file: the last chunk is cut at the range.
        let wanted = 2 * 1024 * 1024 + READAHEAD_CHUNK_SIZE / 2;
        let file = File::open(&path).await.unwrap();
        let chunks = chunks_of(build_stream_body(
            file,
            wanted as u64,
            DEFAULT_READAHEAD_BYTES,
        ))
        .await;

        let (last, full) = chunks.split_last().unwrap();
        assert!(full.iter().all(|c| c.len() == READAHEAD_CHUNK_SIZE));
        assert_eq!(last.len(), READAHEAD_CHUNK_SIZE / 2);
        assert_eq!(chunks.concat(), &bytes[..wanted]);
    }

    #[tokio::test]
    async fn read_ahead_ends_cleanly_when_the_file_is_shorter_than_announced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cut.mkv");
        let bytes = payload(2 * 1024 * 1024 + 4_321);
        std::fs::write(&path, &bytes).unwrap();

        // The file lost its end after its size was read (a download still being written, a
        // disk error): the body gives the bytes that exist, then ends. It does not wait.
        let announced = bytes.len() as u64 + 5 * 1024 * 1024;
        let file = File::open(&path).await.unwrap();
        let chunks = chunks_of(build_stream_body(file, announced, DEFAULT_READAHEAD_BYTES)).await;

        assert_eq!(chunks.concat(), bytes);
    }
}
