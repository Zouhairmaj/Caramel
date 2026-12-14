//! Zero-FFmpeg, pure-Rust scrubbing / trickplay keyframe thumbnail extraction
//! with HDR10 (PQ / BT.2020) → SDR (sRGB / BT.709) tone mapping (`CAR-71`).
//!
//! Seeks directly to the nearest video keyframe via MKV `Cues` (or cached SQLite
//! `MkvCuePoint`s from `CAR-90`) or MP4 `stss`/`stco`, reads **only** that single
//! I-frame packet, decodes it in pure Rust (`rust_h264` for H.264/AVC or `rust_h265`
//! for HEVC 8-bit & 10-bit), converts YUV → RGB8 (applying ST 2084 PQ EOTF,
//! BT.2020 → BT.709 gamut mapping, Hable filmic tone mapping, and sRGB OETF for
//! 10-bit HDR10 streams), downscales with SIMD (`fast_image_resize`), and encodes
//! a compact JPEG (or WebP) thumbnail.
//!
//! Zero disk bloat, zero `unsafe`, 100% static ARMv8 musl compatible.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use caramel_core::{CaramelError, CaramelResult, MkvCuePoint, TrackedReader};
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use uuid::Uuid;

use crate::remux::mkv_reader::{MkvCodec, MkvIndex, MkvTrack};
use crate::remux::mp4_reader::Mp4Index;

/// Spacing of the scrubbing thumbnail grid: one image per 10 s of video.
pub const TRICKPLAY_INTERVAL_SECS: u64 = 10;
/// Default scrubbing thumbnail width in pixels.
pub const DEFAULT_THUMBNAIL_WIDTH: u32 = 320;
/// Minimum allowed thumbnail width in pixels.
pub const MIN_THUMBNAIL_WIDTH: u32 = 80;
/// Maximum allowed thumbnail width in pixels.
pub const MAX_THUMBNAIL_WIDTH: u32 = 640;
/// Default JPEG encoding quality for scrubbing thumbnails (compact ~10–20 KiB at 320px).
const DEFAULT_JPEG_QUALITY: u8 = 80;
/// Maximum number of thumbnails kept warm in the in-memory LRU cache (~2–3 MiB max RAM).
pub const TRICKPLAY_CACHE_CAPACITY: usize = 128;
/// The cached thumbnails together stay under this (`CAR-351`, chosen by Zouhair on
/// 2026-12-14): 128 thumbnails at 640 px wide would otherwise reach about 7 MiB.
pub const TRICKPLAY_CACHE_BYTES: usize = 5 * 1024 * 1024;

/// Output image format for extracted thumbnails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThumbnailFormat {
    /// Compact lossy JPEG (`image/jpeg`), fast on ARMv8 NAS CPUs and universally supported.
    #[default]
    Jpeg,
    /// Lossless WebP (`image/webp`).
    Webp,
}

impl ThumbnailFormat {
    /// HTTP `Content-Type` header value for this format.
    #[must_use]
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }
}

/// Options controlling thumbnail extraction, scaling, and encoding.
#[derive(Debug, Clone, Copy)]
pub struct ThumbnailOptions {
    /// Target thumbnail width in pixels (clamped to `80..=640`).
    pub width: u32,
    /// Output image encoding format.
    pub format: ThumbnailFormat,
    /// Optional HDR hint from probed track metadata (`true` forces HDR10 PQ/BT.2020 tonemapping,
    /// `false` forces SDR; `None` auto-detects from decoded bit depth >= 10).
    pub hdr_hint: Option<bool>,
}

impl Default for ThumbnailOptions {
    fn default() -> Self {
        Self {
            width: DEFAULT_THUMBNAIL_WIDTH,
            format: ThumbnailFormat::Jpeg,
            hdr_hint: None,
        }
    }
}

/// Extracted and encoded keyframe thumbnail ready to serve over HTTP.
#[derive(Debug, Clone)]
pub struct ExtractedThumbnail {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
    pub keyframe_ts_ms: u64,
}

/// Color transfer and gamut model used during YUV → RGB8 conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YuvColorSpace {
    /// Standard HD/4K SDR (BT.709 limited range → sRGB).
    SdrBt709,
    /// Standard SD SDR (BT.601 limited range → sRGB).
    SdrBt601,
    /// 10-bit HDR10 (BT.2020 NCL + SMPTE ST 2084 PQ EOTF → BT.709 Hable tonemap → sRGB).
    Hdr10PqBt2020,
}

/// Cache key identifying a rendered scrubbing thumbnail in [`TrickplayCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TrickplayCacheKey {
    pub media_id: Uuid,
    pub modified_secs: i64,
    pub bucket_ts_sec: u64,
    pub width: u32,
}

/// Bounded in-memory LRU cache of extracted scrubbing thumbnails.
///
/// Keeps at most [`TRICKPLAY_CACHE_CAPACITY`] thumbnails and [`TRICKPLAY_CACHE_BYTES`] bytes
/// (~2–3 MiB at the default width) so repeated scrubbing is instant (< 1 ms) without ever
/// writing gigabytes of trickplay JPEGs to disk.
#[derive(Debug)]
pub struct TrickplayCache {
    capacity: usize,
    max_bytes: usize,
    /// Bytes held by the entries, counted as they come and go.
    bytes: usize,
    entries: VecDeque<(TrickplayCacheKey, Arc<ExtractedThumbnail>)>,
}

/// Bytes one cached thumbnail holds.
fn thumbnail_bytes(thumbnail: &ExtractedThumbnail) -> usize {
    size_of::<ExtractedThumbnail>() + thumbnail.bytes.capacity()
}

impl Default for TrickplayCache {
    fn default() -> Self {
        Self::with_capacity(TRICKPLAY_CACHE_CAPACITY)
    }
}

impl TrickplayCache {
    /// Creates an empty LRU cache bounded to `capacity` entries (at least 1).
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self::with_limits(capacity, TRICKPLAY_CACHE_BYTES)
    }

    /// Creates an empty LRU cache bounded to `capacity` entries (at least 1) and `max_bytes`.
    #[must_use]
    pub fn with_limits(capacity: usize, max_bytes: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            max_bytes,
            bytes: 0,
            entries: VecDeque::with_capacity(cap),
        }
    }

    fn pop_oldest(&mut self) {
        if let Some((_, thumbnail)) = self.entries.pop_front() {
            self.bytes = self.bytes.saturating_sub(thumbnail_bytes(&thumbnail));
        }
    }

    /// Looks up a cached thumbnail and promotes it to most-recently-used.
    pub fn get(&mut self, key: &TrickplayCacheKey) -> Option<Arc<ExtractedThumbnail>> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(pos)?;
        let value = Arc::clone(&entry.1);
        self.entries.push_back(entry);
        Some(value)
    }

    /// Inserts or refreshes a thumbnail, evicting the least-recently-used entry when full.
    /// A thumbnail bigger than the whole byte budget is not kept.
    pub fn insert(&mut self, key: TrickplayCacheKey, thumbnail: Arc<ExtractedThumbnail>) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key)
            && let Some((_, old)) = self.entries.remove(pos)
        {
            self.bytes = self.bytes.saturating_sub(thumbnail_bytes(&old));
        }
        let size = thumbnail_bytes(&thumbnail);
        if size > self.max_bytes {
            return;
        }
        while self.entries.len() >= self.capacity || self.bytes + size > self.max_bytes {
            if self.entries.is_empty() {
                break;
            }
            self.pop_oldest();
        }
        self.bytes += size;
        self.entries.push_back((key, thumbnail));
    }

    /// Returns the number of cached thumbnails.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the cache contains no thumbnails.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Largest video frame (in pixels) Caramel will decode for a thumbnail: 4096×2304.
/// A decoded 10-bit 8K frame needs hundreds of MiB, which a 1 GiB NAS cannot spare.
pub const MAX_THUMBNAIL_SOURCE_PIXELS: u64 = 4096 * 2304;

/// Extracts, decodes, tone-maps (if HDR10), downscales, and encodes a single keyframe thumbnail
/// from an MKV or MP4 media file at or before `ts_ms`.
pub fn extract_keyframe_thumbnail(
    path: &Path,
    cached_cues: Option<&[MkvCuePoint]>,
    ts_ms: u64,
    options: ThumbnailOptions,
) -> CaramelResult<ExtractedThumbnail> {
    KeyframeReader::open(path, cached_cues)?.thumbnail_at(ts_ms, options)
}

enum ContainerIndex {
    Mkv(MkvIndex),
    Mp4(Mp4Index),
}

/// An opened media file whose container index has been parsed once, so many thumbnails
/// (for example a whole film's warm-up) can be read without re-parsing it for each one.
pub struct KeyframeReader {
    reader: TrackedReader<File>,
    index: ContainerIndex,
    track: MkvTrack,
}

impl KeyframeReader {
    /// Opens `path` (MKV or MP4) and parses its index and primary video track.
    ///
    /// # Errors
    /// Fails when the file cannot be read, has no video track, or its video frame is larger
    /// than [`MAX_THUMBNAIL_SOURCE_PIXELS`].
    pub fn open(path: &Path, cached_cues: Option<&[MkvCuePoint]>) -> CaramelResult<Self> {
        let file = File::open(path)?;
        let file_size = file.metadata()?.len();
        let mut reader = TrackedReader::with_capacity(64 * 1024, file);

        let mut magic = [0u8; 4];
        reader.read_exact(&mut magic)?;
        reader.seek(SeekFrom::Start(0))?;

        // EBML magic header `1A 45 DF A3` → Matroska / WebM.
        let (index, track) =
            if magic == [0x1A, 0x45, 0xDF, 0xA3] {
                let index = MkvIndex::parse_with_cached_cues(&mut reader, file_size, cached_cues)?;
                let track = index.primary_video_track().cloned().ok_or_else(|| {
                    CaramelError::Validation("MKV contains no video track".into())
                })?;
                (ContainerIndex::Mkv(index), track)
            } else {
                let index = Mp4Index::parse(&mut reader, file_size)?;
                let track = index.primary_video_track().cloned().ok_or_else(|| {
                    CaramelError::Validation("MP4 contains no video track".into())
                })?;
                (ContainerIndex::Mp4(index), track)
            };

        if let (Some(w), Some(h)) = (track.width, track.height)
            && u64::from(w) * u64::from(h) > MAX_THUMBNAIL_SOURCE_PIXELS
        {
            return Err(CaramelError::Validation(format!(
                "video frame {w}x{h} is too large for thumbnails"
            )));
        }
        Ok(Self {
            reader,
            index,
            track,
        })
    }

    /// Decodes the keyframe at or before `ts_ms` and encodes it as a thumbnail.
    ///
    /// # Errors
    /// Fails when no keyframe is found, the codec is not H.264/HEVC, or decoding fails.
    pub fn thumbnail_at(
        &mut self,
        ts_ms: u64,
        options: ThumbnailOptions,
    ) -> CaramelResult<ExtractedThumbnail> {
        let track_number = self.track.track_number;
        let keyframe = match &self.index {
            ContainerIndex::Mkv(index) => {
                index.read_nearest_keyframe(&mut self.reader, track_number, ts_ms)?
            }
            ContainerIndex::Mp4(index) => {
                index.read_nearest_keyframe(&mut self.reader, track_number, ts_ms)?
            }
        }
        .ok_or_else(|| CaramelError::Validation("no decodable video keyframe found".into()))?;

        let decoded = match self.track.codec {
            MkvCodec::H264 => decode_h264_keyframe(&self.track.codec_private, &keyframe.data)?,
            MkvCodec::Hevc => decode_hevc_keyframe(&self.track.codec_private, &keyframe.data)?,
            ref other => {
                return Err(CaramelError::Validation(format!(
                    "trickplay thumbnail extraction does not support video codec {other:?}"
                )));
            }
        };

        let color_space = select_color_space(&decoded, options.hdr_hint);
        let target_width = options
            .width
            .clamp(MIN_THUMBNAIL_WIDTH, MAX_THUMBNAIL_WIDTH);
        // Box-average the YUV planes down to ~2× the target width first, so the per-pixel
        // colour conversion (and the PQ tone mapping for HDR10) runs on ~16× fewer pixels
        // for a 4K source. This matters on the 4× Cortex-A55 NAS CPUs Caramel targets.
        let decoded = decimate_yuv(decoded, target_width);
        let rgb = yuv_to_rgb8(&decoded, color_space);
        let (scaled_rgb, out_w, out_h) =
            resize_rgb8(rgb, decoded.width, decoded.height, target_width)?;
        let bytes = encode_rgb8(&scaled_rgb, out_w, out_h, options.format)?;

        Ok(ExtractedThumbnail {
            bytes,
            content_type: options.format.content_type(),
            width: out_w,
            height: out_h,
            keyframe_ts_ms: keyframe.pts_ns / 1_000_000,
        })
    }
}

/// Unified decoded planar YUV frame returned by either `rust_h264` or `rust_h265`.
#[derive(Debug, Clone)]
pub struct DecodedYuvFrame {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    /// Horizontal chroma subsampling shift (`1` for 4:2:0 / 4:2:2, `0` for 4:4:4).
    pub chroma_shift_x: u32,
    /// Vertical chroma subsampling shift (`1` for 4:2:0, `0` for 4:2:2 / 4:4:4).
    pub chroma_shift_y: u32,
    pub planes: YuvPlanes,
}

/// Sample storage for decoded YUV planes.
#[derive(Debug, Clone)]
pub enum YuvPlanes {
    U8 {
        y: Vec<u8>,
        u: Vec<u8>,
        v: Vec<u8>,
    },
    U16 {
        y: Vec<u16>,
        u: Vec<u16>,
        v: Vec<u16>,
    },
}

fn select_color_space(frame: &DecodedYuvFrame, hdr_hint: Option<bool>) -> YuvColorSpace {
    if hdr_hint == Some(true) || (hdr_hint.is_none() && frame.bit_depth >= 10) {
        YuvColorSpace::Hdr10PqBt2020
    } else if frame.height >= 720 {
        YuvColorSpace::SdrBt709
    } else {
        YuvColorSpace::SdrBt601
    }
}

/// Refuses an H.264 parameter set that declares a picture larger than
/// [`MAX_THUMBNAIL_SOURCE_PIXELS`].
fn check_h264_thumbnail_source(nal: &rust_h264::nal::NalUnit<'_>) -> CaramelResult<()> {
    match crate::remux::video_transcode::h264_sps_coded_size(nal) {
        // Not a parameter set, or one the decoder will refuse by itself (same parser).
        None | Some(None) => Ok(()),
        Some(Some((width, height)))
            if u64::from(width) * u64::from(height) <= MAX_THUMBNAIL_SOURCE_PIXELS =>
        {
            Ok(())
        }
        Some(Some(_)) => Err(CaramelError::Validation(
            "H.264 picture too large for a thumbnail".into(),
        )),
    }
}

/// Decodes a single H.264/AVC keyframe using pure-Rust `rust_h264`.
fn decode_h264_keyframe(codec_private: &[u8], sample: &[u8]) -> CaramelResult<DecodedYuvFrame> {
    use rust_h264::decoder::{ChromaFormat, Decoder};
    use rust_h264::nal::{parse_annex_b, parse_avcc, parse_avcc_config};

    let mut decoder = Decoder::new();
    let mut emitted = None;

    let (config_nals, sample_nals) = if let Ok(cfg) = parse_avcc_config(codec_private) {
        let sample_nals = parse_avcc(sample, cfg.length_size);
        let mut config_nals = cfg.sps_nals;
        config_nals.extend(cfg.pps_nals);
        (config_nals, sample_nals)
    } else {
        (parse_annex_b(codec_private), parse_annex_b(sample))
    };
    // The decoder sizes its pictures on the parameter sets, in the configuration or in the
    // sample itself, not on the container's width and height: each one is checked.
    for nal in config_nals.iter().chain(&sample_nals) {
        check_h264_thumbnail_source(nal)?;
    }
    for nal in &config_nals {
        let _ = decoder.decode_nal(nal);
    }
    for nal in &sample_nals {
        if let Ok(Some(frame)) = decoder.decode_nal(nal) {
            emitted = Some(frame);
            break;
        }
    }

    let frame = emitted
        .or_else(|| decoder.flush())
        .ok_or_else(|| CaramelError::Validation("H.264 decoder produced no frame".into()))?;

    let chroma_shift_y = match frame.chroma_format {
        ChromaFormat::Yuv420 => 1,
        ChromaFormat::Yuv422 => 0,
    };

    let planes = if frame.bit_depth > 8 {
        YuvPlanes::U16 {
            y: le_bytes_to_u16(&frame.y),
            u: le_bytes_to_u16(&frame.u),
            v: le_bytes_to_u16(&frame.v),
        }
    } else {
        YuvPlanes::U8 {
            y: frame.y,
            u: frame.u,
            v: frame.v,
        }
    };

    Ok(DecodedYuvFrame {
        width: frame.width,
        height: frame.height,
        bit_depth: frame.bit_depth,
        chroma_shift_x: 1,
        chroma_shift_y,
        planes,
    })
}

fn le_bytes_to_u16(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect()
}

/// Decodes a single H.265/HEVC keyframe (8-bit Main or 10-bit Main 10) using pure-Rust `rust_h265`.
fn decode_hevc_keyframe(codec_private: &[u8], sample: &[u8]) -> CaramelResult<DecodedYuvFrame> {
    use rust_h265::{
        DecodeLimits, Decoder, NalUnitType, PixelData, parse_annex_b, parse_hvcc, parse_nal,
    };

    // The decoder refuses, before it allocates, any parameter set (configuration or sample)
    // that declares a larger picture than a thumbnail may be made from.
    let mut decoder = Decoder::with_limits(DecodeLimits {
        max_picture_pixels: MAX_THUMBNAIL_SOURCE_PIXELS,
        ..DecodeLimits::default()
    });
    let mut emitted = None;

    if let Some((length_size, config_nals)) = parse_hvcc_config(codec_private) {
        for raw_nal in config_nals {
            if let Some(nal) = parse_nal(raw_nal)
                && nal.nuh_layer_id == 0
                && !matches!(nal.nal_unit_type, NalUnitType::Other(_))
            {
                let _ = decoder.decode_nal(&nal);
            }
        }
        for nal in parse_hvcc(sample, length_size) {
            if nal.nuh_layer_id != 0 || matches!(nal.nal_unit_type, NalUnitType::Other(_)) {
                continue;
            }
            if let Ok(Some(frame)) = decoder.decode_nal(&nal) {
                emitted = Some(frame);
                break;
            }
        }
    } else {
        for nal in parse_annex_b(codec_private) {
            if nal.nuh_layer_id == 0 && !matches!(nal.nal_unit_type, NalUnitType::Other(_)) {
                let _ = decoder.decode_nal(&nal);
            }
        }
        for nal in parse_annex_b(sample) {
            if nal.nuh_layer_id != 0 || matches!(nal.nal_unit_type, NalUnitType::Other(_)) {
                continue;
            }
            if let Ok(Some(frame)) = decoder.decode_nal(&nal) {
                emitted = Some(frame);
                break;
            }
        }
    }

    let frame = emitted
        .or_else(|| decoder.flush())
        .ok_or_else(|| CaramelError::Validation("HEVC decoder produced no frame".into()))?;

    let (chroma_shift_x, chroma_shift_y) = match frame.chroma_format_idc {
        1 => (1, 1), // 4:2:0
        2 => (1, 0), // 4:2:2
        3 => (0, 0), // 4:4:4
        _ => (1, 1),
    };

    let planes = match (frame.y, frame.u, frame.v) {
        (PixelData::U8(y), PixelData::U8(u), PixelData::U8(v)) => YuvPlanes::U8 { y, u, v },
        (PixelData::U16(y), PixelData::U16(u), PixelData::U16(v)) => YuvPlanes::U16 { y, u, v },
        _ => {
            return Err(CaramelError::Validation(
                "HEVC decoder returned mismatched luma/chroma sample depths".into(),
            ));
        }
    };

    Ok(DecodedYuvFrame {
        width: frame.width,
        height: frame.height,
        bit_depth: frame.bit_depth,
        chroma_shift_x,
        chroma_shift_y,
        planes,
    })
}

/// Parses an ISO/IEC 14496-15 `HEVCDecoderConfigurationRecord` (`hvcC`) box payload,
/// returning `(nal_length_size, raw_parameter_set_nals)`.
fn parse_hvcc_config(data: &[u8]) -> Option<(u8, Vec<&[u8]>)> {
    // Header is 23 bytes: bytes 0..21 config fields, byte 21 lengthSizeMinusOne, byte 22 numOfArrays.
    if data.len() < 23 {
        return None;
    }
    let length_size = (data[21] & 0x03) + 1;
    if !matches!(length_size, 1 | 2 | 4) {
        return None;
    }
    let num_arrays = usize::from(data[22]);
    let mut off = 23usize;
    let mut nals = Vec::new();
    for _ in 0..num_arrays {
        if off + 3 > data.len() {
            return None;
        }
        // Byte `off` is array_completeness + nal_unit_type; bytes `off+1..off+3` are numNalus.
        let num_nalus = usize::from(u16::from_be_bytes([data[off + 1], data[off + 2]]));
        off += 3;
        for _ in 0..num_nalus {
            if off + 2 > data.len() {
                return None;
            }
            let nal_len = usize::from(u16::from_be_bytes([data[off], data[off + 1]]));
            off += 2;
            if off + nal_len > data.len() {
                return None;
            }
            nals.push(&data[off..off + nal_len]);
            off += nal_len;
        }
    }
    Some((length_size, nals))
}

/// Converts a decoded planar YUV frame (8-bit or 10-bit) into packed `RGB8` bytes.
///
/// For [`YuvColorSpace::Hdr10PqBt2020`], performs full 10-bit precision BT.2020 NCL →
/// SMPTE ST 2084 PQ EOTF → BT.2020-to-BT.709 gamut mapping → Hable filmic tone mapping →
/// sRGB OETF so HDR10 thumbnails render with rich contrast instead of washed-out grey.
#[must_use]
pub fn yuv_to_rgb8(frame: &DecodedYuvFrame, color_space: YuvColorSpace) -> Vec<u8> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let cw = (w + ((1 << frame.chroma_shift_x) - 1)) >> frame.chroma_shift_x;
    let ch = (h + ((1 << frame.chroma_shift_y) - 1)) >> frame.chroma_shift_y;
    let mut rgb = vec![0u8; w * h * 3];

    let shift = frame.bit_depth.saturating_sub(8);
    let scale = f32::from(1u16 << shift);
    let y_min = 16.0 * scale;
    let y_range = 219.0 * scale;
    let c_mid = 128.0 * scale;
    let c_range = 224.0 * scale;

    match color_space {
        YuvColorSpace::SdrBt709 => {
            convert_sdr(
                frame,
                w,
                h,
                cw,
                ch,
                y_min,
                y_range,
                c_mid,
                c_range,
                (1.5748, -0.187324, -0.468124, 1.8556),
                &mut rgb,
            );
        }
        YuvColorSpace::SdrBt601 => {
            convert_sdr(
                frame,
                w,
                h,
                cw,
                ch,
                y_min,
                y_range,
                c_mid,
                c_range,
                (1.402, -0.344136, -0.714136, 1.772),
                &mut rgb,
            );
        }
        YuvColorSpace::Hdr10PqBt2020 => {
            convert_hdr10_pq_to_srgb(
                frame, w, h, cw, ch, y_min, y_range, c_mid, c_range, &mut rgb,
            );
        }
    }

    rgb
}

/// Integer box-filter decimation of a planar YUV frame so its luma width stays at least
/// `2 × target_width`. Returns the frame untouched when it is already small enough.
#[must_use]
pub fn decimate_yuv(frame: DecodedYuvFrame, target_width: u32) -> DecodedYuvFrame {
    let factor = (frame.width / target_width.max(1).saturating_mul(2)).max(1) as usize;
    if factor < 2 {
        return frame;
    }
    let w = frame.width as usize;
    let h = frame.height as usize;
    let cw = (w + ((1 << frame.chroma_shift_x) - 1)) >> frame.chroma_shift_x;
    let ch = (h + ((1 << frame.chroma_shift_y) - 1)) >> frame.chroma_shift_y;
    let out_w = w.div_ceil(factor);
    let out_h = h.div_ceil(factor);
    let planes = match frame.planes {
        YuvPlanes::U8 { y, u, v } => YuvPlanes::U8 {
            y: box_decimate(&y, w, h, factor),
            u: box_decimate(&u, cw, ch, factor),
            v: box_decimate(&v, cw, ch, factor),
        },
        YuvPlanes::U16 { y, u, v } => YuvPlanes::U16 {
            y: box_decimate(&y, w, h, factor),
            u: box_decimate(&u, cw, ch, factor),
            v: box_decimate(&v, cw, ch, factor),
        },
    };
    DecodedYuvFrame {
        width: out_w as u32,
        height: out_h as u32,
        planes,
        ..frame
    }
}

/// Averages `factor × factor` blocks of one plane (edge blocks average what exists).
fn box_decimate<T>(plane: &[T], w: usize, h: usize, factor: usize) -> Vec<T>
where
    T: Copy + Into<u32> + TryFrom<u32>,
{
    let out_w = w.div_ceil(factor);
    let out_h = h.div_ceil(factor);
    let mut out = Vec::with_capacity(out_w * out_h);
    for oy in 0..out_h {
        let y0 = oy * factor;
        let y1 = (y0 + factor).min(h);
        for ox in 0..out_w {
            let x0 = ox * factor;
            let x1 = (x0 + factor).min(w);
            let mut sum = 0u32;
            let mut count = 0u32;
            for yy in y0..y1 {
                let row = yy * w;
                for xx in x0..x1 {
                    if let Some(&sample) = plane.get(row + xx) {
                        sum += sample.into();
                        count += 1;
                    }
                }
            }
            let avg = sum.checked_div(count).unwrap_or(0);
            out.push(T::try_from(avg).unwrap_or_else(|_| unreachable!("average of T fits in T")));
        }
    }
    out
}

#[inline]
fn read_sample(planes: &YuvPlanes, plane_idx: usize, idx: usize) -> f32 {
    match planes {
        YuvPlanes::U8 { y, u, v } => {
            let slice = match plane_idx {
                0 => y,
                1 => u,
                _ => v,
            };
            f32::from(slice.get(idx).copied().unwrap_or(0))
        }
        YuvPlanes::U16 { y, u, v } => {
            let slice = match plane_idx {
                0 => y,
                1 => u,
                _ => v,
            };
            f32::from(slice.get(idx).copied().unwrap_or(0))
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "plane buffers, strides and sizes of one frame, passed as is to the pixel loop"
)]
fn convert_sdr(
    frame: &DecodedYuvFrame,
    w: usize,
    h: usize,
    cw: usize,
    ch: usize,
    y_min: f32,
    y_range: f32,
    c_mid: f32,
    c_range: f32,
    coeffs: (f32, f32, f32, f32),
    rgb: &mut [u8],
) {
    let (cr_to_r, cb_to_g, cr_to_g, cb_to_b) = coeffs;
    let inv_y = 1.0 / y_range;
    let inv_c = 1.0 / c_range;

    for row in 0..h {
        let crow = (row >> frame.chroma_shift_y).min(ch.saturating_sub(1));
        let y_row_off = row * w;
        let c_row_off = crow * cw;
        let out_row_off = row * w * 3;
        for col in 0..w {
            let ccol = (col >> frame.chroma_shift_x).min(cw.saturating_sub(1));
            let y_val = (read_sample(&frame.planes, 0, y_row_off + col) - y_min) * inv_y;
            let cb = (read_sample(&frame.planes, 1, c_row_off + ccol) - c_mid) * inv_c;
            let cr = (read_sample(&frame.planes, 2, c_row_off + ccol) - c_mid) * inv_c;

            let r = (y_val + cr_to_r * cr).clamp(0.0, 1.0);
            let g = (y_val + cb_to_g * cb + cr_to_g * cr).clamp(0.0, 1.0);
            let b = (y_val + cb_to_b * cb).clamp(0.0, 1.0);

            let dst = out_row_off + col * 3;
            rgb[dst] = (r * 255.0 + 0.5) as u8;
            rgb[dst + 1] = (g * 255.0 + 0.5) as u8;
            rgb[dst + 2] = (b * 255.0 + 0.5) as u8;
        }
    }
}

/// Precomputed SMPTE ST 2084 PQ EOTF lookup table (4096 entries) normalized to SDR diffuse white
/// (203 cd/m² per ITU-R BT.2408). Avoids per-pixel `powf` calls on ARMv8 NAS CPUs.
fn pq_eotf_lut() -> &'static [f32; 4096] {
    static LUT: OnceLock<[f32; 4096]> = OnceLock::new();
    LUT.get_or_init(|| {
        const M1: f64 = 2610.0 / 16384.0;
        const M2: f64 = 2523.0 / 4096.0 * 128.0;
        const C1: f64 = 3424.0 / 4096.0;
        const C2: f64 = 2413.0 / 4096.0 * 32.0;
        const C3: f64 = 2392.0 / 4096.0 * 32.0;
        const SDR_REF_WHITE_NITS: f64 = 203.0;

        let mut table = [0.0f32; 4096];
        for (i, slot) in table.iter_mut().enumerate() {
            let e_pq = (i as f64) / 4095.0;
            let p = e_pq.powf(1.0 / M2);
            let num = (p - C1).max(0.0);
            let den = (C2 - C3 * p).max(1e-9);
            let nits = 10_000.0 * (num / den).powf(1.0 / M1);
            *slot = (nits / SDR_REF_WHITE_NITS) as f32;
        }
        table
    })
}

/// Evaluates the ST 2084 PQ EOTF (normalized to 203 nits = 1.0) via linear interpolation of the LUT.
#[inline]
pub fn pq_eotf_normalized(e_pq: f32) -> f32 {
    let lut = pq_eotf_lut();
    let clamped = e_pq.clamp(0.0, 1.0);
    let scaled = clamped * 4095.0;
    let idx = (scaled as usize).min(4094);
    let frac = scaled - (idx as f32);
    lut[idx] + (lut[idx + 1] - lut[idx]) * frac
}

/// Hable (Uncharted 2) filmic tone-mapping curve.
#[inline]
fn hable_curve(x: f32) -> f32 {
    const A: f32 = 0.15;
    const B: f32 = 0.50;
    const C: f32 = 0.10;
    const D: f32 = 0.20;
    const E: f32 = 0.02;
    const F: f32 = 0.30;
    ((x * (A * x + C * B) + D * E) / (x * (A * x + B) + D * F)) - E / F
}

/// Converts a linear BT.709 / sRGB channel in `[0.0, 1.0]` to sRGB gamma-encoded `[0, 255]`.
#[inline]
fn linear_to_srgb_u8(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let srgb = if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (srgb.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[expect(
    clippy::too_many_arguments,
    reason = "plane buffers, strides and sizes of one frame, passed as is to the pixel loop"
)]
fn convert_hdr10_pq_to_srgb(
    frame: &DecodedYuvFrame,
    w: usize,
    h: usize,
    cw: usize,
    ch: usize,
    y_min: f32,
    y_range: f32,
    c_mid: f32,
    c_range: f32,
    rgb: &mut [u8],
) {
    let inv_y = 1.0 / y_range;
    let inv_c = 1.0 / c_range;
    // Reference 1000-nit mastering peak relative to 203-nit SDR white, with mild exposure lift
    // so midtones in dark HDR cinema frames stay readable in small 320px scrubbing previews.
    const HDR_EXPOSURE: f32 = 1.6;
    let white_scale = 1.0 / hable_curve((1000.0 / 203.0) * HDR_EXPOSURE);

    for row in 0..h {
        let crow = (row >> frame.chroma_shift_y).min(ch.saturating_sub(1));
        let y_row_off = row * w;
        let c_row_off = crow * cw;
        let out_row_off = row * w * 3;
        for col in 0..w {
            let ccol = (col >> frame.chroma_shift_x).min(cw.saturating_sub(1));
            let y_val =
                ((read_sample(&frame.planes, 0, y_row_off + col) - y_min) * inv_y).clamp(0.0, 1.0);
            let cb = (read_sample(&frame.planes, 1, c_row_off + ccol) - c_mid) * inv_c;
            let cr = (read_sample(&frame.planes, 2, c_row_off + ccol) - c_mid) * inv_c;

            // 1. BT.2020 NCL YCbCr → non-linear PQ R'G'B'
            let r_pq = (y_val + 1.4746 * cr).clamp(0.0, 1.0);
            let g_pq = (y_val - 0.164_553 * cb - 0.571_353 * cr).clamp(0.0, 1.0);
            let b_pq = (y_val + 1.8814 * cb).clamp(0.0, 1.0);

            // 2. ST 2084 PQ EOTF → linear BT.2020 light (normalized to 203 nits = 1.0)
            let r2020 = pq_eotf_normalized(r_pq);
            let g2020 = pq_eotf_normalized(g_pq);
            let b2020 = pq_eotf_normalized(b_pq);

            // 3. Linear BT.2020 → linear BT.709 gamut mapping (D65)
            let r709 = (1.660_491 * r2020 - 0.587_641 * g2020 - 0.072_850 * b2020).max(0.0);
            let g709 = (-0.124_550 * r2020 + 1.132_9 * g2020 - 0.008_349 * b2020).max(0.0);
            let b709 = (-0.018_151 * r2020 - 0.100_579 * g2020 + 1.118_73 * b2020).max(0.0);

            // 4. Luminance-preserving Hable filmic tone mapping
            let luma = 0.2126 * r709 + 0.7152 * g709 + 0.0722 * b709;
            let (r_tm, g_tm, b_tm) = if luma > 1e-6 {
                let mapped = (hable_curve(luma * HDR_EXPOSURE) * white_scale).clamp(0.0, 1.0);
                let ratio = mapped / luma;
                (
                    (r709 * ratio).clamp(0.0, 1.0),
                    (g709 * ratio).clamp(0.0, 1.0),
                    (b709 * ratio).clamp(0.0, 1.0),
                )
            } else {
                (0.0, 0.0, 0.0)
            };

            // 5. sRGB OETF → RGB8
            let dst = out_row_off + col * 3;
            rgb[dst] = linear_to_srgb_u8(r_tm);
            rgb[dst + 1] = linear_to_srgb_u8(g_tm);
            rgb[dst + 2] = linear_to_srgb_u8(b_tm);
        }
    }
}

/// Downscales an `RGB8` buffer to `target_width` (preserving aspect ratio, never upscaling)
/// using SIMD-accelerated [`fast_image_resize`] (`CatmullRom`).
fn resize_rgb8(
    rgb: Vec<u8>,
    src_w: u32,
    src_h: u32,
    target_width: u32,
) -> CaramelResult<(Vec<u8>, u32, u32)> {
    if src_w == 0 || src_h == 0 {
        return Err(CaramelError::Validation(
            "decoded keyframe has zero dimensions".into(),
        ));
    }
    if src_w <= target_width {
        return Ok((rgb, src_w, src_h));
    }
    let dst_w = target_width.max(1);
    let dst_h = ((u64::from(src_h) * u64::from(dst_w) + u64::from(src_w) / 2) / u64::from(src_w))
        .max(1) as u32;

    let src_image = Image::from_vec_u8(src_w, src_h, rgb, PixelType::U8x3)
        .map_err(|err| CaramelError::Internal(format!("invalid RGB source buffer: {err}")))?;
    let mut dst_image = Image::new(dst_w, dst_h, PixelType::U8x3);
    let mut resizer = Resizer::new();
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::CatmullRom));
    resizer
        .resize(&src_image, &mut dst_image, &options)
        .map_err(|err| CaramelError::Internal(format!("SIMD thumbnail resize failed: {err}")))?;

    Ok((dst_image.into_vec(), dst_w, dst_h))
}

/// Encodes an `RGB8` image into compact JPEG or WebP bytes.
fn encode_rgb8(
    rgb: &[u8],
    width: u32,
    height: u32,
    format: ThumbnailFormat,
) -> CaramelResult<Vec<u8>> {
    let mut out = Vec::with_capacity(16 * 1024);
    match format {
        ThumbnailFormat::Jpeg => {
            let mut encoder = JpegEncoder::new_with_quality(&mut out, DEFAULT_JPEG_QUALITY);
            encoder
                .encode(rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(|err| CaramelError::Internal(format!("JPEG encode failed: {err}")))?;
        }
        ThumbnailFormat::Webp => {
            let encoder = WebPEncoder::new_lossless(&mut out);
            encoder
                .encode(rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(|err| CaramelError::Internal(format!("WebP encode failed: {err}")))?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_h264_parameter_set_larger_than_the_thumbnail_limit_is_refused_before_decoding() {
        use crate::remux::video_transcode::sps_limit_tests::annex_b_sps;

        // 4096 × 2304, the limit itself: the parameter set passes (no picture follows).
        let at_limit = annex_b_sps(256, 144);
        let err = decode_h264_keyframe(&at_limit, &[]).expect_err("no picture");
        assert!(err.to_string().contains("no frame"), "{err}");

        // One macroblock row more, in the configuration or in the sample itself.
        let too_large = annex_b_sps(256, 145);
        for (config, sample) in [(&too_large[..], &[][..]), (&at_limit[..], &too_large[..])] {
            let err = decode_h264_keyframe(config, sample).expect_err("too large");
            assert!(err.to_string().contains("too large"), "{err}");
        }
    }

    #[test]
    fn sdr_bt709_8bit_yuv_to_rgb8_maps_black_white_and_midgrey() {
        // 2x2 frame: limited-range black (Y=16), mid-grey (Y=126), white (Y=235), white (Y=235)
        let frame = DecodedYuvFrame {
            width: 2,
            height: 2,
            bit_depth: 8,
            chroma_shift_x: 1,
            chroma_shift_y: 1,
            planes: YuvPlanes::U8 {
                y: vec![16, 126, 235, 235],
                u: vec![128],
                v: vec![128],
            },
        };
        let rgb = yuv_to_rgb8(&frame, YuvColorSpace::SdrBt709);
        assert_eq!(rgb.len(), 12);
        // Pixel (0,0): black
        assert_eq!(&rgb[0..3], &[0, 0, 0]);
        // Pixel (1,0): mid-grey (~128)
        assert!((125..=132).contains(&rgb[3]));
        assert_eq!(rgb[3], rgb[4]);
        assert_eq!(rgb[4], rgb[5]);
        // Pixel (0,1): white
        assert_eq!(&rgb[6..9], &[255, 255, 255]);
    }

    #[test]
    fn hdr10_pq_10bit_tonemapping_is_monotonic_finite_and_preserves_contrast() {
        // 4x2 10-bit PQ frame with ascending luma ramp from black (64) to peak white (940)
        // and neutral chroma (512).
        let frame = DecodedYuvFrame {
            width: 4,
            height: 2,
            bit_depth: 10,
            chroma_shift_x: 1,
            chroma_shift_y: 1,
            planes: YuvPlanes::U16 {
                y: vec![64, 300, 580, 940, 64, 300, 580, 940],
                u: vec![512, 512],
                v: vec![512, 512],
            },
        };
        let rgb = yuv_to_rgb8(&frame, YuvColorSpace::Hdr10PqBt2020);
        assert_eq!(rgb.len(), 24);

        let r0 = rgb[0];
        let r1 = rgb[3];
        let r2 = rgb[6];
        let r3 = rgb[9];

        // Black stays black, highlights approach white, and brightness is strictly increasing.
        assert_eq!(r0, 0);
        assert!(r1 > r0, "expected r1 ({r1}) > r0 ({r0})");
        assert!(r2 > r1, "expected r2 ({r2}) > r1 ({r1})");
        assert!(r3 > r2, "expected r3 ({r3}) > r2 ({r2})");
        assert!(r3 >= 220, "expected peak HDR highlight >= 220, got {r3}");

        // Neutral chroma should keep R == G == B within 1 LSB rounding.
        for px in 0..4 {
            let r = i16::from(rgb[px * 3]);
            let g = i16::from(rgb[px * 3 + 1]);
            let b = i16::from(rgb[px * 3 + 2]);
            assert!((r - g).abs() <= 1 && (g - b).abs() <= 1);
        }

        // Verify PQ EOTF LUT has no NaN/Inf across the entire [0, 1] domain.
        for i in 0..=1023 {
            let val = pq_eotf_normalized(i as f32 / 1023.0);
            assert!(val.is_finite() && val >= 0.0);
        }
    }

    #[test]
    fn decimate_yuv_box_averages_planes_and_keeps_small_frames() {
        // 8×4 luma, 4:2:0 chroma 4×2; target width 2 → factor 2.
        let y: Vec<u16> = (0..32).collect();
        let frame = DecodedYuvFrame {
            width: 8,
            height: 4,
            bit_depth: 10,
            chroma_shift_x: 1,
            chroma_shift_y: 1,
            planes: YuvPlanes::U16 {
                y,
                u: vec![100, 200, 300, 400, 500, 600, 700, 800],
                v: vec![512; 8],
            },
        };
        let small = decimate_yuv(frame.clone(), 2);
        assert_eq!((small.width, small.height), (4, 2));
        let YuvPlanes::U16 { y, u, v } = small.planes else {
            panic!("expected 16-bit planes");
        };
        // First block: (0 + 1 + 8 + 9) / 4 = 4.
        assert_eq!(y, vec![4, 6, 8, 10, 20, 22, 24, 26]);
        assert_eq!(
            u,
            vec![(100 + 200 + 500 + 600) / 4, (300 + 400 + 700 + 800) / 4]
        );
        assert_eq!(v, vec![512, 512]);

        // Already at or below 2× the target width: untouched.
        let same = decimate_yuv(frame, 4);
        assert_eq!((same.width, same.height), (8, 4));
    }

    #[test]
    fn trickplay_cache_keeps_to_its_byte_budget() {
        let jpeg = |len: usize, ts: u64| {
            Arc::new(ExtractedThumbnail {
                bytes: vec![0; len],
                content_type: "image/jpeg",
                width: 640,
                height: 360,
                keyframe_ts_ms: ts,
            })
        };
        let key = |ts: u64| TrickplayCacheKey {
            media_id: Uuid::nil(),
            modified_secs: 1_700_000_000,
            bucket_ts_sec: ts,
            width: 640,
        };
        let budget = 3 * (1_000 + size_of::<ExtractedThumbnail>());
        let mut cache = TrickplayCache::with_limits(128, budget);
        for ts in 0..10 {
            cache.insert(key(ts), jpeg(1_000, ts));
        }
        assert_eq!(cache.len(), 3, "the budget holds three");
        assert!(cache.get(&key(9)).is_some(), "the newest stay");
        assert!(cache.get(&key(6)).is_none(), "the oldest went");
        cache.insert(key(99), jpeg(budget, 99));
        assert!(
            cache.get(&key(99)).is_none(),
            "bigger than the budget: not kept"
        );
        assert_eq!(cache.len(), 3, "and nothing was dropped for it");
        // Replacing an entry gives its bytes back.
        cache.insert(key(9), jpeg(1_000, 9));
        assert_eq!(cache.len(), 3);
    }

    #[test]
    fn trickplay_cache_evicts_least_recently_used() {
        let mut cache = TrickplayCache::with_capacity(2);
        let id = Uuid::new_v4();
        let make = |ts| {
            Arc::new(ExtractedThumbnail {
                bytes: vec![1, 2, 3],
                content_type: "image/jpeg",
                width: 320,
                height: 180,
                keyframe_ts_ms: ts,
            })
        };
        let k1 = TrickplayCacheKey {
            media_id: id,
            modified_secs: 1_700_000_000,
            bucket_ts_sec: 10,
            width: 320,
        };
        let k2 = TrickplayCacheKey {
            media_id: id,
            modified_secs: 1_700_000_000,
            bucket_ts_sec: 20,
            width: 320,
        };
        let k3 = TrickplayCacheKey {
            media_id: id,
            modified_secs: 1_700_000_000,
            bucket_ts_sec: 30,
            width: 320,
        };

        cache.insert(k1, make(10_000));
        cache.insert(k2, make(20_000));
        // Touch k1 so k2 becomes least-recently-used.
        assert!(cache.get(&k1).is_some());
        cache.insert(k3, make(30_000));

        assert_eq!(cache.len(), 2);
        assert!(cache.get(&k1).is_some());
        assert!(cache.get(&k2).is_none());
        assert!(cache.get(&k3).is_some());
    }
}
