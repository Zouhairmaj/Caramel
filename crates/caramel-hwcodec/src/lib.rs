//! Hardware H.264 encoding for Caramel's fallback video transcode (`CAR-171`, `CAR-295`).
//!
//! `caramel-streamer` decodes and scales each picture in pure Rust; this crate hands the
//! scaled 8-bit 4:2:0 pictures to the machine's video chip instead of the software encoder.
//!
//! | Backend | Chips | Where |
//! | :--- | :--- | :--- |
//! | VideoToolbox | Apple silicon, Intel Macs with a T2 or Quick Sync | macOS |
//! | NVENC | NVIDIA | x86-64 Linux with glibc |
//! | VA-API | Intel (Quick Sync), AMD | x86-64 Linux with glibc |
//! | Media Foundation | NVIDIA, Intel, AMD (the encoder each driver installs) | Windows |
//!
//! The Linux backends load the vendor's driver libraries at run time, and the Windows one
//! loads Media Foundation at run time. On a machine without them, on a static (musl) build
//! and on every other system, [`H264Encoder::new`] returns [`HwError::Unsupported`] and the
//! caller keeps its software encoder.
//!
//! This is the only crate besides `caramel-macos-menu` that needs `unsafe` (FFI calls into
//! the system frameworks and drivers), all of it in the backend modules and in `memory`
//! (the machine's RAM on Windows, how the static and glibc builds hand memory back).

use std::fmt;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[cfg(any(caramel_pc_gpu, target_os = "windows"))]
mod annexb;
#[cfg(target_os = "windows")]
mod mediafoundation;
pub mod memory;
#[cfg(caramel_pc_gpu)]
mod nvenc;
#[cfg(any(target_os = "windows", test))]
mod sps;
#[cfg(caramel_pc_gpu)]
mod vaapi;
#[cfg(target_os = "macos")]
mod videotoolbox;
#[cfg(any(target_os = "macos", test))]
mod watchdog;

/// A way to reach a video chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Apple's VideoToolbox (macOS).
    VideoToolbox,
    /// NVIDIA's NVENC.
    Nvenc,
    /// VA-API: Intel Quick Sync and AMD on Linux.
    Vaapi,
    /// Media Foundation: the hardware encoder the NVIDIA, Intel or AMD driver installs on
    /// Windows.
    MediaFoundation,
}

impl Backend {
    /// Name for logs and messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::VideoToolbox => "VideoToolbox",
            Self::Nvenc => "NVENC",
            Self::Vaapi => "VA-API",
            Self::MediaFoundation => "Media Foundation",
        }
    }

    /// `true` once Caramel's own tests have seen this backend encode on a real chip. The
    /// others are written against the vendors' documentation and third-party crates tested on
    /// their authors' machines: callers leave them off until the user asks for them.
    #[must_use]
    pub fn proven(self) -> bool {
        match self {
            Self::VideoToolbox => true,
            Self::Nvenc | Self::Vaapi | Self::MediaFoundation => false,
        }
    }
}

/// The backends this build can try, best first: on a PC with an NVIDIA card and an Intel
/// processor, the card encodes.
const CANDIDATES: &[Backend] = &[
    #[cfg(target_os = "macos")]
    Backend::VideoToolbox,
    #[cfg(caramel_pc_gpu)]
    Backend::Nvenc,
    #[cfg(caramel_pc_gpu)]
    Backend::Vaapi,
    #[cfg(target_os = "windows")]
    Backend::MediaFoundation,
];

/// The backends compiled into this build, in the order they are tried.
#[must_use]
pub fn candidates() -> &'static [Backend] {
    CANDIDATES
}

/// What the encoder should produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncoderConfig {
    /// Picture size in pixels, both even (4:2:0).
    pub width: u32,
    pub height: u32,
    /// Frame rate as a fraction (`24000/1001`).
    pub fps_num: u32,
    pub fps_den: u32,
    /// Colour description written in the stream's VUI, as ITU-T H.273 code points.
    pub color: ColorTags,
}

/// ITU-T H.273 colour code points (`1` = BT.709, `6` = BT.601 525, `5` = BT.601 625…).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ColorTags {
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
}

/// One 8-bit 4:2:0 picture, planes tightly packed (strides = width, width / 2).
#[derive(Debug, Clone, Copy)]
pub struct Yuv420<'a> {
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
}

/// One encoded picture, in decode order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// The `index` the picture was given to [`H264Encoder::encode`] with.
    pub index: i64,
    /// An IDR picture.
    pub keyframe: bool,
    /// NAL units with 4-byte big-endian length prefixes (the MP4 / `avcC` layout).
    pub data: Vec<u8>,
}

/// Why the hardware encoder cannot be used or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HwError {
    /// No hardware backend on this OS, or the machine has no usable video chip.
    Unsupported,
    /// The configuration was refused (size, frame rate…).
    InvalidConfig(String),
    /// The system encoder returned an error.
    Encoder(String),
    /// The video chip did not answer one call within this time: taken for stuck.
    NoAnswer(Duration),
}

impl fmt::Display for HwError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("no hardware video encoder on this machine"),
            Self::InvalidConfig(why) => write!(f, "hardware encoder configuration refused: {why}"),
            Self::Encoder(why) => write!(f, "hardware encoder failed: {why}"),
            Self::NoAnswer(limit) => write!(
                f,
                "the video chip gave no answer in {} s",
                limit.as_secs_f64()
            ),
        }
    }
}

impl std::error::Error for HwError {}

/// What looking for a video chip found, once per process.
struct Detection {
    /// The first backend that opened an encoder.
    backend: Option<Backend>,
    /// Why each backend tried before it (or all of them) did not open.
    failures: Vec<(Backend, String)>,
}

/// Opens a small real session on each candidate, in order, until one works (on Windows, it
/// also encodes one picture: see [`Inner::probe`]). Done once and
/// remembered for the life of the process: every encoder of a transcode must come from the
/// same backend (the init segment fixes the `avcC`).
fn detection() -> &'static Detection {
    static DETECTION: OnceLock<Detection> = OnceLock::new();
    DETECTION.get_or_init(|| {
        let probe = EncoderConfig {
            width: 640,
            height: 360,
            fps_num: 25,
            fps_den: 1,
            color: ColorTags {
                primaries: 1,
                transfer: 1,
                matrix: 1,
            },
        };
        let mut failures = Vec::new();
        for &backend in CANDIDATES {
            match Inner::probe(backend, probe) {
                Ok(()) => {
                    return Detection {
                        backend: Some(backend),
                        failures,
                    };
                }
                // The backend's own words, without the "hardware encoder failed" wrapper.
                Err(HwError::Encoder(why)) => failures.push((backend, why)),
                Err(e) => failures.push((backend, e.to_string())),
            }
        }
        Detection {
            backend: None,
            failures,
        }
    })
}

/// The backend hardware encoders use on this machine, `None` without a usable video chip.
/// Looks for one on the first call (see [`h264_available`]).
#[must_use]
pub fn backend() -> Option<Backend> {
    detection().backend
}

/// Name of the hardware backend in use on this machine, `None` without one.
#[must_use]
pub fn backend_name() -> Option<&'static str> {
    backend().map(Backend::name)
}

/// `true` when a hardware H.264 encoder works on this machine. Checked once (by opening a
/// small real session) and remembered for the life of the process.
#[must_use]
pub fn h264_available() -> bool {
    backend().is_some()
}

/// Why each backend tried before the one in use (or every backend, when none is) did not
/// open: what to show someone whose video chip is not picked up.
#[must_use]
pub fn detection_failures() -> &'static [(Backend, String)] {
    &detection().failures
}

/// Remembers, for the life of the process, that the video chip once left a call unanswered
/// ([`HwError::NoAnswer`]). A stuck chip rarely comes back by itself, and each new encoder
/// would wait for it again before its transcode falls back to software.
struct StuckChip(AtomicBool);

impl StuckChip {
    const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    /// Passes `result` on, remembering a call without answer.
    fn note<T>(&self, result: Result<T, HwError>) -> Result<T, HwError> {
        if matches!(result, Err(HwError::NoAnswer(_))) {
            self.0.store(true, Ordering::Relaxed);
        }
        result
    }

    /// Fails once the chip has left a call unanswered.
    fn check(&self) -> Result<(), HwError> {
        if self.0.load(Ordering::Relaxed) {
            Err(HwError::Encoder(
                "the video chip stopped answering earlier; restart Caramel to try it again".into(),
            ))
        } else {
            Ok(())
        }
    }
}

/// The video chip of this process (see [`StuckChip`]).
static STUCK_CHIP: StuckChip = StuckChip::new();

/// The encoder of one backend. Empty on a build without any backend.
enum Inner {
    #[cfg(target_os = "macos")]
    VideoToolbox(watchdog::Watched),
    #[cfg(caramel_pc_gpu)]
    Nvenc(Box<nvenc::NvencEncoder>),
    #[cfg(caramel_pc_gpu)]
    Vaapi(Box<vaapi::VaapiEncoder>),
    #[cfg(target_os = "windows")]
    MediaFoundation(mediafoundation::MfEncoder),
}

impl Inner {
    /// What detection asks of a backend. Media Foundation hands out whatever encoder the
    /// driver registered, which may open and then refuse Caramel's pictures, and VideoToolbox
    /// can open a session on a chip that then never finishes a picture (GitHub's macOS
    /// virtual machine, `CAR-323`): there, one picture is encoded. The other backends open a
    /// session, which already talks to the chip.
    fn probe(backend: Backend, config: EncoderConfig) -> Result<(), HwError> {
        match backend {
            #[cfg(target_os = "windows")]
            Backend::MediaFoundation => mediafoundation::probe(config),
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox => videotoolbox::probe(config),
            _ => Self::open(backend, config).map(drop),
        }
    }

    fn open(backend: Backend, config: EncoderConfig) -> Result<Self, HwError> {
        match backend {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox => videotoolbox::open(config).map(Self::VideoToolbox),
            #[cfg(caramel_pc_gpu)]
            Backend::Nvenc => nvenc::NvencEncoder::new(config).map(|e| Self::Nvenc(Box::new(e))),
            #[cfg(caramel_pc_gpu)]
            Backend::Vaapi => vaapi::VaapiEncoder::new(config).map(|e| Self::Vaapi(Box::new(e))),
            #[cfg(target_os = "windows")]
            Backend::MediaFoundation => {
                mediafoundation::MfEncoder::new(config).map(Self::MediaFoundation)
            }
            // A backend of another system.
            _ => {
                let _ = config;
                Err(HwError::Unsupported)
            }
        }
    }
}

/// A hardware H.264 encoder (High or Main profile, 8-bit 4:2:0). Every picture is an IDR or a
/// P picture (no B-frames), and the first picture given to a new encoder is always an IDR.
pub struct H264Encoder {
    inner: Inner,
}

impl fmt::Debug for H264Encoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("H264Encoder").finish_non_exhaustive()
    }
}

impl H264Encoder {
    /// Opens a hardware encoder for `config`, on the backend [`backend`] found.
    ///
    /// # Errors
    ///
    /// [`HwError::Unsupported`] when this machine has no hardware encoder (the caller falls
    /// back to software), [`HwError::InvalidConfig`] for an odd size or a zero frame rate,
    /// [`HwError::Encoder`] when the chip refuses this configuration or left an earlier call
    /// unanswered, [`HwError::NoAnswer`] when it does not answer now.
    pub fn new(config: EncoderConfig) -> Result<Self, HwError> {
        validate(&config)?;
        let backend = backend().ok_or(HwError::Unsupported)?;
        STUCK_CHIP.check()?;
        Ok(Self {
            inner: STUCK_CHIP.note(Inner::open(backend, config))?,
        })
    }

    /// Encodes one picture. `index` comes back in the [`Packet`]s (pictures are numbered in
    /// display order). Returns the pictures the chip has finished so far, maybe none.
    ///
    /// # Errors
    ///
    /// [`HwError::InvalidConfig`] when the planes do not match the configured size,
    /// [`HwError::Encoder`] when the system encoder fails, [`HwError::NoAnswer`] when the chip
    /// does not answer in time (VideoToolbox and Media Foundation; the encoder is then lost).
    pub fn encode(&mut self, picture: Yuv420<'_>, index: i64) -> Result<Vec<Packet>, HwError> {
        STUCK_CHIP.note(self.encode_on_chip(picture, index))
    }

    fn encode_on_chip(&mut self, picture: Yuv420<'_>, index: i64) -> Result<Vec<Packet>, HwError> {
        match &mut self.inner {
            #[cfg(target_os = "macos")]
            Inner::VideoToolbox(encoder) => encoder.encode(picture, index),
            #[cfg(caramel_pc_gpu)]
            Inner::Nvenc(encoder) => encoder.encode(picture, index),
            #[cfg(caramel_pc_gpu)]
            Inner::Vaapi(encoder) => encoder.encode(picture, index),
            #[cfg(target_os = "windows")]
            Inner::MediaFoundation(encoder) => encoder.encode(picture, index),
            #[cfg(not(any(target_os = "macos", target_os = "windows", caramel_pc_gpu)))]
            never => {
                let _ = (picture, index);
                match *never {}
            }
        }
    }

    /// Waits for every picture still in the chip and returns them.
    ///
    /// # Errors
    ///
    /// [`HwError::Encoder`] when the system encoder fails, [`HwError::NoAnswer`] as for
    /// [`H264Encoder::encode`].
    pub fn flush(&mut self) -> Result<Vec<Packet>, HwError> {
        STUCK_CHIP.note(self.flush_on_chip())
    }

    fn flush_on_chip(&mut self) -> Result<Vec<Packet>, HwError> {
        match &mut self.inner {
            #[cfg(target_os = "macos")]
            Inner::VideoToolbox(encoder) => encoder.flush(),
            #[cfg(caramel_pc_gpu)]
            Inner::Nvenc(encoder) => encoder.flush(),
            #[cfg(caramel_pc_gpu)]
            Inner::Vaapi(encoder) => encoder.flush(),
            #[cfg(target_os = "windows")]
            Inner::MediaFoundation(encoder) => encoder.flush(),
            #[cfg(not(any(target_os = "macos", target_os = "windows", caramel_pc_gpu)))]
            never => match *never {},
        }
    }

    /// The `avcC` record (SPS + PPS) of the stream, known once the first picture is out.
    #[must_use]
    pub fn avcc(&self) -> Option<Vec<u8>> {
        match &self.inner {
            #[cfg(target_os = "macos")]
            Inner::VideoToolbox(encoder) => encoder.avcc(),
            #[cfg(caramel_pc_gpu)]
            Inner::Nvenc(encoder) => encoder.avcc(),
            #[cfg(caramel_pc_gpu)]
            Inner::Vaapi(encoder) => encoder.avcc(),
            #[cfg(target_os = "windows")]
            Inner::MediaFoundation(encoder) => encoder.avcc(),
            #[cfg(not(any(target_os = "macos", target_os = "windows", caramel_pc_gpu)))]
            never => match *never {},
        }
    }
}

/// Average bits per pixel per frame of the output (about 2.2 Mb/s for 720p24, 5 Mb/s for
/// 1080p24): close to what the software encoder's CRF 23 gives on film.
#[cfg(any(caramel_pc_gpu, target_os = "windows"))]
const BITS_PER_PIXEL: f64 = 0.1;

/// The average bitrate, in bits per second, a backend aims for with `config`.
#[cfg(any(caramel_pc_gpu, target_os = "windows"))]
fn average_bitrate(config: &EncoderConfig) -> u32 {
    let pixels_per_second =
        f64::from(config.width) * f64::from(config.height) * f64::from(config.fps_num)
            / f64::from(config.fps_den);
    let bits = (pixels_per_second * BITS_PER_PIXEL).clamp(100_000.0, 200_000_000.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 100 kb/s..200 Mb/s just above; pedantic rules, not active in the CI"
    )]
    let bits = bits as u32;
    bits
}

/// The frame rate as a whole number of pictures per second (23.976 → 24), at least 1.
#[cfg(caramel_pc_gpu)]
fn rounded_frame_rate(config: &EncoderConfig) -> u32 {
    ((config.fps_num + config.fps_den / 2) / config.fps_den).max(1)
}

/// Largest picture side accepted: H.264 level 6.2 stops at 8192.
const MAX_SIDE: u32 = 8192;

fn validate(config: &EncoderConfig) -> Result<(), HwError> {
    let EncoderConfig {
        width,
        height,
        fps_num,
        fps_den,
        ..
    } = *config;
    if width < 16 || height < 16 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(HwError::InvalidConfig(format!("size {width}x{height}")));
    }
    if width % 2 != 0 || height % 2 != 0 {
        return Err(HwError::InvalidConfig(format!(
            "odd size {width}x{height} (4:2:0 needs even sides)"
        )));
    }
    if fps_num == 0 || fps_den == 0 {
        return Err(HwError::InvalidConfig(format!(
            "frame rate {fps_num}/{fps_den}"
        )));
    }
    Ok(())
}

#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows", caramel_pc_gpu, test)),
    expect(dead_code, reason = "used by the backends only")
)]
/// Checks that `picture` holds the planes of a `width`×`height` 4:2:0 picture.
fn check_planes(picture: &Yuv420<'_>, width: u32, height: u32) -> Result<(), HwError> {
    let (w, h) = (width as usize, height as usize);
    let chroma = (w / 2) * (h / 2);
    if picture.y.len() < w * h || picture.u.len() < chroma || picture.v.len() < chroma {
        return Err(HwError::InvalidConfig(format!(
            "picture planes too small for {width}x{height}"
        )));
    }
    Ok(())
}

#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows", caramel_pc_gpu, test)),
    expect(dead_code, reason = "used by the backends only")
)]
/// Builds an `avcC` record (ISO/IEC 14496-15 § 5.3.3.1) from one SPS and one PPS, with
/// 4-byte NAL lengths. High profiles get the chroma / bit depth trailer (8-bit 4:2:0).
fn avcc_record(sps: &[u8], pps: &[u8]) -> Option<Vec<u8>> {
    if sps.len() < 4 || pps.is_empty() {
        return None;
    }
    let sps_len = u16::try_from(sps.len()).ok()?;
    let pps_len = u16::try_from(pps.len()).ok()?;
    let profile = sps[1];
    let mut out = Vec::with_capacity(11 + sps.len() + pps.len() + 4);
    out.extend_from_slice(&[1, profile, sps[2], sps[3], 0xFF, 0xE1]);
    out.extend_from_slice(&sps_len.to_be_bytes());
    out.extend_from_slice(sps);
    out.push(1);
    out.extend_from_slice(&pps_len.to_be_bytes());
    out.extend_from_slice(pps);
    if matches!(profile, 100 | 110 | 122 | 144) {
        // chroma_format_idc = 1, bit depths 8, no SPS extension.
        out.extend_from_slice(&[0xFD, 0xF8, 0xF8, 0]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(width: u32, height: u32) -> EncoderConfig {
        EncoderConfig {
            width,
            height,
            fps_num: 24_000,
            fps_den: 1001,
            color: ColorTags::default(),
        }
    }

    #[test]
    fn odd_or_empty_sizes_are_refused_before_any_system_call() {
        assert!(matches!(
            H264Encoder::new(config(1281, 720)),
            Err(HwError::InvalidConfig(_))
        ));
        assert!(matches!(
            H264Encoder::new(config(0, 0)),
            Err(HwError::InvalidConfig(_))
        ));
        assert!(matches!(
            H264Encoder::new(config(16_384, 720)),
            Err(HwError::InvalidConfig(_))
        ));
        let mut zero_rate = config(1280, 720);
        zero_rate.fps_den = 0;
        assert!(matches!(
            H264Encoder::new(zero_rate),
            Err(HwError::InvalidConfig(_))
        ));
    }

    #[test]
    fn short_planes_are_refused() {
        let y = vec![0u8; 16 * 16];
        let c = vec![0u8; 8 * 8];
        let ok = Yuv420 {
            y: &y,
            u: &c,
            v: &c,
        };
        assert!(check_planes(&ok, 16, 16).is_ok());
        assert!(check_planes(&ok, 32, 16).is_err());
    }

    #[test]
    fn avcc_record_of_a_high_profile_stream_has_the_chroma_trailer() {
        let sps = [0x67, 100, 0, 31, 0xAC];
        let pps = [0x68, 0xEE, 0x3C, 0x80];
        let avcc = avcc_record(&sps, &pps).unwrap();
        assert_eq!(&avcc[..6], &[1, 100, 0, 31, 0xFF, 0xE1]);
        assert_eq!(&avcc[6..8], &[0, 5]);
        assert_eq!(&avcc[8..13], &sps);
        assert_eq!(avcc[13], 1);
        assert_eq!(&avcc[14..16], &[0, 4]);
        assert_eq!(&avcc[16..20], &pps);
        assert_eq!(&avcc[20..], &[0xFD, 0xF8, 0xF8, 0]);
        // Main profile: no trailer.
        let main = avcc_record(&[0x67, 77, 0, 31], &pps).unwrap();
        assert_eq!(main.len(), 6 + 2 + 4 + 1 + 2 + 4);
        assert!(avcc_record(&[0x67], &pps).is_none());
    }

    /// A moving diagonal gradient: `count` pictures of `width`×`height`, given to `encode` one
    /// by one. Returns every packet that came out.
    #[cfg_attr(
        not(any(caramel_pc_gpu, target_os = "windows")),
        expect(dead_code, reason = "used by the tests of the PC backends")
    )]
    pub(crate) fn encode_test_pictures(
        mut encode: impl FnMut(Yuv420<'_>, i64) -> Result<Vec<Packet>, HwError>,
        width: usize,
        height: usize,
    ) -> Vec<Packet> {
        let mut packets = Vec::new();
        for index in 0..5_usize {
            let y: Vec<u8> = (0..width * height)
                .map(|i| ((i % width + i / width + index * 8) % 256) as u8)
                .collect();
            let u = vec![110_u8; (width / 2) * (height / 2)];
            let v = vec![150_u8; (width / 2) * (height / 2)];
            let picture = Yuv420 {
                y: &y,
                u: &u,
                v: &v,
            };
            packets.extend(encode(picture, index as i64).unwrap());
        }
        packets
    }

    /// What every backend must give for the five test pictures: five packets in order, the
    /// first one an IDR, each made of whole length-prefixed NAL units without parameter sets,
    /// and an `avcC` record.
    #[cfg_attr(
        not(any(caramel_pc_gpu, target_os = "windows")),
        expect(dead_code, reason = "used by the tests of the PC backends")
    )]
    pub(crate) fn assert_stream(packets: &[Packet], avcc: Option<&[u8]>) {
        assert_eq!(packets.len(), 5);
        for (i, packet) in packets.iter().enumerate() {
            assert_eq!(packet.index, i as i64);
            assert_eq!(packet.keyframe, i == 0, "picture {i}");
            let mut rest = &packet.data[..];
            let mut slices = 0;
            while !rest.is_empty() {
                let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
                let nal = &rest[4..4 + len];
                let kind = nal[0] & 0x1F;
                assert!(!matches!(kind, 7..=9), "NAL type {kind} in a sample");
                slices += usize::from(matches!(kind, 1 | 5));
                rest = &rest[4 + len..];
            }
            assert!(slices > 0, "picture {i} has no slice");
        }
        let avcc = avcc.expect("avcC known after the first picture");
        assert_eq!(avcc[0], 1);
        assert!(matches!(avcc[1], 77 | 100), "profile {}", avcc[1]);
    }

    /// Whatever the machine: either a chip was found and encoders open, or every candidate
    /// said why not and encoders report `Unsupported`. Never a panic, never a half answer.
    #[test]
    fn detection_and_encoders_agree() {
        match backend() {
            Some(found) => {
                assert!(candidates().contains(&found));
                assert_eq!(backend_name(), Some(found.name()));
                assert!(h264_available());
                assert!(H264Encoder::new(config(1280, 720)).is_ok());
            }
            None => {
                assert_eq!(
                    H264Encoder::new(config(1280, 720)).unwrap_err(),
                    HwError::Unsupported
                );
                assert!(!h264_available());
                assert_eq!(backend_name(), None);
                let tried: Vec<Backend> = detection_failures().iter().map(|(b, _)| *b).collect();
                assert_eq!(tried, candidates());
                for (backend, why) in detection_failures() {
                    assert!(!why.is_empty(), "{} gave no reason", backend.name());
                }
            }
        }
    }

    #[test]
    fn a_chip_that_stopped_answering_is_not_used_again() {
        let chip = StuckChip::new();
        assert!(chip.check().is_ok());
        // Other failures are the segment's own: the next encoder tries the chip again.
        let refused: Result<(), HwError> = Err(HwError::Encoder("refused".into()));
        assert!(chip.note(refused).is_err());
        assert!(chip.check().is_ok());
        let ok: Result<u8, HwError> = Ok(3);
        assert_eq!(chip.note(ok), Ok(3));
        // A call without answer: no new encoder opens until Caramel restarts, so the next
        // transcode starts in software at once instead of waiting for the chip again.
        let stuck: Result<(), HwError> = Err(HwError::NoAnswer(Duration::from_secs(15)));
        assert_eq!(
            chip.note(stuck),
            Err(HwError::NoAnswer(Duration::from_secs(15)))
        );
        assert!(matches!(chip.check(), Err(HwError::Encoder(_))));
    }

    #[test]
    fn only_backends_seen_on_a_real_chip_are_proven() {
        assert!(Backend::VideoToolbox.proven());
        assert!(!Backend::Nvenc.proven());
        assert!(!Backend::Vaapi.proven());
        assert!(!Backend::MediaFoundation.proven());
    }

    #[cfg(any(caramel_pc_gpu, target_os = "windows"))]
    #[test]
    fn bitrate_follows_the_configuration() {
        // 1280x720 at 23.976: 0.1 bit per pixel is about 2.2 Mb/s.
        assert!((2_200_000..2_220_000).contains(&average_bitrate(&config(1280, 720))));
        // Tiny pictures keep a floor.
        assert_eq!(average_bitrate(&config(16, 16)), 100_000);
    }

    #[cfg(caramel_pc_gpu)]
    #[test]
    fn frame_rate_is_rounded_to_whole_pictures() {
        assert_eq!(rounded_frame_rate(&config(1280, 720)), 24);
        let mut slow = config(1280, 720);
        slow.fps_num = 1;
        slow.fps_den = 4;
        assert_eq!(rounded_frame_rate(&slow), 1);
    }
}
