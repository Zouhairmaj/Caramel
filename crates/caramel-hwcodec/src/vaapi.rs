//! H.264 encoding on Intel (Quick Sync) and AMD video chips through VA-API.
//!
//! The work is done by `kodecs-vaapi`, which loads the system's `libva` at run time and opens
//! the first DRM render node (`/dev/dri/renderD*`) whose driver encodes H.264 at the asked
//! size. Each picture is uploaded as NV12 and comes back at once as an Annex B access unit
//! (IDR and P pictures only, Main profile), which [`crate::annexb`] turns into MP4 samples.
//!
//! No `unsafe` here: the FFI calls are inside `kodecs-vaapi`.

use std::num::NonZeroU32;

use kodecs_vaapi::encode::{Config, DEFAULT_MIN_QP, Encoder, MAX_QP};
use kodecs_vaapi::{Codec, Color};

use crate::{
    EncoderConfig, HwError, Packet, Yuv420, annexb, avcc_record, average_bitrate, check_planes,
    rounded_frame_rate,
};

/// Pictures between two IDRs. A segment opens its own encoder, whose first picture is an IDR,
/// and is far shorter than this: only that first picture is one.
const GOP: NonZeroU32 = NonZeroU32::new(100_000).expect("100 000 is not zero");

pub(crate) struct VaapiEncoder {
    encoder: Encoder,
    config: EncoderConfig,
    /// NV12 copy of the picture being encoded, reused from one picture to the next.
    nv12: Vec<u8>,
    avcc: Option<Vec<u8>>,
    first: bool,
}

impl VaapiEncoder {
    pub(crate) fn new(config: EncoderConfig) -> Result<Self, HwError> {
        let color = color(&config)?;
        let encoder = Encoder::new(Config {
            codec: Codec::H264,
            width: config.width,
            height: config.height,
            framerate: rounded_frame_rate(&config),
            bitrate: average_bitrate(&config),
            gop: GOP,
            qp: DEFAULT_MIN_QP..=MAX_QP,
            device: None,
            color,
        })
        .map_err(|e| HwError::Encoder(format!("VA-API: {e:#}")))?;
        Ok(Self {
            encoder,
            config,
            nv12: Vec::new(),
            avcc: None,
            first: true,
        })
    }

    pub(crate) fn encode(
        &mut self,
        picture: Yuv420<'_>,
        index: i64,
    ) -> Result<Vec<Packet>, HwError> {
        check_planes(&picture, self.config.width, self.config.height)?;
        annexb::nv12(
            &picture,
            self.config.width,
            self.config.height,
            &mut self.nv12,
        );
        let stream = self
            .encoder
            .encode_nv12(&self.nv12, self.first)
            .map_err(|e| HwError::Encoder(format!("VA-API encode: {e:#}")))?;
        self.first = false;
        let unit = annexb::access_unit(&stream);
        if let (Some(sps), Some(pps)) = (&unit.sps, &unit.pps) {
            self.avcc = avcc_record(sps, pps);
        }
        if unit.data.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![Packet {
            index,
            keyframe: unit.keyframe,
            data: unit.data,
        }])
    }

    /// Nothing to wait for: every picture comes back from its own `encode` call.
    #[allow(
        clippy::unnecessary_wraps,
        clippy::unused_self,
        reason = "same shape as the other backends' flush; pedantic rules, not active in the CI"
    )]
    pub(crate) fn flush(&mut self) -> Result<Vec<Packet>, HwError> {
        Ok(Vec::new())
    }

    pub(crate) fn avcc(&self) -> Option<Vec<u8>> {
        self.avcc.clone()
    }
}

/// `kodecs-vaapi` can only write a BT.601 or a BT.709 colour description. Video with any
/// other matrix (BT.2020, SMPTE 240M…) would be tagged BT.709 and shown with wrong colours:
/// the caller's software encoder, which writes any tag, takes that film instead.
fn color(config: &EncoderConfig) -> Result<Color, HwError> {
    match config.color.matrix {
        5 | 6 => Ok(Color::BT601),
        // 2 = unspecified: the caller resolves it before the encoder; HD video is BT.709.
        1 | 2 => Ok(Color::BT709),
        other => Err(HwError::InvalidConfig(format!(
            "VA-API cannot tag colour matrix {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColorTags;

    fn config(matrix: u8) -> EncoderConfig {
        EncoderConfig {
            width: 1280,
            height: 720,
            fps_num: 25,
            fps_den: 1,
            color: ColorTags {
                primaries: matrix,
                transfer: 1,
                matrix,
            },
        }
    }

    #[test]
    fn dvd_matrices_stay_bt601_and_hd_is_bt709() {
        assert_eq!(color(&config(5)).ok(), Some(Color::BT601));
        assert_eq!(color(&config(6)).ok(), Some(Color::BT601));
        assert_eq!(color(&config(1)).ok(), Some(Color::BT709));
        assert_eq!(color(&config(2)).ok(), Some(Color::BT709));
    }

    #[test]
    fn other_matrices_are_left_to_the_software_encoder() {
        for matrix in [0, 4, 7, 8, 9, 10, 14] {
            assert!(matches!(
                VaapiEncoder::new(config(matrix)),
                Err(HwError::InvalidConfig(_))
            ));
        }
    }

    /// On a machine with an Intel or AMD chip and its VA-API driver this encodes for real;
    /// anywhere else (the CI) the encoder must refuse to open with a reason, not panic.
    #[test]
    fn opens_on_a_real_chip_or_says_why_not() {
        let config = EncoderConfig {
            width: 640,
            height: 360,
            ..config(1)
        };
        let mut encoder = match VaapiEncoder::new(config) {
            Ok(encoder) => encoder,
            Err(HwError::Encoder(why)) => {
                assert!(why.starts_with("VA-API: "), "{why}");
                eprintln!("no VA-API H.264 encoder here: {why}");
                return;
            }
            Err(other) => panic!("unexpected error: {other}"),
        };
        let packets = crate::tests::encode_test_pictures(
            |picture, index| encoder.encode(picture, index),
            640,
            360,
        );
        crate::tests::assert_stream(&packets, encoder.avcc().as_deref());
    }
}
