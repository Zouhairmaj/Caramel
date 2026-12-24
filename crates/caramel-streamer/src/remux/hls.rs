//! HLS v7 (CMAF/fMP4) playlist generation, on-demand segment remuxing, and Axum handlers.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use axum::body::{Body, Bytes};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use caramel_core::{CaramelError, CaramelResult, MkvCuePoint, TrackedReader};
use caramel_probe::disc_film::MediaReader;

use crate::path::resolve_safe_media_path;
use crate::remux::ac3::{Ac3Config, parse_access_unit};
use crate::remux::audio_transcode::{
    AAC_FRAME_SAMPLES, AudioOutputCodec, AudioSourceConfig, FLAC_BLOCK_SAMPLES, LPCM_FRAME_SAMPLES,
    OPUS_FRAME_SAMPLES, OPUS_SAMPLE_RATE, OpusLayout, aac_lc_config_bytes, flac_bits_per_sample,
    flac_dfla_payload, lpcm_bits_per_sample, lpcm_pcmc_payload, source_window_ms_for_codec,
    transcode_segment_with_codec,
};
use crate::remux::av1_vp9::{is_valid_vpcc, parse_vp9_keyframe, vp9_vpcc};
use crate::remux::dolby_vision::{
    DEFAULT_NAL_LENGTH_SIZE, DvProfile7To81Transform, DvSanitizeConfig, DvSanitizeTransform,
    parse_hvcc_nal_length_size,
};
use crate::remux::dts::{self, DtsConfig};
use crate::remux::dv_hdr10plus::{
    DvToHdr10PlusTransform, dv_config_has_displayable_base, dv_config_has_hdr10_base,
};
use crate::remux::fmp4::{
    DolbyVisionHlsSignal, Fmp4TrackConfig, FrameTransform, IdentityTransform, build_init_segment,
    build_media_segment, dolby_vision_hls_signal,
};
use crate::remux::hdr10plus_dv::{
    Hdr10PlusToDvTransform, access_unit_hdr10plus, access_unit_static_metadata,
    dv_profile_81_config_record,
};
use crate::remux::mkv_reader::{CueEntry, MkvCodec, MkvFrame, MkvIndex, MkvTrack};
use crate::remux::mp4_reader::{Mp4Index, looks_like_mp4};
use crate::remux::segment_jobs::{JobControl, SegmentJobs};
use crate::remux::ts_reader::{TsIndex, looks_like_ts};
use crate::remux::video_transcode::{
    VideoTranscodeTarget, VideoTranscoder, decoder_codec, transcode_turn,
};

/// Container index behind an [`HlsSession`]: Matroska (Cues + clusters), MP4 (sample tables)
/// or MPEG-TS (a time grid, places found while reading).
enum SourceIndex {
    Mkv(MkvIndex),
    Mp4(Mp4Index),
    Ts(TsIndex),
}

impl SourceIndex {
    fn open(path: &Path) -> CaramelResult<Self> {
        Self::open_with_cached_cues(path, None)
    }

    fn open_with_cached_cues(
        path: &Path,
        cached_cues: Option<&[MkvCuePoint]>,
    ) -> CaramelResult<Self> {
        if looks_like_mp4(path) {
            Ok(Self::Mp4(Mp4Index::open(path)?))
        } else if looks_like_ts(path) {
            Ok(Self::Ts(TsIndex::open(path)?))
        } else {
            Ok(Self::Mkv(MkvIndex::open_with_cached_cues(
                path,
                cached_cues,
            )?))
        }
    }

    fn primary_video_track(&self) -> Option<&MkvTrack> {
        match self {
            Self::Mkv(i) => i.primary_video_track(),
            Self::Mp4(i) => i.primary_video_track(),
            Self::Ts(i) => i.primary_video_track(),
        }
    }

    /// The video track to transcode: the default one the decoders know, else the first.
    fn transcodable_video_track(&self) -> Option<&MkvTrack> {
        let tracks = match self {
            Self::Mkv(i) => i.tracks.as_slice(),
            Self::Mp4(i) => i.tracks.as_slice(),
            Self::Ts(i) => i.tracks.as_slice(),
        };
        let usable = |t: &&MkvTrack| {
            t.kind == caramel_core::TrackKind::Video && decoder_codec(&t.codec).is_some()
        };
        tracks
            .iter()
            .filter(usable)
            .find(|t| t.is_default)
            .or_else(|| tracks.iter().find(usable))
    }

    fn primary_audio_track(
        &self,
        dts_core_passthrough: bool,
        night_mode: bool,
    ) -> Option<&MkvTrack> {
        match self {
            Self::Mkv(i) => i.primary_audio_track_with_options(dts_core_passthrough, night_mode),
            Self::Mp4(i) => i.primary_audio_track_with_options(dts_core_passthrough, night_mode),
            Self::Ts(i) => i.primary_audio_track_with_options(dts_core_passthrough, night_mode),
        }
    }

    fn audio_track(
        &self,
        stream_index: Option<u32>,
        dts_core_passthrough: bool,
        night_mode: bool,
    ) -> Option<&MkvTrack> {
        if let Some(idx) = stream_index {
            // Matroska keeps every track in file order, the scanner's index; an MP4 keeps some
            // of its tracks and the index the scanner gave each.
            let track = match self {
                Self::Mkv(i) => i.tracks.get(idx as usize),
                Self::Mp4(i) => i.track_by_stream_index(idx),
                Self::Ts(i) => i.track_by_stream_index(idx),
            };
            if let Some(track) = track
                && track.kind == caramel_core::TrackKind::Audio
                && (track.codec.is_fmp4_compatible()
                    || track.codec.needs_opus_conversion()
                    || (night_mode && track.codec.is_night_mode_decodable()))
            {
                return Some(track);
            }
        }
        self.primary_audio_track(dts_core_passthrough, night_mode)
    }

    fn cues(&self) -> &[CueEntry] {
        match self {
            Self::Mkv(i) => &i.cues,
            Self::Mp4(i) => &i.cues,
            Self::Ts(i) => &i.cues,
        }
    }

    /// Where reading starts for segment 0 (MKV: first Cluster; MP4: unused, sample index 0).
    fn first_cluster_offset(&self) -> Option<u64> {
        match self {
            Self::Mkv(i) => i.first_cluster_offset,
            Self::Mp4(_) | Self::Ts(_) => Some(0),
        }
    }

    fn duration_ms(&self) -> u64 {
        match self {
            Self::Mkv(i) => i.duration_ms,
            Self::Mp4(i) => i.duration_ms,
            Self::Ts(i) => i.duration_ms,
        }
    }

    fn file_size(&self) -> u64 {
        match self {
            Self::Mkv(i) => i.file_size,
            Self::Mp4(i) => i.file_size,
            Self::Ts(i) => i.file_size,
        }
    }

    fn seek_offset_for_ms(&self, ms: u64) -> Option<u64> {
        match self {
            Self::Mkv(i) => i.seek_offset_for_ms(ms),
            Self::Mp4(_) | Self::Ts(_) => Some(0),
        }
    }

    /// Frames of `tracks` for `[start_ms, end_ms)`; `offset` is the MKV Cluster to start
    /// from (ignored for MP4, which seeks each sample directly).
    fn read_frames<R: std::io::Read + std::io::Seek>(
        &self,
        reader: &mut R,
        offset: u64,
        start_ms: u64,
        end_ms: u64,
        tracks: &[u64],
    ) -> CaramelResult<Vec<MkvFrame>> {
        match self {
            Self::Mkv(i) => i.read_frames_from_offset(reader, offset, start_ms, end_ms, tracks),
            Self::Mp4(i) => i.read_frames(reader, start_ms, end_ms, tracks),
            Self::Ts(i) => i.read_frames(reader, start_ms, end_ms, tracks),
        }
    }
}

/// Query string added to every playlist URI of a session that converts its audio to Opus, so
/// players that resolve `media.m3u8`, `init.mp4` and `seg_N.m4s` relatively stay in that mode.
pub const OPUS_AUDIO_QUERY: &str = "?audio=opus";

/// Query string added to every playlist URI of a session that extracts pure DTS 5.1 Core (`dtsc`)
/// from a DTS-HD MA / DTS:X track (`CAR-88`).
pub const DTS_CORE_QUERY: &str = "?dts_core=1";

/// Default target HLS segment duration in seconds (aligned to MKV Cue keyframe boundaries).
pub const DEFAULT_TARGET_SEGMENT_DURATION_SECS: f64 = 4.0;
/// Longest segment aimed for when every frame of the source is a key frame (ProRes).
const ALL_INTRA_SEGMENT_MS: u64 = 2_000;

/// MIME type for HLS playlists (`.m3u8`).
pub const MIME_HLS_PLAYLIST: &str = "application/vnd.apple.mpegurl";

/// MIME type for fMP4 init and media segments (`init.mp4`, `seg_*.m4s`).
pub const MIME_FMP4_SEGMENT: &str = "video/mp4";

/// Configuration for an [`HlsSession`].
#[derive(Clone)]
pub struct HlsConfig {
    /// Target duration for each HLS segment in seconds (actual boundaries align to MKV Cues).
    pub target_segment_duration_secs: f64,
    /// Optional frame/config transform hook (e.g. Dolby Vision Profile 7 → 8.1 RPU rewrite).
    pub transform: Arc<dyn FrameTransform>,
}

impl Default for HlsConfig {
    fn default() -> Self {
        Self {
            target_segment_duration_secs: DEFAULT_TARGET_SEGMENT_DURATION_SECS,
            transform: Arc::new(IdentityTransform),
        }
    }
}

impl HlsConfig {
    /// Sets a custom [`FrameTransform`] hook on this configuration.
    #[must_use]
    pub fn with_transform(mut self, transform: Arc<dyn FrameTransform>) -> Self {
        self.transform = transform;
        self
    }

    /// Enables on-the-fly Dolby Vision Profile 7 → 8.1 RPU conversion & EL stripping.
    #[must_use]
    pub fn with_dv_p7_to_81(mut self) -> Self {
        self.transform = Arc::new(DvProfile7To81Transform::new());
        self
    }
}

/// High-level options for opening an [`HlsSession`] with built-in transforms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HlsOptions {
    /// Target duration for each HLS segment in seconds (actual boundaries align to MKV Cues).
    pub target_segment_duration_secs: f64,
    /// When `true`, enables on-the-fly Dolby Vision Profile 7 → 8.1 RPU rewriting & EL stripping,
    /// automatically detecting the HEVC NAL length prefix size from the track's `hvcC`.
    pub convert_dv_p7_to_81: bool,
    /// Explicit Dolby Vision sanitizer configuration (`CAR-87`: P7 → 8.1, L5 crop fix,
    /// CMv4.0 → CMv2.9 downgrade, or clean HDR10 RPU strip). Takes precedence over
    /// `convert_dv_p7_to_81` when set.
    pub dv_sanitize: Option<DvSanitizeConfig>,
    /// When `true`, an AC-3 / E-AC-3 primary audio track is converted on the fly using
    /// `audio_output_codec` (Opus by default, or AAC-LC / FLAC when selected). The video is
    /// never re-encoded.
    pub audio_to_opus: bool,
    /// Target codec for on-the-fly pure-Rust audio transcoding (`Opus` by default, `Aac` for
    /// Apple TV / Safari / Tizen / webOS, or lossless `Flac` for Hi-Fi / AVR clients).
    pub audio_output_codec: AudioOutputCodec,
    /// When `true`, enables Night Mode / Clear Dialogue DSP (`CAR-89`): converts audio on the fly
    /// into 2.0 stereo (Opus by default, or `audio_output_codec`) with center-channel dialogue
    /// boost (+4.5 dB), surround/LFE attenuation, and soft-knee DRC + limiter. Video is never
    /// re-encoded.
    pub night_mode: bool,
    /// Optional 0-based container stream index of the audio track to remux/transcode.
    /// When `None`, the primary (default or first) fMP4-compatible audio track is selected.
    pub audio_track: Option<u32>,
    /// When `true`, an HDR10+ HEVC track without Dolby Vision gets a Dolby Vision Profile 8.1
    /// RPU generated from its HDR10+ statistics on every frame (for Dolby Vision screens that
    /// cannot read HDR10+). The picture itself is never re-encoded. Ignored for a track that
    /// already carries Dolby Vision or is not HEVC.
    pub hdr10plus_to_dv81: bool,
    /// When `true`, a Dolby Vision HEVC track whose base layer is HDR10 (profile 7 or 8.1)
    /// loses its Dolby Vision layer and gets an HDR10+ SEI generated from the Dolby Vision
    /// Level 1 statistics of every frame (`CAR-91`, Samsung TVs read HDR10+ but not Dolby
    /// Vision). The picture itself is never re-encoded. Any other Dolby Vision profile is
    /// only stripped to its base layer; a track without Dolby Vision is left alone.
    pub dv_to_hdr10plus: bool,
    /// When `true`, allows muxing a DTS / DTS-HD MA / DTS:X track into CMAF/fMP4 (`dtsc`) by
    /// stripping the `EXSS` extension substream on the fly (0 % CPU) to produce standard DTS 5.1
    /// Core frames (`CAR-88`). Defaults to `false` because web browsers cannot decode `dtsc`.
    pub dts_core_passthrough: bool,
    /// When set, the video is decoded and encoded again as 8-bit H.264 (`CAR-18`) for players
    /// that cannot decode the source codec (MPEG-2, 10-bit H.264, HEVC, AV1, VP9). Dolby Vision
    /// and HDR10+ conversions are then off: the output is a plain H.264 picture.
    pub video_transcode: Option<VideoTranscodeTarget>,
}

impl Default for HlsOptions {
    fn default() -> Self {
        Self {
            target_segment_duration_secs: DEFAULT_TARGET_SEGMENT_DURATION_SECS,
            convert_dv_p7_to_81: false,
            dv_sanitize: None,
            audio_to_opus: false,
            audio_output_codec: AudioOutputCodec::Opus,
            night_mode: false,
            audio_track: None,
            hdr10plus_to_dv81: false,
            dv_to_hdr10plus: false,
            dts_core_passthrough: false,
            video_transcode: None,
        }
    }
}

/// Metadata for a single keyframe-aligned HLS segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HlsSegmentInfo {
    /// 0-based segment index.
    pub index: u32,
    /// Inclusive segment start timestamp in milliseconds.
    pub start_ms: u64,
    /// Exclusive segment end timestamp in milliseconds.
    pub end_ms: u64,
    /// Segment duration in seconds.
    pub duration_secs: f64,
    /// Byte offset of the MKV `Cluster` containing this segment's starting keyframe.
    pub cluster_offset: u64,
}

/// State of an active on-the-fly pure-Rust audio transcode inside an [`HlsSession`].
struct OpusAudioState {
    track_number: u64,
    source: AudioSourceConfig,
    layout: OpusLayout,
    night_mode: bool,
    output_codec: AudioOutputCodec,
}

/// Pure-Rust on-the-fly MKV / MP4 → fMP4/HLS remuxing session.
///
/// Opens an MKV file (reading its `Info`, `Tracks`, and `Cues`) or an MP4 file (reading its
/// `moov` sample tables) in sub-millisecond time,
/// and generates HLS playlists, `init.mp4`, and any requested `seg_N.m4s` on demand
/// in pure Rust without spawning external processes or scanning the full file.
pub struct HlsSession {
    path: PathBuf,
    index: SourceIndex,
    tracks: Vec<Fmp4TrackConfig>,
    segments: Vec<HlsSegmentInfo>,
    transform: Arc<dyn FrameTransform>,
    /// Set when the selected audio track is converted to Opus on the fly.
    opus_audio: Option<OpusAudioState>,
    /// Set when the selected audio track is a DTS / DTS-HD track stripped to pure DTS Core (`dtsc`).
    dts_core_track: Option<u64>,
    /// Whether the selected audio track can be served through the Night Mode DSP pipeline.
    supports_night_mode: bool,
    /// Set when the video is transcoded to H.264 on the fly.
    video_transcoder: Option<VideoTranscoder>,
    /// The video to transcode only has key frames (ProRes).
    source_all_intra: bool,
    /// Segment work shared by repeated requests, and the last finished segments.
    segment_jobs: SegmentJobs,
    /// How long the last segments took to prepare, for the Active Streams page (`CAR-114`).
    preparations: std::sync::Mutex<std::collections::VecDeque<SegmentPreparation>>,
}

/// Most segment preparation times an [`HlsSession`] remembers.
const MAX_PREPARATIONS: usize = 16;

/// Seconds one segment spent in audio and video conversion.
#[derive(Debug, Clone, Copy, Default)]
struct PreparationSplit {
    audio_secs: Option<f64>,
    video_secs: Option<f64>,
}

/// How long one segment took to prepare (remux, audio or video conversion).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentPreparation {
    /// 0-based segment index.
    pub index: u32,
    /// Seconds of film in the segment.
    pub media_secs: f64,
    /// Seconds spent preparing it (without the wait for a video conversion turn).
    pub prep_secs: f64,
    /// Part of `prep_secs` spent converting the audio, when it is converted.
    pub audio_secs: Option<f64>,
    /// Part of `prep_secs` spent converting the video, when it is converted.
    pub video_secs: Option<f64>,
    /// When the preparation finished.
    pub finished_at: std::time::Instant,
}

impl HlsSession {
    /// Opens an MKV file with default [`HlsConfig`].
    pub fn open(path: &Path) -> CaramelResult<Self> {
        Self::open_with_config(path, HlsConfig::default())
    }

    /// Opens an MKV file with a custom [`FrameTransform`] and default target segment duration.
    pub fn open_with_transform(
        path: &Path,
        transform: Arc<dyn FrameTransform>,
    ) -> CaramelResult<Self> {
        Self::open_with_config(path, HlsConfig::default().with_transform(transform))
    }

    /// Opens an MKV file with high-level [`HlsOptions`] (such as on-the-fly Dolby Vision
    /// Profile 7 → 8.1 conversion with automatic `hvcC` NAL length size detection).
    pub fn open_with_options(path: &Path, options: HlsOptions) -> CaramelResult<Self> {
        Self::open_with_options_and_cues(path, options, None)
    }

    /// Opens an MKV/MP4 file with high-level [`HlsOptions`] and optional pre-loaded MKV `Cues`
    /// from SQLite so multi-gigabyte MKV files skip tail seeks on playback start.
    pub fn open_with_options_and_cues(
        path: &Path,
        options: HlsOptions,
        cached_cues: Option<&[MkvCuePoint]>,
    ) -> CaramelResult<Self> {
        let index = SourceIndex::open_with_cached_cues(path, cached_cues)?;
        let mut generated_dv_config = None;
        let dv_sanitize = options
            .dv_sanitize
            .or_else(|| options.convert_dv_p7_to_81.then(DvSanitizeConfig::p7_to_81));
        let transform: Arc<dyn FrameTransform> = if options.video_transcode.is_some() {
            // A transcoded picture is plain H.264: no Dolby Vision metadata to rewrite.
            Arc::new(IdentityTransform)
        } else if options.dv_to_hdr10plus
            && let Some(dv_transform) = dv_to_hdr10plus_setup(&index)
        {
            dv_transform
        } else if let Some(cfg) = dv_sanitize {
            let dv_transform = index
                .primary_video_track()
                .map(|v| DvSanitizeTransform::from_hvcc(&v.codec_private, cfg))
                .unwrap_or_else(|| DvSanitizeTransform::new(cfg));
            Arc::new(dv_transform)
        } else if options.hdr10plus_to_dv81
            && let Some((dv_transform, record)) = hdr10plus_to_dv_setup(path, &index)
        {
            generated_dv_config = Some(record);
            Arc::new(dv_transform)
        } else {
            Arc::new(IdentityTransform)
        };
        Self::from_index(
            path,
            index,
            options.target_segment_duration_secs,
            transform,
            options.audio_to_opus,
            options.audio_output_codec,
            options.dts_core_passthrough,
            options.night_mode,
            options.audio_track,
            generated_dv_config,
            options.video_transcode,
        )
    }

    /// Opens an MKV file with on-the-fly Dolby Vision Profile 7 → 8.1 conversion enabled.
    pub fn open_with_dv_p7_to_81(path: &Path) -> CaramelResult<Self> {
        Self::open_with_options(
            path,
            HlsOptions {
                convert_dv_p7_to_81: true,
                ..HlsOptions::default()
            },
        )
    }

    /// Opens an MKV file with a custom [`HlsConfig`] (e.g. custom target duration or [`FrameTransform`]).
    pub fn open_with_config(path: &Path, config: HlsConfig) -> CaramelResult<Self> {
        let index = SourceIndex::open(path)?;
        Self::from_index(
            path,
            index,
            config.target_segment_duration_secs,
            config.transform,
            false,
            AudioOutputCodec::Opus,
            false,
            false,
            None,
            None,
            None,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "built once from the parsed index; a params struct would only wrap this call"
    )]
    fn from_index(
        path: &Path,
        index: SourceIndex,
        target_segment_duration_secs: f64,
        transform: Arc<dyn FrameTransform>,
        audio_to_opus: bool,
        audio_output_codec: AudioOutputCodec,
        dts_core_passthrough: bool,
        night_mode: bool,
        audio_track: Option<u32>,
        generated_dv_config: Option<Vec<u8>>,
        video_transcode: Option<VideoTranscodeTarget>,
    ) -> CaramelResult<Self> {
        let mut tracks = Vec::new();
        let mut next_track_id = 1u32;
        let mut video_transcoder = None;
        let mut source_all_intra = false;

        if let Some(target) = video_transcode {
            let video = index.transcodable_video_track().ok_or_else(|| {
                CaramelError::Validation("no video track can be transcoded".into())
            })?;
            let offset = index.first_cluster_offset().ok_or_else(|| {
                CaramelError::Validation("video track has no readable frames".into())
            })?;
            let file = MediaReader::open(path)?;
            let mut reader = TrackedReader::with_capacity(64 * 1024, file);
            // Five seconds from the first key frame, wherever the film's clock starts (a cut
            // or recorded file can begin minutes after zero).
            let (probe_offset, probe_start_ms) = first_cue(&index).unwrap_or((offset, 0));
            let first_packets = index.read_frames(
                &mut reader,
                probe_offset,
                probe_start_ms,
                // Five seconds of 4K ProRes would be 700 MB, and its first frame is enough.
                probe_start_ms.saturating_add(if video.codec == MkvCodec::ProRes {
                    250
                } else {
                    5_000
                }),
                &[video.track_number],
            )?;
            let transcoder = VideoTranscoder::new(video, &first_packets, target)?;
            let (width, height) = transcoder.output_size();
            source_all_intra = video.codec == MkvCodec::ProRes;
            let mut output = video.clone();
            output.codec = MkvCodec::H264;
            output.codec_private = transcoder.avcc().to_vec();
            output.width = Some(width);
            output.height = Some(height);
            output.dv_config = None;
            output.default_duration_ns = Some(transcoder.frame_duration_ns());
            tracks.push(Fmp4TrackConfig::from_mkv_track(&output, next_track_id)?);
            next_track_id += 1;
            video_transcoder = Some(transcoder);
        } else if let Some(video) = index.primary_video_track() {
            let mut config = Fmp4TrackConfig::from_mkv_track(video, next_track_id)?;
            // VP9 carries no mandatory configuration record, and Matroska's optional
            // `CodecPrivate` uses its own feature-list format (not `vpcC`): read it off the first
            // key frame. Only an MP4 `vp09` entry already holds a real `vpcC`.
            let from_mkv = matches!(index, SourceIndex::Mkv(_));
            if video.codec == MkvCodec::Vp9 && (from_mkv || !is_valid_vpcc(&config.codec_private)) {
                config.codec_private = vp9_vpcc_from_first_keyframe(path, &index, video)
                    .ok_or_else(|| {
                        CaramelError::Validation("VP9 track has no readable key frame".into())
                    })?;
            }
            if let Some(record) = generated_dv_config {
                // The transform adds a Dolby Vision RPU to every frame: describe the output.
                config.dv_config = Some(record);
            }
            tracks.push(config);
            next_track_id += 1;
        }
        let allow_audio_transcode = night_mode || audio_output_codec != AudioOutputCodec::Opus;
        let mut audio_bit_depth: Option<u16> = None;
        let mut audio_codec_delay_ns = 0u64;
        let mut always_converted = false;
        if let Some(audio) =
            index.audio_track(audio_track, dts_core_passthrough, allow_audio_transcode)
        {
            audio_bit_depth = audio.bit_depth;
            audio_codec_delay_ns = audio.codec_delay_ns;
            always_converted = audio.codec.needs_opus_conversion();
            tracks.push(Fmp4TrackConfig::from_mkv_track_with_transcode(
                audio,
                next_track_id,
                allow_audio_transcode || always_converted,
            )?);
        }

        if tracks.is_empty() {
            return Err(CaramelError::Validation(
                "MKV contains no fMP4-compatible video or audio tracks".into(),
            ));
        }

        let mut target_ms = (target_segment_duration_secs.max(1.0) * 1000.0).round() as u64;
        if source_all_intra {
            // Every ProRes frame is a key frame and weighs megabytes: short segments keep the
            // memory one takes, and the wait for the first one, down.
            target_ms = target_ms.min(ALL_INTRA_SEGMENT_MS);
        }
        let segments = build_segment_table(
            index.cues(),
            index.first_cluster_offset(),
            index.duration_ms(),
            target_ms,
        )?;

        let mut opus_audio = None;
        let mut supports_night_mode = false;
        let transcode_requested =
            audio_to_opus || night_mode || audio_output_codec != AudioOutputCodec::Opus;
        if let Some(audio) = tracks.iter_mut().find(|t| {
            t.kind == caramel_core::TrackKind::Audio
                && (t.codec.is_night_mode_decodable() || t.codec.needs_opus_conversion())
        }) {
            if matches!(audio.codec, MkvCodec::Ac3 | MkvCodec::Eac3) {
                // Matroska carries no `dac3`/`dec3`: describe the real layout from the first
                // syncframe, otherwise players assume stereo (5.1 shown as 2.0).
                // If no syncframe is found early in the file, fall back to the container's
                // channel count so the conversion still happens (decoding is per segment anyway).
                let eac3 = audio.codec == MkvCodec::Eac3;
                let ac3 = probe_first_ac3_access_unit(path, &index, &segments, audio)
                    .unwrap_or_else(|| {
                        Ac3Config::from_container(audio.channels, audio.sample_rate, eac3)
                    });
                if audio.codec_private.is_empty() {
                    audio.codec_private.clone_from(&ac3.specific_box);
                }
                audio.channels = ac3.channels;
                supports_night_mode = ac3.channels >= 1;
                if night_mode
                    || (transcode_requested
                        && (audio_output_codec != AudioOutputCodec::Opus
                            || ac3.sample_rate == OPUS_SAMPLE_RATE))
                {
                    let source = AudioSourceConfig {
                        codec: audio.codec.clone(),
                        codec_private: audio.codec_private.clone(),
                        sample_rate: ac3.sample_rate,
                        channels: ac3.channels,
                        bit_depth: audio_bit_depth,
                        timeline_origin_ns: None,
                        codec_delay_ns: audio_codec_delay_ns,
                    };
                    let layout = if night_mode {
                        OpusLayout::stereo()
                    } else {
                        OpusLayout::for_source(ac3.acmod, ac3.lfeon)
                    };
                    configure_transcoded_audio_track(audio, &source, &layout, audio_output_codec);
                    opus_audio = Some(OpusAudioState {
                        track_number: audio.mkv_track_number,
                        source,
                        layout,
                        night_mode,
                        output_codec: audio_output_codec,
                    });
                }
            } else if always_converted {
                // Every sound but AAC and Dolby Digital (Plus): always transcoded (Opus, AAC-LC, or
                // lossless FLAC), unless a device asked for the DTS Core as is (`dts_core=1`,
                // outside Night Mode and explicit FLAC/AAC transcode).
                supports_night_mode = true;
                let passthrough = audio.codec == MkvCodec::Dts
                    && dts_core_passthrough
                    && !night_mode
                    && audio_output_codec == AudioOutputCodec::Opus;
                if !passthrough {
                    let (sample_rate, channels) = if audio.codec == MkvCodec::Dts {
                        // The Core is what gets decoded: its layout, not the container's
                        // (a DTS-HD MA 7.1 track has a 5.1 Core).
                        probe_first_dts_access_unit(path, &index, &segments, audio)
                            .map_or((audio.sample_rate, audio.channels), |cfg| {
                                (cfg.sample_rate, cfg.channels)
                            })
                    } else {
                        (audio.sample_rate, audio.channels)
                    };
                    // Vorbis and Opus packets do not all last the same time: no grid to snap to.
                    // An MP4 file gives the exact place of ALAC and PCM sound: no need for one.
                    let exact = matches!(index, SourceIndex::Mp4(_))
                        && (audio.codec == MkvCodec::Alac || audio.codec.is_pcm());
                    let on_frame_grid =
                        !exact && !matches!(audio.codec, MkvCodec::Vorbis | MkvCodec::Opus);
                    let timeline_origin_ns = if on_frame_grid {
                        probe_first_frame_pts(path, &index, &segments, audio)
                    } else {
                        None
                    };
                    let source = AudioSourceConfig {
                        codec: audio.codec.clone(),
                        codec_private: audio.codec_private.clone(),
                        sample_rate,
                        channels: audio.channels,
                        bit_depth: audio_bit_depth,
                        timeline_origin_ns,
                        codec_delay_ns: audio_codec_delay_ns,
                    };
                    let layout = if night_mode {
                        OpusLayout::stereo()
                    } else {
                        layout_for_channel_count(channels, audio_output_codec)
                    };
                    configure_transcoded_audio_track(audio, &source, &layout, audio_output_codec);
                    opus_audio = Some(OpusAudioState {
                        track_number: audio.mkv_track_number,
                        source,
                        layout,
                        night_mode,
                        output_codec: audio_output_codec,
                    });
                }
            } else {
                // AAC (1..=8 ch via rusty_aac): copied, unless for Night Mode 2.0 or an explicit
                // lossless output.
                supports_night_mode = audio.channels >= 1;
                let should_transcode = night_mode && supports_night_mode
                    || matches!(
                        audio_output_codec,
                        AudioOutputCodec::Flac | AudioOutputCodec::Lpcm
                    );
                if should_transcode {
                    // Matroska rounds block timestamps to the millisecond, so AAC frames (1024
                    // samples, 21.33 ms) of two segments would join up to half a millisecond off
                    // (CAR-293). Snap to their grid.
                    let timeline_origin_ns = probe_first_frame_pts(path, &index, &segments, audio);
                    let source = AudioSourceConfig {
                        codec: audio.codec.clone(),
                        codec_private: audio.codec_private.clone(),
                        sample_rate: audio.sample_rate,
                        channels: audio.channels,
                        bit_depth: audio_bit_depth,
                        timeline_origin_ns,
                        codec_delay_ns: audio_codec_delay_ns,
                    };
                    let layout = if night_mode {
                        OpusLayout::stereo()
                    } else {
                        layout_for_channel_count(audio.channels, audio_output_codec)
                    };
                    configure_transcoded_audio_track(audio, &source, &layout, audio_output_codec);
                    opus_audio = Some(OpusAudioState {
                        track_number: audio.mkv_track_number,
                        source,
                        layout,
                        night_mode,
                        output_codec: audio_output_codec,
                    });
                }
            }
        }

        let mut dts_core_track = None;
        if let Some(audio) = tracks.iter_mut().find(|t| t.codec == MkvCodec::Dts) {
            let dts_cfg = probe_first_dts_access_unit(path, &index, &segments, audio)
                .unwrap_or_else(|| DtsConfig::from_container(audio.channels, audio.sample_rate));
            audio.codec_private = dts_cfg.specific_box;
            audio.channels = dts_cfg.channels;
            audio.sample_rate = dts_cfg.sample_rate;
            audio.timescale = dts_cfg.sample_rate;
            audio.default_duration_ticks = dts_cfg.samples_per_frame;
            dts_core_track = Some(audio.mkv_track_number);
        }

        Ok(Self {
            path: path.to_path_buf(),
            index,
            tracks,
            segments,
            transform,
            opus_audio,
            dts_core_track,
            supports_night_mode,
            video_transcoder,
            source_all_intra,
            segment_jobs: SegmentJobs::default(),
            preparations: std::sync::Mutex::default(),
        })
    }

    /// The last segment preparation times, oldest first (at most 16).
    #[must_use]
    pub fn recent_preparations(&self) -> Vec<SegmentPreparation> {
        self.preparations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .copied()
            .collect()
    }

    fn note_preparation(&self, index: u32, prep_secs: f64, split: PreparationSplit) {
        let Some(seg) = self.segments.get(index as usize) else {
            return;
        };
        let mut log = self
            .preparations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if log.len() >= MAX_PREPARATIONS {
            log.pop_front();
        }
        log.push_back(SegmentPreparation {
            index,
            media_secs: seg.duration_secs,
            prep_secs,
            audio_secs: split.audio_secs,
            video_secs: split.video_secs,
            finished_at: std::time::Instant::now(),
        });
    }

    /// Returns the underlying parsed [`MkvIndex`] (`None` for an MP4 or MPEG-TS source).
    pub fn mkv_index(&self) -> Option<&MkvIndex> {
        match &self.index {
            SourceIndex::Mkv(i) => Some(i),
            SourceIndex::Mp4(_) | SourceIndex::Ts(_) => None,
        }
    }

    /// Returns the resolved fMP4 track configurations.
    pub fn tracks(&self) -> &[Fmp4TrackConfig] {
        &self.tracks
    }

    /// Returns the keyframe-aligned HLS segment table.
    pub fn segments(&self) -> &[HlsSegmentInfo] {
        &self.segments
    }

    /// Builds an HLS v7 master playlist (`master.m3u8`).
    pub fn build_master_playlist(&self, media_playlist_uri: &str) -> String {
        self.build_master_playlist_with_night_mode(media_playlist_uri, false, None, None)
    }

    /// Builds an HLS v7 master playlist (`master.m3u8`), optionally advertising a virtual
    /// Night Mode / Clear Dialogue `#EXT-X-MEDIA:TYPE=AUDIO` rendition pointing to `?night=1`
    /// so web HLS players surface it automatically in their native audio-track menu.
    pub fn build_master_playlist_with_night_mode(
        &self,
        media_playlist_uri: &str,
        advertise_night_mode: bool,
        night_mode_label: Option<&str>,
        night_mode_language: Option<&str>,
    ) -> String {
        let codecs = self
            .tracks
            .iter()
            .map(Fmp4TrackConfig::rfc6381_codec_string)
            .collect::<Vec<_>>()
            .join(",");

        let bandwidth = estimate_bandwidth_bps(self.index.file_size(), self.index.duration_ms());
        let resolution_attr = self
            .tracks
            .iter()
            .find(|t| t.kind == caramel_core::TrackKind::Video)
            .map(|v| format!(",RESOLUTION={}x{}", v.width, v.height))
            .unwrap_or_default();

        // Dolby Vision that an HDR10 / HLG decoder can also play (profile 8, after the
        // transform if there is one) is announced as Apple's HLS specification and Jellyfin
        // do: the base HEVC codec in CODECS, Dolby Vision in SUPPLEMENTAL-CODECS. A player
        // with a Dolby Vision decoder then uses it; any other one plays the HDR base layer.
        let dolby_vision_attr = self
            .output_dolby_vision_signal()
            .map(|dv| {
                format!(
                    ",SUPPLEMENTAL-CODECS=\"{}\",VIDEO-RANGE={}",
                    dv.supplemental_codecs, dv.video_range
                )
            })
            .unwrap_or_default();

        let variant_uri = append_query_to_uri(media_playlist_uri, self.uri_query_params());
        let include_night_rendition =
            advertise_night_mode && self.supports_night_mode && !self.is_night_mode();

        let mut out = String::with_capacity(384);
        out.push_str("#EXTM3U\n");
        out.push_str("#EXT-X-VERSION:7\n");
        out.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
        let audio_group_attr = if include_night_rendition {
            let night_uri = append_query_to_uri(&variant_uri, "night=1");
            // Both values come from the media file (track language): they must stay inside
            // their quoted attribute, whatever the file says.
            let label =
                quoted_attribute_text(night_mode_label.unwrap_or("Audio — Mode Nuit (2.0)"));
            let lang_attr = night_mode_language
                .map(str::trim)
                .filter(|s| !s.eq_ignore_ascii_case("und") && is_language_tag(s))
                .map(|l| format!(",LANGUAGE=\"{l}\""))
                .unwrap_or_default();
            out.push_str(
                "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"Original\",DEFAULT=YES,AUTOSELECT=YES\n",
            );
            let _ = writeln!(
                out,
                "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"{label}\"{lang_attr},DEFAULT=NO,AUTOSELECT=NO,URI=\"{night_uri}\""
            );
            ",AUDIO=\"audio\""
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "#EXT-X-STREAM-INF:BANDWIDTH={bandwidth}{resolution_attr},CODECS=\"{codecs}\"{dolby_vision_attr}{audio_group_attr}"
        );
        out.push_str(&variant_uri);
        out.push('\n');
        out
    }

    /// How the Dolby Vision video track, as this session outputs it, is announced in HLS.
    fn output_dolby_vision_signal(&self) -> Option<DolbyVisionHlsSignal> {
        let video = self
            .tracks
            .iter()
            .find(|t| t.kind == caramel_core::TrackKind::Video)?;
        let source = video.dv_config.clone()?;
        let output = self
            .transform
            .transform_codec_config(caramel_core::TrackKind::Video, source)
            .ok()?;
        dolby_vision_hls_signal(&output)
    }

    /// Returns `true` when this session turns a Dolby Vision Profile 7 video into 8.1 on the
    /// fly, whether asked for or chosen on its own (`CAR-333`). A transcoded picture carries no
    /// Dolby Vision, so it never does.
    #[must_use]
    pub fn converts_dv_p7_to_81(&self) -> bool {
        let Some(source) = self
            .tracks
            .iter()
            .find(|t| t.kind == caramel_core::TrackKind::Video)
            .and_then(|v| v.dv_config.clone())
        else {
            return false;
        };
        if super::dv_hdr10plus::dv_profile_and_compatibility(&source).map(|(p, _)| p) != Some(7) {
            return false;
        }
        self.transform
            .transform_codec_config(caramel_core::TrackKind::Video, source)
            .ok()
            .and_then(|out| super::dv_hdr10plus::dv_profile_and_compatibility(&out))
            .is_some_and(|(profile, _)| profile == 8)
    }

    /// Bytes of the source file behind segment `index` (from its cluster to the next
    /// segment's), about what the prepared segment will hold in memory. The last segment
    /// reuses the size of the one before it. `None` for an MP4: its cues hold sample
    /// numbers, not byte offsets, so the caller falls back to its default.
    #[must_use]
    pub fn segment_source_bytes(&self, index: u32) -> Option<u64> {
        if !matches!(self.index, SourceIndex::Mkv(_)) {
            return None;
        }
        let at = usize::try_from(index).ok()?;
        let span = |i: usize| -> Option<u64> {
            let start = self.segments.get(i)?.cluster_offset;
            let end = self.segments.get(i.checked_add(1)?)?.cluster_offset;
            end.checked_sub(start)
        };
        span(at).or_else(|| span(at.checked_sub(1)?))
    }

    /// Returns `true` when the video is decoded and encoded again as H.264 (`CAR-18`).
    #[must_use]
    pub fn transcodes_video(&self) -> bool {
        self.video_transcoder.is_some()
    }

    /// The H.264 encoder of a video transcode (`software`, `VideoToolbox`), `None` when the
    /// video is copied as it is.
    #[must_use]
    pub fn video_encoder(&self) -> Option<&'static str> {
        self.video_transcoder.as_ref().map(|t| t.backend().name())
    }

    /// Returns `true` when this session converts its selected audio track on the fly.
    #[must_use]
    pub fn converts_audio_to_opus(&self) -> bool {
        self.opus_audio.is_some()
    }

    /// Returns the active on-the-fly audio output codec (`Opus`, `Aac`, `Flac` or `Lpcm`), if any.
    #[must_use]
    pub fn output_audio_codec(&self) -> Option<AudioOutputCodec> {
        self.opus_audio.as_ref().map(|a| a.output_codec)
    }

    /// Returns `true` when this session extracts pure DTS Core (`dtsc`) from a DTS/DTS-HD track.
    #[must_use]
    pub fn extracts_dts_core(&self) -> bool {
        self.dts_core_track.is_some()
    }

    /// Returns `true` when Night Mode / Clear Dialogue DSP is active on this session.
    #[must_use]
    pub fn is_night_mode(&self) -> bool {
        self.opus_audio.as_ref().is_some_and(|a| a.night_mode)
    }

    /// Returns `true` when this session's audio track is eligible for Night Mode DSP.
    #[must_use]
    pub fn supports_night_mode(&self) -> bool {
        self.supports_night_mode
    }

    /// Query key/value pairs (without leading `?`) to propagate in playlist URIs.
    fn uri_query_params(&self) -> &'static str {
        match &self.opus_audio {
            Some(audio) if audio.night_mode => match audio.output_codec {
                AudioOutputCodec::Opus => "night=1",
                AudioOutputCodec::Aac => "night=1&audio_codec=aac",
                AudioOutputCodec::Flac => "night=1&audio_codec=flac",
                AudioOutputCodec::Lpcm => "night=1&audio_codec=lpcm",
            },
            Some(audio) => match audio.output_codec {
                AudioOutputCodec::Opus => "audio=opus",
                AudioOutputCodec::Aac => "audio_codec=aac",
                AudioOutputCodec::Flac => "audio_codec=flac",
                AudioOutputCodec::Lpcm => "audio_codec=lpcm",
            },
            None if self.dts_core_track.is_some() => "dts_core=1",
            None => "",
        }
    }

    /// Builds an HLS v7 VOD media playlist (`media.m3u8`) referencing `init_uri` and `seg_{i}.m4s`.
    pub fn build_media_playlist(&self, init_uri: &str, segment_uri_prefix: &str) -> String {
        let max_dur = self
            .segments
            .iter()
            .map(|s| s.duration_secs)
            .fold(1.0f64, f64::max)
            .ceil() as u64;

        let mut out = String::with_capacity(256 + self.segments.len() * 48);
        out.push_str("#EXTM3U\n");
        out.push_str("#EXT-X-VERSION:7\n");
        let _ = writeln!(out, "#EXT-X-TARGETDURATION:{max_dur}");
        out.push_str("#EXT-X-MEDIA-SEQUENCE:0\n");
        out.push_str("#EXT-X-PLAYLIST-TYPE:VOD\n");
        out.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
        let query = self.uri_query_params();
        let resolved_init = append_query_to_uri(init_uri, query);
        let _ = writeln!(out, "#EXT-X-MAP:URI=\"{resolved_init}\"");

        for seg in &self.segments {
            let _ = writeln!(out, "#EXTINF:{:.3},", seg.duration_secs);
            let seg_uri =
                append_query_to_uri(&format!("{segment_uri_prefix}seg_{}.m4s", seg.index), query);
            let _ = writeln!(out, "{seg_uri}");
        }

        out.push_str("#EXT-X-ENDLIST\n");
        out
    }

    /// Generates the CMAF/fMP4 initialization segment (`init.mp4`).
    pub fn generate_init_segment(&self) -> CaramelResult<Vec<u8>> {
        build_init_segment(
            &self.tracks,
            self.index.duration_ms(),
            self.transform.as_ref(),
        )
    }

    /// Generates the CMAF/fMP4 media segment (`seg_{segment_index}.m4s`) on demand
    /// by seeking directly to the segment's MKV Cue cluster.
    ///
    /// A session that transcodes its video does not wait for the server's transcode turn here:
    /// [`serve_hls_segment_session`] does, and can also stop the work half-way.
    pub fn generate_media_segment(&self, segment_index: u32) -> CaramelResult<Vec<u8>> {
        self.generate_media_segment_cancellable(segment_index, &AtomicBool::new(false))
    }

    /// Like [`Self::generate_media_segment`], giving up as soon as `cancel` is set (the
    /// request was dropped: the player seeked elsewhere or was closed).
    pub fn generate_media_segment_cancellable(
        &self,
        segment_index: u32,
        cancel: &AtomicBool,
    ) -> CaramelResult<Vec<u8>> {
        self.generate_media_segment_timed(segment_index, cancel)
            .map(|(bytes, _)| bytes)
    }

    /// [`Self::generate_media_segment_cancellable`], with the time spent converting the
    /// audio and the video (Settings › Active Streams).
    fn generate_media_segment_timed(
        &self,
        segment_index: u32,
        cancel: &AtomicBool,
    ) -> CaramelResult<(Vec<u8>, PreparationSplit)> {
        let mut split = PreparationSplit::default();
        check_cancelled(cancel)?;
        let seg = self.segments.get(segment_index as usize).ok_or_else(|| {
            CaramelError::NotFound(format!("HLS segment index {segment_index} out of range"))
        })?;

        let is_last = (segment_index as usize) + 1 == self.segments.len();
        // For the final segment, allow trailing frames slightly past header duration_ms.
        let read_end_ms = if is_last { u64::MAX } else { seg.end_ms };

        let opus_track = self.opus_audio.as_ref().map(|a| a.track_number);
        let video_transcode_track = self.video_transcoder.as_ref().map(|_| {
            self.tracks
                .iter()
                .find(|t| t.kind == caramel_core::TrackKind::Video)
                .map_or(0, |t| t.mkv_track_number)
        });
        let track_numbers: Vec<u64> = self
            .tracks
            .iter()
            .map(|t| t.mkv_track_number)
            .filter(|n| Some(*n) != opus_track && Some(*n) != video_transcode_track)
            .collect();
        let file = MediaReader::open(&self.path)?;
        let mut reader = TrackedReader::with_capacity(64 * 1024, file);

        let mut frames = self.index.read_frames(
            &mut reader,
            seg.cluster_offset,
            seg.start_ms,
            read_end_ms,
            &track_numbers,
        )?;

        if let (Some(transcoder), Some(track)) = (&self.video_transcoder, video_transcode_track) {
            // Read a little past the end: open-GOP pictures shown at the end of this segment
            // come after the next key frame in decode order (not in ProRes: all key frames).
            let past_end_ms = if self.source_all_intra { 0 } else { 2_000 };
            let source = self.index.read_frames(
                &mut reader,
                seg.cluster_offset,
                seg.start_ms,
                read_end_ms.saturating_add(past_end_ms),
                &[track],
            )?;
            let end_ns = if is_last {
                u64::MAX
            } else {
                seg.end_ms.saturating_mul(1_000_000)
            };
            let started = std::time::Instant::now();
            frames.extend(transcoder.transcode_segment(
                &source,
                seg.start_ms.saturating_mul(1_000_000),
                end_ns,
                cancel,
            )?);
            split.video_secs = Some(started.elapsed().as_secs_f64());
        }

        if let Some(opus) = &self.opus_audio {
            // The audio conversion is the slow part on a NAS: skip it for nobody.
            check_cancelled(cancel)?;
            // Decode a little audio before the segment too, to warm the encoder up.
            let (src_start, src_end) =
                source_window_ms_for_codec(seg.start_ms, read_end_ms, opus.output_codec);
            let offset = self
                .index
                .seek_offset_for_ms(src_start)
                .unwrap_or(seg.cluster_offset);
            let source = self.index.read_frames(
                &mut reader,
                offset,
                src_start,
                src_end,
                &[opus.track_number],
            )?;
            let started = std::time::Instant::now();
            frames.extend(transcode_segment_with_codec(
                &source,
                opus.track_number,
                &opus.source,
                &opus.layout,
                seg.start_ms,
                read_end_ms,
                opus.night_mode,
                opus.output_codec,
            )?);
            split.audio_secs = Some(started.elapsed().as_secs_f64());
        }

        if let Some(dts_track) = self.dts_core_track {
            // Strip EXSS extension substreams in-place (0 % CPU, zero allocation) so every
            // muxed sample is a pure DTS 5.1 Core frame.
            for frame in &mut frames {
                if frame.track_number == dts_track
                    && let Some(core_len) = dts::extract_dts_core(&frame.data).map(<[u8]>::len)
                {
                    frame.data.truncate(core_len);
                }
            }
        }

        check_cancelled(cancel)?;
        build_media_segment(&self.tracks, frames, segment_index, self.transform.as_ref())
            .map(|bytes| (bytes, split))
    }
}

fn cancelled_error() -> CaramelError {
    CaramelError::Internal(crate::remux::video_transcode::CANCELLED.into())
}

fn check_cancelled(cancel: &AtomicBool) -> CaramelResult<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(cancelled_error())
    } else {
        Ok(())
    }
}

/// Picks the output surround/stereo layout for a decoded channel count: 7.1 (and 6.1, spread to
/// 7.1 when decoded) stays 7.1 unless the output codec stops at 5.1 (AAC-LC).
fn layout_for_channel_count(channels: u16, output_codec: AudioOutputCodec) -> OpusLayout {
    match channels {
        7.. if output_codec.keeps_7_1() => OpusLayout::seven_one(),
        6.. => OpusLayout::for_source(7, true),
        5 => OpusLayout::for_source(7, false),
        1 => OpusLayout::for_source(1, false),
        _ => OpusLayout::stereo(),
    }
}

/// Rewrites an [`Fmp4TrackConfig`] to describe the pure-Rust transcoded output stream
/// (`Opus` + `dOps`, `mp4a` + `esds`, lossless `fLaC` + `dfLa`, or lossless `ipcm` + `pcmC`).
fn configure_transcoded_audio_track(
    audio: &mut Fmp4TrackConfig,
    source: &AudioSourceConfig,
    layout: &OpusLayout,
    output_codec: AudioOutputCodec,
) {
    let channels = u16::from(layout.channels);
    audio.channels = channels;
    // The converter drops the source's priming samples itself (CAR-285).
    audio.priming_ticks = 0;
    audio.sample_rate = OPUS_SAMPLE_RATE;
    audio.timescale = OPUS_SAMPLE_RATE;
    match output_codec {
        AudioOutputCodec::Opus => {
            audio.codec = MkvCodec::Opus;
            audio.codec_private = layout.dops();
            audio.default_duration_ticks = OPUS_FRAME_SAMPLES as u32;
        }
        AudioOutputCodec::Aac => {
            audio.codec = MkvCodec::Aac;
            audio.codec_private = aac_lc_config_bytes(OPUS_SAMPLE_RATE, channels);
            audio.default_duration_ticks = AAC_FRAME_SAMPLES as u32;
        }
        AudioOutputCodec::Flac => {
            audio.codec = MkvCodec::Flac;
            audio.codec_private =
                flac_dfla_payload(OPUS_SAMPLE_RATE, channels, flac_bits_per_sample(source));
            audio.default_duration_ticks = FLAC_BLOCK_SAMPLES as u32;
        }
        AudioOutputCodec::Lpcm => {
            audio.codec = MkvCodec::PcmIntLe;
            audio.codec_private = lpcm_pcmc_payload(lpcm_bits_per_sample(source));
            audio.default_duration_ticks = LPCM_FRAME_SAMPLES as u32;
        }
    }
}

/// Reads the first access unit of a DTS / DTS-HD track and parses its DTS Core header to build
/// the `ddts` box. Returns `None` if no valid DTS Core syncframe is found early in the file.
fn probe_first_dts_access_unit(
    path: &Path,
    index: &SourceIndex,
    segments: &[HlsSegmentInfo],
    track: &Fmp4TrackConfig,
) -> Option<DtsConfig> {
    let first = segments.first()?;
    let offset = index.first_cluster_offset().unwrap_or(first.cluster_offset);
    let file = MediaReader::open(path).ok()?;
    let mut reader = TrackedReader::with_capacity(64 * 1024, file);
    let frames = index
        .read_frames(
            &mut reader,
            offset,
            0,
            first.start_ms.saturating_add(2_000),
            &[track.mkv_track_number],
        )
        .ok()?;
    frames
        .iter()
        .take(8)
        .find_map(|f| dts::parse_access_unit(&f.data))
}

/// Timestamp of the first frame of `track`, read from the first cluster.
fn probe_first_frame_pts(
    path: &Path,
    index: &SourceIndex,
    segments: &[HlsSegmentInfo],
    track: &Fmp4TrackConfig,
) -> Option<u64> {
    let first = segments.first()?;
    let offset = index.first_cluster_offset().unwrap_or(first.cluster_offset);
    let file = MediaReader::open(path).ok()?;
    let mut reader = TrackedReader::with_capacity(64 * 1024, file);
    let frames = index
        .read_frames(
            &mut reader,
            offset,
            0,
            first.start_ms.saturating_add(2_000),
            &[track.mkv_track_number],
        )
        .ok()?;
    frames.iter().map(|f| f.pts_ns).min()
}

/// Reads the first access unit of an AC-3 / E-AC-3 track and parses its syncframe header.
/// Returns `None` (keeping the container's values) if it cannot be read or parsed.
fn probe_first_ac3_access_unit(
    path: &Path,
    index: &SourceIndex,
    segments: &[HlsSegmentInfo],
    track: &Fmp4TrackConfig,
) -> Option<Ac3Config> {
    let first = segments.first()?;
    let offset = index.first_cluster_offset().unwrap_or(first.cluster_offset);
    let file = MediaReader::open(path).ok()?;
    let mut reader = TrackedReader::with_capacity(64 * 1024, file);
    let frames = index
        .read_frames(
            &mut reader,
            offset,
            0,
            first.start_ms.saturating_add(2_000),
            &[track.mkv_track_number],
        )
        .ok()?;
    let eac3 = track.codec == MkvCodec::Eac3;
    frames
        .iter()
        .take(8)
        .find_map(|f| parse_access_unit(&f.data, eac3))
}

/// Where segment 0 starts: byte offset and timestamp of the first key frame the index knows
/// (`None` without any). Probes read from there, not from the top of the file: when the
/// first cue is minutes in, everything before it would be loaded in memory for nothing.
fn first_cue(index: &SourceIndex) -> Option<(u64, u64)> {
    let cue = index.cues().first()?;
    let offset = match index {
        SourceIndex::Mkv(_) => cue.cluster_offset,
        SourceIndex::Mp4(_) | SourceIndex::Ts(_) => 0,
    };
    Some((offset, cue.timestamp_ms))
}

/// Builds the `vpcC` record of a VP9 track from the uncompressed header of its first key frame.
fn vp9_vpcc_from_first_keyframe(
    path: &Path,
    index: &SourceIndex,
    video: &MkvTrack,
) -> Option<Vec<u8>> {
    let offset = index.first_cluster_offset()?;
    let file = MediaReader::open(path).ok()?;
    let mut reader = TrackedReader::with_capacity(64 * 1024, file);
    // Segment 0 starts on a key frame: one second from it is enough to find one, wherever
    // the film's clock starts.
    let (offset, start_ms) = first_cue(index).unwrap_or((offset, 0));
    let frames = index
        .read_frames(
            &mut reader,
            offset,
            start_ms,
            start_ms.saturating_add(1_000),
            &[video.track_number],
        )
        .ok()?;
    let info = frames
        .iter()
        .filter(|f| f.is_keyframe)
        .take(4)
        .find_map(|f| parse_vp9_keyframe(&f.data))?;
    Some(vp9_vpcc(
        &info,
        video.width.unwrap_or(1920),
        video.height.unwrap_or(1080),
    ))
}

/// Prepares the HDR10+ → Dolby Vision 8.1 conversion for the primary video track: the frame
/// transform and the `DOVIDecoderConfigurationRecord` describing its output.
///
/// `None` (no conversion) unless the track is HEVC, has no Dolby Vision of its own, and its
/// first frames really carry HDR10+ statistics. The static HDR10 metadata (mastering display,
/// MaxCLL) is read from those first frames too.
fn hdr10plus_to_dv_setup(
    path: &Path,
    index: &SourceIndex,
) -> Option<(Hdr10PlusToDvTransform, Vec<u8>)> {
    let video = index.primary_video_track()?;
    if video.codec != MkvCodec::Hevc || video.dv_config.is_some() {
        return None;
    }
    let nal_length_size =
        parse_hvcc_nal_length_size(&video.codec_private).unwrap_or(DEFAULT_NAL_LENGTH_SIZE);

    let offset = index.first_cluster_offset()?;
    let file = MediaReader::open(path).ok()?;
    let mut reader = TrackedReader::with_capacity(64 * 1024, file);
    let frames = index
        .read_frames(&mut reader, offset, 0, 2_000, &[video.track_number])
        .ok()?;
    let head = || frames.iter().take(48);
    if !head().any(|f| access_unit_hdr10plus(&f.data, nal_length_size).is_some()) {
        return None;
    }
    let static_metadata = head()
        .find_map(|f| access_unit_static_metadata(&f.data, nal_length_size))
        .unwrap_or_default();

    let transform = Hdr10PlusToDvTransform::new(&video.codec_private, static_metadata).ok()?;
    let frames_per_second = video
        .default_duration_ns
        .filter(|ns| *ns > 0)
        .map_or(24.0, |ns| 1_000_000_000.0 / ns as f64);
    let width = u16::try_from(video.width.unwrap_or(0)).unwrap_or(u16::MAX);
    let height = u16::try_from(video.height.unwrap_or(0)).unwrap_or(u16::MAX);
    let record = dv_profile_81_config_record(width, height, frames_per_second);
    Some((transform, record))
}

/// Prepares the Dolby Vision → HDR10+ conversion for the primary video track (`CAR-91`).
///
/// `None` (no conversion) unless the track is HEVC with Dolby Vision. A base layer that is not
/// HDR10 (8.2, 8.4) gets no HDR10+, only the clean strip to its base layer. Profile 5 is left
/// as it is: it has no base layer to strip to (IPT colours), and this mode can be asked for a
/// file whose other video track is Profile 8.1 while the remux plays the Profile 5 one.
fn dv_to_hdr10plus_setup(index: &SourceIndex) -> Option<Arc<dyn FrameTransform>> {
    let video = index.primary_video_track()?;
    if video.codec != MkvCodec::Hevc {
        return None;
    }
    let dv_config = video.dv_config.as_deref()?;
    if !dv_config_has_displayable_base(dv_config) {
        return None;
    }
    Some(if dv_config_has_hdr10_base(dv_config) {
        Arc::new(DvToHdr10PlusTransform::from_hvcc(&video.codec_private))
    } else {
        Arc::new(DvSanitizeTransform::from_hvcc(
            &video.codec_private,
            DvSanitizeConfig::strip_to_hdr10(),
        ))
    })
}

/// Builds a keyframe-aligned segment table from MKV Cues (or fallback Cluster index).
fn build_segment_table(
    cues: &[CueEntry],
    first_cluster_offset: Option<u64>,
    duration_ms: u64,
    target_segment_ms: u64,
) -> CaramelResult<Vec<HlsSegmentInfo>> {
    if cues.is_empty() {
        let Some(offset) = first_cluster_offset else {
            return Err(CaramelError::Validation(
                "MKV contains no Clusters or Cues".into(),
            ));
        };
        let end_ms = duration_ms.max(1000);
        return Ok(vec![HlsSegmentInfo {
            index: 0,
            start_ms: 0,
            end_ms,
            duration_secs: (end_ms as f64) / 1000.0,
            cluster_offset: offset,
        }]);
    }

    let mut chosen: Vec<CueEntry> = Vec::new();
    chosen.push(cues[0]);

    for &cue in &cues[1..] {
        let last_start = chosen.last().map(|c| c.timestamp_ms).unwrap_or(0);
        if cue.timestamp_ms.saturating_sub(last_start) >= target_segment_ms {
            chosen.push(cue);
        }
    }

    let total_end_ms = duration_ms.max(
        chosen
            .last()
            .map(|c| c.timestamp_ms.saturating_add(1000))
            .unwrap_or(1000),
    );

    let mut segments = Vec::with_capacity(chosen.len());
    for (i, cue) in chosen.iter().enumerate() {
        let start_ms = cue.timestamp_ms;
        let end_ms = if i + 1 < chosen.len() {
            chosen[i + 1].timestamp_ms
        } else {
            total_end_ms
        };
        let dur_ms = end_ms.saturating_sub(start_ms).max(1);
        segments.push(HlsSegmentInfo {
            index: i as u32,
            start_ms,
            end_ms,
            duration_secs: (dur_ms as f64) / 1000.0,
            cluster_offset: cue.cluster_offset,
        });
    }

    Ok(segments)
}

/// Appends `query` (e.g. `"night=1"` or `"audio=opus"`) to `uri` without producing duplicate
/// `?` separators or duplicating a parameter key already present in `uri`.
fn append_query_to_uri(uri: &str, query: &str) -> String {
    if query.is_empty() {
        return uri.to_owned();
    }
    let existing_keys: Vec<&str> = uri
        .split_once('?')
        .map(|(_, q)| {
            q.split('&')
                .filter_map(|pair| pair.split_once('=').map(|(k, _)| k))
                .collect()
        })
        .unwrap_or_default();

    let mut out = uri.to_owned();
    let mut has_query = uri.contains('?');
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let key = pair.split_once('=').map_or(pair, |(k, _)| k);
        if existing_keys.iter().any(|k| k.eq_ignore_ascii_case(key)) {
            continue;
        }
        out.push(if has_query { '&' } else { '?' });
        out.push_str(pair);
        has_query = true;
    }
    out
}

fn estimate_bandwidth_bps(file_size: u64, duration_ms: u64) -> u64 {
    if duration_ms == 0 || file_size == 0 {
        return 4_000_000;
    }
    let bps = (u128::from(file_size) * 8 * 1000) / u128::from(duration_ms);
    (bps as u64).max(128_000)
}

/// Opens an [`HlsSession`] for a media file safely resolved inside `library_root`.
pub async fn open_hls_session(
    library_root: &Path,
    media_path: &Path,
    options: HlsOptions,
) -> CaramelResult<HlsSession> {
    let safe_path = resolve_safe_media_path(library_root, media_path)?;
    // Opening a transcoding session decodes the first picture and sets an encoder up: it
    // waits for its turn like a segment does.
    let turn = if options.video_transcode.is_some() {
        Some(transcode_turn().await)
    } else {
        None
    };
    tokio::task::spawn_blocking(move || {
        let _turn = turn;
        HlsSession::open_with_options(&safe_path, options)
    })
    .await
    .map_err(|err| CaramelError::Internal(format!("HLS open task panicked: {err}")))?
}

/// Axum helper: serves `master.m3u8` from an already-opened [`HlsSession`].
#[must_use]
pub fn serve_hls_master_session(session: &HlsSession) -> Response {
    let playlist = session.build_master_playlist("media.m3u8");
    build_bytes_response(playlist.into_bytes(), MIME_HLS_PLAYLIST, "no-cache")
}

/// Axum helper: serves `media.m3u8` from an already-opened [`HlsSession`].
#[must_use]
pub fn serve_hls_media_session(session: &HlsSession) -> Response {
    let playlist = session.build_media_playlist("init.mp4", "");
    build_bytes_response(playlist.into_bytes(), MIME_HLS_PLAYLIST, "no-cache")
}

/// Axum helper: serves `init.mp4` from an already-opened [`HlsSession`].
pub async fn serve_hls_init_session(session: Arc<HlsSession>) -> CaramelResult<Response> {
    let bytes = tokio::task::spawn_blocking(move || session.generate_init_segment())
        .await
        .map_err(|err| CaramelError::Internal(format!("HLS init task panicked: {err}")))??;

    Ok(build_bytes_response(
        bytes,
        MIME_FMP4_SEGMENT,
        "public, max-age=3600",
    ))
}

/// Axum helper: serves `seg_{segment_index}.m4s` from an already-opened [`HlsSession`].
///
/// A segment is prepared once however many times it is asked for: a player that gave up
/// waiting and asks again joins the work already running, and a segment finished in the
/// last seconds is sent again at once (see [`SegmentJobs`]).
pub async fn serve_hls_segment_session(
    session: Arc<HlsSession>,
    segment_index: u32,
) -> CaramelResult<Response> {
    // A film is being watched: background work slows down (CAR-224).
    caramel_core::load_guard::note_playback();
    let jobs = session.segment_jobs.clone();
    // Prepare the next segments while the player downloads this one: on a NAS, preparing
    // and downloading one after the other takes longer than the segment plays. Not for a
    // video conversion, which already takes its turn and the whole CPU.
    // Weak: the session keeps this work for the segments after, so a strong reference
    // would keep the session alive forever once the cache drops it.
    let next = (!session.transcodes_video()).then(|| Arc::downgrade(&session));
    let bytes = jobs
        .get(segment_index, move |control| {
            run_segment_job(session, segment_index, control)
        })
        .await?;
    // Not when memory is short or the machine swaps (a 1 GB NAS with several players): a
    // segment prepared ahead stays in memory until the player takes it (CAR-362). Checked
    // before each segment ahead starts, once this one is ready, so its memory is counted.
    if let Some(next) = next
        && let Some(count) = next
            .upgrade()
            .map(|s| u32::try_from(s.segments.len()).unwrap_or(u32::MAX))
    {
        let sizes = Weak::clone(&next);
        jobs.prefetch_if(
            segment_index.saturating_add(1),
            count,
            move |index| {
                sizes.upgrade().is_some_and(|s| {
                    caramel_core::load_guard::room_to_prefetch(s.segment_source_bytes(index))
                })
            },
            move |index, control| {
                let session = next.upgrade();
                async move {
                    match session {
                        Some(session) => run_segment_job(session, index, control).await,
                        None => Err(CaramelError::Internal("HLS session closed".into())),
                    }
                }
            },
        );
    }
    Ok(build_bytes_response(
        bytes,
        MIME_FMP4_SEGMENT,
        "public, max-age=3600",
    ))
}

/// The work behind one segment, run once for every request that asks for it.
async fn run_segment_job(
    session: Arc<HlsSession>,
    segment_index: u32,
    control: JobControl,
) -> CaramelResult<Vec<u8>> {
    let JobControl { cancel, cancelled } = control;
    // One video conversion at a time. Work given up while it waits (seek, player closed)
    // leaves the queue without opening the file.
    let turn = if session.transcodes_video() {
        tokio::select! {
            turn = transcode_turn() => Some(turn),
            () = cancelled.notified() => return Err(cancelled_error()),
        }
    } else {
        None
    };
    tokio::task::spawn_blocking(move || {
        let _turn = turn;
        let started = std::time::Instant::now();
        let (bytes, split) = session.generate_media_segment_timed(segment_index, &cancel)?;
        session.note_preparation(segment_index, started.elapsed().as_secs_f64(), split);
        Ok(bytes)
    })
    .await
    .map_err(|err| CaramelError::Internal(format!("HLS segment task panicked: {err}")))?
}

/// Axum helper: serves `master.m3u8` for a media file safely resolved inside `library_root`.
pub async fn serve_hls_master(library_root: &Path, media_path: &Path) -> CaramelResult<Response> {
    serve_hls_master_with_options(library_root, media_path, HlsOptions::default()).await
}

/// Axum helper: serves `master.m3u8` with explicit [`HlsOptions`] (e.g. DV Profile 7 → 8.1).
pub async fn serve_hls_master_with_options(
    library_root: &Path,
    media_path: &Path,
    options: HlsOptions,
) -> CaramelResult<Response> {
    let session = open_hls_session(library_root, media_path, options).await?;
    Ok(serve_hls_master_session(&session))
}

/// Axum helper: serves `media.m3u8` for a media file safely resolved inside `library_root`.
pub async fn serve_hls_media(library_root: &Path, media_path: &Path) -> CaramelResult<Response> {
    serve_hls_media_with_options(library_root, media_path, HlsOptions::default()).await
}

/// Axum helper: serves `media.m3u8` with explicit [`HlsOptions`].
pub async fn serve_hls_media_with_options(
    library_root: &Path,
    media_path: &Path,
    options: HlsOptions,
) -> CaramelResult<Response> {
    let session = open_hls_session(library_root, media_path, options).await?;
    Ok(serve_hls_media_session(&session))
}

/// Axum helper: serves `init.mp4` for a media file safely resolved inside `library_root`.
pub async fn serve_hls_init(library_root: &Path, media_path: &Path) -> CaramelResult<Response> {
    serve_hls_init_with_options(library_root, media_path, HlsOptions::default()).await
}

/// Axum helper: serves `init.mp4` with explicit [`HlsOptions`] (e.g. DV Profile 7 → 8.1 `dvcC` rewrite).
pub async fn serve_hls_init_with_options(
    library_root: &Path,
    media_path: &Path,
    options: HlsOptions,
) -> CaramelResult<Response> {
    let session = Arc::new(open_hls_session(library_root, media_path, options).await?);
    serve_hls_init_session(session).await
}

/// Axum helper: serves `seg_{segment_index}.m4s` for a media file safely resolved inside `library_root`.
pub async fn serve_hls_segment(
    library_root: &Path,
    media_path: &Path,
    segment_index: u32,
) -> CaramelResult<Response> {
    serve_hls_segment_with_options(
        library_root,
        media_path,
        segment_index,
        HlsOptions::default(),
    )
    .await
}

/// Axum helper: serves `seg_{segment_index}.m4s` with explicit [`HlsOptions`] (e.g. DV Profile 7 → 8.1).
pub async fn serve_hls_segment_with_options(
    library_root: &Path,
    media_path: &Path,
    segment_index: u32,
    options: HlsOptions,
) -> CaramelResult<Response> {
    let session = Arc::new(open_hls_session(library_root, media_path, options).await?);
    serve_hls_segment_session(session, segment_index).await
}

fn build_bytes_response(
    bytes: impl Into<Bytes>,
    content_type: &'static str,
    cache_control: &'static str,
) -> Response {
    let bytes: Bytes = bytes.into();
    let len = bytes.len();
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    if let Ok(len_val) = HeaderValue::from_str(&len.to_string()) {
        headers.insert(header::CONTENT_LENGTH, len_val);
    }
    response
}

/// Text safe inside an HLS quoted-string attribute (RFC 8216 §4.2: no `"`, CR or LF):
/// a double quote becomes a single one, control characters are dropped.
fn quoted_attribute_text(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '"' { '\'' } else { c })
        .collect()
}

/// A plausible language tag (`fr`, `fre`, `pt-BR`, `zh-Hant-TW`): ASCII letters and digits in
/// `-`-separated subtags of 1 to 8 characters, 35 characters at most (RFC 5646 §4.4.1).
fn is_language_tag(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 35
        && value.split('-').all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_attribute_text_cannot_leave_its_quotes_or_its_line() {
        let hostile = "fre\"\r\n#EXT-X-CONTENT-STEERING:SERVER-URI=\"https://evil.example/\"";
        let safe = quoted_attribute_text(hostile);
        assert!(!safe.contains('"') && !safe.contains('\n') && !safe.contains('\r'));
        assert_eq!(
            quoted_attribute_text("FRE — Mode Nuit (2.0)"),
            "FRE — Mode Nuit (2.0)"
        );
    }

    #[test]
    fn language_tags_are_letters_digits_and_hyphens_only() {
        for ok in ["fr", "fre", "pt-BR", "zh-Hant-TW", "es-419"] {
            assert!(is_language_tag(ok), "{ok}");
        }
        for bad in [
            "",
            "fr\"",
            "fr\nX",
            "fr,URI=x",
            "-fr",
            "fr-",
            "abcdefghi",
            "fr fr",
        ] {
            assert!(!is_language_tag(bad), "{bad:?}");
        }
        assert!(!is_language_tag(&"a-".repeat(20)));
    }

    #[test]
    fn groups_cues_into_target_duration_segments() {
        let cues = vec![
            CueEntry {
                timestamp_ms: 0,
                cluster_offset: 100,
                track_number: 1,
            },
            CueEntry {
                timestamp_ms: 2000,
                cluster_offset: 200,
                track_number: 1,
            },
            CueEntry {
                timestamp_ms: 4000,
                cluster_offset: 300,
                track_number: 1,
            },
            CueEntry {
                timestamp_ms: 6000,
                cluster_offset: 400,
                track_number: 1,
            },
            CueEntry {
                timestamp_ms: 8000,
                cluster_offset: 500,
                track_number: 1,
            },
        ];

        let segs = build_segment_table(&cues, Some(100), 10_000, 4_000).unwrap();
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].start_ms, 0);
        assert_eq!(segs[0].end_ms, 4000);
        assert_eq!(segs[1].start_ms, 4000);
        assert_eq!(segs[1].end_ms, 8000);
        assert_eq!(segs[2].start_ms, 8000);
        assert_eq!(segs[2].end_ms, 10_000);
    }
}
