//! 3-tier streaming engine: Direct Play, pure-Rust MKV→HLS remux + DV P7→8.1, and GPU fallback.

pub mod headers;
pub mod path;
pub mod range;
pub mod stream;

pub use headers::{
    compute_etag, compute_etag_from_parts, content_type_for_path, if_none_match_matches,
    if_range_allows_range,
};
pub use path::resolve_safe_media_path;
pub use range::{ByteRange, RangeError, parse_byte_range};
pub use stream::{STREAM_CHUNK_SIZE, stream_media_file, stream_media_file_in_library};

/// Playback strategy selected for a given client + media pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackMode {
    DirectPlay,
    DirectStreamRemux,
    HardwareTranscode,
}
