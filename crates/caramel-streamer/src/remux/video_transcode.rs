//! Fallback video transcoding in pure Rust (`CAR-18`, step 2).
//!
//! When a player cannot decode a film's video (MPEG-2 from a DVD, ProRes, 10-bit H.264, HEVC in
//! Firefox, AV1/VP9 in an older Safari, VP8 with another audio track), each HLS segment is
//! decoded with `craft-video`, deinterlaced if needed, scaled down to fit the server's size budget, and encoded again as 8-bit H.264 High.
//!
//! Every segment starts on a source key frame and is encoded by a fresh encoder whose first
//! picture is an IDR, so segments stay independent: seeking works, and two segments can be built
//! at the same time. All encoders share one configuration, so their SPS/PPS (the `avcC` of the
//! init segment) are identical.
//!
//! An HDR source (PQ or HLG) is tone-mapped to BT.709 SDR on the scaled planes (`CAR-172`,
//! see [`crate::remux::tone_map`]): 8-bit H.264 cannot carry HDR, and HDR tags on it would make
//! every player show washed-out colours.
//!
//! The pipeline streams picture by picture (decode → scale → encode) to keep memory flat on a
//! 1 GB NAS: only the scaled pictures waiting in the encoder's lookahead are held.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use caramel_core::{CaramelError, CaramelResult, TrackKind};
use craft_media::{CodecId, CodecParams};
use craft_video::TrackDecoder;
use craft_video::frame::{
    ColorFamily, ColorTags, FieldOrder, Plane, Samples, Subsampling, VideoFrame,
};
use craft_video::h264::{
    ColorConfig, Encoder, EncoderConfig, PacketFormat, Preset, Profile, RateControl, YuvFrame,
};
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::remux::hdr10plus_dv::access_unit_static_metadata;
use crate::remux::mkv_reader::{MkvCodec, MkvFrame, MkvTrack};
use crate::remux::tone_map::{HdrTransfer, ToneMapper, content_peak_nits};

/// Default output height when nothing else is configured: 720p on a desktop-class CPU,
/// 480p on ARM boards and NAS (measured on a DS223j: 24 fps at 480p, 9 fps at 720p).
#[must_use]
pub fn default_max_height() -> u32 {
    if cfg!(any(target_arch = "x86_64", target_os = "macos")) {
        720
    } else {
        480
    }
}

/// Tallest source picture the fallback transcode accepts: unlimited on a desktop-class CPU,
/// 1088 lines on ARM boards and NAS, whose RAM (1 GB on a DS223j) cannot hold the 4K reference
/// pictures of the decoder.
#[must_use]
pub fn max_source_height() -> Option<u32> {
    if cfg!(any(target_arch = "x86_64", target_os = "macos")) {
        None
    } else {
        Some(1088)
    }
}

/// `true` when a source picture `height` lines tall is too big to transcode on this machine
/// (see [`max_source_height`]).
#[must_use]
pub fn source_too_tall(height: u32) -> bool {
    max_source_height().is_some_and(|max| height > max)
}

/// Most coded luma samples of an H.264 picture: the largest frame of level 6.2 (8192×4352).
pub(crate) const MAX_H264_CODED_PIXELS: u64 = 8192 * 4352;

/// Most pictures one packet may hand back. A packet is one access unit; with reordering the
/// decoder releases a few at once, never dozens.
const MAX_PICTURES_PER_PACKET: usize = 32;

/// The coded size an H.264 NAL declares when it is a sequence parameter set, `None` for any
/// other NAL. `Some(None)`: a parameter set that cannot be read, which no decoder should get.
///
/// The decoder sizes its pictures on this, wherever the parameter set comes from: the
/// configuration record or the middle of the stream. The container's width and height are
/// other fields, which a file can set to anything.
pub(crate) fn h264_sps_coded_size(nal: &rust_h264::nal::NalUnit<'_>) -> Option<Option<(u32, u32)>> {
    if nal.nal_unit_type != rust_h264::nal::NalUnitType::Sps {
        return None;
    }
    Some(
        rust_h264::nal::parse_sps_info(nal)
            .ok()
            .map(|info| (info.coded_width, info.coded_height)),
    )
}

/// `true` when the fallback transcode may give `nal` to its H.264 decoder: any NAL but a
/// parameter set that is unreadable, larger than the format allows, or taller than this
/// machine can decode (see [`max_source_height`]).
fn h264_nal_fits_this_machine(nal: &rust_h264::nal::NalUnit<'_>) -> bool {
    match h264_sps_coded_size(nal) {
        None => true,
        Some(None) => false,
        Some(Some((width, height))) => {
            u64::from(width) * u64::from(height) <= MAX_H264_CODED_PIXELS
                // Coded heights are multiples of 16: 1080 lines are coded as 1088.
                && !source_too_tall(height)
        }
    }
}

/// Serialises video transcodes across every session of the server.
static TRANSCODE_TURN: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

/// This server's transcode turn, held while the value lives.
#[derive(Debug)]
pub struct TranscodeTurn {
    _permit: Option<tokio::sync::SemaphorePermit<'static>>,
}

/// Waits for this server's transcode turn. One conversion runs at a time: each already uses
/// every core, and two at once would only double the memory (a NAS has 1 GB) and make both
/// late.
///
/// Wait here *before* handing the work to a blocking thread: a request whose player went away
/// (seek, tab closed) is dropped while it waits and leaves the queue at once, holding no file
/// and no frame. Move the turn into the blocking task so it lasts until the work really ends.
pub async fn transcode_turn() -> TranscodeTurn {
    // The semaphore is never closed, so `acquire` cannot fail.
    TranscodeTurn {
        _permit: TRANSCODE_TURN.acquire().await.ok(),
    }
}

/// Error text of a transcode stopped because its request was dropped.
pub(crate) const CANCELLED: &str = "video transcode cancelled: the player went away";

/// Constant quality of the H.264 output (roughly the QP of P frames).
const OUTPUT_CRF: f32 = 23.0;

/// Packets read from the start of the film to find the first decodable picture at open.
const PROBE_PACKETS: usize = 120;

/// Output size and quality of a fallback transcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VideoTranscodeTarget {
    /// The picture fits in a 16:9 box this tall (720 → 1280×720). Never upscaled.
    pub max_height: u32,
    /// Taller box used instead when the video chip encodes and the source is at most 1080p
    /// (`None`: always `max_height`). The chip encodes 1080p as fast as 720p; what limits a
    /// 4K source is its software decoding, so a 4K film keeps `max_height`.
    pub hardware_max_height: Option<u32>,
}

impl Default for VideoTranscodeTarget {
    fn default() -> Self {
        Self {
            max_height: default_max_height(),
            hardware_max_height: Some(HARDWARE_MAX_HEIGHT),
        }
    }
}

/// Output height when the video chip encodes a source of 1080p or less. Measured on an M1
/// iMac (2026-12-13): 1080p HEVC → 1080p at 7.6x real time with the chip, 2.5x in software.
pub const HARDWARE_MAX_HEIGHT: u32 = 1080;

/// Tallest source (coded height, so 1080p counts as 1088) that gets [`HARDWARE_MAX_HEIGHT`].
pub const HARDWARE_FULL_SIZE_SOURCE: u32 = 1088;

/// The box height for `source_height` lines: the hardware one when the chip encodes a source
/// of 1080p or less, else `max_height`.
fn box_height(target: VideoTranscodeTarget, source_height: u32, hardware: bool) -> u32 {
    match target.hardware_max_height {
        Some(h) if hardware && source_height <= HARDWARE_FULL_SIZE_SOURCE => h,
        _ => target.max_height,
    }
}

/// The `craft-video` codec behind a container codec this module can decode.
#[must_use]
pub fn decoder_codec(codec: &MkvCodec) -> Option<CodecId> {
    match codec {
        MkvCodec::H264 => Some(CodecId::H264),
        MkvCodec::Hevc => Some(CodecId::Hevc),
        MkvCodec::Av1 => Some(CodecId::Av1),
        MkvCodec::Vp9 => Some(CodecId::Vp9),
        MkvCodec::Mpeg2 => Some(CodecId::Mpeg2Video),
        MkvCodec::Vp8 => Some(CodecId::Vp8),
        MkvCodec::ProRes => Some(CodecId::ProRes),
        _ => None,
    }
}

/// What the first decoded picture says about the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePicture {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    /// Sample aspect ratio (`1:1` for square pixels; DVDs are anamorphic).
    pub sar: (u32, u32),
    pub interlaced: bool,
}

/// A configured fallback transcoder for one video track.
#[derive(Debug, Clone)]
pub struct VideoTranscoder {
    params: CodecParams,
    track_number: u64,
    source: SourcePicture,
    out_width: u32,
    out_height: u32,
    fps_num: u32,
    fps_den: u32,
    frame_duration_ns: u64,
    color: ColorConfig,
    avcc: Vec<u8>,
    /// H.264 above 8 bits: decoded by `rust_h264`.
    deep_h264: bool,
    /// Set for an HDR source: its pictures are converted to SDR.
    tone_map: Option<Arc<ToneMapper>>,
    /// Which H.264 encoder writes the segments (the same for all of them).
    backend: EncoderBackend,
}

/// The H.264 encoder behind a transcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderBackend {
    /// `craft-video`'s pure Rust encoder, on the CPU.
    Software,
    /// The machine's video chip (`caramel-hwcodec`: VideoToolbox on a Mac, NVENC or VA-API on
    /// a Linux PC, Media Foundation on Windows).
    Hardware,
}

impl EncoderBackend {
    /// Short name for logs: `software`, or the hardware backend (`VideoToolbox`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Software => "software",
            Self::Hardware => caramel_hwcodec::backend_name().unwrap_or("hardware"),
        }
    }
}

/// Whether video conversions may use the video chip: `CARAMEL_TRANSCODE_HW`, else the
/// switch in Settings ([`set_video_chip_preference`]), else the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareSetting {
    /// `0`, `off`, `false`, `no`: always the software encoder.
    Off,
    /// `1`, `on`, `true`, `yes`: the video chip whenever an encoder opens on it, including
    /// through a backend Caramel has not been tested with on a real chip yet (NVENC, VA-API, Media Foundation).
    On,
    /// Unset or anything else: the video chip only through a backend proven on real hardware
    /// (VideoToolbox on a Mac).
    Auto,
}

fn hardware_setting(value: Option<&str>) -> Option<HardwareSetting> {
    let value = value?.trim();
    let is = |words: &[&str]| words.iter().any(|w| value.eq_ignore_ascii_case(w));
    if is(&["0", "off", "false", "no"]) {
        Some(HardwareSetting::Off)
    } else if is(&["1", "on", "true", "yes"]) {
        Some(HardwareSetting::On)
    } else {
        None
    }
}

/// The switch of Settings: 0 = not set (default), 1 = off, 2 = on.
static PREFERENCE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Records the Settings switch of the video chip: `Some(true)` on, `Some(false)` off, `None`
/// the default. `CARAMEL_TRANSCODE_HW`, when set, still wins. Applies from the next video
/// conversion on.
pub fn set_video_chip_preference(preference: Option<bool>) {
    let raw = match preference {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    PREFERENCE.store(raw, std::sync::atomic::Ordering::Relaxed);
}

fn preference_setting() -> HardwareSetting {
    match PREFERENCE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => HardwareSetting::Off,
        2 => HardwareSetting::On,
        _ => HardwareSetting::Auto,
    }
}

/// `true` when `CARAMEL_TRANSCODE_HW` holds a value Caramel understands: Settings cannot
/// change the video chip then.
#[must_use]
pub fn video_chip_set_by_environment() -> bool {
    hardware_setting(std::env::var("CARAMEL_TRANSCODE_HW").ok().as_deref()).is_some()
}

fn resolve_setting(environment: Option<&str>, preference: HardwareSetting) -> HardwareSetting {
    hardware_setting(environment).unwrap_or(preference)
}

/// What decides the video chip right now: `CARAMEL_TRANSCODE_HW`, else Settings.
#[must_use]
pub fn hardware_setting_now() -> HardwareSetting {
    resolve_setting(
        std::env::var("CARAMEL_TRANSCODE_HW").ok().as_deref(),
        preference_setting(),
    )
}

/// `true` when this build has at least one way to reach a video chip.
#[must_use]
pub fn video_chip_compiled() -> bool {
    !caramel_hwcodec::candidates().is_empty()
}

/// `true` when transcodes use the video chip: allowed by [`hardware_setting_now`], and an
/// encoder opens on this machine (looked for once, on the first need, not at start-up).
#[must_use]
pub fn hardware_encoder_available() -> bool {
    match hardware_setting_now() {
        HardwareSetting::Off => false,
        HardwareSetting::On => caramel_hwcodec::h264_available(),
        // Without a proven backend in this build, the drivers are not even loaded.
        HardwareSetting::Auto => {
            caramel_hwcodec::candidates().iter().any(|b| b.proven())
                && caramel_hwcodec::backend().is_some_and(caramel_hwcodec::Backend::proven)
        }
    }
}

/// For the log, when the video chip is turned on by hand (`CARAMEL_TRANSCODE_HW=1` or the
/// Settings switch): which backend video transcodes use, or why each one tried did not open.
/// `None` when the setting is not on. Looks for the chip like [`hardware_encoder_available`]
/// does; read again on each call, since the switch can change while Caramel runs.
#[must_use]
pub fn hardware_notice() -> Option<String> {
    (hardware_setting_now() == HardwareSetting::On).then(|| {
        let report = video_chip_report();
        hardware_notice_text(report.backend, &report.failures)
    })
}

/// What looking for a video chip finds on this machine, whatever `CARAMEL_TRANSCODE_HW` or
/// Settings say (`caramel --video-chip`, Settings > Playback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoChipReport {
    /// The backend an encoder opened on (`VideoToolbox`, `NVENC`, `VA-API`, `Media Foundation`).
    pub backend: Option<&'static str>,
    /// That backend is used without asking; the others wait to be turned on (Settings or
    /// `CARAMEL_TRANSCODE_HW=1`).
    pub on_by_default: bool,
    /// Video transcodes use that backend with the current setting.
    pub in_use: bool,
    /// `backend: reason` for each backend that did not open.
    pub failures: Vec<String>,
}

/// Looks for a video chip encoder now (opens a small real session on each backend).
#[must_use]
pub fn video_chip_report() -> VideoChipReport {
    let backend = caramel_hwcodec::backend();
    let on_by_default = backend.is_some_and(caramel_hwcodec::Backend::proven);
    VideoChipReport {
        backend: backend.map(caramel_hwcodec::Backend::name),
        on_by_default,
        in_use: match hardware_setting_now() {
            HardwareSetting::Off => false,
            HardwareSetting::On => backend.is_some(),
            HardwareSetting::Auto => on_by_default,
        },
        failures: caramel_hwcodec::detection_failures()
            .iter()
            .map(|(backend, why)| {
                // The backends start their own messages with their name.
                if why.starts_with(backend.name()) {
                    why.clone()
                } else {
                    format!("{}: {why}", backend.name())
                }
            })
            .collect(),
    }
}

fn hardware_notice_text(backend: Option<&str>, failures: &[String]) -> String {
    let mut text = match backend {
        Some(backend) => format!("video transcodes use the video chip ({backend})"),
        None => "CARAMEL_TRANSCODE_HW is on but no video chip encoder opened: video transcodes stay on the processor".to_owned(),
    };
    if !failures.is_empty() {
        text.push_str("; not usable: ");
        text.push_str(&failures.join("; "));
    }
    text
}

impl VideoTranscoder {
    /// Prepares the transcode of `track`, decoding its first picture from `first_packets`
    /// (the first frames of the film, in decode order) to learn its real size and format.
    pub fn new(
        track: &MkvTrack,
        first_packets: &[MkvFrame],
        target: VideoTranscodeTarget,
    ) -> CaramelResult<Self> {
        let codec = decoder_codec(&track.codec).ok_or_else(|| {
            CaramelError::Validation(format!(
                "video codec {} cannot be transcoded",
                track.codec_id
            ))
        })?;
        let mut params = CodecParams::new(codec);
        params.extradata.clone_from(&track.codec_private);
        params.width = track.width;
        params.height = track.height;
        // Checked on the track really read (the server only guesses which one an MP4 with
        // several video tracks gives): Profile 5 has no HDR10 base, its colours would be wrong.
        if is_dolby_vision_profile_5(track.dv_config.as_deref()) {
            return Err(CaramelError::Validation(
                "Dolby Vision Profile 5 video cannot be converted".into(),
            ));
        }
        // Refused before any picture is decoded: the decoder's own buffers are the problem.
        if let Some(height) = track.height.filter(|h| source_too_tall(*h)) {
            return Err(too_tall_error(height));
        }

        let (first, deep_h264) = first_picture(&params, first_packets)?;
        // The container header can be missing or wrong: the decoded picture has the last word.
        if source_too_tall(first.height()) {
            return Err(too_tall_error(first.height()));
        }
        let source = SourcePicture {
            width: first.width(),
            height: first.height(),
            bit_depth: first.bit_depth(),
            sar: first
                .sar
                .filter(|(n, d)| *n > 0 && *d > 0)
                .unwrap_or((1, 1)),
            interlaced: first.field_order != FieldOrder::Progressive,
        };
        // Read once: the Settings switch may change while this film opens.
        let try_hardware = hardware_encoder_available();
        let (out_width, out_height) =
            output_size(&source, box_height(target, source.height, try_hardware));

        let frame_duration_ns = track
            .default_duration_ns
            .filter(|ns| *ns >= 1_000_000)
            .unwrap_or(41_708_333); // 23.976 fps
        let (fps_num, fps_den) = frame_rate(frame_duration_ns);
        let tone_map = HdrTransfer::from_tags(first.color).map(|transfer| {
            let peak = if params.codec == CodecId::Hevc {
                hevc_peak_nits(&track.codec_private, first_packets)
            } else {
                content_peak_nits(0, 0)
            };
            Arc::new(ToneMapper::new(transfer, peak))
        });
        let color = if tone_map.is_some() {
            BT709
        } else {
            output_color(&first)
        };

        // The video chip when there is one; its `avcC` is only known once a picture is out,
        // so the first picture is encoded once here. Any failure keeps the software encoder.
        let hardware_avcc = try_hardware
            .then(|| {
                let mut scaler =
                    Scaler::new(out_width, out_height, tone_map.as_ref().map(Arc::clone));
                let picture = scaler.scale(&first).ok()?;
                let mut encoder = SegmentEncoder::open(
                    EncoderBackend::Hardware,
                    out_width,
                    out_height,
                    fps_num,
                    fps_den,
                    color,
                )
                .ok()?;
                encoder.encode(&picture, 0).ok()?;
                encoder.flush().ok()?;
                encoder.avcc()
            })
            .flatten();
        let (backend, avcc, out_width, out_height) = match hardware_avcc {
            Some(avcc) => (EncoderBackend::Hardware, avcc, out_width, out_height),
            None => {
                // The software encoder gets the software size budget.
                let (out_width, out_height) = output_size(&source, target.max_height);
                let encoder = Encoder::new(encoder_config(
                    out_width, out_height, fps_num, fps_den, color,
                ))
                .map_err(setup_error)?;
                (
                    EncoderBackend::Software,
                    encoder.avcc(),
                    out_width,
                    out_height,
                )
            }
        };

        Ok(Self {
            params,
            track_number: track.track_number,
            source,
            out_width,
            out_height,
            fps_num,
            fps_den,
            frame_duration_ns,
            color,
            avcc,
            deep_h264,
            tone_map,
            backend,
        })
    }

    /// The H.264 encoder this transcoder uses.
    #[must_use]
    pub fn backend(&self) -> EncoderBackend {
        self.backend
    }

    /// The `avcC` record of every segment this transcoder writes.
    #[must_use]
    pub fn avcc(&self) -> &[u8] {
        &self.avcc
    }

    /// Output picture size.
    #[must_use]
    pub fn output_size(&self) -> (u32, u32) {
        (self.out_width, self.out_height)
    }

    /// What the first decoded picture said about the source.
    #[must_use]
    pub fn source(&self) -> SourcePicture {
        self.source
    }

    /// Duration of one output frame, in nanoseconds.
    #[must_use]
    pub fn frame_duration_ns(&self) -> u64 {
        self.frame_duration_ns
    }

    /// Decodes the video `packets` of one segment and encodes them again as length-prefixed
    /// H.264 samples, in decode order.
    ///
    /// `packets` are in decode order, starting on the segment's key frame, and should run a
    /// little past `end_ns`: with open GOPs, the last pictures of a segment come after the next
    /// key frame in decode order and need it as a reference. Only pictures shown in
    /// `[start_ns, end_ns)` are encoded. A packet the decoder rejects (a leading picture whose
    /// reference lies in the previous segment) is skipped.
    ///
    /// `cancel` is read before every packet: once set (the request was dropped), the work
    /// stops with an error instead of converting a segment nobody will read.
    ///
    /// When the video chip fails (it stopped answering, or is gone), the segment is written
    /// again by the software encoder at the same size: its own SPS and PPS go in-band, so the
    /// player keeps going (`CAR-323`). Once the chip has left a call unanswered, later
    /// segments skip it at once (`caramel_hwcodec` remembers it until Caramel restarts).
    pub fn transcode_segment(
        &self,
        packets: &[MkvFrame],
        start_ns: u64,
        end_ns: u64,
        cancel: &AtomicBool,
    ) -> CaramelResult<Vec<MkvFrame>> {
        match self.transcode_segment_with(self.backend, packets, start_ns, end_ns, cancel) {
            Err(error)
                if self.backend == EncoderBackend::Hardware && is_video_chip_error(&error) =>
            {
                self.transcode_segment_with(
                    EncoderBackend::Software,
                    packets,
                    start_ns,
                    end_ns,
                    cancel,
                )
            }
            result => result,
        }
    }

    fn transcode_segment_with(
        &self,
        backend: EncoderBackend,
        packets: &[MkvFrame],
        start_ns: u64,
        end_ns: u64,
        cancel: &AtomicBool,
    ) -> CaramelResult<Vec<MkvFrame>> {
        let packets: Vec<&MkvFrame> = packets
            .iter()
            .filter(|p| p.track_number == self.track_number)
            .collect();
        // Every picture shown before `end_ns` is decoded once the last such packet is in. With
        // open GOPs those last pictures follow the next key frame in decode order, so that key
        // frame (their reference) is included too.
        let needed = packets
            .iter()
            .rposition(|p| p.pts_ns < end_ns)
            .map_or(0, |i| i + 1);
        let mut decoder = SourceDecoder::new(&self.params, self.deep_h264)?;
        let mut encoder = SegmentEncoder::open(
            backend,
            self.out_width,
            self.out_height,
            self.fps_num,
            self.fps_den,
            self.color,
        )?;
        let mut scaler = Scaler::new(
            self.out_width,
            self.out_height,
            self.tone_map.as_ref().map(Arc::clone),
        );

        // Presentation time (ns) of each picture handed to the encoder, by input index.
        let mut pts_by_index: Vec<u64> = Vec::new();
        let mut encoded = Vec::new();
        let mut last_pts: Option<u64> = None;

        let mut feed = |frame: VideoFrame,
                        encoder: &mut SegmentEncoder,
                        scaler: &mut Scaler,
                        pts_by_index: &mut Vec<u64>,
                        encoded: &mut Vec<EncodedPicture>|
         -> CaramelResult<()> {
            let Some(pts) = frame.pts.and_then(|p| u64::try_from(p).ok()) else {
                return Ok(());
            };
            if pts < start_ns || pts >= end_ns {
                return Ok(());
            }
            // Display order must move forward; a late leftover of the previous GOP is dropped.
            if last_pts.is_some_and(|prev| pts <= prev) {
                return Ok(());
            }
            last_pts = Some(pts);
            let picture = scaler.scale(&frame)?;
            let index = i64::try_from(pts_by_index.len()).unwrap_or(i64::MAX);
            pts_by_index.push(pts);
            encoded.extend(encoder.encode(&picture, index)?);
            Ok(())
        };

        for packet in &packets[..needed] {
            if cancel.load(Ordering::Relaxed) {
                return Err(CaramelError::Internal(CANCELLED.into()));
            }
            let pts = i64::try_from(packet.pts_ns).unwrap_or(i64::MAX);
            for frame in decoder.decode(&packet.data, pts) {
                feed(
                    frame,
                    &mut encoder,
                    &mut scaler,
                    &mut pts_by_index,
                    &mut encoded,
                )?;
            }
        }
        for frame in decoder.flush() {
            feed(
                frame,
                &mut encoder,
                &mut scaler,
                &mut pts_by_index,
                &mut encoded,
            )?;
        }
        encoded.extend(encoder.flush()?);
        // A hardware encoder writes the same parameter sets for one configuration (checked by
        // a test on the Mac). Should one ever differ from the init segment's `avcC`, they are
        // sent in-band ahead of the segment's IDR, so the player still decodes it.
        if let Some(first) = encoded.first_mut()
            && let Some(avcc) = encoder.avcc().filter(|a| *a != self.avcc)
        {
            let mut data = in_band_parameter_sets(&avcc);
            data.append(&mut first.data);
            first.data = data;
        }

        let mut out = Vec::with_capacity(encoded.len());
        for (i, packet) in encoded.into_iter().enumerate() {
            let index = usize::try_from(packet.index).unwrap_or(usize::MAX);
            let Some(&pts_ns) = pts_by_index.get(index) else {
                continue;
            };
            let next = pts_by_index.get(index + 1).copied();
            let duration_ns = next
                .map(|n| n.saturating_sub(pts_ns))
                .filter(|d| *d > 0)
                .unwrap_or(self.frame_duration_ns);
            out.push(MkvFrame {
                track_number: self.track_number,
                kind: TrackKind::Video,
                pts_ns,
                duration_ns: Some(duration_ns),
                // Only the first picture of a segment is an IDR (no B-frames, no scene cuts).
                is_keyframe: packet.keyframe || i == 0,
                data: packet.data,
            });
        }
        Ok(out)
    }
}

/// BT.709 colour tags, limited range: what a tone-mapped picture is.
const BT709: ColorConfig = ColorConfig {
    primaries: 1,
    transfer: 1,
    matrix: 1,
    full_range: false,
};

/// The peak light level of an HEVC film, read from the static HDR10 metadata (mastering
/// display, content light level) its first access units repeat; 1000 cd/m² when absent.
fn hevc_peak_nits(hvcc: &[u8], packets: &[MkvFrame]) -> f64 {
    // `lengthSizeMinusOne` is the low two bits of byte 21 of the `hvcC` record.
    let length_size = hvcc.get(21).map_or(4, |b| usize::from(b & 3) + 1);
    packets
        .iter()
        .take(PROBE_PACKETS)
        .find_map(|p| access_unit_static_metadata(&p.data, length_size))
        .map_or_else(
            || content_peak_nits(0, 0),
            |meta| content_peak_nits(meta.max_cll, meta.max_display_luminance),
        )
}

/// Whether a `DOVIDecoderConfigurationRecord` (`dvcC`/`dvvC` payload) announces Profile 5:
/// `dv_profile` is the top 7 bits of its third byte.
fn is_dolby_vision_profile_5(record: Option<&[u8]>) -> bool {
    record.is_some_and(|r| r.len() >= 3 && r[2] >> 1 == 5)
}

fn too_tall_error(height: u32) -> CaramelError {
    CaramelError::Validation(format!(
        "this video ({height} lines) is too big to convert on this machine"
    ))
}

/// Decodes `packets` until the first picture comes out. Returns it, and whether the stream is
/// H.264 deeper than 8 bits (which `craft-video` does not decode yet: `rust_h264` does).
fn first_picture(params: &CodecParams, packets: &[MkvFrame]) -> CaramelResult<(VideoFrame, bool)> {
    let mut last_error = String::new();
    for deep_h264 in [false, true] {
        if deep_h264 && params.codec != CodecId::H264 {
            break;
        }
        let mut decoder = SourceDecoder::new(params, deep_h264)?;
        for packet in packets.iter().take(PROBE_PACKETS) {
            let pts = i64::try_from(packet.pts_ns).unwrap_or(i64::MAX);
            if let Some(frame) = decoder.decode(&packet.data, pts).into_iter().next() {
                return Ok((frame, deep_h264));
            }
        }
        if let Some(frame) = decoder.flush().into_iter().next() {
            return Ok((frame, deep_h264));
        }
        last_error = decoder
            .last_error
            .take()
            .unwrap_or_else(|| format!("{} packets read", packets.len().min(PROBE_PACKETS)));
    }
    Err(CaramelError::Validation(format!(
        "no picture could be decoded from the video track ({last_error})"
    )))
}

/// The decoder behind a transcode: `craft-video` for every codec, `rust_h264` for H.264
/// above 8 bits (Hi10P anime).
enum DecoderKind {
    Craft {
        decoder: TrackDecoder,
        codec: CodecId,
    },
    DeepH264 {
        decoder: Box<rust_h264::decoder::OrderedDecoder<i64>>,
        length_size: usize,
        /// The colour description of the stream's SPS: `rust_h264` pictures carry none, and
        /// an HDR source must be recognised to be tone-mapped.
        color: ColorTags,
    },
}

/// The packet to give the decoder. ProRes and VP8 pictures each say their own size, which can
/// be far larger than the one the container gave: one too big for this machine is refused.
/// Matroska leaves out the 8 bytes a ProRes frame starts with; they are put back.
fn checked_packet(codec: CodecId, packet: &[u8]) -> Result<Cow<'_, [u8]>, String> {
    const PRORES_FRAME: &[u8] = b"icpf";
    let mut packet = Cow::Borrowed(packet);
    let size = match codec {
        CodecId::ProRes => {
            if packet.get(4..8) != Some(PRORES_FRAME) {
                let size = u32::try_from(packet.len() + 8).map_err(|e| e.to_string())?;
                packet = Cow::Owned([&size.to_be_bytes(), PRORES_FRAME, &packet].concat());
            }
            let header = craft_video::prores::probe(&packet).map_err(|e| e.to_string())?;
            Some((u32::from(header.width), u32::from(header.height)))
        }
        CodecId::Vp8 => {
            craft_video::vp8::keyframe_info(&packet).map(|info| (info.width, info.height))
        }
        _ => None,
    };
    if size.is_some_and(|(width, height)| {
        source_too_tall(height) || u64::from(width) * u64::from(height) > MAX_H264_CODED_PIXELS
    }) {
        return Err("picture too large to decode on this machine".into());
    }
    Ok(packet)
}

/// A decoder that never fails a segment: a rejected packet is skipped (and remembered).
struct SourceDecoder {
    kind: DecoderKind,
    last_error: Option<String>,
}

impl SourceDecoder {
    fn new(params: &CodecParams, deep_h264: bool) -> CaramelResult<Self> {
        let kind = if deep_h264 {
            let mut decoder = Box::new(rust_h264::decoder::OrderedDecoder::new());
            let config = rust_h264::nal::parse_avcc_config(&params.extradata).map_err(|e| {
                CaramelError::Validation(format!("H.264 configuration unreadable: {e}"))
            })?;
            for nal in config.sps_nals.iter().chain(config.pps_nals.iter()) {
                if !h264_nal_fits_this_machine(nal) {
                    return Err(CaramelError::Validation(
                        "H.264 picture too large to decode on this machine".into(),
                    ));
                }
                decoder
                    .decode_nal_with_meta(nal, 0)
                    .map_err(|e| CaramelError::Validation(format!("H.264 SPS/PPS: {e}")))?;
            }
            let color = config
                .sps_nals
                .first()
                .and_then(|nal| rust_h264::nal::parse_sps_info(nal).ok())
                .map_or(ColorTags::UNSPECIFIED, |sps| ColorTags {
                    primaries: sps.primaries,
                    transfer: sps.transfer,
                    matrix: sps.matrix,
                    full_range: sps.full_range,
                });
            DecoderKind::DeepH264 {
                decoder,
                length_size: config.length_size,
                color,
            }
        } else {
            DecoderKind::Craft {
                decoder: TrackDecoder::new(params).map_err(|e| {
                    CaramelError::Validation(format!("video cannot be decoded: {e}"))
                })?,
                codec: params.codec,
            }
        };
        Ok(Self {
            kind,
            last_error: None,
        })
    }

    fn decode(&mut self, packet: &[u8], pts: i64) -> Vec<VideoFrame> {
        match &mut self.kind {
            DecoderKind::Craft { decoder, codec } => {
                let decoded = checked_packet(*codec, packet)
                    .and_then(|p| decoder.decode(&p, pts).map_err(|e| e.to_string()));
                match decoded {
                    Ok(frames) => frames,
                    Err(e) => {
                        self.last_error = Some(e);
                        Vec::new()
                    }
                }
            }
            DecoderKind::DeepH264 {
                decoder,
                length_size,
                color,
            } => {
                let mut out = Vec::new();
                for nal in rust_h264::nal::parse_avcc(packet, *length_size) {
                    // A parameter set in the stream can ask for far larger pictures than the
                    // one the transcode was accepted with: it is checked like the first.
                    if !h264_nal_fits_this_machine(&nal) {
                        self.last_error = Some("H.264 picture size changed past the limit".into());
                        continue;
                    }
                    // One packet is one picture. A packet stuffed with pictures would keep
                    // them all in memory until its last byte is decoded.
                    if out.len() >= MAX_PICTURES_PER_PACKET {
                        self.last_error = Some("too many pictures in one packet".into());
                        break;
                    }
                    // The decoder panics on input it considers impossible: keep the server up.
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        decoder.decode_nal_with_meta(&nal, pts)
                    }));
                    match result {
                        Ok(Ok(frames)) => out.extend(
                            frames
                                .into_iter()
                                .filter_map(|frame| deep_frame(frame, *color)),
                        ),
                        Ok(Err(e)) => self.last_error = Some(e.to_string()),
                        Err(_) => self.last_error = Some("H.264 decoder panicked".into()),
                    }
                }
                out
            }
        }
    }

    fn flush(&mut self) -> Vec<VideoFrame> {
        match &mut self.kind {
            DecoderKind::Craft { decoder, .. } => decoder.flush().unwrap_or_default(),
            DecoderKind::DeepH264 { decoder, color, .. } => {
                let color = *color;
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decoder.flush_with_meta()))
                    .map(|frames| {
                        frames
                            .into_iter()
                            .filter_map(|frame| deep_frame(frame, color))
                            .collect()
                    })
                    .unwrap_or_default()
            }
        }
    }
}

/// A `rust_h264` picture (packed, 16-bit little-endian above 8 bits) as a [`VideoFrame`], with
/// the colour description of its SPS.
fn deep_frame(
    (frame, pts): (rust_h264::decoder::Frame, i64),
    color: ColorTags,
) -> Option<VideoFrame> {
    let subsampling = match frame.chroma_format {
        rust_h264::decoder::ChromaFormat::Yuv420 => Subsampling::S420,
        rust_h264::decoder::ChromaFormat::Yuv422 => Subsampling::S422,
    };
    let (cw, ch) = (frame.chroma_width(), frame.chroma_height());
    let plane = |data: &[u8], w: u32, h: u32| -> Option<Plane> {
        let samples = if frame.bit_depth > 8 {
            Samples::U16(
                data.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| u16::from_le_bytes(*b))
                    .collect(),
            )
        } else {
            Samples::U8(data.to_vec())
        };
        Plane::packed(w, h, frame.bit_depth, samples).ok()
    };
    let planes = vec![
        plane(&frame.y, frame.width, frame.height)?,
        plane(&frame.u, cw, ch)?,
        plane(&frame.v, cw, ch)?,
    ];
    let mut out = VideoFrame::new(
        frame.width,
        frame.height,
        ColorFamily::YCbCr,
        subsampling,
        planes,
        None,
    )
    .ok()?;
    out.pts = Some(pts);
    out.color = color;
    Some(out)
}

/// Output size: square pixels, inside a 16:9 box `max_height` tall, never larger than the
/// source, even on both sides (4:2:0).
#[must_use]
pub fn output_size(source: &SourcePicture, max_height: u32) -> (u32, u32) {
    let (sar_n, sar_d) = source.sar;
    let src_h = f64::from(source.height.max(2));
    let display_w = f64::from(source.width.max(2)) * f64::from(sar_n) / f64::from(sar_d.max(1));
    let box_h = f64::from(max_height.max(2)).min(src_h);
    let box_w = (f64::from(max_height.max(2)) * 16.0 / 9.0).min(display_w);
    let scale = (box_w / display_w).min(box_h / src_h);
    let even = |v: f64| ((v / 2.0).round() as u32).max(1) * 2;
    (even(display_w * scale), even(src_h * scale))
}

/// Frame rate as a fraction, from a frame duration in nanoseconds (NTSC rates exact).
fn frame_rate(frame_duration_ns: u64) -> (u32, u32) {
    let fps = 1e9 / frame_duration_ns as f64;
    for (num, den) in [(24_000, 1001), (30_000, 1001), (60_000, 1001)] {
        if (fps - f64::from(num) / f64::from(den)).abs() < 0.01 {
            return (num, den);
        }
    }
    let rounded = (fps * 1000.0).round().clamp(1.0, 240_000.0) as u32;
    (rounded, 1000)
}

/// Colour description of the output: the source's, with SD sources defaulting to BT.601 and HD
/// to BT.709 when the stream says nothing. HDR sources are tone-mapped and tagged [`BT709`].
fn output_color(frame: &VideoFrame) -> ColorConfig {
    let tags = frame.color;
    let unspecified = |v: u8| v == 2 || v == 0;
    let sd = frame.height() <= 576;
    let default = if sd { 6 } else { 1 };
    let pick = |v: u8| if unspecified(v) { default } else { v };
    ColorConfig {
        primaries: if unspecified(tags.primaries) {
            if sd { 6 } else { 1 }
        } else {
            tags.primaries
        },
        transfer: pick(tags.transfer),
        matrix: pick(tags.matrix),
        full_range: false,
    }
}

fn encoder_config(
    width: u32,
    height: u32,
    fps_num: u32,
    fps_den: u32,
    color: ColorConfig,
) -> EncoderConfig {
    let mut cfg = EncoderConfig::new(width, height, fps_num, fps_den);
    cfg.profile = Profile::High;
    cfg.preset = Preset::Speed;
    cfg.rate = RateControl::Crf(OUTPUT_CRF);
    // One IDR at the start of each segment; the segment's own length bounds the GOP.
    cfg.keyint = 100_000;
    cfg.bframes = 0;
    cfg.scenecut = false;
    cfg.threads = 0;
    cfg.format = PacketFormat::LengthPrefixed;
    cfg.aud = false;
    cfg.color = color;
    cfg.writer = format!("Caramel {}", env!("CARGO_PKG_VERSION"));
    cfg
}

/// One encoded picture, whichever encoder wrote it.
struct EncodedPicture {
    /// Input index of the picture (display order).
    index: i64,
    keyframe: bool,
    /// Length-prefixed NAL units.
    data: Vec<u8>,
}

fn setup_error(e: impl std::fmt::Display) -> CaramelError {
    CaramelError::Internal(format!("H.264 encoder setup failed: {e}"))
}

fn encode_error(e: impl std::fmt::Display) -> CaramelError {
    CaramelError::Internal(format!("H.264 encode failed: {e}"))
}

/// Start of the message of every error that comes from the video chip: what
/// [`is_video_chip_error`] looks for to send a segment to software (the test
/// `only_errors_of_the_video_chip_send_a_segment_to_software` keeps the two together).
const VIDEO_CHIP_FAILED: &str = "video chip H.264 encoder failed";

fn video_chip_error(e: &caramel_hwcodec::HwError) -> CaramelError {
    CaramelError::Internal(format!("{VIDEO_CHIP_FAILED}: {e}"))
}

/// An error of the video chip (open, encode or flush): the software encoder can do the work.
fn is_video_chip_error(error: &CaramelError) -> bool {
    matches!(error, CaramelError::Internal(why) if why.starts_with(VIDEO_CHIP_FAILED))
}

/// The encoder of one segment: software or the video chip.
///
/// The choice is made once, in [`VideoTranscoder::new`]: the init segment fixes the `avcC` and
/// the picture size. A segment whose chip fails later is written again in software at that
/// same size, its own SPS and PPS in-band ([`VideoTranscoder::transcode_segment`]).
enum SegmentEncoder {
    Software(Box<Encoder>),
    Hardware(caramel_hwcodec::H264Encoder),
}

impl SegmentEncoder {
    fn open(
        backend: EncoderBackend,
        width: u32,
        height: u32,
        fps_num: u32,
        fps_den: u32,
        color: ColorConfig,
    ) -> CaramelResult<Self> {
        match backend {
            EncoderBackend::Software => {
                Encoder::new(encoder_config(width, height, fps_num, fps_den, color))
                    .map(|e| Self::Software(Box::new(e)))
                    .map_err(setup_error)
            }
            EncoderBackend::Hardware => {
                caramel_hwcodec::H264Encoder::new(caramel_hwcodec::EncoderConfig {
                    width,
                    height,
                    fps_num,
                    fps_den,
                    color: caramel_hwcodec::ColorTags {
                        primaries: color.primaries,
                        transfer: color.transfer,
                        matrix: color.matrix,
                    },
                })
                .map(Self::Hardware)
                .map_err(|e| video_chip_error(&e))
            }
        }
    }

    fn encode(&mut self, picture: &Picture, index: i64) -> CaramelResult<Vec<EncodedPicture>> {
        match self {
            Self::Software(encoder) => encoder
                .encode(&picture.yuv_frame(), index)
                .map(|packets| packets.into_iter().map(from_craft).collect())
                .map_err(encode_error),
            Self::Hardware(encoder) => encoder
                .encode(
                    caramel_hwcodec::Yuv420 {
                        y: &picture.y,
                        u: &picture.u,
                        v: &picture.v,
                    },
                    index,
                )
                .map(|packets| packets.into_iter().map(from_hw).collect())
                .map_err(|e| video_chip_error(&e)),
        }
    }

    fn flush(&mut self) -> CaramelResult<Vec<EncodedPicture>> {
        match self {
            Self::Software(encoder) => Ok(encoder.flush().into_iter().map(from_craft).collect()),
            Self::Hardware(encoder) => encoder
                .flush()
                .map(|packets| packets.into_iter().map(from_hw).collect())
                .map_err(|e| video_chip_error(&e)),
        }
    }

    /// The `avcC` this encoder wrote (software: known from the start).
    fn avcc(&self) -> Option<Vec<u8>> {
        match self {
            Self::Software(encoder) => Some(encoder.avcc()),
            Self::Hardware(encoder) => encoder.avcc(),
        }
    }
}

fn from_craft(packet: craft_video::h264::Packet) -> EncodedPicture {
    EncodedPicture {
        index: packet.pts,
        keyframe: packet.keyframe,
        data: packet.data,
    }
}

fn from_hw(packet: caramel_hwcodec::Packet) -> EncodedPicture {
    EncodedPicture {
        index: packet.index,
        keyframe: packet.keyframe,
        data: packet.data,
    }
}

/// The SPS and PPS of an `avcC` record as 4-byte length-prefixed NAL units.
fn in_band_parameter_sets(avcc: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 5;
    for count_mask in [0x1F_u8, 0xFF] {
        let Some(&count) = avcc.get(pos) else {
            return out;
        };
        pos += 1;
        for _ in 0..(count & count_mask) {
            let Some(len) = avcc
                .get(pos..pos + 2)
                .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
            else {
                return out;
            };
            pos += 2;
            let Some(nal) = avcc.get(pos..pos + len) else {
                return out;
            };
            pos += len;
            out.extend_from_slice(&u32::try_from(len).unwrap_or(0).to_be_bytes());
            out.extend_from_slice(nal);
        }
    }
    out
}

/// An 8-bit 4:2:0 picture of the output size, planes tightly packed.
struct Picture {
    width: usize,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

impl Picture {
    fn yuv_frame(&self) -> YuvFrame<'_> {
        YuvFrame {
            y: &self.y,
            u: &self.u,
            v: &self.v,
            y_stride: self.width,
            uv_stride: self.width / 2,
        }
    }
}

/// Converts decoded pictures (any bit depth or chroma layout) to the output size, 8-bit 4:2:0,
/// tone-mapping HDR pictures to SDR.
struct Scaler {
    out_width: u32,
    out_height: u32,
    resizer: Resizer,
    tone_map: Option<Arc<ToneMapper>>,
}

impl Scaler {
    fn new(out_width: u32, out_height: u32, tone_map: Option<Arc<ToneMapper>>) -> Self {
        Self {
            out_width,
            out_height,
            resizer: Resizer::new(),
            tone_map,
        }
    }

    fn scale(&mut self, frame: &VideoFrame) -> CaramelResult<Picture> {
        let planes = frame.planes();
        let Some(luma) = planes.first() else {
            return Err(CaramelError::Internal(
                "decoded picture has no plane".into(),
            ));
        };
        let interlaced = frame.field_order != FieldOrder::Progressive;
        let (cw, ch) = (self.out_width / 2, self.out_height / 2);
        if let Some(tone_map) = self.tone_map.as_ref().map(Arc::clone) {
            // Scaled at full precision: tone mapping 8-bit samples would band the shadows.
            let bit_depth = luma.bit_depth();
            let y = self.scale_plane_u16(luma, self.out_width, self.out_height, interlaced)?;
            let (u, v) = if planes.len() >= 3 {
                (
                    self.scale_plane_u16(&planes[1], cw, ch, interlaced)?,
                    self.scale_plane_u16(&planes[2], cw, ch, interlaced)?,
                )
            } else {
                let mid = vec![1u16 << (bit_depth.clamp(8, 16) - 1); (cw * ch) as usize];
                (mid.clone(), mid)
            };
            let (y, u, v) = tone_map.convert_420(
                &y,
                &u,
                &v,
                self.out_width as usize,
                self.out_height as usize,
                bit_depth,
                frame.color.full_range,
            );
            return Ok(Picture {
                width: self.out_width as usize,
                y,
                u,
                v,
            });
        }
        let y = self.scale_plane(luma, self.out_width, self.out_height, interlaced)?;
        let (u, v) = if planes.len() >= 3 {
            (
                self.scale_plane(&planes[1], cw, ch, interlaced)?,
                self.scale_plane(&planes[2], cw, ch, interlaced)?,
            )
        } else {
            // Monochrome (4:0:0): neutral grey chroma.
            let grey = vec![128u8; (cw * ch) as usize];
            (grey.clone(), grey)
        };
        Ok(Picture {
            width: self.out_width as usize,
            y,
            u,
            v,
        })
    }

    /// [`Self::scale_plane`] keeping the source's samples (any bit depth, in `u16`).
    fn scale_plane_u16(
        &mut self,
        plane: &Plane,
        width: u32,
        height: u32,
        interlaced: bool,
    ) -> CaramelResult<Vec<u16>> {
        let mut packed = plane_to_u16(plane);
        let (pw, ph) = (plane.width(), plane.height());
        if interlaced {
            blend_fields(&mut packed, pw as usize, ph as usize);
        }
        if pw == width && ph == height {
            return Ok(packed);
        }
        // `fast_image_resize` reads 16-bit pixels as native-endian byte pairs.
        let bytes = packed.into_iter().flat_map(u16::to_ne_bytes).collect();
        let src = Image::from_vec_u8(pw, ph, bytes, PixelType::U16)
            .map_err(|e| CaramelError::Internal(format!("invalid decoded plane: {e}")))?;
        let mut dst = Image::new(width, height, PixelType::U16);
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
        self.resizer
            .resize(&src, &mut dst, &options)
            .map_err(|e| CaramelError::Internal(format!("video scaling failed: {e}")))?;
        Ok(dst
            .buffer()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_ne_bytes(*b))
            .collect())
    }

    fn scale_plane(
        &mut self,
        plane: &Plane,
        width: u32,
        height: u32,
        interlaced: bool,
    ) -> CaramelResult<Vec<u8>> {
        let mut packed = plane_to_u8(plane);
        let (pw, ph) = (plane.width(), plane.height());
        if interlaced {
            blend_fields(&mut packed, pw as usize, ph as usize);
        }
        if pw == width && ph == height {
            return Ok(packed);
        }
        let src = Image::from_vec_u8(pw, ph, packed, PixelType::U8)
            .map_err(|e| CaramelError::Internal(format!("invalid decoded plane: {e}")))?;
        let mut dst = Image::new(width, height, PixelType::U8);
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
        self.resizer
            .resize(&src, &mut dst, &options)
            .map_err(|e| CaramelError::Internal(format!("video scaling failed: {e}")))?;
        Ok(dst.into_vec())
    }
}

/// Copies a plane into a tightly packed 8-bit buffer (deeper samples are rounded down to 8 bits).
fn plane_to_u8(plane: &Plane) -> Vec<u8> {
    let (w, h, stride) = (
        plane.width() as usize,
        plane.height() as usize,
        plane.stride(),
    );
    let mut out = Vec::with_capacity(w * h);
    match plane.samples() {
        Samples::U8(samples) => {
            for row in 0..h {
                let start = row * stride;
                out.extend_from_slice(&samples[start..start + w]);
            }
        }
        Samples::U16(samples) => {
            let shift = u32::from(plane.bit_depth().saturating_sub(8));
            let round = if shift > 0 { 1u32 << (shift - 1) } else { 0 };
            for row in 0..h {
                let start = row * stride;
                out.extend(
                    samples[start..start + w]
                        .iter()
                        .map(|&s| ((u32::from(s) + round) >> shift).min(255) as u8),
                );
            }
        }
    }
    out
}

/// Copies a plane into a tightly packed `u16` buffer, keeping its bit depth.
fn plane_to_u16(plane: &Plane) -> Vec<u16> {
    let (w, h, stride) = (
        plane.width() as usize,
        plane.height() as usize,
        plane.stride(),
    );
    let mut out = Vec::with_capacity(w * h);
    for row in 0..h {
        let start = row * stride;
        match plane.samples() {
            Samples::U8(samples) => {
                out.extend(samples[start..start + w].iter().map(|&s| u16::from(s)));
            }
            Samples::U16(samples) => out.extend_from_slice(&samples[start..start + w]),
        }
    }
    out
}

/// Cheap deinterlacing: a vertical `[1 2 1] / 4` blend that merges the two fields, removing the
/// combing of moving edges at the cost of a little vertical softness (hidden by the downscale).
fn blend_fields<T>(buf: &mut [T], width: usize, height: usize)
where
    T: Copy + Default + Into<u32> + TryFrom<u32>,
{
    if height < 3 || width == 0 {
        return;
    }
    let mut prev = buf[..width].to_vec();
    let mut saved = vec![T::default(); width];
    for row in 1..height - 1 {
        let start = row * width;
        saved.copy_from_slice(&buf[start..start + width]);
        for x in 0..width {
            let below: u32 = buf[start + width + x].into();
            let sum = prev[x].into() + 2 * saved[x].into() + below;
            // The mean of samples of type `T` always fits in `T`.
            buf[start + x] = T::try_from((sum + 2) / 4).unwrap_or(saved[x]);
        }
        std::mem::swap(&mut prev, &mut saved);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(width: u32, height: u32, sar: (u32, u32)) -> SourcePicture {
        SourcePicture {
            width,
            height,
            bit_depth: 8,
            sar,
            interlaced: false,
        }
    }

    #[test]
    fn dolby_vision_profile_5_is_read_from_the_configuration_record() {
        assert!(is_dolby_vision_profile_5(Some(&[1, 0, 5 << 1, 0x35, 0])));
        // Profile 8.1 (HDR10 base) and Profile 7 can be converted.
        assert!(!is_dolby_vision_profile_5(Some(&[
            1,
            0,
            8 << 1,
            0x35,
            0x10
        ])));
        assert!(!is_dolby_vision_profile_5(Some(&[
            1,
            0,
            (7 << 1) | 1,
            0x35,
            0
        ])));
        assert!(!is_dolby_vision_profile_5(Some(&[1, 0])));
        assert!(!is_dolby_vision_profile_5(None));
    }

    #[test]
    fn output_size_fits_the_box_and_never_upscales() {
        assert_eq!(output_size(&src(1920, 1080, (1, 1)), 720), (1280, 720));
        assert_eq!(output_size(&src(3840, 2160, (1, 1)), 480), (854, 480));
        // Scope film: width bound.
        assert_eq!(output_size(&src(1920, 800, (1, 1)), 720), (1280, 534));
        // Smaller than the box: kept.
        assert_eq!(output_size(&src(640, 360, (1, 1)), 720), (640, 360));
    }

    #[test]
    fn output_size_makes_anamorphic_dvds_square() {
        // PAL 16:9 DVD: 720×576 with SAR 64:45 shows as 1024×576.
        assert_eq!(output_size(&src(720, 576, (64, 45)), 480), (854, 480));
        // NTSC 4:3 DVD: 720×480 with SAR 8:9 shows as 640×480.
        assert_eq!(output_size(&src(720, 480, (8, 9)), 480), (640, 480));
    }

    #[test]
    fn frame_rate_recognises_ntsc() {
        assert_eq!(frame_rate(41_708_333), (24_000, 1001));
        assert_eq!(frame_rate(33_366_667), (30_000, 1001));
        assert_eq!(frame_rate(40_000_000), (25_000, 1000));
    }

    #[test]
    fn blend_fields_removes_combing() {
        // Alternating rows 0 / 200 (combing) become a flat middle grey inside the picture.
        let (w, h) = (4, 6);
        let mut buf: Vec<u8> = (0..h)
            .flat_map(|r| std::iter::repeat_n(if r % 2 == 0 { 0 } else { 200 }, w))
            .collect();
        blend_fields(&mut buf, w, h);
        for row in 1..h - 1 {
            for x in 0..w {
                let v = buf[row * w + x];
                assert!((v as i32 - 100).abs() <= 1, "row {row}: {v}");
            }
        }
    }

    #[test]
    fn in_band_parameter_sets_are_length_prefixed_sps_then_pps() {
        // avcC: version, profile 100, compat, level 31, 4-byte lengths, 1 SPS, 1 PPS.
        let avcc = [
            1, 100, 0, 31, 0xFF, 0xE1, 0, 3, 0x67, 100, 0, 1, 0, 2, 0x68, 0xEE, 0xFD, 0xF8, 0xF8, 0,
        ];
        assert_eq!(
            in_band_parameter_sets(&avcc),
            vec![0, 0, 0, 3, 0x67, 100, 0, 0, 0, 0, 2, 0x68, 0xEE]
        );
        // A truncated record gives what could be read, never a panic.
        assert_eq!(in_band_parameter_sets(&avcc[..9]), Vec::<u8>::new());
    }

    #[test]
    fn the_chip_keeps_1080p_sources_full_size_but_not_4k() {
        let target = VideoTranscodeTarget {
            max_height: 720,
            hardware_max_height: Some(1080),
        };
        assert_eq!(box_height(target, 1080, true), 1080);
        assert_eq!(box_height(target, 1088, true), 1080);
        assert_eq!(
            box_height(target, 2160, true),
            720,
            "4K: decoding is the limit"
        );
        assert_eq!(box_height(target, 1080, false), 720, "software budget");
        // A size set by hand (CARAMEL_TRANSCODE_MAX_HEIGHT) wins.
        let fixed = VideoTranscodeTarget {
            max_height: 480,
            hardware_max_height: None,
        };
        assert_eq!(box_height(fixed, 1080, true), 480);
    }

    #[test]
    fn the_video_chip_can_be_turned_off_and_on() {
        assert_eq!(hardware_setting(None), None);
        assert_eq!(hardware_setting(Some("auto")), None);
        assert_eq!(hardware_setting(Some("")), None);
        for off in ["0", "off", "OFF", " false ", "no"] {
            assert_eq!(
                hardware_setting(Some(off)),
                Some(HardwareSetting::Off),
                "{off}"
            );
        }
        for on in ["1", "on", "ON", " true ", "yes"] {
            assert_eq!(
                hardware_setting(Some(on)),
                Some(HardwareSetting::On),
                "{on}"
            );
        }
        assert_eq!(EncoderBackend::Software.name(), "software");
    }

    #[test]
    fn the_environment_wins_over_settings() {
        // Nothing set anywhere: the default.
        assert_eq!(
            resolve_setting(None, HardwareSetting::Auto),
            HardwareSetting::Auto
        );
        // Settings alone decide when the variable is absent or not understood.
        assert_eq!(
            resolve_setting(None, HardwareSetting::On),
            HardwareSetting::On
        );
        assert_eq!(
            resolve_setting(Some("auto"), HardwareSetting::Off),
            HardwareSetting::Off
        );
        // The variable wins over Settings either way.
        assert_eq!(
            resolve_setting(Some("0"), HardwareSetting::On),
            HardwareSetting::Off
        );
        assert_eq!(
            resolve_setting(Some("1"), HardwareSetting::Off),
            HardwareSetting::On
        );
    }

    #[test]
    fn the_notice_names_the_chip_or_says_why_there_is_none() {
        assert_eq!(
            hardware_notice_text(Some("VA-API"), &["NVENC: driver missing".to_owned()]),
            "video transcodes use the video chip (VA-API); not usable: NVENC: driver missing"
        );
        let none = hardware_notice_text(None, &["NVENC: a".to_owned(), "VA-API: b".to_owned()]);
        assert!(none.starts_with("CARAMEL_TRANSCODE_HW is on but no video chip"));
        assert!(none.ends_with("; not usable: NVENC: a; VA-API: b"));
        assert_eq!(
            hardware_notice_text(Some("VideoToolbox"), &[]),
            "video transcodes use the video chip (VideoToolbox)"
        );
    }

    /// Ten pictures of a 64×48 H.264 film (a moving gradient), as an MKV track and its packets.
    fn small_h264_film() -> (MkvTrack, Vec<MkvFrame>) {
        let (w, h) = (64_u32, 48_u32);
        let mut encoder = Encoder::new(encoder_config(w, h, 25, 1, BT709)).unwrap();
        let mut packets = Vec::new();
        for i in 0..10_usize {
            let y: Vec<u8> = (0..(w * h) as usize)
                .map(|p| ((p % 64 + p / 64 + i * 6) % 200 + 16) as u8)
                .collect();
            let c = vec![128_u8; (w as usize / 2) * (h as usize / 2)];
            let frame = YuvFrame {
                y: &y,
                u: &c,
                v: &c,
                y_stride: w as usize,
                uv_stride: w as usize / 2,
            };
            packets.extend(encoder.encode(&frame, i as i64).unwrap());
        }
        packets.extend(encoder.flush());
        let frames = packets
            .into_iter()
            .map(|p| MkvFrame {
                track_number: 1,
                kind: TrackKind::Video,
                pts_ns: u64::try_from(p.pts).unwrap() * 40_000_000,
                duration_ns: Some(40_000_000),
                is_keyframe: p.keyframe,
                data: p.data,
            })
            .collect();
        let track = MkvTrack {
            track_number: 1,
            kind: TrackKind::Video,
            codec: MkvCodec::H264,
            codec_id: "V_MPEG4/ISO/AVC".into(),
            codec_private: encoder.avcc(),
            default_duration_ns: Some(40_000_000),
            is_default: true,
            language: None,
            name: None,
            width: Some(w),
            height: Some(h),
            sample_rate: None,
            channels: None,
            bit_depth: None,
            header_strip_bytes: Vec::new(),
            zlib_compressed: false,
            dv_config: None,
            codec_delay_ns: 0,
            quarter_turns: 0,
        };
        (track, frames)
    }

    /// A film whose transcode picked the video chip, which then stopped working (it hangs:
    /// `CAR-323`; here, it is simply missing): its segments are still written, in software.
    #[test]
    fn a_segment_falls_back_to_software_when_the_video_chip_fails() {
        let (track, frames) = small_h264_film();
        let target = VideoTranscodeTarget {
            max_height: 720,
            hardware_max_height: Some(1080),
        };
        let mut transcoder = VideoTranscoder::new(&track, &frames, target).unwrap();
        transcoder.backend = EncoderBackend::Hardware;
        let cancel = AtomicBool::new(false);
        let out = transcoder
            .transcode_segment(&frames, 0, 400_000_000, &cancel)
            .unwrap();
        assert_eq!(out.len(), 10);
        assert!(out[0].is_keyframe);
        let pts: Vec<u64> = out.iter().map(|f| f.pts_ns).collect();
        assert_eq!(pts, (0..10).map(|i| i * 40_000_000).collect::<Vec<u64>>());
    }

    #[test]
    fn only_errors_of_the_video_chip_send_a_segment_to_software() {
        let stuck = caramel_hwcodec::HwError::NoAnswer(std::time::Duration::from_secs(15));
        assert!(is_video_chip_error(&video_chip_error(&stuck)));
        assert!(!is_video_chip_error(&encode_error("bad picture")));
        assert!(!is_video_chip_error(&CaramelError::Internal(
            CANCELLED.into()
        )));
    }

    #[test]
    fn deep_planes_round_to_eight_bits() {
        let plane = Plane::packed(2, 1, 10, Samples::U16(vec![1023, 512])).unwrap();
        assert_eq!(plane_to_u8(&plane), vec![255, 128]);
    }
}

#[cfg(test)]
pub(crate) mod sps_limit_tests {
    use super::*;

    /// An Annex B H.264 sequence parameter set (Baseline, progressive, no cropping) that
    /// declares a coded picture of `width_mbs` × `height_mbs` macroblocks.
    pub(crate) fn annex_b_sps(width_mbs: u32, height_mbs: u32) -> Vec<u8> {
        let mut bits: Vec<bool> = Vec::new();
        let ue = |bits: &mut Vec<bool>, value: u32| {
            let v = u64::from(value) + 1;
            let len = 64 - v.leading_zeros();
            bits.extend(std::iter::repeat_n(false, len as usize - 1));
            bits.extend((0..len).rev().map(|i| (v >> i) & 1 == 1));
        };
        ue(&mut bits, 0); // seq_parameter_set_id
        ue(&mut bits, 0); // log2_max_frame_num_minus4
        ue(&mut bits, 0); // pic_order_cnt_type
        ue(&mut bits, 0); // log2_max_pic_order_cnt_lsb_minus4
        ue(&mut bits, 1); // max_num_ref_frames
        bits.push(false); // gaps_in_frame_num_value_allowed_flag
        ue(&mut bits, width_mbs - 1);
        ue(&mut bits, height_mbs - 1);
        bits.push(true); // frame_mbs_only_flag
        bits.push(true); // direct_8x8_inference_flag
        bits.push(false); // frame_cropping_flag
        bits.push(false); // vui_parameters_present_flag
        bits.push(true); // rbsp_stop_one_bit
        // Start code, NAL header (SPS), profile 66, constraint flags, level 4.0.
        let mut out = vec![0, 0, 0, 1, 0x67, 66, 0xC0, 40];
        let mut rbsp = vec![0u8; bits.len().div_ceil(8)];
        for (i, _) in bits.iter().enumerate().filter(|(_, set)| **set) {
            rbsp[i / 8] |= 1 << (7 - i % 8);
        }
        out.extend(rbsp);
        out
    }

    fn fits(width_mbs: u32, height_mbs: u32) -> bool {
        let data = annex_b_sps(width_mbs, height_mbs);
        let nals = rust_h264::nal::parse_annex_b(&data);
        h264_nal_fits_this_machine(&nals[0])
    }

    #[test]
    fn the_coded_size_is_read_from_a_parameter_set_only() {
        let data = annex_b_sps(120, 68);
        let nals = rust_h264::nal::parse_annex_b(&data);
        assert_eq!(h264_sps_coded_size(&nals[0]), Some(Some((1920, 1088))));

        // A picture parameter set (NAL type 8) is no size at all.
        let pps = [0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80];
        let nals = rust_h264::nal::parse_annex_b(&pps);
        assert_eq!(h264_sps_coded_size(&nals[0]), None);
    }

    #[test]
    fn a_parameter_set_past_the_format_or_the_machine_is_kept_from_the_decoder() {
        assert!(fits(120, 68), "1080p");
        // 16,384 × 16,384: four times the largest picture of the format.
        assert!(!fits(1024, 1024));
        // 4K is refused only where the machine cannot decode it.
        assert_eq!(fits(240, 135), !source_too_tall(2160));
    }
}
