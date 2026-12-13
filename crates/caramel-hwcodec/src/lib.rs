//! Hardware H.264 encoding for Caramel's fallback video transcode (`CAR-171`).
//!
//! `caramel-streamer` decodes and scales each picture in pure Rust; this crate hands the
//! scaled 8-bit 4:2:0 pictures to the machine's video chip instead of the software encoder.
//! Backends: VideoToolbox on macOS (Apple silicon and Intel Macs with a T2 or Quick Sync).
//! NVIDIA NVENC, Intel Quick Sync and VAAPI come later; on those systems
//! [`H264Encoder::new`] returns [`HwError::Unsupported`] and the caller keeps its software
//! encoder.
//!
//! This is the only crate besides `caramel-macos-menu` that needs `unsafe` (FFI calls into
//! the system frameworks), all of it in the backend modules.

use std::fmt;

#[cfg(target_os = "macos")]
mod videotoolbox;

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
}

impl fmt::Display for HwError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("no hardware video encoder on this machine"),
            Self::InvalidConfig(why) => write!(f, "hardware encoder configuration refused: {why}"),
            Self::Encoder(why) => write!(f, "hardware encoder failed: {why}"),
        }
    }
}

impl std::error::Error for HwError {}

/// Name of the hardware backend this build can use, `None` where there is none.
#[must_use]
pub fn backend_name() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("VideoToolbox")
    } else {
        None
    }
}

/// `true` when a hardware H.264 encoder works on this machine. Checked once (by opening a
/// small real session) and remembered for the life of the process.
#[must_use]
pub fn h264_available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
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
        H264Encoder::new(probe).is_ok()
    })
}

/// A hardware H.264 High encoder. Every picture is an IDR or a P picture (no B-frames), and
/// the first picture given to a new encoder is always an IDR.
pub struct H264Encoder {
    #[cfg(target_os = "macos")]
    inner: videotoolbox::VtEncoder,
}

impl fmt::Debug for H264Encoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("H264Encoder").finish_non_exhaustive()
    }
}

impl H264Encoder {
    /// Opens a hardware encoder for `config`.
    ///
    /// # Errors
    ///
    /// [`HwError::Unsupported`] when this machine has no hardware encoder (the caller falls
    /// back to software), [`HwError::InvalidConfig`] for an odd size or a zero frame rate.
    pub fn new(config: EncoderConfig) -> Result<Self, HwError> {
        validate(&config)?;
        #[cfg(target_os = "macos")]
        {
            Ok(Self {
                inner: videotoolbox::VtEncoder::new(config)?,
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(HwError::Unsupported)
        }
    }

    /// Encodes one picture. `index` comes back in the [`Packet`]s (pictures are numbered in
    /// display order). Returns the pictures the chip has finished so far, maybe none.
    ///
    /// # Errors
    ///
    /// [`HwError::InvalidConfig`] when the planes do not match the configured size,
    /// [`HwError::Encoder`] when the system encoder fails.
    pub fn encode(&mut self, picture: Yuv420<'_>, index: i64) -> Result<Vec<Packet>, HwError> {
        #[cfg(target_os = "macos")]
        {
            self.inner.encode(picture, index)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (picture, index);
            Err(HwError::Unsupported)
        }
    }

    /// Waits for every picture still in the chip and returns them.
    ///
    /// # Errors
    ///
    /// [`HwError::Encoder`] when the system encoder fails.
    pub fn flush(&mut self) -> Result<Vec<Packet>, HwError> {
        #[cfg(target_os = "macos")]
        {
            self.inner.flush()
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(HwError::Unsupported)
        }
    }

    /// The `avcC` record (SPS + PPS) of the stream, known once the first picture is out.
    #[must_use]
    pub fn avcc(&self) -> Option<Vec<u8>> {
        #[cfg(target_os = "macos")]
        {
            self.inner.avcc()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }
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
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "used by the VideoToolbox backend only")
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
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "used by the VideoToolbox backend only")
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

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn without_a_backend_the_encoder_is_unsupported() {
        assert_eq!(
            H264Encoder::new(config(1280, 720)).unwrap_err(),
            HwError::Unsupported
        );
        assert!(!h264_available());
        assert_eq!(backend_name(), None);
    }
}
