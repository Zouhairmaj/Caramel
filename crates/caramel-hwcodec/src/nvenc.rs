//! H.264 encoding on NVIDIA video chips through NVENC.
//!
//! `kodecs-nvenc` loads the driver's `libnvidia-encode` at run time and `cudarc` loads
//! `libcuda` for the CUDA context the session encodes on; neither is needed to build or to
//! start Caramel. Each picture is copied as NV12 into one of the session's input buffers and
//! comes back at once as an Annex B access unit (IDR and P pictures only), which
//! [`crate::annexb`] turns into MP4 samples.
//!
//! The session settings follow the ones `moq-video` (the crate `kodecs-nvenc` was written
//! for) verified on an RTX 3070 Ti: low-latency tuning with picture-type decision left on,
//! constant quality under a bitrate cap, SPS and PPS repeated on every IDR.
#![expect(
    unsafe_code,
    reason = "three kodecs-nvenc calls are unsafe (raw config, config union, pitched row copy) and libcuda is probed with dlopen; every unsafe block has a SAFETY comment"
)]

use cudarc::driver::CudaContext;
use kodecs_nvenc::sys::nvEncodeAPI::{
    NV_ENC_BUFFER_FORMAT, NV_ENC_CODEC_H264_GUID, NV_ENC_PARAMS_RC_MODE, NV_ENC_PRESET_P4_GUID,
    NV_ENC_TUNING_INFO, NV_ENC_VUI_COLOR_PRIMARIES, NV_ENC_VUI_MATRIX_COEFFS,
    NV_ENC_VUI_TRANSFER_CHARACTERISTIC, NV_ENC_VUI_VIDEO_FORMAT,
};
use kodecs_nvenc::{Bitstream, Buffer, EncodePictureParams, Encoder, EncoderInitParams, Session};

use crate::{
    ColorTags, EncoderConfig, HwError, Packet, Yuv420, annexb, avcc_record, average_bitrate,
    check_planes,
};

/// Pictures between two IDRs. A segment opens its own encoder, whose first picture is an IDR,
/// and is far shorter than this: only that first picture is one.
const GOP: u32 = 100_000;

/// Constant quality target (NVENC's CQ, on the QP scale): the software encoder's CRF 23.
const TARGET_QUALITY: u8 = 23;

/// The bitrate cap, as a multiple of the average bitrate the other backends aim for: the
/// quality target decides what a picture costs, the cap only bounds a very busy scene.
const PEAK_FACTOR: u32 = 2;

fn failed(what: &str, error: impl std::fmt::Display) -> HwError {
    HwError::Encoder(format!("NVENC: {what}: {error}"))
}

pub(crate) struct NvencEncoder {
    // Field order matters: the buffers go before the session they belong to, the session
    // before the CUDA context it encodes on.
    input: Option<Buffer>,
    output: Option<Bitstream>,
    session: Session,
    _cuda: std::sync::Arc<CudaContext>,
    config: EncoderConfig,
    /// Interleaved U,V rows of the picture being encoded, reused from one picture to the next.
    nv12: Vec<u8>,
    avcc: Option<Vec<u8>>,
    first: bool,
}

impl NvencEncoder {
    pub(crate) fn new(config: EncoderConfig) -> Result<Self, HwError> {
        // The row copy in `encode` counts on whole chroma rows.
        if !config.width.is_multiple_of(2) || !config.height.is_multiple_of(2) {
            return Err(HwError::InvalidConfig(format!(
                "odd picture size {}x{}",
                config.width, config.height
            )));
        }
        let (colour_primaries, transfer_characteristics, colour_matrix) = vui_color(config.color)?;
        Encoder::load().map_err(|e| failed("driver", e))?;
        // cudarc panics when libcuda is missing: look for it first.
        if !cuda_driver_present() {
            return Err(failed("driver", "libcuda.so.1 not found"));
        }
        // cudarc's DriverError has no Display.
        let cuda = CudaContext::new(0).map_err(|e| failed("CUDA context", format!("{e:?}")))?;
        let encoder = Encoder::initialize_with_cuda(std::sync::Arc::clone(&cuda))
            .map_err(|e| failed("session", e))?;

        let tuning = NV_ENC_TUNING_INFO::NV_ENC_TUNING_INFO_LOW_LATENCY;
        let mut preset = encoder
            .get_preset_config(NV_ENC_CODEC_H264_GUID, NV_ENC_PRESET_P4_GUID, tuning)
            .map_err(|e| failed("preset", e))?;
        let cfg = &mut preset.presetCfg;
        cfg.gopLength = GOP;
        cfg.frameIntervalP = 1; // no B-frames
        let peak = average_bitrate(&config).saturating_mul(PEAK_FACTOR);
        cfg.rcParams.rateControlMode = NV_ENC_PARAMS_RC_MODE::NV_ENC_PARAMS_RC_VBR;
        cfg.rcParams.averageBitRate = 0;
        cfg.rcParams.maxBitRate = peak;
        cfg.rcParams.targetQuality = TARGET_QUALITY;
        // One second of buffer at the cap: a film is not a live stream, an IDR may cost more
        // than a few pictures' worth of bits.
        cfg.rcParams.vbvBufferSize = peak;
        cfg.rcParams.vbvInitialDelay = peak;

        // SAFETY: `get_preset_config` initialised the codec union for H.264 (the GUID asked
        // for), so `h264Config` is the live member.
        unsafe {
            let h264 = &mut cfg.encodeCodecConfig.h264Config;
            h264.set_repeatSPSPPS(1);
            h264.idrPeriod = GOP;
            let vui = &mut h264.h264VUIParameters;
            vui.videoSignalTypePresentFlag = 1;
            vui.videoFormat = NV_ENC_VUI_VIDEO_FORMAT::NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED;
            vui.videoFullRangeFlag = 0;
            vui.colourDescriptionPresentFlag = 1;
            vui.colourPrimaries = colour_primaries;
            vui.transferCharacteristics = transfer_characteristics;
            vui.colourMatrix = colour_matrix;
        }

        let mut init = EncoderInitParams::new(NV_ENC_CODEC_H264_GUID, config.width, config.height);
        init.preset_guid(NV_ENC_PRESET_P4_GUID)
            .tuning_info(tuning)
            .framerate(config.fps_num, config.fps_den)
            .enable_picture_type_decision();
        // SAFETY: the preset-derived config holds no borrowed extension pointer and is copied
        // into the init parameters.
        unsafe { init.encode_config(*cfg) };
        let session = encoder
            .start_session(NV_ENC_BUFFER_FORMAT::NV_ENC_BUFFER_FORMAT_NV12, init)
            .map_err(|e| failed("start session", e))?;

        Ok(Self {
            input: None,
            output: None,
            session,
            _cuda: cuda,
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
        let (width, height) = (self.config.width, self.config.height);
        check_planes(&picture, width, height)?;
        let (w, h) = (width as usize, height as usize);
        annexb::nv12(&picture, width, height, &mut self.nv12);

        let mut input = match self.input.take() {
            Some(input) => input,
            None => self
                .session
                .create_input_buffer()
                .map_err(|e| failed("input buffer", e))?,
        };
        let output = match self.output.take() {
            Some(output) => output,
            None => self
                .session
                .create_output_bitstream()
                .map_err(|e| failed("output buffer", e))?,
        };

        {
            let mut lock = input.lock().map_err(|e| failed("lock input", e))?;
            let pitch = lock.pitch() as usize;
            if pitch < w {
                return Err(failed(
                    "lock input",
                    format!("pitch {pitch} under width {w}"),
                ));
            }
            let (luma, chroma) = self.nv12.split_at(w * h);
            // SAFETY: an NV12 input buffer holds `pitch * h * 3 / 2` bytes: `h` luma rows, then
            // `h / 2` rows of interleaved chroma, all `pitch` apart. Each source plane holds
            // exactly `rows * w` bytes (`annexb::nv12`), and `w <= pitch` was checked above.
            // `w` and `h` are even: `new` refuses any other size.
            unsafe {
                lock.write_rows(0, pitch, luma, w, h);
                lock.write_rows(pitch * h, pitch, chroma, w, h / 2);
            }
        }

        let params = EncodePictureParams {
            input_timestamp: u64::try_from(index).unwrap_or(0),
            force_idr: self.first,
        };
        let submission = match self.session.encode_picture(input, output, params) {
            Ok(submission) => submission,
            Err(rejected) => {
                // The driver never took the picture: both buffers can serve again.
                self.input = Some(rejected.input);
                self.output = Some(rejected.output);
                return Err(failed("encode", rejected.error));
            }
        };
        // Waits for the picture; the driver is done with the input once this returns.
        let (stream, _kind, input, output) =
            submission.finish().map_err(|e| failed("output", e))?;
        self.input = Some(input);
        self.output = Some(output);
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

/// `true` when the CUDA driver library can be opened.
fn cuda_driver_present() -> bool {
    ["libcuda.so.1", "libcuda.so"].iter().any(|name| {
        // SAFETY: the library is only opened and closed again, never called; opening runs its
        // initialisers, which is what any program using the NVIDIA driver does.
        unsafe { libloading::Library::new(*name) }.is_ok()
    })
}

/// The colour description to write, or why NVENC cannot write it. A tag with no NVENC value
/// would have to be written as another one, and the film shown with wrong colours: the
/// caller's software encoder, which writes any tag, takes that film instead.
fn vui_color(
    color: ColorTags,
) -> Result<
    (
        NV_ENC_VUI_COLOR_PRIMARIES,
        NV_ENC_VUI_TRANSFER_CHARACTERISTIC,
        NV_ENC_VUI_MATRIX_COEFFS,
    ),
    HwError,
> {
    let unknown =
        |what: &str, code: u8| HwError::InvalidConfig(format!("NVENC cannot tag {what} {code}"));
    Ok((
        primaries(color.primaries).ok_or_else(|| unknown("colour primaries", color.primaries))?,
        transfer(color.transfer).ok_or_else(|| unknown("transfer", color.transfer))?,
        matrix(color.matrix).ok_or_else(|| unknown("colour matrix", color.matrix))?,
    ))
}

/// H.273 colour primaries → NVENC's VUI value (the same numbers, as an enum). `None` for a
/// code point the enum has no value for.
fn primaries(code: u8) -> Option<NV_ENC_VUI_COLOR_PRIMARIES> {
    Some(match code {
        1 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_BT709,
        2 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_UNSPECIFIED,
        4 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_BT470M,
        5 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_BT470BG,
        6 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_SMPTE170M,
        7 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_SMPTE240M,
        8 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_FILM,
        9 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_BT2020,
        10 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_SMPTE428,
        11 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_SMPTE431,
        12 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_SMPTE432,
        22 => NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_JEDEC_P22,
        _ => return None,
    })
}

/// H.273 transfer characteristics → NVENC's VUI value. The pictures are SDR (HDR is tone
/// mapped before the encoder), so the HDR and cinema curves (PQ, SMPTE 428, HLG) are refused with the unknown ones.
fn transfer(code: u8) -> Option<NV_ENC_VUI_TRANSFER_CHARACTERISTIC> {
    Some(match code {
        1 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709,
        2 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_UNSPECIFIED,
        4 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT470M,
        5 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT470BG,
        6 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SMPTE170M,
        7 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SMPTE240M,
        8 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_LINEAR,
        9 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_LOG,
        10 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_LOG_SQRT,
        11 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_IEC61966_2_4,
        12 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT1361_ECG,
        13 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SRGB,
        14 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT2020_10,
        15 => NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT2020_12,
        _ => return None,
    })
}

/// H.273 matrix coefficients → NVENC's VUI value. Only the Y'CbCr matrices the pictures can
/// be in: not RGB (0), YCgCo, constant luminance or ICtCp.
fn matrix(code: u8) -> Option<NV_ENC_VUI_MATRIX_COEFFS> {
    Some(match code {
        1 => NV_ENC_VUI_MATRIX_COEFFS::NV_ENC_VUI_MATRIX_COEFFS_BT709,
        2 => NV_ENC_VUI_MATRIX_COEFFS::NV_ENC_VUI_MATRIX_COEFFS_UNSPECIFIED,
        4 => NV_ENC_VUI_MATRIX_COEFFS::NV_ENC_VUI_MATRIX_COEFFS_FCC,
        5 => NV_ENC_VUI_MATRIX_COEFFS::NV_ENC_VUI_MATRIX_COEFFS_BT470BG,
        6 => NV_ENC_VUI_MATRIX_COEFFS::NV_ENC_VUI_MATRIX_COEFFS_SMPTE170M,
        7 => NV_ENC_VUI_MATRIX_COEFFS::NV_ENC_VUI_MATRIX_COEFFS_SMPTE240M,
        9 => NV_ENC_VUI_MATRIX_COEFFS::NV_ENC_VUI_MATRIX_COEFFS_BT2020_NCL,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_tags_keep_their_h273_meaning() {
        // Every code point is either written as itself or refused, never as another one.
        for code in 0..=u8::MAX {
            for written in [
                primaries(code).map(|v| v as u32),
                transfer(code).map(|v| v as u32),
                matrix(code).map(|v| v as u32),
            ]
            .into_iter()
            .flatten()
            {
                assert_eq!(written, u32::from(code));
            }
        }
        // DVDs (PAL and NTSC), HD and SDR BT.2020 keep the chip.
        for tags in [(5, 5, 5), (6, 6, 6), (1, 1, 1), (9, 14, 9)] {
            assert!(primaries(tags.0).is_some() && transfer(tags.1).is_some());
            assert!(matrix(tags.2).is_some());
        }
    }

    /// A tag NVENC has no value for, or that SDR Y'CbCr pictures cannot be in, is refused, so
    /// the software encoder takes the film.
    #[test]
    fn unknown_colour_tags_are_left_to_the_software_encoder() {
        let tags = |primaries, transfer, matrix| ColorTags {
            primaries,
            transfer,
            matrix,
        };
        assert!(vui_color(tags(1, 1, 1)).is_ok());
        for refused in [
            tags(3, 1, 1),
            tags(1, 16, 1),
            tags(1, 18, 1),
            tags(1, 1, 0),
            tags(1, 1, 10),
        ] {
            assert!(matches!(vui_color(refused), Err(HwError::InvalidConfig(_))));
            let config = EncoderConfig {
                width: 640,
                height: 360,
                fps_num: 25,
                fps_den: 1,
                color: refused,
            };
            assert!(matches!(
                NvencEncoder::new(config),
                Err(HwError::InvalidConfig(_))
            ));
        }
    }

    /// On a machine with an NVIDIA chip and its driver this encodes for real; anywhere else
    /// (the CI) the encoder must refuse to open with a reason, not panic.
    #[test]
    fn opens_on_a_real_chip_or_says_why_not() {
        let config = EncoderConfig {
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
        let mut encoder = match NvencEncoder::new(config) {
            Ok(encoder) => encoder,
            Err(HwError::Encoder(why)) => {
                assert!(why.starts_with("NVENC: "), "{why}");
                eprintln!("no NVENC encoder here: {why}");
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
