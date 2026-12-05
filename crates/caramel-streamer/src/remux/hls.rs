//! HLS v7 (CMAF/fMP4) playlist generation, on-demand segment remuxing, and Axum handlers.

use std::fmt::Write as _;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use caramel_core::{CaramelError, CaramelResult};

use crate::path::resolve_safe_media_path;
use crate::remux::dolby_vision::DvProfile7To81Transform;
use crate::remux::fmp4::{
    Fmp4TrackConfig, FrameTransform, IdentityTransform, build_init_segment, build_media_segment,
};
use crate::remux::mkv_reader::{CueEntry, MkvIndex};

/// Default target HLS segment duration in seconds (aligned to MKV Cue keyframe boundaries).
pub const DEFAULT_TARGET_SEGMENT_DURATION_SECS: f64 = 4.0;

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
}

impl Default for HlsOptions {
    fn default() -> Self {
        Self {
            target_segment_duration_secs: DEFAULT_TARGET_SEGMENT_DURATION_SECS,
            convert_dv_p7_to_81: false,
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

/// Pure-Rust on-the-fly MKV → fMP4/HLS remuxing session.
///
/// Opens an MKV file, reads its `Info`, `Tracks`, and `Cues` in sub-millisecond time,
/// and generates HLS playlists, `init.mp4`, and any requested `seg_N.m4s` on demand
/// in pure Rust without spawning external processes or scanning the full file.
pub struct HlsSession {
    path: PathBuf,
    index: MkvIndex,
    tracks: Vec<Fmp4TrackConfig>,
    segments: Vec<HlsSegmentInfo>,
    transform: Arc<dyn FrameTransform>,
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
        let index = MkvIndex::open(path)?;
        let transform: Arc<dyn FrameTransform> = if options.convert_dv_p7_to_81 {
            let dv_transform = index
                .primary_video_track()
                .map(|v| DvProfile7To81Transform::from_hvcc(&v.codec_private))
                .unwrap_or_default();
            Arc::new(dv_transform)
        } else {
            Arc::new(IdentityTransform)
        };
        Self::from_index(path, index, options.target_segment_duration_secs, transform)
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
        let index = MkvIndex::open(path)?;
        Self::from_index(
            path,
            index,
            config.target_segment_duration_secs,
            config.transform,
        )
    }

    fn from_index(
        path: &Path,
        index: MkvIndex,
        target_segment_duration_secs: f64,
        transform: Arc<dyn FrameTransform>,
    ) -> CaramelResult<Self> {
        let mut tracks = Vec::new();
        let mut next_track_id = 1u32;

        if let Some(video) = index.primary_video_track() {
            tracks.push(Fmp4TrackConfig::from_mkv_track(video, next_track_id)?);
            next_track_id += 1;
        }
        if let Some(audio) = index.primary_audio_track() {
            tracks.push(Fmp4TrackConfig::from_mkv_track(audio, next_track_id)?);
        }

        if tracks.is_empty() {
            return Err(CaramelError::Validation(
                "MKV contains no fMP4-compatible video or audio tracks".into(),
            ));
        }

        let target_ms = (target_segment_duration_secs.max(1.0) * 1000.0).round() as u64;
        // Segment boundaries must land on video keyframes: when Cues also index other
        // tracks (audio, subtitles), only keep the video track's entries.
        let video_cues: Vec<CueEntry> = index
            .primary_video_track()
            .map(|video| {
                index
                    .cues
                    .iter()
                    .copied()
                    .filter(|c| c.track_number == video.track_number)
                    .collect()
            })
            .unwrap_or_default();
        let cues = if video_cues.is_empty() {
            &index.cues
        } else {
            &video_cues
        };
        let segments = build_segment_table(
            cues,
            index.first_cluster_offset,
            index.duration_ms,
            target_ms,
        )?;

        Ok(Self {
            path: path.to_path_buf(),
            index,
            tracks,
            segments,
            transform,
        })
    }

    /// Returns the underlying parsed [`MkvIndex`].
    pub fn mkv_index(&self) -> &MkvIndex {
        &self.index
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
        let codecs = self
            .tracks
            .iter()
            .map(Fmp4TrackConfig::rfc6381_codec_string)
            .collect::<Vec<_>>()
            .join(",");

        let bandwidth = estimate_bandwidth_bps(self.index.file_size, self.index.duration_ms);
        let resolution_attr = self
            .tracks
            .iter()
            .find(|t| t.kind == caramel_core::TrackKind::Video)
            .map(|v| format!(",RESOLUTION={}x{}", v.width, v.height))
            .unwrap_or_default();

        let mut out = String::with_capacity(256);
        out.push_str("#EXTM3U\n");
        out.push_str("#EXT-X-VERSION:7\n");
        out.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
        let _ = writeln!(
            out,
            "#EXT-X-STREAM-INF:BANDWIDTH={bandwidth}{resolution_attr},CODECS=\"{codecs}\""
        );
        out.push_str(media_playlist_uri);
        out.push('\n');
        out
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
        let _ = writeln!(out, "#EXT-X-MAP:URI=\"{init_uri}\"");

        for seg in &self.segments {
            let _ = writeln!(out, "#EXTINF:{:.3},", seg.duration_secs);
            let _ = writeln!(out, "{segment_uri_prefix}seg_{}.m4s", seg.index);
        }

        out.push_str("#EXT-X-ENDLIST\n");
        out
    }

    /// Generates the CMAF/fMP4 initialization segment (`init.mp4`).
    pub fn generate_init_segment(&self) -> CaramelResult<Vec<u8>> {
        build_init_segment(
            &self.tracks,
            self.index.duration_ms,
            self.transform.as_ref(),
        )
    }

    /// Generates the CMAF/fMP4 media segment (`seg_{segment_index}.m4s`) on demand
    /// by seeking directly to the segment's MKV Cue cluster.
    pub fn generate_media_segment(&self, segment_index: u32) -> CaramelResult<Vec<u8>> {
        let seg = self.segments.get(segment_index as usize).ok_or_else(|| {
            CaramelError::NotFound(format!("HLS segment index {segment_index} out of range"))
        })?;

        let is_last = (segment_index as usize) + 1 == self.segments.len();
        // For the final segment, allow trailing frames slightly past header duration_ms.
        let read_end_ms = if is_last { u64::MAX } else { seg.end_ms };

        let track_numbers: Vec<u64> = self.tracks.iter().map(|t| t.mkv_track_number).collect();
        let file = File::open(&self.path)?;
        let mut reader = BufReader::with_capacity(64 * 1024, file);

        let frames = self.index.read_frames_from_offset(
            &mut reader,
            seg.cluster_offset,
            seg.start_ms,
            read_end_ms,
            &track_numbers,
        )?;

        build_media_segment(&self.tracks, frames, segment_index, self.transform.as_ref())
    }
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
    tokio::task::spawn_blocking(move || HlsSession::open_with_options(&safe_path, options))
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
pub async fn serve_hls_segment_session(
    session: Arc<HlsSession>,
    segment_index: u32,
) -> CaramelResult<Response> {
    let bytes = tokio::task::spawn_blocking(move || session.generate_media_segment(segment_index))
        .await
        .map_err(|err| CaramelError::Internal(format!("HLS segment task panicked: {err}")))??;

    Ok(build_bytes_response(
        bytes,
        MIME_FMP4_SEGMENT,
        "public, max-age=3600",
    ))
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
    bytes: Vec<u8>,
    content_type: &'static str,
    cache_control: &'static str,
) -> Response {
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

#[cfg(test)]
mod tests {
    use super::*;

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
