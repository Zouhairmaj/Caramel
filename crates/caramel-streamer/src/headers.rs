//! Media MIME detection, ETag generation, and HTTP precondition evaluation.

use std::fs::Metadata;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, header};

/// Returns the HTTP `Content-Type` MIME value for a media or subtitle file path.
pub fn content_type_for_path(path: &Path) -> &'static str {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return "application/octet-stream";
    };

    match ext.to_ascii_lowercase().as_str() {
        "mkv" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "avi" | "divx" => "video/x-msvideo",
        // A film cut over several stream files or in a disc image is sent as one `.m2ts`.
        "ts" | "m2ts" | "mpls" | "iso" => "video/mp2t",
        "srt" => "application/x-subrip",
        "vtt" => "text/vtt",
        _ => "application/octet-stream",
    }
}

/// Computes a strong ETag (`"<size>-<mtime_nanos>"`) from file metadata.
pub fn compute_etag(metadata: &Metadata) -> String {
    compute_etag_of(metadata.len(), metadata.modified().ok())
}

/// [`compute_etag`] from a file's size and date.
pub fn compute_etag_of(size: u64, modified: Option<SystemTime>) -> String {
    let mtime_nanos = modified
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    compute_etag_from_parts(size, mtime_nanos)
}

/// Formats a strong ETag from explicit file size and mtime nanoseconds.
pub fn compute_etag_from_parts(size: u64, mtime_nanos: u128) -> String {
    format!("\"{size}-{mtime_nanos}\"")
}

/// Evaluates `If-None-Match` against the current `etag` using RFC 9110 §13.1.2
/// weak comparison (supports `*` and comma-separated entity-tags).
pub fn if_none_match_matches(headers: &HeaderMap, etag: &str) -> bool {
    let current = strip_weak_prefix(etag);

    for value in headers.get_all(header::IF_NONE_MATCH) {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for candidate in raw.split(',') {
            let trimmed = candidate.trim();
            if trimmed == "*" {
                return true;
            }
            if strip_weak_prefix(trimmed) == current {
                return true;
            }
        }
    }

    false
}

/// Evaluates `If-Range` against the current `etag` per RFC 9110 §13.1.5.
///
/// Returns `true` if `If-Range` is absent or strongly matches `etag`, meaning
/// a `Range` request may be served with `206 Partial Content`. Returns `false`
/// on mismatch or weak/unrecognized values, instructing the caller to fall back
/// to `200 OK` with the full representation.
pub fn if_range_allows_range(headers: &HeaderMap, etag: &str) -> bool {
    let Some(value) = headers.get(header::IF_RANGE) else {
        return true;
    };

    let Ok(raw) = value.to_str() else {
        return false;
    };
    let trimmed = raw.trim();

    // RFC 9110 §13.1.5: weak entity-tags MUST NOT match If-Range.
    if trimmed.starts_with("W/") || trimmed.starts_with("w/") {
        return false;
    }

    // Strong entity-tag comparison.
    if trimmed.starts_with('"') && trimmed.ends_with('"') {
        return trimmed == etag;
    }

    // HTTP-date or unrecognized value: conservatively serve full 200 OK.
    false
}

fn strip_weak_prefix(tag: &str) -> &str {
    tag.strip_prefix("W/")
        .or_else(|| tag.strip_prefix("w/"))
        .unwrap_or(tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn detects_media_mime_types_case_insensitively() {
        assert_eq!(
            content_type_for_path(Path::new("a.mkv")),
            "video/x-matroska"
        );
        assert_eq!(
            content_type_for_path(Path::new("a.MKV")),
            "video/x-matroska"
        );
        assert_eq!(content_type_for_path(Path::new("a.mp4")), "video/mp4");
        assert_eq!(content_type_for_path(Path::new("a.m4v")), "video/mp4");
        assert_eq!(content_type_for_path(Path::new("a.mov")), "video/quicktime");
        assert_eq!(content_type_for_path(Path::new("a.webm")), "video/webm");
        assert_eq!(content_type_for_path(Path::new("a.ts")), "video/mp2t");
        assert_eq!(content_type_for_path(Path::new("a.m2ts")), "video/mp2t");
        assert_eq!(content_type_for_path(Path::new("a.AVI")), "video/x-msvideo");
        assert_eq!(
            content_type_for_path(Path::new("a.divx")),
            "video/x-msvideo"
        );
        assert_eq!(content_type_for_path(Path::new("a.iso")), "video/mp2t");
        assert_eq!(
            content_type_for_path(Path::new("a.srt")),
            "application/x-subrip"
        );
        assert_eq!(content_type_for_path(Path::new("a.vtt")), "text/vtt");
        assert_eq!(
            content_type_for_path(Path::new("a.bin")),
            "application/octet-stream"
        );
        assert_eq!(
            content_type_for_path(Path::new("no_ext")),
            "application/octet-stream"
        );
    }

    #[test]
    fn if_none_match_handles_strong_weak_list_and_wildcard() {
        let etag = compute_etag_from_parts(1024, 123456789);

        let mut headers = HeaderMap::new();
        headers.insert(header::IF_NONE_MATCH, HeaderValue::from_str(&etag).unwrap());
        assert!(if_none_match_matches(&headers, &etag));

        headers.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_str(&format!("\"other\", W/{etag}")).unwrap(),
        );
        assert!(if_none_match_matches(&headers, &etag));

        headers.insert(header::IF_NONE_MATCH, HeaderValue::from_static("*"));
        assert!(if_none_match_matches(&headers, &etag));

        headers.insert(header::IF_NONE_MATCH, HeaderValue::from_static("\"nope\""));
        assert!(!if_none_match_matches(&headers, &etag));
    }

    #[test]
    fn if_range_requires_strong_match() {
        let etag = compute_etag_from_parts(2048, 999);

        let empty = HeaderMap::new();
        assert!(if_range_allows_range(&empty, &etag));

        let mut strong = HeaderMap::new();
        strong.insert(header::IF_RANGE, HeaderValue::from_str(&etag).unwrap());
        assert!(if_range_allows_range(&strong, &etag));

        let mut weak = HeaderMap::new();
        weak.insert(
            header::IF_RANGE,
            HeaderValue::from_str(&format!("W/{etag}")).unwrap(),
        );
        assert!(!if_range_allows_range(&weak, &etag));

        let mut mismatch = HeaderMap::new();
        mismatch.insert(header::IF_RANGE, HeaderValue::from_static("\"other\""));
        assert!(!if_range_allows_range(&mismatch, &etag));
    }
}
