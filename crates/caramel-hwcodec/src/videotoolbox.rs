//! H.264 encoding on the Mac's video chip through VideoToolbox (`VTCompressionSession`).
//!
//! Each picture is copied into an NV12 `CVPixelBuffer` and handed to the session. The session
//! calls [`output_callback`] on its own thread when a picture is done; the callback copies the
//! length-prefixed NAL units out of the `CMSampleBuffer` into a shared queue that
//! [`VtSession::encode`] and [`VtSession::flush`] drain.
//!
//! VideoToolbox has no time limit of its own: on a chip that stops answering,
//! `VTCompressionSessionCompleteFrames` waits forever (GitHub's macOS virtual machine,
//! `CAR-323`). So the session runs behind a [`Watched`] thread and every call gives up after
//! [`ANSWER_TIMEOUT`]; the transcode then falls back to software (see `caramel-streamer`).
#![expect(
    unsafe_code,
    reason = "FFI calls into VideoToolbox, CoreMedia and CoreVideo; every unsafe block has a SAFETY comment"
)]

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    CMFormatDescription, CMSampleBuffer, CMTime,
    CMVideoFormatDescriptionGetH264ParameterSetAtIndex, kCMSampleAttachmentKey_NotSync,
    kCMTimeInvalid, kCMVideoCodecType_H264,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVImageBufferColorPrimaries_EBU_3213,
    kCVImageBufferColorPrimaries_ITU_R_709_2, kCVImageBufferColorPrimaries_ITU_R_2020,
    kCVImageBufferColorPrimaries_SMPTE_C, kCVImageBufferTransferFunction_ITU_R_709_2,
    kCVImageBufferYCbCrMatrix_ITU_R_601_4, kCVImageBufferYCbCrMatrix_ITU_R_709_2,
    kCVImageBufferYCbCrMatrix_ITU_R_2020, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_video_toolbox::{
    VTCompressionSession, VTEncodeInfoFlags, VTSessionSetProperty,
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
    kVTCompressionPropertyKey_ColorPrimaries, kVTCompressionPropertyKey_ExpectedFrameRate,
    kVTCompressionPropertyKey_MaxKeyFrameInterval, kVTCompressionPropertyKey_ProfileLevel,
    kVTCompressionPropertyKey_RealTime, kVTCompressionPropertyKey_TransferFunction,
    kVTCompressionPropertyKey_YCbCrMatrix, kVTEncodeFrameOptionKey_ForceKeyFrame,
    kVTProfileLevel_H264_High_AutoLevel,
    kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder,
};

use crate::watchdog::{Session, Watched};
use crate::{EncoderConfig, HwError, Packet, Yuv420, avcc_record, check_planes};

/// How long Caramel waits for the chip to answer one call (open, one picture, flush). It
/// encodes a picture in a few milliseconds; past this it is taken for stuck, the call fails
/// and the session's thread is left behind. Same limit as Media Foundation.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);

/// Opens a VideoToolbox session for `config` on its own thread (see [`Watched`]).
pub(crate) fn open(config: EncoderConfig) -> Result<Watched, HwError> {
    Watched::open("caramel-vt-encoder", ANSWER_TIMEOUT, move || {
        VtSession::new(config)
    })
}

/// What looking for a chip does (once per process): opens a session for `config`, encodes one
/// grey picture and waits for it. A chip that opens a session and then never finishes a
/// picture is reported here, in at most [`ANSWER_TIMEOUT`] per call, instead of stalling the
/// first transcode of every film.
pub(crate) fn probe(config: EncoderConfig) -> Result<(), HwError> {
    let mut encoder = open(config)?;
    let (luma, chroma) = (
        config.width as usize * config.height as usize,
        (config.width as usize / 2) * (config.height as usize / 2),
    );
    let (y, c) = (vec![128_u8; luma], vec![128_u8; chroma]);
    let picture = Yuv420 {
        y: &y,
        u: &c,
        v: &c,
    };
    let mut packets = encoder.encode(picture, 0)?;
    packets.extend(encoder.flush()?);
    if packets.is_empty() || encoder.avcc().is_none() {
        return Err(HwError::Encoder(
            "VideoToolbox: the test picture gave no picture or no SPS and PPS".into(),
        ));
    }
    Ok(())
}

/// Average bits per pixel per frame of the output (about 2.2 Mb/s for 720p24, 5 Mb/s for
/// 1080p24): close to what the software encoder's CRF 23 gives on film.
const BITS_PER_PIXEL: f64 = 0.1;

/// `kVTCouldNotFindVideoEncoderErr`: no hardware H.264 encoder on this machine.
const NO_ENCODER: i32 = -12908;

/// What the output callback shares with the encoder.
#[derive(Default)]
struct Shared {
    packets: Vec<Packet>,
    error: Option<String>,
    avcc: Option<Vec<u8>>,
}

/// One `VTCompressionSession`, used from the thread of its [`Watched`] only.
struct VtSession {
    session: CFRetained<VTCompressionSession>,
    /// Owned by this struct; the session holds a raw pointer to it (its `refcon`) until
    /// [`Drop`] has invalidated the session.
    shared: Arc<Mutex<Shared>>,
    shared_ptr: *const Mutex<Shared>,
    config: EncoderConfig,
    first: bool,
}

impl VtSession {
    fn new(config: EncoderConfig) -> Result<Self, HwError> {
        let shared = Arc::new(Mutex::new(Shared::default()));
        // One strong count is lent to the session as its refcon; it is taken back in `Drop`.
        let shared_ptr = Arc::into_raw(Arc::clone(&shared));

        let spec_keys: [&CFString; 1] =
            // SAFETY: the static is a CFString constant exported by VideoToolbox.
            [unsafe { kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder }];
        let spec_values: [&CFBoolean; 1] = [CFBoolean::new(true)];
        let spec = CFDictionary::from_slices(&spec_keys, &spec_values);

        let width =
            i32::try_from(config.width).map_err(|_| HwError::InvalidConfig("width".into()))?;
        let height =
            i32::try_from(config.height).map_err(|_| HwError::InvalidConfig("height".into()))?;

        let mut raw: *mut VTCompressionSession = ptr::null_mut();
        // SAFETY: every pointer is valid for the call; `output_callback` matches
        // `VTCompressionOutputCallback`; `shared_ptr` stays valid until the session is
        // invalidated in `Drop` (or below, on failure).
        let status = unsafe {
            VTCompressionSession::create(
                None,
                width,
                height,
                kCMVideoCodecType_H264,
                Some(spec.as_opaque()),
                None,
                None,
                Some(output_callback),
                shared_ptr.cast_mut().cast(),
                NonNull::from(&mut raw),
            )
        };
        let created = NonNull::new(raw);
        if status != 0 || created.is_none() {
            if let Some(raw) = created {
                // SAFETY: a session returned despite the error is still ours ("Create" rule):
                // closed before the refcon's count is taken back.
                let session = unsafe { CFRetained::from_raw(raw) };
                // SAFETY: the session is alive; nothing was encoded on it.
                unsafe { session.invalidate() };
            }
            // SAFETY: no session uses `shared_ptr` any more, so this count is ours again.
            drop(unsafe { Arc::from_raw(shared_ptr) });
            return Err(if status == NO_ENCODER || status == 0 {
                HwError::Unsupported
            } else {
                HwError::Encoder(format!("VTCompressionSessionCreate returned {status}"))
            });
        }
        let Some(raw) = created else {
            return Err(HwError::Unsupported);
        };
        // SAFETY: `create` returned a +1 reference ("Create" rule).
        let session = unsafe { CFRetained::from_raw(raw) };

        let encoder = Self {
            session,
            shared,
            shared_ptr,
            config,
            first: true,
        };
        encoder.configure()?;
        Ok(encoder)
    }

    fn set<V: AsRef<CFType> + ?Sized>(&self, key: &CFString, value: &V) -> Result<(), HwError> {
        // SAFETY: the session is alive; key and value are valid CF objects.
        let status = unsafe { VTSessionSetProperty(&self.session, key, Some(value.as_ref())) };
        if status == 0 {
            Ok(())
        } else {
            Err(HwError::Encoder(format!("setting {key} failed ({status})")))
        }
    }

    fn configure(&self) -> Result<(), HwError> {
        let c = &self.config;
        let fps = f64::from(c.fps_num) / f64::from(c.fps_den);
        let bitrate = (f64::from(c.width) * f64::from(c.height) * fps * BITS_PER_PIXEL)
            .clamp(200_000.0, 40_000_000.0) as i32;
        let true_ = CFBoolean::new(true);
        let false_ = CFBoolean::new(false);
        // SAFETY (every static below): CFString constants exported by VideoToolbox / CoreVideo.
        unsafe {
            self.set(kVTCompressionPropertyKey_RealTime, true_)?;
            // No B-frames: pictures come out in display order, one IDR per segment.
            self.set(kVTCompressionPropertyKey_AllowFrameReordering, false_)?;
            self.set(
                kVTCompressionPropertyKey_ProfileLevel,
                kVTProfileLevel_H264_High_AutoLevel,
            )?;
            // The segment's own length bounds the GOP: only its first picture is an IDR.
            self.set(
                kVTCompressionPropertyKey_MaxKeyFrameInterval,
                &*CFNumber::new_i32(100_000),
            )?;
            self.set(
                kVTCompressionPropertyKey_AverageBitRate,
                &*CFNumber::new_i32(bitrate),
            )?;
            // Not every encoder knows these two: a refusal is not an error.
            let _ = self.set(
                kVTCompressionPropertyKey_ExpectedFrameRate,
                &*CFNumber::new_f64(fps),
            );
            if let Some(primaries) = primaries(c.color.primaries) {
                let _ = self.set(kVTCompressionPropertyKey_ColorPrimaries, primaries);
            }
            if let Some(transfer) = transfer(c.color.transfer) {
                let _ = self.set(kVTCompressionPropertyKey_TransferFunction, transfer);
            }
            if let Some(matrix) = matrix(c.color.matrix) {
                let _ = self.set(kVTCompressionPropertyKey_YCbCrMatrix, matrix);
            }
        }
        Ok(())
    }

    fn timescale(&self) -> Result<i32, HwError> {
        i32::try_from(self.config.fps_num).map_err(|_| HwError::InvalidConfig("frame rate".into()))
    }

    fn drain(&self) -> Result<Vec<Packet>, HwError> {
        let mut shared = lock(&self.shared);
        if let Some(error) = shared.error.take() {
            return Err(HwError::Encoder(error));
        }
        Ok(std::mem::take(&mut shared.packets))
    }

    /// Copies `picture` into a new NV12 (`420v`) pixel buffer.
    fn pixel_buffer(&self, picture: Yuv420<'_>) -> Result<CFRetained<CVPixelBuffer>, HwError> {
        let (w, h) = (self.config.width as usize, self.config.height as usize);
        let mut raw: *mut CVPixelBuffer = ptr::null_mut();
        // SAFETY: `raw` is a valid out pointer; no attributes.
        let status = unsafe {
            CVPixelBufferCreate(
                None,
                w,
                h,
                kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                None,
                NonNull::from(&mut raw),
            )
        };
        let raw = NonNull::new(raw)
            .filter(|_| status == 0)
            .ok_or_else(|| HwError::Encoder(format!("CVPixelBufferCreate returned {status}")))?;
        // SAFETY: "Create" rule: we own this reference.
        let buffer = unsafe { CFRetained::from_raw(raw) };

        // SAFETY: the buffer is alive; it is unlocked below on every path.
        let status = unsafe { CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) };
        if status != 0 {
            return Err(HwError::Encoder(format!(
                "pixel buffer lock returned {status}"
            )));
        }
        let y_base = CVPixelBufferGetBaseAddressOfPlane(&buffer, 0).cast::<u8>();
        let y_stride = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 0);
        let uv_base = CVPixelBufferGetBaseAddressOfPlane(&buffer, 1).cast::<u8>();
        let uv_stride = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 1);
        let ok = !y_base.is_null() && !uv_base.is_null() && y_stride >= w && uv_stride >= w;
        if ok {
            for row in 0..h {
                // SAFETY: the buffer is locked and planar NV12 of `w`×`h`: plane 0 has `h`
                // rows of `y_stride >= w` bytes; `check_planes` made sure the source rows exist.
                let dst = unsafe { std::slice::from_raw_parts_mut(y_base.add(row * y_stride), w) };
                dst.copy_from_slice(&picture.y[row * w..(row + 1) * w]);
            }
            let cw = w / 2;
            for row in 0..h / 2 {
                // SAFETY: plane 1 has `h / 2` rows of `uv_stride >= w` bytes (interleaved CbCr).
                let dst =
                    unsafe { std::slice::from_raw_parts_mut(uv_base.add(row * uv_stride), w) };
                let (u, v) = (
                    &picture.u[row * cw..(row + 1) * cw],
                    &picture.v[row * cw..(row + 1) * cw],
                );
                for (pair, (cb, cr)) in dst.as_chunks_mut::<2>().0.iter_mut().zip(u.iter().zip(v)) {
                    pair[0] = *cb;
                    pair[1] = *cr;
                }
            }
        }
        // SAFETY: locked above with the same flags.
        unsafe { CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) };
        if ok {
            Ok(buffer)
        } else {
            Err(HwError::Encoder(
                "pixel buffer has an unexpected layout".into(),
            ))
        }
    }
}

impl Session for VtSession {
    fn encode(&mut self, picture: Yuv420<'_>, index: i64) -> Result<Vec<Packet>, HwError> {
        check_planes(&picture, self.config.width, self.config.height)?;
        let buffer = self.pixel_buffer(picture)?;
        let timescale = self.timescale()?;
        // SAFETY: plain constructors of a value type.
        let pts = unsafe {
            CMTime::new(
                index.saturating_mul(i64::from(self.config.fps_den)),
                timescale,
            )
        };
        // SAFETY: plain constructor of a value type.
        let duration = unsafe { CMTime::new(i64::from(self.config.fps_den), timescale) };

        let force_key;
        let options = if self.first {
            // SAFETY: CFString constant exported by VideoToolbox.
            let keys: [&CFString; 1] = [unsafe { kVTEncodeFrameOptionKey_ForceKeyFrame }];
            let values: [&CFBoolean; 1] = [CFBoolean::new(true)];
            force_key = CFDictionary::from_slices(&keys, &values);
            Some(force_key.as_opaque())
        } else {
            None
        };
        self.first = false;

        let mut flags = VTEncodeInfoFlags(0);
        // SAFETY: the session and pixel buffer are alive for the call; the frame refcon is
        // the picture index smuggled in a pointer, never dereferenced.
        let status = unsafe {
            self.session.encode_frame(
                &buffer,
                pts,
                duration,
                options,
                index as usize as *mut c_void,
                &mut flags,
            )
        };
        if status != 0 {
            return Err(HwError::Encoder(format!("encode_frame returned {status}")));
        }
        self.drain()
    }

    fn flush(&mut self) -> Result<Vec<Packet>, HwError> {
        // SAFETY: the session is alive; `kCMTimeInvalid` means "every pending frame".
        let status = unsafe { self.session.complete_frames(kCMTimeInvalid) };
        if status != 0 {
            return Err(HwError::Encoder(format!(
                "complete_frames returned {status}"
            )));
        }
        self.drain()
    }

    fn avcc(&self) -> Option<Vec<u8>> {
        lock(&self.shared).avcc.clone()
    }
}

impl Drop for VtSession {
    fn drop(&mut self) {
        // SAFETY: `complete_frames` returns once every pending picture has gone through the
        // callback, and after `invalidate` the session calls no more callbacks, so the
        // refcon's strong count can be taken back.
        unsafe {
            let _ = self.session.complete_frames(kCMTimeInvalid);
            self.session.invalidate();
            drop(Arc::from_raw(self.shared_ptr));
        }
    }
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    // A panic in the callback cannot happen (it only copies bytes); a poisoned lock still
    // holds consistent data.
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Called by VideoToolbox, on its own thread, for every finished picture. A panic (an
/// allocation failure while copying) never unwinds into VideoToolbox: it becomes the error
/// of the next `encode` or `flush`.
unsafe extern "C-unwind" fn output_callback(
    refcon: *mut c_void,
    frame_refcon: *mut c_void,
    status: i32,
    flags: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    // SAFETY: `refcon` is the `shared_ptr` given at creation, alive until the session is
    // invalidated (which waits for running callbacks).
    let shared = unsafe { &*refcon.cast_const().cast::<Mutex<Shared>>() };
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: the caller's arguments, passed on unchanged.
        unsafe { store_output(shared, frame_refcon, status, flags, sample) }
    }));
    if caught.is_err() {
        lock(shared).error = Some("copying an encoded picture panicked".into());
    }
}

/// Copies one finished picture into `shared` (the body of [`output_callback`]).
///
/// # Safety
///
/// `sample` is null or a valid `CMSampleBuffer` for the duration of the call.
unsafe fn store_output(
    shared: &Mutex<Shared>,
    frame_refcon: *mut c_void,
    status: i32,
    flags: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    let mut shared = lock(shared);
    if status != 0 {
        shared.error = Some(format!("frame encode returned {status}"));
        return;
    }
    if flags.contains(VTEncodeInfoFlags::FrameDropped) {
        return;
    }
    // SAFETY: a non-null sample buffer is valid for the duration of the callback.
    let Some(sample) = (unsafe { sample.as_ref() }) else {
        return;
    };
    let index = frame_refcon as usize as i64;
    // SAFETY: `sample` is a valid CMSampleBuffer.
    match unsafe { copy_sample(sample) } {
        Ok(CopiedSample {
            data,
            keyframe,
            avcc,
        }) => {
            if shared.avcc.is_none() {
                shared.avcc = avcc;
            }
            shared.packets.push(Packet {
                index,
                keyframe,
                data,
            });
        }
        Err(why) => shared.error = Some(why),
    }
}

/// One finished picture copied out of its `CMSampleBuffer`.
struct CopiedSample {
    /// NAL units with 4-byte lengths, as VideoToolbox writes them.
    data: Vec<u8>,
    /// A sync (IDR) sample.
    keyframe: bool,
    /// The `avcC` record of the sample's format.
    avcc: Option<Vec<u8>>,
}

/// Copies the encoded picture, its sync flag and its format out of `sample`.
///
/// # Safety
///
/// `sample` must be a valid, ready `CMSampleBuffer`.
unsafe fn copy_sample(sample: &CMSampleBuffer) -> Result<CopiedSample, String> {
    // SAFETY: valid sample buffer (caller).
    let block = unsafe { sample.data_buffer() }.ok_or("sample has no data")?;
    // SAFETY: valid block buffer.
    let len = unsafe { block.data_length() };
    let mut data = vec![0u8; len];
    if len > 0 {
        // SAFETY: `data` has room for `len` bytes.
        let status = unsafe {
            block.copy_data_bytes(
                0,
                len,
                NonNull::new(data.as_mut_ptr().cast()).ok_or("null")?,
            )
        };
        if status != 0 {
            return Err(format!("copying the encoded picture failed ({status})"));
        }
    }

    // A sample is a sync sample unless its attachments say `NotSync = true`.
    let mut keyframe = true;
    // SAFETY: valid sample buffer; the array holds one CFDictionary per sample.
    if let Some(attachments) = unsafe { sample.sample_attachments_array(false) }
        && attachments.count() > 0
    {
        // SAFETY: index 0 exists; the element is a CFDictionary owned by the array.
        let dict = unsafe { attachments.value_at_index(0) }.cast::<CFDictionary>();
        // SAFETY: `dict` is a valid CFDictionary while `attachments` lives.
        if let Some(dict) = unsafe { dict.as_ref() } {
            // SAFETY: CFString constant exported by CoreMedia; `value` returns a borrowed
            // CFBoolean or null.
            let not_sync = unsafe {
                dict.value((kCMSampleAttachmentKey_NotSync as *const CFString).cast::<c_void>())
            };
            // SAFETY: the value of `NotSync` is a CFBoolean.
            if let Some(value) = unsafe { not_sync.cast::<CFBoolean>().as_ref() } {
                keyframe = !value.value();
            }
        }
    }

    // SAFETY: valid sample buffer.
    let avcc = unsafe { sample.format_description() }.and_then(|desc| {
        // SAFETY: `desc` is a retained H.264 video format description.
        unsafe { parameter_sets(&desc) }
    });
    Ok(CopiedSample {
        data,
        keyframe,
        avcc,
    })
}

/// The `avcC` record built from the SPS and PPS of an H.264 format description.
///
/// # Safety
///
/// `desc` must be a valid H.264 video format description.
unsafe fn parameter_sets(desc: &CMFormatDescription) -> Option<Vec<u8>> {
    let get = |index: usize| -> Option<Vec<u8>> {
        let mut ptr: *const u8 = ptr::null();
        let mut size = 0usize;
        // SAFETY: out pointers are valid; the returned bytes live as long as `desc`.
        let status = unsafe {
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                desc,
                index,
                &mut ptr,
                &mut size,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if status != 0 || ptr.is_null() {
            return None;
        }
        // SAFETY: CoreMedia returned `size` readable bytes at `ptr`.
        Some(unsafe { std::slice::from_raw_parts(ptr, size) }.to_vec())
    };
    avcc_record(&get(0)?, &get(1)?)
}

/// VideoToolbox's name for an H.273 colour primaries code.
fn primaries(code: u8) -> Option<&'static CFType> {
    // SAFETY (all arms): CFString constants exported by CoreVideo.
    let value: &'static CFString = unsafe {
        match code {
            1 => kCVImageBufferColorPrimaries_ITU_R_709_2,
            5 => kCVImageBufferColorPrimaries_EBU_3213,
            6 | 7 => kCVImageBufferColorPrimaries_SMPTE_C,
            9 => kCVImageBufferColorPrimaries_ITU_R_2020,
            _ => return None,
        }
    };
    Some(value.as_ref())
}

/// VideoToolbox's name for an H.273 transfer characteristics code (SDR output only).
fn transfer(code: u8) -> Option<&'static CFType> {
    // SAFETY: CFString constant exported by CoreVideo.
    let value: &'static CFString = unsafe {
        match code {
            // BT.709, BT.601 and BT.2020 10/12-bit share the BT.709 curve.
            1 | 6 | 14 | 15 => kCVImageBufferTransferFunction_ITU_R_709_2,
            _ => return None,
        }
    };
    Some(value.as_ref())
}

/// VideoToolbox's name for an H.273 matrix coefficients code.
fn matrix(code: u8) -> Option<&'static CFType> {
    // SAFETY: CFString constants exported by CoreVideo.
    let value: &'static CFString = unsafe {
        match code {
            1 => kCVImageBufferYCbCrMatrix_ITU_R_709_2,
            5 | 6 => kCVImageBufferYCbCrMatrix_ITU_R_601_4,
            9 => kCVImageBufferYCbCrMatrix_ITU_R_2020,
            _ => return None,
        }
    };
    Some(value.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColorTags;

    fn config() -> EncoderConfig {
        EncoderConfig {
            width: 320,
            height: 240,
            fps_num: 25,
            fps_den: 1,
            color: ColorTags {
                primaries: 1,
                transfer: 1,
                matrix: 1,
            },
        }
    }

    /// A moving gradient, so that P pictures are not empty.
    fn picture(i: usize, w: usize, h: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let y = (0..w * h)
            .map(|p| ((p % w + p / w + i * 4) % 220 + 16) as u8)
            .collect();
        let c = (w / 2) * (h / 2);
        (y, vec![128; c], vec![(100 + i % 50) as u8; c])
    }

    /// What the tests do where the chip cannot be used: say why and skip. GitHub's macOS
    /// virtual machine has no encoder (`Unsupported`) or one that never answers (`NoAnswer`,
    /// after [`ANSWER_TIMEOUT`]: the test can no longer hang, `CAR-323`).
    fn skipped(error: &HwError) -> bool {
        let skip = matches!(error, HwError::Unsupported | HwError::NoAnswer(_));
        if skip {
            eprintln!("no working hardware H.264 encoder here ({error}): skipped");
        }
        skip
    }

    /// Runs on any Mac with a video chip (every Apple silicon Mac).
    #[test]
    fn encodes_an_idr_then_p_pictures_with_an_avcc() {
        let run = || -> Result<(Vec<Packet>, Option<Vec<u8>>), HwError> {
            let mut encoder = open(config())?;
            let mut packets = Vec::new();
            for i in 0..30 {
                let (y, u, v) = picture(i, 320, 240);
                let picture = Yuv420 {
                    y: &y,
                    u: &u,
                    v: &v,
                };
                packets.extend(encoder.encode(picture, i as i64)?);
            }
            packets.extend(encoder.flush()?);
            Ok((packets, encoder.avcc()))
        };
        let (packets, avcc) = match run() {
            Ok(out) => out,
            Err(e) if skipped(&e) => return,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(packets.len(), 30);
        let indexes: Vec<i64> = packets.iter().map(|p| p.index).collect();
        assert_eq!(indexes, (0..30).collect::<Vec<i64>>(), "no reordering");
        assert!(packets[0].keyframe, "first picture is an IDR");
        assert!(
            packets[1..].iter().all(|p| !p.keyframe),
            "then P pictures only"
        );
        // 4-byte length prefixes; the first NAL of the IDR packet set is a slice/SEI, never Annex B.
        let first = &packets[0].data;
        let len = u32::from_be_bytes([first[0], first[1], first[2], first[3]]) as usize;
        assert!(len + 4 <= first.len());
        let avcc = avcc.expect("avcC known after the first picture");
        assert_eq!(avcc[0], 1);
        assert_eq!(avcc[1], 100, "High profile");
    }

    #[test]
    fn two_encoders_with_one_configuration_write_the_same_avcc() {
        let run = || -> Result<Option<Vec<u8>>, HwError> {
            let mut encoder = open(config())?;
            let (y, u, v) = picture(0, 320, 240);
            let picture = Yuv420 {
                y: &y,
                u: &u,
                v: &v,
            };
            encoder.encode(picture, 0)?;
            encoder.flush()?;
            Ok(encoder.avcc())
        };
        let (a, b) = match (run(), run()) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) if skipped(&e) => return,
            (Err(e), _) | (_, Err(e)) => panic!("{e}"),
        };
        assert!(a.is_some(), "avcC known after the first picture");
        assert_eq!(a, b);
    }

    #[test]
    fn detection_encodes_a_test_picture() {
        match probe(config()) {
            Ok(()) => {}
            Err(e) if skipped(&e) => {}
            Err(e) => panic!("{e}"),
        }
    }
}
