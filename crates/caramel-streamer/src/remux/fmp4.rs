//! Pure-Rust CMAF / fragmented MP4 (ISOBMFF) muxer.
//!
//! Generates standards-compliant:
//! - **Init segments** (`ftyp` + `moov` with `mvhd`, `trak` (`avc1`/`hvc1`/`mp4a`/`ac-3`/`ec-3`),
//!   and `mvex`/`trex`).
//! - **Media segments** (`styp` + `moof` (`mfhd`, `traf` (`tfhd`, `tfdt`, `trun`)) + `mdat`).
//!
//! Exposes the [`FrameTransform`] trait so downstream pipelines such as Dolby Vision
//! Profile 7 → 8.1 RPU rewriting (`CAR-12`) can intercept and rewrite video samples
//! and codec configuration boxes without refactoring the remuxer.

use caramel_core::{CaramelError, CaramelResult, TrackKind};
use std::fmt::Write as _;

use crate::remux::audio_transcode::MAX_CODEC_DELAY_NS;
use crate::remux::av1_vp9::{av1_codec_string, is_valid_av1c, is_valid_vpcc, vp9_codec_string};
use crate::remux::mkv_reader::{MkvCodec, MkvFrame, MkvTrack};

/// Standard MPEG/CMAF timescale for video tracks (90 kHz).
pub const VIDEO_TIMESCALE: u32 = 90_000;

/// Metadata about a single frame passed to [`FrameTransform::transform_frame`].
#[derive(Debug, Clone, Copy)]
pub struct FrameContext {
    /// 1-based MP4 track ID.
    pub track_id: u32,
    pub track_kind: TrackKind,
    /// Presentation timestamp in milliseconds.
    pub pts_ms: u64,
    pub is_keyframe: bool,
    /// 0-based HLS segment index.
    pub segment_index: u32,
}

/// Extensible hook for transforming raw media payloads before writing them into fMP4 `mdat`.
///
/// Designed as the direct plug-in point for `CAR-12` (Dolby Vision Profile 7 → 8.1 RPU rewrite).
pub trait FrameTransform: Send + Sync {
    /// Transforms a single sample payload before it is written to `mdat`.
    fn transform_frame(&self, ctx: &FrameContext, payload: Vec<u8>) -> CaramelResult<Vec<u8>>;

    /// Optional hook to transform track codec configuration (`avcC`, `hvcC`, `esds` ASC, etc.)
    /// when constructing the fMP4 init segment.
    fn transform_codec_config(
        &self,
        _track_kind: TrackKind,
        config: Vec<u8>,
    ) -> CaramelResult<Vec<u8>> {
        Ok(config)
    }

    /// The transform to use for the pictures of one media segment, when it must remember
    /// something from one picture to the next (a scene change, for instance).
    ///
    /// Each segment build asks for its own, so two segments prepared at the same time, or the
    /// same segment prepared twice, never read each other's memory. `None` (the default) for a
    /// transform that treats every picture on its own: `self` is then used directly.
    fn for_segment(&self) -> Option<Box<dyn FrameTransform + '_>> {
        None
    }
}

/// Default no-op [`FrameTransform`] that passes frames and codec configs through unchanged.
#[derive(Debug, Default, Clone, Copy)]
pub struct IdentityTransform;

impl FrameTransform for IdentityTransform {
    fn transform_frame(&self, _ctx: &FrameContext, payload: Vec<u8>) -> CaramelResult<Vec<u8>> {
        Ok(payload)
    }
}

/// Track configuration resolved for fMP4 muxing.
#[derive(Debug, Clone)]
pub struct Fmp4TrackConfig {
    /// 1-based ISOBMFF track ID.
    pub track_id: u32,
    /// Original MKV track number.
    pub mkv_track_number: u64,
    pub kind: TrackKind,
    pub codec: MkvCodec,
    pub timescale: u32,
    pub default_duration_ticks: u32,
    pub codec_private: Vec<u8>,
    /// Optional raw `DOVIDecoderConfigurationRecord` (`dvcC`/`dvvC`) for Dolby Vision tracks.
    pub dv_config: Option<Vec<u8>>,
    pub language: Option<String>,
    pub width: u16,
    pub height: u16,
    pub sample_rate: u32,
    pub channels: u16,
    /// Encoder priming at the start of an audio track sent as is, in `timescale` ticks: the
    /// Matroska `CodecDelay` of an AC-3, E-AC-3 or AAC track. Written as the track's edit list
    /// (`elst` media time) so players drop it, or the sound would lag the picture by as much
    /// (CAR-293). 0 for video, for converted audio (the converter already drops it) and for
    /// Opus, whose `dOps` pre-skip says it instead.
    pub priming_ticks: u32,
    /// Quarter turns clockwise the picture is to be shown with.
    pub quarter_turns: u8,
}

impl Fmp4TrackConfig {
    /// Builds an [`Fmp4TrackConfig`] from a parsed [`MkvTrack`].
    pub fn from_mkv_track(track: &MkvTrack, track_id: u32) -> CaramelResult<Self> {
        Self::from_mkv_track_with_transcode(track, track_id, false)
    }

    /// Builds an [`Fmp4TrackConfig`] from a parsed [`MkvTrack`], optionally allowing codecs
    /// that will be transcoded on the fly to Opus (Night Mode `CAR-89`).
    pub fn from_mkv_track_with_transcode(
        track: &MkvTrack,
        track_id: u32,
        allow_night_mode_transcode: bool,
    ) -> CaramelResult<Self> {
        if !track.codec.is_fmp4_compatible_with_dts(true)
            && !track.codec.needs_opus_conversion()
            && !(allow_night_mode_transcode && track.codec.is_night_mode_decodable())
        {
            return Err(CaramelError::Validation(format!(
                "codec {} is not directly fMP4-compatible",
                track.codec_id
            )));
        }

        let (timescale, default_duration_ticks) = match track.kind {
            TrackKind::Video => {
                let ts = VIDEO_TIMESCALE;
                let default_dur = track
                    .default_duration_ns
                    .map(|ns| ns_to_ticks(ns, ts).max(1) as u32)
                    .unwrap_or(3_750); // 24fps fallback (90000 / 24)
                (ts, default_dur)
            }
            TrackKind::Audio => {
                let sr = track.sample_rate.unwrap_or(48_000).max(8_000);
                let default_dur = match track.codec {
                    MkvCodec::Aac => 1024,
                    MkvCodec::Ac3 | MkvCodec::Eac3 => 1536,
                    MkvCodec::Dts => 512,
                    MkvCodec::Opus => 960,
                    MkvCodec::Flac => 4096,
                    _ => track
                        .default_duration_ns
                        .map(|ns| ns_to_ticks(ns, sr).max(1) as u32)
                        .unwrap_or(1024),
                };
                (sr, default_dur)
            }
            TrackKind::Subtitle => {
                return Err(CaramelError::Validation(
                    "subtitle tracks are not muxed into fMP4 segments".into(),
                ));
            }
        };

        Ok(Self {
            track_id,
            mkv_track_number: track.track_number,
            kind: track.kind,
            codec: track.codec.clone(),
            timescale,
            default_duration_ticks,
            codec_private: track.codec_private.clone(),
            dv_config: track.dv_config.clone(),
            language: track.language.clone(),
            width: track.width.unwrap_or(1920).min(u32::from(u16::MAX)) as u16,
            height: track.height.unwrap_or(1080).min(u32::from(u16::MAX)) as u16,
            sample_rate: track.sample_rate.unwrap_or(48_000),
            channels: track.channels.unwrap_or(2),
            priming_ticks: priming_ticks(track, timescale),
            quarter_turns: track.quarter_turns,
        })
    }

    /// Returns the RFC 6381 codec string for HLS `CODECS` attribute.
    pub fn rfc6381_codec_string(&self) -> String {
        match self.codec {
            MkvCodec::H264 => {
                if self.codec_private.len() >= 4 {
                    format!(
                        "avc1.{:02X}{:02X}{:02X}",
                        self.codec_private[1], self.codec_private[2], self.codec_private[3]
                    )
                } else {
                    "avc1.640028".to_string()
                }
            }
            MkvCodec::Hevc => hevc_codec_string(&self.codec_private)
                .unwrap_or_else(|| "hvc1.1.6.L120.90".to_string()),
            MkvCodec::Av1 => {
                av1_codec_string(&self.codec_private).unwrap_or_else(|| "av01.0.08M.08".to_string())
            }
            MkvCodec::Vp9 => {
                vp9_codec_string(&self.codec_private).unwrap_or_else(|| "vp09.00.41.08".to_string())
            }
            MkvCodec::Aac => {
                let obj_type = self
                    .codec_private
                    .first()
                    .map(|b| b >> 3)
                    .filter(|&t| t > 0)
                    .unwrap_or(2);
                format!("mp4a.40.{obj_type}")
            }
            MkvCodec::Ac3 => "ac-3".to_string(),
            MkvCodec::Eac3 => "ec-3".to_string(),
            MkvCodec::Dts => "dtsc".to_string(),
            MkvCodec::TrueHd => "mlpa".to_string(),
            MkvCodec::Opus => "opus".to_string(),
            MkvCodec::Flac => "fLaC".to_string(),
            MkvCodec::Alac => "alac".to_string(),
            MkvCodec::Mp3 => "mp4a.40.34".to_string(),
            // MPEG-1 audio (ISO/IEC 14496-1 object type 0x6B); always converted before it
            // reaches a playlist.
            MkvCodec::Mp1 | MkvCodec::Mp2 => "mp4a.6B".to_string(),
            MkvCodec::Vorbis => "vorbis".to_string(),
            // Only the LPCM bridge output reaches fMP4 (ISO/IEC 23003-5 `ipcm`).
            MkvCodec::PcmIntLe => "ipcm".to_string(),
            MkvCodec::PcmIntBe | MkvCodec::PcmFloatLe | MkvCodec::PcmFloatBe | MkvCodec::PcmS8 => {
                "lpcm".to_string()
            }
            MkvCodec::PcmALaw => "alaw".to_string(),
            MkvCodec::PcmMuLaw => "ulaw".to_string(),
            MkvCodec::Mpeg2 => "mp2v".to_string(),
            MkvCodec::Vp8 => "vp08".to_string(),
            MkvCodec::ProRes => "apcn".to_string(),
            MkvCodec::Other(ref s) => s.clone(),
        }
    }
}

/// RFC 6381 string for an HEVC track, read from its `hvcC` record (ISO/IEC 14496-15 §E.3):
/// `hvc1.<profile>.<compatibility>.<tier><level>.<constraints>`, e.g. `hvc1.2.4.H153.B0` for
/// a 4K Blu-ray (Main 10, High tier, level 5.1). Players pick a decoder from this string, so
/// the tier and level must be the real ones.
fn hevc_codec_string(hvcc: &[u8]) -> Option<String> {
    // Only a real `hvcC` record (configurationVersion 1); Annex B start codes are not one.
    if hvcc.len() < 13 || hvcc[0] != 1 {
        return None;
    }
    let profile_space = match hvcc[1] >> 6 {
        1 => "A",
        2 => "B",
        3 => "C",
        _ => "",
    };
    let tier = if hvcc[1] & 0x20 == 0 { 'L' } else { 'H' };
    let profile_idc = hvcc[1] & 0x1F;
    // The compatibility flags are written in reverse bit order.
    let compatibility = u32::from_be_bytes([hvcc[2], hvcc[3], hvcc[4], hvcc[5]]).reverse_bits();
    let level_idc = hvcc[12];

    let mut out = format!("hvc1.{profile_space}{profile_idc}.{compatibility:X}.{tier}{level_idc}");
    // Constraint bytes, without the trailing zero bytes.
    let constraints = &hvcc[6..12];
    let used = constraints
        .iter()
        .rposition(|b| *b != 0)
        .map_or(0, |last| last + 1);
    for byte in &constraints[..used] {
        let _ = write!(out, ".{byte:X}");
    }
    Some(out)
}

/// What an HLS master playlist says about a Dolby Vision track that an HDR10 or HLG player
/// can also decode (profile 8): the `SUPPLEMENTAL-CODECS` value and the `VIDEO-RANGE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DolbyVisionHlsSignal {
    /// E.g. `dvh1.08.06/db1p`.
    pub supplemental_codecs: String,
    /// `PQ` or `HLG`.
    pub video_range: &'static str,
}

/// Reads a `DOVIDecoderConfigurationRecord` (the payload of `dvcC` / `dvvC`) and returns how
/// to announce it in HLS. Only cross-compatible profile 8 streams are announced this way
/// (8.1 over HDR10, 8.4 over HLG), as in Apple's HLS authoring specification; other profiles
/// return `None`.
#[must_use]
pub fn dolby_vision_hls_signal(record: &[u8]) -> Option<DolbyVisionHlsSignal> {
    if record.len() < 5 {
        return None;
    }
    let profile = (record[2] >> 1) & 0x7F;
    let level = ((record[2] & 0x01) << 5) | (record[3] >> 3);
    let compatibility_id = record[4] >> 4;
    if profile != 8 {
        return None;
    }
    let (brand, video_range) = match compatibility_id {
        1 => ("db1p", "PQ"),
        4 => ("db4h", "HLG"),
        _ => return None,
    };
    Some(DolbyVisionHlsSignal {
        supplemental_codecs: format!("dvh1.{profile:02}.{level:02}/{brand}"),
        video_range,
    })
}

/// Builds a CMAF/fMP4 initialization segment (`ftyp` + `moov`).
pub fn build_init_segment(
    tracks: &[Fmp4TrackConfig],
    duration_ms: u64,
    transform: &dyn FrameTransform,
) -> CaramelResult<Vec<u8>> {
    if tracks.is_empty() {
        return Err(CaramelError::Validation(
            "cannot build fMP4 init segment without tracks".into(),
        ));
    }

    let mut out = Vec::with_capacity(2048);

    // 1. ftyp: isom / iso5 / iso6 / cmfc / mp41
    write_box(&mut out, *b"ftyp", |buf| {
        buf.extend_from_slice(b"isom");
        buf.extend_from_slice(&0x0000_0200u32.to_be_bytes());
        buf.extend_from_slice(b"isom");
        buf.extend_from_slice(b"iso5");
        buf.extend_from_slice(b"iso6");
        buf.extend_from_slice(b"cmfc");
        buf.extend_from_slice(b"mp41");
    });

    // 2. moov
    let next_track_id = tracks
        .iter()
        .map(|t| t.track_id)
        .max()
        .unwrap_or(0)
        .saturating_add(1);

    let mut moov_body = Vec::with_capacity(1536);

    // mvhd (version 1, timescale = 1000 ms, duration = 0 for fragmented MP4)
    write_full_box(&mut moov_body, *b"mvhd", 1, 0, |buf| {
        buf.extend_from_slice(&0u64.to_be_bytes()); // creation_time
        buf.extend_from_slice(&0u64.to_be_bytes()); // modification_time
        buf.extend_from_slice(&1000u32.to_be_bytes()); // timescale (ms)
        buf.extend_from_slice(&0u64.to_be_bytes()); // duration (0 in fMP4)
        buf.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
        buf.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
        buf.extend_from_slice(&[0u8; 10]); // reserved
        write_unity_matrix(buf);
        buf.extend_from_slice(&[0u8; 24]); // pre_defined
        buf.extend_from_slice(&next_track_id.to_be_bytes());
    });

    // trak for each track
    for track in tracks {
        let codec_config =
            transform.transform_codec_config(track.kind, track.codec_private.clone())?;
        let dv_config = match &track.dv_config {
            Some(dv) => Some(transform.transform_codec_config(track.kind, dv.clone())?),
            None => None,
        };
        write_trak_box(&mut moov_body, track, &codec_config, dv_config.as_deref())?;
    }

    // mvex (mehd + trex per track)
    write_box(&mut moov_body, *b"mvex", |buf| {
        if duration_ms > 0 {
            write_full_box(buf, *b"mehd", 1, 0, |b| {
                b.extend_from_slice(&duration_ms.to_be_bytes());
            });
        }
        for track in tracks {
            write_full_box(buf, *b"trex", 0, 0, |b| {
                b.extend_from_slice(&track.track_id.to_be_bytes());
                b.extend_from_slice(&1u32.to_be_bytes()); // default_sample_description_index
                b.extend_from_slice(&0u32.to_be_bytes()); // default_sample_duration
                b.extend_from_slice(&0u32.to_be_bytes()); // default_sample_size
                b.extend_from_slice(&0u32.to_be_bytes()); // default_sample_flags
            });
        }
    });

    write_raw_box(&mut out, *b"moov", &moov_body);
    Ok(out)
}

/// Size of the `styp` box that opens every media segment: header (8), major brand (4),
/// minor version (4), three compatible brands (12).
const STYP_BOX_LEN: usize = 28;

/// Builds a CMAF/fMP4 media segment (`styp` + `moof` + `mdat`) from extracted MKV frames.
pub fn build_media_segment(
    tracks: &[Fmp4TrackConfig],
    frames: Vec<MkvFrame>,
    segment_index: u32,
    transform: &dyn FrameTransform,
) -> CaramelResult<Vec<u8>> {
    // Partition frames by track config order while preserving decode order within each track.
    let mut per_track_frames: Vec<(&Fmp4TrackConfig, Vec<MkvFrame>)> =
        tracks.iter().map(|t| (t, Vec::new())).collect();

    for frame in frames {
        if let Some((_, bucket)) = per_track_frames
            .iter_mut()
            .find(|(t, _)| t.mkv_track_number == frame.track_number)
        {
            bucket.push(frame);
        }
    }

    // A transform that remembers the previous picture gets a memory of its own for this build.
    let per_segment = transform.for_segment();
    let transform = per_segment.as_deref().unwrap_or(transform);

    // Prepare per-track sample timing & transformed payloads.
    struct PreparedTrack {
        track_id: u32,
        base_decode_time: u64,
        has_cto: bool,
        samples: Vec<PreparedSample>,
        /// The samples themselves, in decode order. They stay where the reader (or the
        /// transform) put them until they are written straight into the segment.
        payloads: Vec<Vec<u8>>,
        /// Sum of the lengths of `payloads`.
        mdat_len: usize,
    }

    struct PreparedSample {
        duration: u32,
        size: u32,
        flags: u32,
        cto: i32,
    }

    let mut prepared_tracks = Vec::new();
    let mut total_mdat_len = 0usize;

    for (cfg, raw_frames) in per_track_frames {
        if raw_frames.is_empty() {
            continue;
        }

        let pts_ticks: Vec<u64> = raw_frames
            .iter()
            .map(|f| ns_to_ticks(f.pts_ns, cfg.timescale))
            .collect();

        // Compute monotonic DTS and signed composition time offsets (handles B-frame reordering).
        let (dts_ticks, cto_values, has_cto) = compute_dts_and_cto(&pts_ticks);

        let base_decode_time = dts_ticks[0];
        let mut samples = Vec::with_capacity(raw_frames.len());
        let mut payloads = Vec::with_capacity(raw_frames.len());
        let mut mdat_len = 0usize;

        for (i, frame) in raw_frames.into_iter().enumerate() {
            let ctx = FrameContext {
                track_id: cfg.track_id,
                track_kind: cfg.kind,
                pts_ms: frame.pts_ns / 1_000_000,
                is_keyframe: frame.is_keyframe,
                segment_index,
            };
            let payload = transform.transform_frame(&ctx, frame.data)?;
            let size = u32::try_from(payload.len())
                .map_err(|_| CaramelError::Validation("media sample exceeds u32 length".into()))?;
            mdat_len = mdat_len.saturating_add(payload.len());
            payloads.push(payload);

            let duration = if i + 1 < dts_ticks.len() {
                let delta = dts_ticks[i + 1].saturating_sub(dts_ticks[i]);
                if delta > 0 {
                    delta.min(u64::from(u32::MAX)) as u32
                } else {
                    cfg.default_duration_ticks
                }
            } else {
                frame
                    .duration_ns
                    .map(|ns| ns_to_ticks(ns, cfg.timescale).max(1) as u32)
                    .unwrap_or(cfg.default_duration_ticks)
            };

            let flags = match cfg.kind {
                TrackKind::Video => {
                    if frame.is_keyframe {
                        0x0200_0000 // sample_depends_on = 2 (no dep), sync sample
                    } else {
                        0x0101_0000 // sample_depends_on = 1 (depends), non-sync
                    }
                }
                TrackKind::Audio | TrackKind::Subtitle => 0x0200_0000,
            };

            samples.push(PreparedSample {
                duration,
                size,
                flags,
                cto: cto_values[i],
            });
        }

        total_mdat_len = total_mdat_len.saturating_add(mdat_len);
        prepared_tracks.push(PreparedTrack {
            track_id: cfg.track_id,
            base_decode_time,
            has_cto,
            samples,
            payloads,
            mdat_len,
        });
    }

    if prepared_tracks.is_empty() {
        return Err(CaramelError::Validation(format!(
            "segment {segment_index} contains no media samples"
        )));
    }

    // The moof is built first, on the side: it is small, and once its size is known the
    // segment is allocated once, at its exact size, and every sample is copied into it once.
    // A 4K remux segment is tens of megabytes: a copy more is that much memory on the NAS.

    // moof (track data_offset patch positions relative to moof_buf start)
    let mut moof_buf = Vec::with_capacity(256 + prepared_tracks.len() * 256);
    // Reserve 8-byte moof header
    moof_buf.extend_from_slice(&0u32.to_be_bytes());
    moof_buf.extend_from_slice(b"moof");

    // mfhd (1-based sequence_number per ISO/IEC 14496-12)
    let seq_num = segment_index.saturating_add(1);
    write_full_box(&mut moof_buf, *b"mfhd", 0, 0, |buf| {
        buf.extend_from_slice(&seq_num.to_be_bytes());
    });

    let mut data_offset_patches: Vec<(usize, usize)> = Vec::with_capacity(prepared_tracks.len());
    let mut running_mdat_offset = 0usize;

    for pt in &prepared_tracks {
        let traf_start = moof_buf.len();
        moof_buf.extend_from_slice(&0u32.to_be_bytes());
        moof_buf.extend_from_slice(b"traf");

        // tfhd: flags = 0x020000 (default-base-is-moof)
        write_full_box(&mut moof_buf, *b"tfhd", 0, 0x020000, |buf| {
            buf.extend_from_slice(&pt.track_id.to_be_bytes());
        });

        // tfdt (version 1, 64-bit baseMediaDecodeTime)
        write_full_box(&mut moof_buf, *b"tfdt", 1, 0, |buf| {
            buf.extend_from_slice(&pt.base_decode_time.to_be_bytes());
        });

        // trun
        // flags: data-offset (0x01) | sample-duration (0x100) | sample-size (0x200) | sample-flags (0x400)
        // plus sample-composition-time-offsets (0x800) with version=1 if any cto != 0
        let (trun_version, trun_flags) = if pt.has_cto {
            (1u8, 0x000F01u32)
        } else {
            (0u8, 0x000701u32)
        };

        let trun_start = moof_buf.len();
        moof_buf.extend_from_slice(&0u32.to_be_bytes());
        moof_buf.extend_from_slice(b"trun");
        moof_buf.push(trun_version);
        moof_buf.extend_from_slice(&trun_flags.to_be_bytes()[1..4]);
        moof_buf.extend_from_slice(&(pt.samples.len() as u32).to_be_bytes());

        // Record placeholder position for data_offset (patched once moof_buf.len() is final)
        let patch_pos = moof_buf.len();
        data_offset_patches.push((patch_pos, running_mdat_offset));
        moof_buf.extend_from_slice(&0i32.to_be_bytes());

        for sample in &pt.samples {
            moof_buf.extend_from_slice(&sample.duration.to_be_bytes());
            moof_buf.extend_from_slice(&sample.size.to_be_bytes());
            moof_buf.extend_from_slice(&sample.flags.to_be_bytes());
            if pt.has_cto {
                moof_buf.extend_from_slice(&sample.cto.to_be_bytes());
            }
        }

        let trun_size = (moof_buf.len() - trun_start) as u32;
        moof_buf[trun_start..trun_start + 4].copy_from_slice(&trun_size.to_be_bytes());

        let traf_size = (moof_buf.len() - traf_start) as u32;
        moof_buf[traf_start..traf_start + 4].copy_from_slice(&traf_size.to_be_bytes());

        running_mdat_offset = running_mdat_offset.saturating_add(pt.mdat_len);
    }

    let moof_size = moof_buf.len();
    let moof_size_u32 = u32::try_from(moof_size)
        .map_err(|_| CaramelError::Validation("moof box exceeds u32 size".into()))?;
    moof_buf[0..4].copy_from_slice(&moof_size_u32.to_be_bytes());

    // Patch every trun's data_offset = moof_size + 8 (mdat header) + track_offset_in_mdat
    for (patch_pos, track_mdat_offset) in data_offset_patches {
        let data_offset = i32::try_from(moof_size + 8 + track_mdat_offset)
            .map_err(|_| CaramelError::Validation("trun data_offset exceeds i32".into()))?;
        moof_buf[patch_pos..patch_pos + 4].copy_from_slice(&data_offset.to_be_bytes());
    }

    let mdat_size = u32::try_from(8usize.saturating_add(total_mdat_len))
        .map_err(|_| CaramelError::Validation("mdat box exceeds u32 size".into()))?;

    let mut out = Vec::with_capacity(
        STYP_BOX_LEN
            .saturating_add(moof_size)
            .saturating_add(8)
            .saturating_add(total_mdat_len),
    );

    // 1. styp
    write_box(&mut out, *b"styp", |buf| {
        buf.extend_from_slice(b"msdh");
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(b"msdh");
        buf.extend_from_slice(b"msix");
        buf.extend_from_slice(b"cmfc");
    });
    debug_assert_eq!(out.len(), STYP_BOX_LEN);

    // 2. moof
    out.extend_from_slice(&moof_buf);
    drop(moof_buf);

    // 3. mdat: each sample is copied once and freed at once, so the samples and the segment
    // are never both whole in memory.
    out.extend_from_slice(&mdat_size.to_be_bytes());
    out.extend_from_slice(b"mdat");
    for pt in prepared_tracks {
        for payload in pt.payloads {
            out.extend_from_slice(&payload);
        }
    }

    Ok(out)
}

/// Computes monotonic DTS and signed composition time offsets (`cto = pts - dts`)
/// from decode-order presentation timestamps.
fn compute_dts_and_cto(pts_ticks: &[u64]) -> (Vec<u64>, Vec<i32>, bool) {
    let is_monotonic = pts_ticks.windows(2).all(|w| w[0] <= w[1]);
    if is_monotonic {
        return (pts_ticks.to_vec(), vec![0i32; pts_ticks.len()], false);
    }

    let mut dts = pts_ticks.to_vec();
    dts.sort_unstable();

    let mut cto = Vec::with_capacity(pts_ticks.len());
    let mut has_cto = false;
    for (&p, &d) in pts_ticks.iter().zip(dts.iter()) {
        let diff = (p as i64 - d as i64).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        if diff != 0 {
            has_cto = true;
        }
        cto.push(diff);
    }
    (dts, cto, has_cto)
}

/// [`Fmp4TrackConfig::priming_ticks`] of a Matroska track.
fn priming_ticks(track: &MkvTrack, timescale: u32) -> u32 {
    let primed = track.kind == TrackKind::Audio
        && matches!(track.codec, MkvCodec::Ac3 | MkvCodec::Eac3 | MkvCodec::Aac);
    if !primed {
        return 0;
    }
    // Rounded to the nearest tick: Matroska stores 256 samples at 48 kHz as 5,333,333 ns.
    let ns = u128::from(track.codec_delay_ns.min(MAX_CODEC_DELAY_NS));
    let ticks = (ns * u128::from(timescale) + 500_000_000) / 1_000_000_000;
    u32::try_from(ticks).unwrap_or(0)
}

fn ns_to_ticks(ns: u64, timescale: u32) -> u64 {
    ((u128::from(ns) * u128::from(timescale)) / 1_000_000_000u128) as u64
}

/// The `tkhd` matrix that turns the picture by `track.quarter_turns`, then moves it back to the
/// top left corner.
fn write_turn_matrix(buf: &mut Vec<u8>, track: &Fmp4TrackConfig) {
    let (width, height) = (i32::from(track.width), i32::from(track.height));
    let (a, b, c, d, x, y) = match track.quarter_turns {
        1 => (0, 1, -1, 0, height, 0),
        2 => (-1, 0, 0, -1, width, height),
        3 => (0, -1, 1, 0, 0, width),
        _ => return write_unity_matrix(buf),
    };
    // 16.16 numbers, but for the last column in 2.30.
    let fixed = |v: i32| v.wrapping_shl(16);
    for v in [
        fixed(a),
        fixed(b),
        0,
        fixed(c),
        fixed(d),
        0,
        fixed(x),
        fixed(y),
        1 << 30,
    ] {
        buf.extend_from_slice(&v.to_be_bytes());
    }
}

fn write_trak_box(
    out: &mut Vec<u8>,
    track: &Fmp4TrackConfig,
    codec_config: &[u8],
    dv_config: Option<&[u8]>,
) -> CaramelResult<()> {
    let mut trak_body = Vec::with_capacity(512);

    // tkhd (version 1, flags = 0x03 = track_enabled | track_in_movie)
    write_full_box(&mut trak_body, *b"tkhd", 1, 0x000003, |buf| {
        buf.extend_from_slice(&0u64.to_be_bytes()); // creation_time
        buf.extend_from_slice(&0u64.to_be_bytes()); // modification_time
        buf.extend_from_slice(&track.track_id.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes()); // reserved
        buf.extend_from_slice(&0u64.to_be_bytes()); // duration (0 in fMP4)
        buf.extend_from_slice(&[0u8; 8]); // reserved
        buf.extend_from_slice(&0i16.to_be_bytes()); // layer
        let alt_group: i16 = if track.kind == TrackKind::Audio { 1 } else { 0 };
        buf.extend_from_slice(&alt_group.to_be_bytes());
        let volume: u16 = if track.kind == TrackKind::Audio {
            0x0100
        } else {
            0
        };
        buf.extend_from_slice(&volume.to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes()); // reserved
        write_turn_matrix(buf, track);
        let (w_fp, h_fp) = if track.kind == TrackKind::Video {
            (u32::from(track.width) << 16, u32::from(track.height) << 16)
        } else {
            (0, 0)
        };
        buf.extend_from_slice(&w_fp.to_be_bytes());
        buf.extend_from_slice(&h_fp.to_be_bytes());
    });

    if track.priming_ticks > 0 {
        // One edit that starts after the priming samples. A duration of 0 in a fragmented
        // file means "every fragment" (ISO/IEC 14496-12, 8.6.6.3).
        write_box(&mut trak_body, *b"edts", |buf| {
            write_full_box(buf, *b"elst", 0, 0, |b| {
                b.extend_from_slice(&1u32.to_be_bytes()); // entry_count
                b.extend_from_slice(&0u32.to_be_bytes()); // segment_duration
                let media_time = i32::try_from(track.priming_ticks).unwrap_or(0);
                b.extend_from_slice(&media_time.to_be_bytes());
                b.extend_from_slice(&1i16.to_be_bytes()); // media_rate_integer
                b.extend_from_slice(&0i16.to_be_bytes()); // media_rate_fraction
            });
        });
    }

    // mdia
    let mut mdia_body = Vec::with_capacity(384);

    // mdhd (version 1)
    write_full_box(&mut mdia_body, *b"mdhd", 1, 0, |buf| {
        buf.extend_from_slice(&0u64.to_be_bytes()); // creation_time
        buf.extend_from_slice(&0u64.to_be_bytes()); // modification_time
        buf.extend_from_slice(&track.timescale.to_be_bytes());
        buf.extend_from_slice(&0u64.to_be_bytes()); // duration
        buf.extend_from_slice(&pack_iso639_language(track.language.as_deref()).to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
    });

    // hdlr
    let (handler_type, handler_name): (&[u8; 4], &[u8]) = match track.kind {
        TrackKind::Video => (b"vide", b"VideoHandler\0"),
        TrackKind::Audio => (b"soun", b"SoundHandler\0"),
        TrackKind::Subtitle => (b"subt", b"SubtitleHandler\0"),
    };
    write_full_box(&mut mdia_body, *b"hdlr", 0, 0, |buf| {
        buf.extend_from_slice(&0u32.to_be_bytes()); // pre_defined
        buf.extend_from_slice(handler_type);
        buf.extend_from_slice(&[0u8; 12]); // reserved
        buf.extend_from_slice(handler_name);
    });

    // minf
    let mut minf_body = Vec::with_capacity(256);

    match track.kind {
        TrackKind::Video => {
            write_full_box(&mut minf_body, *b"vmhd", 0, 1, |buf| {
                buf.extend_from_slice(&[0u8; 8]); // graphicsmode + opcolor
            });
        }
        TrackKind::Audio => {
            write_full_box(&mut minf_body, *b"smhd", 0, 0, |buf| {
                buf.extend_from_slice(&[0u8; 4]); // balance + reserved
            });
        }
        TrackKind::Subtitle => {
            write_full_box(&mut minf_body, *b"nmhd", 0, 0, |_| {});
        }
    }

    // dinf -> dref -> url
    write_box(&mut minf_body, *b"dinf", |buf| {
        write_full_box(buf, *b"dref", 0, 0, |b| {
            b.extend_from_slice(&1u32.to_be_bytes()); // entry_count = 1
            write_full_box(b, *b"url ", 0, 1, |_| {}); // self-contained
        });
    });

    // stbl
    let mut stbl_body = Vec::with_capacity(256);
    write_stsd_box(&mut stbl_body, track, codec_config, dv_config)?;

    // Empty mandatory sample tables for fragmented MP4
    write_full_box(&mut stbl_body, *b"stts", 0, 0, |buf| {
        buf.extend_from_slice(&0u32.to_be_bytes());
    });
    write_full_box(&mut stbl_body, *b"stsc", 0, 0, |buf| {
        buf.extend_from_slice(&0u32.to_be_bytes());
    });
    write_full_box(&mut stbl_body, *b"stsz", 0, 0, |buf| {
        buf.extend_from_slice(&0u32.to_be_bytes()); // sample_size
        buf.extend_from_slice(&0u32.to_be_bytes()); // sample_count
    });
    write_full_box(&mut stbl_body, *b"stco", 0, 0, |buf| {
        buf.extend_from_slice(&0u32.to_be_bytes());
    });

    write_raw_box(&mut minf_body, *b"stbl", &stbl_body);
    write_raw_box(&mut mdia_body, *b"minf", &minf_body);
    write_raw_box(&mut trak_body, *b"mdia", &mdia_body);
    write_raw_box(out, *b"trak", &trak_body);
    Ok(())
}

fn write_stsd_box(
    out: &mut Vec<u8>,
    track: &Fmp4TrackConfig,
    codec_config: &[u8],
    dv_config: Option<&[u8]>,
) -> CaramelResult<()> {
    let mut entry = Vec::with_capacity(128 + codec_config.len());

    match track.codec {
        MkvCodec::H264 => {
            write_box(&mut entry, *b"avc1", |buf| {
                write_visual_sample_entry_header(buf, track.width, track.height);
                write_raw_box(buf, *b"avcC", codec_config);
            });
        }
        MkvCodec::Hevc => {
            write_box(&mut entry, *b"hvc1", |buf| {
                write_visual_sample_entry_header(buf, track.width, track.height);
                write_raw_box(buf, *b"hvcC", codec_config);
                if let Some(dv) = dv_config
                    && dv.len() >= 5
                {
                    let profile = (dv[2] >> 1) & 0x7F;
                    let fourcc = if profile >= 8 { *b"dvvC" } else { *b"dvcC" };
                    write_raw_box(buf, fourcc, dv);
                }
            });
        }
        MkvCodec::Av1 => {
            if !is_valid_av1c(codec_config) {
                return Err(CaramelError::Validation(
                    "AV1 track has no valid av1C record (CodecPrivate)".into(),
                ));
            }
            write_box(&mut entry, *b"av01", |buf| {
                write_visual_sample_entry_header(buf, track.width, track.height);
                write_raw_box(buf, *b"av1C", codec_config);
            });
        }
        MkvCodec::Vp9 => {
            if !is_valid_vpcc(codec_config) {
                return Err(CaramelError::Validation(
                    "VP9 track has no vpcC record (no readable key frame)".into(),
                ));
            }
            write_box(&mut entry, *b"vp09", |buf| {
                write_visual_sample_entry_header(buf, track.width, track.height);
                // `codec_config` is the whole `vpcC` full box body (version + flags included).
                write_raw_box(buf, *b"vpcC", codec_config);
            });
        }
        MkvCodec::Aac => {
            let asc = if codec_config.is_empty() {
                synthesize_aac_lc_asc(track.sample_rate, track.channels)
            } else {
                codec_config.to_vec()
            };
            write_box(&mut entry, *b"mp4a", |buf| {
                write_audio_sample_entry_header(buf, track.channels, track.sample_rate);
                write_esds_box(buf, track.track_id as u16, &asc);
            });
        }
        MkvCodec::Ac3 => {
            let dac3 = if codec_config.len() >= 3 {
                codec_config[..3].to_vec()
            } else {
                // Default 48 kHz, 5.1/stereo minimal AC3SpecificBox
                vec![0x10, 0x11, 0x40]
            };
            write_box(&mut entry, *b"ac-3", |buf| {
                write_audio_sample_entry_header(buf, track.channels, track.sample_rate);
                write_raw_box(buf, *b"dac3", &dac3);
            });
        }
        MkvCodec::Eac3 => {
            let dec3 = if !codec_config.is_empty() {
                codec_config.to_vec()
            } else {
                // Minimal EC3SpecificBox (data_rate=0, num_ind_sub=0, fscod=0 (48kHz), bsid=16, acmod=2, lfeon=0)
                vec![0x00, 0x00, 0x20, 0x04, 0x00]
            };
            write_box(&mut entry, *b"ec-3", |buf| {
                write_audio_sample_entry_header(buf, track.channels, track.sample_rate);
                write_raw_box(buf, *b"dec3", &dec3);
            });
        }
        MkvCodec::Dts => {
            let ddts = if codec_config.len() >= 20 {
                codec_config[..20].to_vec()
            } else {
                crate::remux::dts::DtsConfig::from_container(track.channels, track.sample_rate)
                    .specific_box
            };
            write_box(&mut entry, *b"dtsc", |buf| {
                write_audio_sample_entry_header(buf, track.channels, track.sample_rate);
                write_raw_box(buf, *b"ddts", &ddts);
            });
        }
        MkvCodec::Opus => {
            // `codec_config` is the `dOps` payload (Opus in ISOBMFF §4.3.2).
            write_box(&mut entry, *b"Opus", |buf| {
                write_audio_sample_entry_header(buf, track.channels, track.sample_rate);
                write_raw_box(buf, *b"dOps", codec_config);
            });
        }
        MkvCodec::Flac => {
            // `codec_config` is the FLAC metadata block sequence (at least STREAMINFO with
            // `is_last = 1`, 38 bytes) wrapped inside the ISO BMFF `dfLa` FullBox.
            write_box(&mut entry, *b"fLaC", |buf| {
                write_audio_sample_entry_header(buf, track.channels, track.sample_rate);
                write_full_box(buf, *b"dfLa", 0, 0, |b| {
                    b.extend_from_slice(codec_config);
                });
            });
        }
        // The LPCM bridge output: `codec_config` is the `pcmC` payload (format flags, bit depth).
        MkvCodec::PcmIntLe if codec_config.len() == 2 => {
            let bits = u16::from(codec_config[1]);
            write_box(&mut entry, *b"ipcm", |buf| {
                write_audio_sample_entry_header_bits(buf, track.channels, track.sample_rate, bits);
                write_full_box(buf, *b"pcmC", 0, 0, |b| {
                    b.extend_from_slice(codec_config);
                });
            });
        }
        MkvCodec::TrueHd
        | MkvCodec::Mp1
        | MkvCodec::Mp2
        | MkvCodec::Mp3
        | MkvCodec::Vorbis
        | MkvCodec::PcmIntLe
        | MkvCodec::PcmIntBe
        | MkvCodec::PcmFloatLe
        | MkvCodec::PcmFloatBe
        | MkvCodec::PcmS8
        | MkvCodec::PcmALaw
        | MkvCodec::PcmMuLaw
        | MkvCodec::Alac => {
            return Err(CaramelError::Validation(format!(
                "codec {:?} must be transcoded before fMP4 muxing",
                track.codec
            )));
        }
        MkvCodec::Mpeg2 | MkvCodec::Vp8 | MkvCodec::ProRes => {
            return Err(CaramelError::Validation(format!(
                "{:?} video is only transcoded, never muxed into fMP4",
                track.codec
            )));
        }
        MkvCodec::Other(ref other) => {
            return Err(CaramelError::Validation(format!(
                "unsupported fMP4 codec: {other}"
            )));
        }
    }

    write_full_box(out, *b"stsd", 0, 0, |buf| {
        buf.extend_from_slice(&1u32.to_be_bytes()); // entry_count = 1
        buf.extend_from_slice(&entry);
    });
    Ok(())
}

fn write_visual_sample_entry_header(buf: &mut Vec<u8>, width: u16, height: u16) {
    buf.extend_from_slice(&[0u8; 6]); // reserved
    buf.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
    buf.extend_from_slice(&[0u8; 16]); // pre_defined + reserved
    buf.extend_from_slice(&width.to_be_bytes());
    buf.extend_from_slice(&height.to_be_bytes());
    buf.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // horizresolution (72 dpi)
    buf.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // vertresolution (72 dpi)
    buf.extend_from_slice(&0u32.to_be_bytes()); // reserved
    buf.extend_from_slice(&1u16.to_be_bytes()); // frame_count
    buf.extend_from_slice(&[0u8; 32]); // compressorname
    buf.extend_from_slice(&0x0018u16.to_be_bytes()); // depth = 24
    buf.extend_from_slice(&(-1i16).to_be_bytes()); // pre_defined = -1
}

fn write_audio_sample_entry_header(buf: &mut Vec<u8>, channels: u16, sample_rate: u32) {
    write_audio_sample_entry_header_bits(buf, channels, sample_rate, 16);
}

/// `AudioSampleEntry` fields with an explicit `samplesize` (the PCM bit depth for `ipcm`).
fn write_audio_sample_entry_header_bits(
    buf: &mut Vec<u8>,
    channels: u16,
    sample_rate: u32,
    sample_size: u16,
) {
    buf.extend_from_slice(&[0u8; 6]); // reserved
    buf.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
    buf.extend_from_slice(&[0u8; 8]); // reserved
    buf.extend_from_slice(&channels.to_be_bytes());
    buf.extend_from_slice(&sample_size.to_be_bytes()); // samplesize
    buf.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
    buf.extend_from_slice(&0u16.to_be_bytes()); // reserved
    let sr_fp = sample_rate.min(u32::from(u16::MAX)) << 16;
    buf.extend_from_slice(&sr_fp.to_be_bytes());
}

fn write_esds_box(buf: &mut Vec<u8>, es_id: u16, audio_specific_config: &[u8]) {
    // DecoderSpecificInfo (tag 0x05)
    let mut dsi = Vec::with_capacity(2 + audio_specific_config.len());
    write_mp4_descriptor(&mut dsi, 0x05, audio_specific_config);

    // DecoderConfigDescriptor (tag 0x04)
    let mut dcd_payload = Vec::with_capacity(13 + dsi.len());
    dcd_payload.push(0x40); // objectTypeIndication: MPEG-4 Audio
    dcd_payload.push(0x15); // streamType: AudioStream (5 << 2 | 1)
    dcd_payload.extend_from_slice(&[0u8; 3]); // bufferSizeDB
    dcd_payload.extend_from_slice(&256_000u32.to_be_bytes()); // maxBitrate
    dcd_payload.extend_from_slice(&128_000u32.to_be_bytes()); // avgBitrate
    dcd_payload.extend_from_slice(&dsi);

    let mut dcd = Vec::with_capacity(2 + dcd_payload.len());
    write_mp4_descriptor(&mut dcd, 0x04, &dcd_payload);

    // SLConfigDescriptor (tag 0x06)
    let mut sl = Vec::with_capacity(3);
    write_mp4_descriptor(&mut sl, 0x06, &[0x02]);

    // ES_Descriptor (tag 0x03)
    let mut es_payload = Vec::with_capacity(3 + dcd.len() + sl.len());
    es_payload.extend_from_slice(&es_id.to_be_bytes());
    es_payload.push(0x00); // flags
    es_payload.extend_from_slice(&dcd);
    es_payload.extend_from_slice(&sl);

    write_full_box(buf, *b"esds", 0, 0, |b| {
        write_mp4_descriptor(b, 0x03, &es_payload);
    });
}

fn write_mp4_descriptor(out: &mut Vec<u8>, tag: u8, payload: &[u8]) {
    out.push(tag);
    // Base-128 expandable length encoding (ISO/IEC 14496-1)
    let len = payload.len();
    if len < 0x80 {
        out.push(len as u8);
    } else if len < 0x4000 {
        out.push(((len >> 7) as u8 & 0x7F) | 0x80);
        out.push((len as u8) & 0x7F);
    } else {
        out.push(((len >> 21) as u8 & 0x7F) | 0x80);
        out.push(((len >> 14) as u8 & 0x7F) | 0x80);
        out.push(((len >> 7) as u8 & 0x7F) | 0x80);
        out.push((len as u8) & 0x7F);
    }
    out.extend_from_slice(payload);
}

/// Synthesizes a 2-byte MPEG-4 AudioSpecificConfig for AAC-LC when `CodecPrivate` is absent.
fn synthesize_aac_lc_asc(sample_rate: u32, channels: u16) -> Vec<u8> {
    let freq_idx: u8 = match sample_rate {
        96_000 => 0,
        88_200 => 1,
        64_000 => 2,
        48_000 => 3,
        44_100 => 4,
        32_000 => 5,
        24_000 => 6,
        22_050 => 7,
        16_000 => 8,
        12_000 => 9,
        11_025 => 10,
        8_000 => 11,
        _ => 3, // 48 kHz default
    };
    let ch_cfg: u8 = (channels.min(7) as u8).max(1);
    // audioObjectType = 2 (AAC-LC, 5 bits) | samplingFrequencyIndex (4 bits) | channelConfiguration (4 bits) | 000
    let b0 = (2u8 << 3) | (freq_idx >> 1);
    let b1 = ((freq_idx & 1) << 7) | (ch_cfg << 3);
    vec![b0, b1]
}

fn pack_iso639_language(lang: Option<&str>) -> u16 {
    let code = lang
        .filter(|s| s.len() >= 3 && s.is_ascii())
        .map(|s| &s.as_bytes()[..3])
        .unwrap_or(b"und");
    let c0 = u16::from(code[0].to_ascii_lowercase().saturating_sub(0x60)) & 0x1F;
    let c1 = u16::from(code[1].to_ascii_lowercase().saturating_sub(0x60)) & 0x1F;
    let c2 = u16::from(code[2].to_ascii_lowercase().saturating_sub(0x60)) & 0x1F;
    (c0 << 10) | (c1 << 5) | c2
}

fn write_unity_matrix(buf: &mut Vec<u8>) {
    const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];
    for val in MATRIX {
        buf.extend_from_slice(&val.to_be_bytes());
    }
}

fn write_box<F: FnOnce(&mut Vec<u8>)>(out: &mut Vec<u8>, box_type: [u8; 4], write_body: F) {
    let start = out.len();
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&box_type);
    write_body(out);
    let size = (out.len() - start) as u32;
    out[start..start + 4].copy_from_slice(&size.to_be_bytes());
}

fn write_full_box<F: FnOnce(&mut Vec<u8>)>(
    out: &mut Vec<u8>,
    box_type: [u8; 4],
    version: u8,
    flags: u32,
    write_body: F,
) {
    let start = out.len();
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&box_type);
    out.push(version);
    out.extend_from_slice(&flags.to_be_bytes()[1..4]);
    write_body(out);
    let size = (out.len() - start) as u32;
    out[start..start + 4].copy_from_slice(&size.to_be_bytes());
}

fn write_raw_box(out: &mut Vec<u8>, box_type: [u8; 4], payload: &[u8]) {
    let size = (8 + payload.len()) as u32;
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(&box_type);
    out.extend_from_slice(payload);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_monotonic_dts_and_cto_for_b_frames() {
        // Simulated 25fps B-frame sequence (40ms = 3600 ticks @ 90kHz)
        // Decode order PTS: 0, 10800, 3600, 7200
        let pts = vec![0u64, 10_800, 3_600, 7_200];
        let (dts, cto, has_cto) = compute_dts_and_cto(&pts);
        assert!(has_cto);
        assert_eq!(dts, vec![0, 3_600, 7_200, 10_800]);
        assert_eq!(cto, vec![0, 7_200, -3_600, -3_600]);
        // Reconstructed PTS == DTS + CTO
        for i in 0..pts.len() {
            assert_eq!((dts[i] as i64 + i64::from(cto[i])) as u64, pts[i]);
        }
    }

    fn test_track(track_id: u32, kind: TrackKind, codec: MkvCodec) -> Fmp4TrackConfig {
        Fmp4TrackConfig {
            track_id,
            mkv_track_number: u64::from(track_id),
            kind,
            codec,
            timescale: 90_000,
            default_duration_ticks: 3_600,
            codec_private: Vec::new(),
            dv_config: None,
            language: None,
            width: 1920,
            height: 1080,
            sample_rate: 48_000,
            channels: 2,
            priming_ticks: 0,
            quarter_turns: 0,
        }
    }

    fn test_frame(track: u64, kind: TrackKind, pts_ms: u64, data: &[u8]) -> MkvFrame {
        MkvFrame {
            track_number: track,
            kind,
            pts_ns: pts_ms * 1_000_000,
            duration_ns: Some(40_000_000),
            is_keyframe: pts_ms == 0,
            data: data.to_vec(),
        }
    }

    /// Reads the boxes at the top of a segment: `(type, offset, size)`.
    fn top_boxes(segment: &[u8]) -> Vec<([u8; 4], usize, usize)> {
        let mut boxes = Vec::new();
        let mut at = 0;
        while at + 8 <= segment.len() {
            let size = u32::from_be_bytes(segment[at..at + 4].try_into().unwrap()) as usize;
            boxes.push((segment[at + 4..at + 8].try_into().unwrap(), at, size));
            at += size;
        }
        assert_eq!(at, segment.len(), "the boxes cover the segment exactly");
        boxes
    }

    #[test]
    fn a_media_segment_is_allocated_once_and_holds_each_track_in_one_run() {
        let tracks = [
            test_track(1, TrackKind::Video, MkvCodec::H264),
            test_track(2, TrackKind::Audio, MkvCodec::Aac),
        ];
        // Interleaved as a file gives them: video, audio, video, audio.
        let frames = vec![
            test_frame(1, TrackKind::Video, 0, b"VIDEO-ONE"),
            test_frame(2, TrackKind::Audio, 0, b"aa"),
            test_frame(1, TrackKind::Video, 40, b"VIDEO-TWO!"),
            test_frame(2, TrackKind::Audio, 21, b"bbb"),
        ];

        let segment = build_media_segment(&tracks, frames, 7, &IdentityTransform).unwrap();

        // The buffer was sized exactly before the first byte was written: it never grew.
        // (`Vec::with_capacity` may give more than asked; for bytes it gives exactly that.)
        assert_eq!(segment.capacity(), segment.len());

        let boxes = top_boxes(&segment);
        let kinds: Vec<&[u8; 4]> = boxes.iter().map(|(kind, _, _)| kind).collect();
        assert_eq!(kinds, [b"styp", b"moof", b"mdat"]);
        assert_eq!(boxes[0].2, STYP_BOX_LEN);

        // mdat: all of the video track, then all of the audio track, each in decode order.
        let (_, moof_at, moof_size) = boxes[1];
        let (_, mdat_at, mdat_size) = boxes[2];
        let payload = &segment[mdat_at + 8..mdat_at + mdat_size];
        assert_eq!(payload, b"VIDEO-ONEVIDEO-TWO!aabbb");

        // Each `trun` points at the first byte of its own track (offsets count from `moof`).
        let moof = &segment[moof_at..moof_at + moof_size];
        let data_offsets: Vec<usize> = moof
            .windows(4)
            .enumerate()
            .filter(|(_, w)| w == b"trun")
            // trun: type, version + flags (4), sample_count (4), data_offset (4)
            .map(|(at, _)| i32::from_be_bytes(moof[at + 12..at + 16].try_into().unwrap()) as usize)
            .collect();
        assert_eq!(data_offsets.len(), 2);
        let video_at = moof_at + data_offsets[0];
        let audio_at = moof_at + data_offsets[1];
        assert_eq!(&segment[video_at..video_at + 9], b"VIDEO-ONE");
        assert_eq!(&segment[audio_at..audio_at + 5], b"aabbb");
    }

    /// Doubles every video sample and empties every audio one: sizes in the `trun` and the
    /// place of each track in the `mdat` must follow what the transform returns.
    struct Resizing;

    impl FrameTransform for Resizing {
        fn transform_frame(&self, ctx: &FrameContext, payload: Vec<u8>) -> CaramelResult<Vec<u8>> {
            Ok(match ctx.track_kind {
                TrackKind::Video => payload.repeat(2),
                _ => Vec::new(),
            })
        }
    }

    #[test]
    fn a_media_segment_follows_a_transform_that_resizes_samples_and_skips_an_empty_track() {
        let tracks = [
            test_track(1, TrackKind::Video, MkvCodec::H264),
            // No frame of this track in the segment: it gets no `traf` and no bytes.
            test_track(2, TrackKind::Audio, MkvCodec::Aac),
            test_track(3, TrackKind::Audio, MkvCodec::Aac),
        ];
        // Video in decode order with a B-frame (shown at 40 ms, decoded after the one at 80 ms).
        let frames = vec![
            test_frame(1, TrackKind::Video, 0, b"I"),
            test_frame(3, TrackKind::Audio, 0, b"dropped"),
            test_frame(1, TrackKind::Video, 80, b"Pp"),
            test_frame(1, TrackKind::Video, 40, b"Bbb"),
        ];

        let segment = build_media_segment(&tracks, frames, 0, &Resizing).unwrap();
        assert_eq!(segment.capacity(), segment.len());

        let boxes = top_boxes(&segment);
        let (_, moof_at, moof_size) = boxes[1];
        let (_, mdat_at, mdat_size) = boxes[2];
        assert_eq!(&segment[mdat_at + 8..mdat_at + mdat_size], b"IIPpPpBbbBbb");

        let moof = &segment[moof_at..moof_at + moof_size];
        let truns: Vec<usize> = moof
            .windows(4)
            .enumerate()
            .filter(|(_, w)| w == b"trun")
            .map(|(at, _)| at)
            .collect();
        // Tracks 1 and 3 only; track 3 holds one sample of no byte.
        assert_eq!(truns.len(), 2);

        // Video `trun`: version 1 (signed composition offsets), three samples whose sizes are
        // the transformed ones. Layout after the type: version + flags (4), sample_count (4),
        // data_offset (4), then duration, size, flags, offset (4 bytes each) per sample.
        let video = &moof[truns[0] + 4..];
        assert_eq!(video[0], 1);
        assert_eq!(u32::from_be_bytes(video[4..8].try_into().unwrap()), 3);
        let sizes: Vec<u32> = (0..3)
            .map(|i| {
                u32::from_be_bytes(video[12 + i * 16 + 4..12 + i * 16 + 8].try_into().unwrap())
            })
            .collect();
        assert_eq!(sizes, [2, 4, 6]);
        let data_offset = i32::from_be_bytes(video[8..12].try_into().unwrap()) as usize;
        assert_eq!(moof_at + data_offset, mdat_at + 8);

        // The emptied audio track starts where the video ends: at the end of the `mdat`.
        let audio = &moof[truns[1] + 4..];
        let data_offset = i32::from_be_bytes(audio[8..12].try_into().unwrap()) as usize;
        assert_eq!(moof_at + data_offset, segment.len());
    }

    /// `hvcC` head of a 4K Blu-ray: Main 10, High tier, level 5.1 (general_level_idc 153).
    fn uhd_bluray_hvcc() -> Vec<u8> {
        let mut hvcc = vec![0u8; 23];
        hvcc[0] = 1;
        hvcc[1] = 0x20 | 2; // profile_space 0, High tier, profile_idc 2 (Main 10)
        hvcc[2..6].copy_from_slice(&0x2000_0000u32.to_be_bytes());
        hvcc[6] = 0xB0;
        hvcc[12] = 153;
        hvcc
    }

    #[test]
    fn hevc_codec_string_carries_the_real_tier_level_and_flags() {
        assert_eq!(
            hevc_codec_string(&uhd_bluray_hvcc()).as_deref(),
            Some("hvc1.2.4.H153.B0")
        );

        // Main profile, Main tier, level 4.0, constraint bytes 0x90 0x00...
        let mut main = vec![0u8; 23];
        main[0] = 1;
        main[1] = 1;
        main[2..6].copy_from_slice(&0x6000_0000u32.to_be_bytes());
        main[6] = 0x90;
        main[12] = 120;
        assert_eq!(
            hevc_codec_string(&main).as_deref(),
            Some("hvc1.1.6.L120.90")
        );

        // No constraint byte set: the string stops after the level.
        main[6] = 0;
        assert_eq!(hevc_codec_string(&main).as_deref(), Some("hvc1.1.6.L120"));

        assert_eq!(hevc_codec_string(&[1, 2, 3]), None);
    }

    #[test]
    fn dolby_vision_profile_8_is_announced_with_its_compatible_range() {
        // dv_profile 8, dv_level 6, RPU + BL, compatibility id 1 (HDR10).
        let p81 = [1u8, 0, 8 << 1, (6 << 3) | 0b101, 1 << 4];
        assert_eq!(
            dolby_vision_hls_signal(&p81),
            Some(DolbyVisionHlsSignal {
                supplemental_codecs: "dvh1.08.06/db1p".to_string(),
                video_range: "PQ",
            })
        );

        // Compatibility id 4 (HLG) is profile 8.4.
        let p84 = [1u8, 0, 8 << 1, (6 << 3) | 0b101, 4 << 4];
        assert_eq!(
            dolby_vision_hls_signal(&p84).map(|s| (s.supplemental_codecs, s.video_range)),
            Some(("dvh1.08.06/db4h".to_string(), "HLG"))
        );

        // Profile 7 (dual layer) and profile 5 are not cross-compatible streams.
        let p7 = [1u8, 0, 7 << 1, (6 << 3) | 0b111, 6 << 4];
        assert_eq!(dolby_vision_hls_signal(&p7), None);
        let p5 = [1u8, 0, 5 << 1, (6 << 3) | 0b101, 0];
        assert_eq!(dolby_vision_hls_signal(&p5), None);
        assert_eq!(dolby_vision_hls_signal(&[1, 0]), None);
    }

    #[test]
    fn packs_iso639_language_codes() {
        assert_eq!(pack_iso639_language(Some("und")), 0x55C4);
        assert_eq!(pack_iso639_language(None), 0x55C4);
        assert_eq!(pack_iso639_language(Some("eng")), 0x15C7);
    }

    #[test]
    fn synthesizes_aac_lc_asc_48k_stereo() {
        // AAC-LC (2), 48kHz (3), stereo (2) -> 0x11, 0x90
        assert_eq!(synthesize_aac_lc_asc(48_000, 2), vec![0x11, 0x90]);
    }
}
