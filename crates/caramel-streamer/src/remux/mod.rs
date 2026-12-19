//! Pure-Rust on-the-fly MKV (EBML/Matroska) → CMAF fMP4 / HLS v7 remuxing engine.
//!
//! Zero external process spawning, `#![forbid(unsafe_code)]`, 100% static musl-compatible.

pub mod ac3;
pub mod audio_transcode;
pub mod av1_vp9;
pub mod dolby_vision;
pub mod dts;
pub mod dv_direct;
pub mod dv_hdr10plus;
pub mod fmp4;
pub mod hdr10plus_dv;
pub mod hls;
pub mod mkv_reader;
pub mod mp4_reader;
pub mod segment_jobs;
pub mod tone_map;
pub mod ts_reader;
pub mod video_transcode;

pub use audio_transcode::AudioOutputCodec;
pub use dolby_vision::{
    DEFAULT_NAL_LENGTH_SIZE, DvProfile7To81Transform, DvSanitizeConfig, DvSanitizeTransform,
    DvTransformMode, HEVC_NAL_UNSPEC62, HEVC_NAL_UNSPEC63, SameSizeOutcome,
    convert_p7_sample_same_size, parse_hvcc_nal_length_size, rewrite_dv_config_p7_to_81,
    strip_dv_sample_same_size,
};
pub use dv_direct::{DvDirectPlan, DvDirectReader, DvDirectStats};
pub use fmp4::{
    Fmp4TrackConfig, FrameContext, FrameTransform, IdentityTransform, VIDEO_TIMESCALE,
    build_init_segment, build_media_segment,
};
pub use hls::{
    DEFAULT_TARGET_SEGMENT_DURATION_SECS, DTS_CORE_QUERY, HlsConfig, HlsOptions, HlsSegmentInfo,
    HlsSession, MIME_FMP4_SEGMENT, MIME_HLS_PLAYLIST, OPUS_AUDIO_QUERY, SegmentPreparation,
    open_hls_session, serve_hls_init, serve_hls_init_session, serve_hls_init_with_options,
    serve_hls_master, serve_hls_master_session, serve_hls_master_with_options, serve_hls_media,
    serve_hls_media_session, serve_hls_media_with_options, serve_hls_segment,
    serve_hls_segment_session, serve_hls_segment_with_options,
};
pub use mkv_reader::{CueEntry, MkvCodec, MkvFrame, MkvIndex, MkvTrack};
pub use mp4_reader::Mp4Index;
