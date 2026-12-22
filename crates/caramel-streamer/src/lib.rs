//! 3-tier streaming engine: Direct Play, pure-Rust MKV→HLS remux + DV P7→8.1, and GPU fallback.

mod dvbsub;
pub mod headers;
pub mod path;
pub mod range;
pub mod remux;
pub mod stream;
pub mod subtitles;
mod teletext;
pub mod trickplay;
pub mod vobsub;

pub use headers::{
    compute_etag, compute_etag_from_parts, content_type_for_path, if_none_match_matches,
    if_range_allows_range,
};
pub use path::resolve_safe_media_path;
pub use range::{ByteRange, RangeError, parse_byte_range};
pub use remux::{
    AudioOutputCodec, DvProfile7To81Transform, DvSanitizeConfig, DvSanitizeTransform,
    DvTransformMode, Fmp4TrackConfig, FrameContext, FrameTransform, HlsConfig, HlsOptions,
    HlsSegmentInfo, HlsSession, IdentityTransform, MkvCodec, MkvFrame, MkvIndex, MkvTrack,
    open_hls_session, parse_hvcc_nal_length_size, rewrite_dv_config_p7_to_81, serve_hls_init,
    serve_hls_init_session, serve_hls_init_with_options, serve_hls_master,
    serve_hls_master_session, serve_hls_master_with_options, serve_hls_media,
    serve_hls_media_session, serve_hls_media_with_options, serve_hls_segment,
    serve_hls_segment_session, serve_hls_segment_with_options,
};
pub use stream::{
    DirectPlayBytes, STREAM_CHUNK_SIZE, media_stat, stream_media_file, stream_media_file_as,
    stream_media_file_in_library, stream_media_file_in_library_as,
};
pub use subtitles::{
    BitmapSubtitleCue, BitmapSubtitleKind, EmbeddedFont, EmbeddedFontData, SubtitleCue,
    cue_text_without_references, decode_pgs_display_sets, list_embedded_fonts,
    read_ass_subtitle_script, read_bitmap_subtitle_cues, read_embedded_font,
    read_external_ass_script, read_external_subtitle_cues, read_pgs_subtitle_cues,
    read_pgs_sup_stream, read_text_subtitle_cues,
};
pub use trickplay::{
    DEFAULT_THUMBNAIL_WIDTH, ExtractedThumbnail, KeyframeReader, MAX_THUMBNAIL_SOURCE_PIXELS,
    MAX_THUMBNAIL_WIDTH, MIN_THUMBNAIL_WIDTH, TRICKPLAY_CACHE_CAPACITY, TRICKPLAY_INTERVAL_SECS,
    ThumbnailFormat, ThumbnailOptions, TrickplayCache, TrickplayCacheKey, YuvColorSpace,
    extract_keyframe_thumbnail,
};

/// Playback strategy selected for a given client + media pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackMode {
    DirectPlay,
    DirectStreamRemux,
    HardwareTranscode,
}
