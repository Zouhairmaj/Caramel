//! H.264 encoding on NVIDIA, Intel and AMD video chips on Windows, through the hardware
//! encoder each driver registers with Media Foundation (`CAR-318`).
//!
//! The encoder is an asynchronous Media Foundation transform (MFT): Caramel feeds it NV12
//! pictures in system memory when it asks for one (`METransformNeedInput`) and takes the
//! Annex B access units it announces (`METransformHaveOutput`), which [`crate::annexb`] turns
//! into MP4 samples. The event handling follows `moq-video`'s Media Foundation backend
//! (MIT / Apache-2.0), which its authors ran on NVIDIA cards.
//!
//! Three things are Caramel's own:
//!
//! - **Media Foundation is loaded at run time.** `mfplat.dll` is missing on the "N" editions
//!   of Windows without the Media Feature Pack and on Server Core: a program that imports it
//!   does not start there. Caramel looks for it in the system folder when the first encoder
//!   opens and reports its absence like a missing chip.
//! - **Each encoder lives on its own thread.** COM objects stay on the thread that made them,
//!   so the encoder can move between Caramel's worker threads, and a driver that stops
//!   answering costs one segment ([`ANSWER_TIMEOUT`]) instead of hanging the transcode.
//! - **The colour tags are written by Caramel.** Media Foundation takes them as a request, so
//!   [`crate::sps::with_color`] sets them in the SPS that goes in the `avcC` record.
#![expect(
    unsafe_code,
    reason = "Media Foundation is a COM API: every call into it is unsafe, and mfplat.dll is loaded by hand; every unsafe block has a SAFETY comment"
)]

use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncCommonMaxBitRate, CODECAPI_AVEncCommonMeanBitRate,
    CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVDefaultBPictureCount,
    CODECAPI_AVEncMPVGOPSize, CODECAPI_AVEncVideoMinQP, CODECAPI_AVLowLatencyMode, ICodecAPI,
    IMFActivate, IMFMediaBuffer, IMFMediaEvent, IMFMediaEventGenerator, IMFMediaType, IMFSample,
    IMFShutdown, IMFTransform, METransformDrainComplete, METransformHaveOutput,
    METransformNeedInput, MF_E_NO_EVENTS_AVAILABLE, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_EVENT_FLAG_NO_WAIT, MF_EVENT_FLAG_NONE, MF_MT_AVG_BITRATE,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
    MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_MT_TRANSFER_FUNCTION,
    MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX, MF_TRANSFORM_ASYNC_UNLOCK,
    MF_VERSION, MFMediaType_Video, MFNominalRange_16_235, MFSTARTUP_FULL,
    MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_MESSAGE_COMMAND_DRAIN, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive, MFVideoPrimaries_BT470_2_SysBG,
    MFVideoPrimaries_BT470_2_SysM, MFVideoPrimaries_BT709, MFVideoPrimaries_BT2020,
    MFVideoPrimaries_SMPTE170M, MFVideoPrimaries_SMPTE240M, MFVideoTransFunc_22,
    MFVideoTransFunc_28, MFVideoTransFunc_240M, MFVideoTransFunc_709, MFVideoTransFunc_2020,
    MFVideoTransFunc_sRGB, MFVideoTransferMatrix_BT601, MFVideoTransferMatrix_BT709,
    MFVideoTransferMatrix_BT2020_10, MFVideoTransferMatrix_SMPTE240M,
    eAVEncCommonRateControlMode_CBR, eAVEncCommonRateControlMode_PeakConstrainedVBR,
    eAVEncH264VProfile_High,
};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_UI4};
use windows::core::{GUID, HRESULT, Interface};

use crate::{
    ColorTags, EncoderConfig, HwError, Packet, Yuv420, annexb, avcc_record, average_bitrate,
    check_planes, sps,
};

/// Pictures between two IDRs. A segment opens its own encoder, whose first picture is an IDR,
/// and is far shorter than this: only that first picture is one.
const GOP: u32 = 100_000;

/// The finest quantizer the rate control may use, where the encoder takes one: the value the
/// VA-API backend uses on the same Intel and AMD chips (`kodecs-vaapi`'s `DEFAULT_MIN_QP`).
/// A calm scene then costs less than the average bitrate instead of filling it.
const MIN_QP: u32 = 24;

/// The peak bitrate, as a multiple of the average: a busy scene may cost this much.
const PEAK_FACTOR: u32 = 2;

/// Media Foundation's clock: 100 ns units.
const TICKS_PER_SECOND: i64 = 10_000_000;

/// How long Caramel waits for the encoder thread to answer one call. A chip encodes a
/// picture in a few milliseconds; past this the driver is taken for stuck, the call fails
/// and the thread is left behind.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);

fn failed(what: &str, error: impl std::fmt::Display) -> HwError {
    HwError::Encoder(format!("Media Foundation: {what}: {error}"))
}

/// The handful of functions Caramel calls in `mfplat.dll`, found at run time. Everything else
/// in Media Foundation is reached through COM interfaces, which import nothing.
struct MfPlat {
    startup: unsafe extern "system" fn(version: u32, flags: u32) -> HRESULT,
    shutdown: unsafe extern "system" fn() -> HRESULT,
    enumerate: unsafe extern "system" fn(
        category: GUID,
        flags: u32,
        input: *const MFT_REGISTER_TYPE_INFO,
        output: *const MFT_REGISTER_TYPE_INFO,
        activates: *mut *mut Option<IMFActivate>,
        count: *mut u32,
    ) -> HRESULT,
    create_media_type: unsafe extern "system" fn(out: *mut Option<IMFMediaType>) -> HRESULT,
    create_sample: unsafe extern "system" fn(out: *mut Option<IMFSample>) -> HRESULT,
    create_memory_buffer:
        unsafe extern "system" fn(len: u32, out: *mut Option<IMFMediaBuffer>) -> HRESULT,
    /// Keeps `mfplat.dll` loaded for as long as the function pointers above exist.
    _library: libloading::os::windows::Library,
}

impl MfPlat {
    /// `mfplat.dll`, loaded once and kept for the life of the process.
    fn get() -> Result<&'static Self, HwError> {
        static MFPLAT: OnceLock<Result<MfPlat, String>> = OnceLock::new();
        MFPLAT
            .get_or_init(Self::load)
            .as_ref()
            .map_err(|why| HwError::Encoder(why.clone()))
    }

    fn load() -> Result<Self, String> {
        use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
        let missing = |what: &str, e: libloading::Error| {
            format!("Media Foundation is not installed on this Windows ({what}: {e})")
        };
        // SAFETY: mfplat.dll is a Windows system library, looked for in the system folder
        // only (never next to caramel.exe or in the current folder); loading it runs no code
        // of Caramel's.
        let library =
            unsafe { Library::load_with_flags("mfplat.dll", LOAD_LIBRARY_SEARCH_SYSTEM32) }
                .map_err(|e| missing("mfplat.dll", e))?;
        macro_rules! function {
            ($name:literal) => {
                // SAFETY: the type each pointer is stored as (the field of `MfPlat`) is the
                // function's documented signature, with the `windows` crate's own types for
                // the interfaces and structures.
                *unsafe { library.get(concat!($name, "\0").as_bytes()) }
                    .map_err(|e| missing($name, e))?
            };
        }
        Ok(Self {
            startup: function!("MFStartup"),
            shutdown: function!("MFShutdown"),
            enumerate: function!("MFTEnumEx"),
            create_media_type: function!("MFCreateMediaType"),
            create_sample: function!("MFCreateSample"),
            create_memory_buffer: function!("MFCreateMemoryBuffer"),
            _library: library,
        })
    }

    fn media_type(&self) -> Result<IMFMediaType, HwError> {
        let mut out = None;
        // SAFETY: `out` is a valid place for the interface pointer the function returns.
        unsafe { (self.create_media_type)(&raw mut out) }
            .ok()
            .map_err(|e| failed("MFCreateMediaType", e))?;
        out.ok_or_else(|| failed("MFCreateMediaType", "no media type"))
    }

    fn sample(&self) -> Result<IMFSample, HwError> {
        let mut out = None;
        // SAFETY: as in `media_type`.
        unsafe { (self.create_sample)(&raw mut out) }
            .ok()
            .map_err(|e| failed("MFCreateSample", e))?;
        out.ok_or_else(|| failed("MFCreateSample", "no sample"))
    }

    fn memory_buffer(&self, len: u32) -> Result<IMFMediaBuffer, HwError> {
        let mut out = None;
        // SAFETY: as in `media_type`.
        unsafe { (self.create_memory_buffer)(len, &raw mut out) }
            .ok()
            .map_err(|e| failed("MFCreateMemoryBuffer", e))?;
        out.ok_or_else(|| failed("MFCreateMemoryBuffer", "no buffer"))
    }
}

/// COM (multithreaded apartment) and Media Foundation on the calling thread, both released on
/// drop. Declared last in [`Session`] so that every COM object goes first.
struct ComGuard {
    mf: &'static MfPlat,
    started: bool,
}

impl ComGuard {
    fn new(mf: &'static MfPlat) -> Result<Self, HwError> {
        // SAFETY: called on the encoder's own thread, which no one else initialised; balanced
        // by the CoUninitialize in `drop`, which runs only if this succeeded.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|e| failed("CoInitializeEx", e))?;
        let mut guard = Self { mf, started: false };
        // SAFETY: plain call; balanced by the MFShutdown in `drop`.
        unsafe { (mf.startup)(MF_VERSION, MFSTARTUP_FULL) }
            .ok()
            .map_err(|e| failed("MFStartup", e))?;
        guard.started = true;
        Ok(guard)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: undoes, in reverse order, what `new` did on this same thread.
        unsafe {
            if self.started {
                let _ = (self.mf.shutdown)();
            }
            CoUninitialize();
        }
    }
}

/// An `IMFMediaBuffer` locked for access, unlocked on drop.
struct Locked<'a> {
    buffer: &'a IMFMediaBuffer,
    data: *mut u8,
    max: usize,
    current: usize,
}

impl<'a> Locked<'a> {
    fn new(buffer: &'a IMFMediaBuffer) -> Result<Self, HwError> {
        let mut data = std::ptr::null_mut();
        let (mut max, mut current) = (0_u32, 0_u32);
        // SAFETY: the three out pointers are valid for the call; the lock is released in
        // `drop`.
        unsafe { buffer.Lock(&raw mut data, Some(&raw mut max), Some(&raw mut current)) }
            .map_err(|e| failed("lock buffer", e))?;
        let locked = Self {
            buffer,
            data,
            max: max as usize,
            current: current as usize,
        };
        if locked.data.is_null() && locked.max != 0 {
            return Err(failed("lock buffer", "null address"));
        }
        Ok(locked)
    }

    /// The bytes the buffer holds.
    fn data(&self) -> &[u8] {
        if self.data.is_null() {
            return &[];
        }
        // SAFETY: the lock maps `max` bytes at `data` until it is released, which the
        // borrow of `self` outlives; `current` is clamped to `max`.
        unsafe { std::slice::from_raw_parts(self.data, self.current.min(self.max)) }
    }

    /// The first `len` bytes, to write.
    fn data_mut(&mut self, len: usize) -> Result<&mut [u8], HwError> {
        if len > self.max || self.data.is_null() {
            return Err(failed(
                "lock buffer",
                format!("{} bytes where {len} are needed", self.max),
            ));
        }
        // SAFETY: as in `data`, `len` is within the mapped bytes, and `&mut self` excludes
        // any other view of them.
        Ok(unsafe { std::slice::from_raw_parts_mut(self.data, len) })
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        // SAFETY: releases the lock `new` took on this buffer.
        let _ = unsafe { self.buffer.Unlock() };
    }
}

/// Two 32-bit values in one 64-bit attribute: how Media Foundation stores a size
/// (width, height) and a ratio (numerator, denominator).
fn pack(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

fn variant_u32(value: u32) -> VARIANT {
    let mut variant = VARIANT::default();
    // SAFETY: writes the union member that matches the type tag set with it.
    unsafe {
        let inner = &mut variant.Anonymous.Anonymous;
        inner.vt = VT_UI4;
        inner.Anonymous.ulVal = value;
    }
    variant
}

fn variant_true() -> VARIANT {
    let mut variant = VARIANT::default();
    // SAFETY: as in `variant_u32`.
    unsafe {
        let inner = &mut variant.Anonymous.Anonymous;
        inner.vt = VT_BOOL;
        inner.Anonymous.boolVal = windows::Win32::Foundation::VARIANT_TRUE;
    }
    variant
}

/// What Media Foundation is told about the colour of the pictures (its own code points, not
/// H.273's). The driver may or may not write it in the stream: the SPS that reaches the
/// player is tagged by [`sps::with_color`] either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MfColor {
    primaries: u32,
    transfer: u32,
    matrix: u32,
}

/// The Media Foundation code points for H.273 `tags`. Tags Media Foundation has no word for
/// are refused, so the caller's software encoder takes that film.
fn mf_color(tags: ColorTags) -> Result<MfColor, HwError> {
    let primaries = match tags.primaries {
        1 => MFVideoPrimaries_BT709,
        4 => MFVideoPrimaries_BT470_2_SysM,
        5 => MFVideoPrimaries_BT470_2_SysBG,
        6 => MFVideoPrimaries_SMPTE170M,
        7 => MFVideoPrimaries_SMPTE240M,
        9 => MFVideoPrimaries_BT2020,
        _ => return Err(untaggable(tags)),
    };
    let transfer = match tags.transfer {
        // Code points 1, 6, 14 and 15 are the same curve.
        1 | 6 => MFVideoTransFunc_709,
        14 | 15 => MFVideoTransFunc_2020,
        4 => MFVideoTransFunc_22,
        5 => MFVideoTransFunc_28,
        7 => MFVideoTransFunc_240M,
        13 => MFVideoTransFunc_sRGB,
        _ => return Err(untaggable(tags)),
    };
    let matrix = match tags.matrix {
        1 => MFVideoTransferMatrix_BT709,
        5 | 6 => MFVideoTransferMatrix_BT601,
        7 => MFVideoTransferMatrix_SMPTE240M,
        9 => MFVideoTransferMatrix_BT2020_10,
        _ => return Err(untaggable(tags)),
    };
    // The enums are small positive numbers.
    Ok(MfColor {
        primaries: primaries.0.unsigned_abs(),
        transfer: transfer.0.unsigned_abs(),
        matrix: matrix.0.unsigned_abs(),
    })
}

fn untaggable(tags: ColorTags) -> HwError {
    HwError::InvalidConfig(format!(
        "Media Foundation cannot describe colour primaries {}, transfer {}, matrix {}",
        tags.primaries, tags.transfer, tags.matrix
    ))
}

/// Who allocates the output samples.
#[derive(Clone, Copy)]
enum Output {
    /// The encoder (what hardware encoders do).
    Provided,
    /// Caramel, this many bytes each.
    Allocated(u32),
}

/// Where the encoder stands.
enum Phase {
    /// Configured; the stream starts with the first picture.
    Ready,
    Streaming {
        output: Output,
        /// Pictures the encoder asked for (one `METransformNeedInput` each) and has not been
        /// given yet. An encoder can ask for several at once and then asks for no more until
        /// they came.
        requested: u32,
    },
    /// Flushed or failed: takes no more pictures.
    Ended,
}

/// What one call hands back: the finished pictures, and the `avcC` once known.
struct Finished {
    packets: Vec<Packet>,
    avcc: Option<Vec<u8>>,
}

/// The encoder itself. Lives on its own thread from `open` to drop.
struct Session {
    mf: &'static MfPlat,
    transform: IMFTransform,
    events: IMFMediaEventGenerator,
    config: EncoderConfig,
    color: MfColor,
    bitrate: u32,
    phase: Phase,
    /// Pictures given to the encoder so far.
    fed: i64,
    /// Pictures inside the encoder, oldest first: the sample time each went in with and the
    /// caller's index for it.
    pending: VecDeque<(i64, i64)>,
    ready: Vec<Packet>,
    avcc: Option<Vec<u8>>,
    // Last: COM objects above are released before COM itself.
    _com: ComGuard,
}

impl Session {
    /// Opens the first hardware H.264 encoder that takes `config`.
    fn open(config: EncoderConfig, color: MfColor) -> Result<Self, HwError> {
        let mf = MfPlat::get()?;
        let com = ComGuard::new(mf)?;
        let mut refusals = Vec::new();
        for activate in hardware_encoders(mf)? {
            // SAFETY: plain COM call on an activation object the enumeration returned.
            let transform = match unsafe { activate.ActivateObject::<IMFTransform>() } {
                Ok(transform) => transform,
                Err(e) => {
                    refusals.push(format!("Media Foundation: activation: {e}"));
                    continue;
                }
            };
            match configure(mf, &transform, &config, color) {
                Ok(events) => {
                    return Ok(Self {
                        mf,
                        transform,
                        events,
                        config,
                        color,
                        bitrate: average_bitrate(&config),
                        phase: Phase::Ready,
                        fed: 0,
                        pending: VecDeque::new(),
                        ready: Vec::new(),
                        avcc: None,
                        _com: com,
                    });
                }
                Err(error) => {
                    // SAFETY: plain COM call; tells the activation object to release the
                    // encoder it made, which this loop does not keep.
                    let _ = unsafe { activate.ShutdownObject() };
                    refusals.push(match error {
                        HwError::Encoder(why) => why,
                        other => other.to_string(),
                    });
                }
            }
        }
        if refusals.is_empty() {
            return Err(HwError::Encoder(
                "Media Foundation: no hardware H.264 encoder (no video chip, or its driver is not installed)"
                    .to_owned(),
            ));
        }
        Err(HwError::Encoder(refusals.join("; ")))
    }

    /// Sets the input type and starts the stream, when the first picture comes.
    fn start(&mut self) -> Result<(), HwError> {
        // A start that fails leaves the encoder half configured: it takes nothing more.
        self.phase = Phase::Ended;
        let media = video_type(self.mf, &MFVideoFormat_NV12, &self.config, self.color)?;
        // SAFETY: plain COM calls on live objects of this thread.
        unsafe {
            self.transform
                .SetInputType(0, &media, 0)
                .map_err(|e| failed("input type", e))?;
        }
        let output = self.output_info()?;
        // SAFETY: as above.
        unsafe {
            self.transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .map_err(|e| failed("begin streaming", e))?;
            self.transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .map_err(|e| failed("start of stream", e))?;
        }
        self.phase = Phase::Streaming {
            output,
            requested: 0,
        };
        Ok(())
    }

    fn output_info(&self) -> Result<Output, HwError> {
        // SAFETY: plain COM call.
        let info = unsafe { self.transform.GetOutputStreamInfo(0) }
            .map_err(|e| failed("output stream info", e))?;
        let provides = MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0.unsigned_abs();
        Ok(if info.dwFlags & provides != 0 {
            Output::Provided
        } else {
            Output::Allocated(info.cbSize)
        })
    }

    /// Pictures the encoder is waiting for.
    fn requested(&mut self) -> Result<&mut u32, HwError> {
        match &mut self.phase {
            Phase::Streaming { requested, .. } => Ok(requested),
            Phase::Ready => Err(failed("encode", "the stream has not started")),
            Phase::Ended => Err(failed("encode", "the encoder was flushed or has failed")),
        }
    }

    /// One frame of Media Foundation's clock.
    fn tick(&self) -> i64 {
        TICKS_PER_SECOND * i64::from(self.config.fps_den) / i64::from(self.config.fps_num.max(1))
    }

    /// Gives one picture to the encoder and takes what it has finished.
    fn encode(&mut self, nv12: &[u8], index: i64) -> Result<(), HwError> {
        self.feed(nv12, index).map_err(|error| self.fail(error))
    }

    fn feed(&mut self, nv12: &[u8], index: i64) -> Result<(), HwError> {
        if matches!(self.phase, Phase::Ready) {
            self.start()?;
        }
        // Wait until the encoder asks for a picture, taking what it finishes meanwhile.
        while *self.requested()? == 0 {
            self.next_event(MF_EVENT_FLAG_NONE)?;
        }
        let time = self.fed * self.tick();
        let sample = self.input_sample(nv12, time)?;
        // SAFETY: plain COM call; the sample is complete.
        unsafe { self.transform.ProcessInput(0, &sample, 0) }
            .map_err(|e| failed("ProcessInput", e))?;
        let requested = self.requested()?;
        *requested = requested.saturating_sub(1);
        self.pending.push_back((time, index));
        self.fed += 1;
        // Wait for this picture to come out, or for the encoder to ask for the next one: an
        // encoder that holds a picture until the next arrives has to ask for it, so the
        // wait ends either way.
        while *self.requested()? == 0 && self.pending.iter().any(|(fed, _)| *fed == time) {
            self.next_event(MF_EVENT_FLAG_NONE)?;
        }
        // And whatever is already queued behind it.
        while self.next_event(MF_EVENT_FLAG_NO_WAIT)?.is_some() {}
        Ok(())
    }

    /// Ends the stream and waits for every picture still inside the encoder.
    fn flush(&mut self) -> Result<(), HwError> {
        match self.phase {
            Phase::Ready => return Ok(()),
            Phase::Ended => return Err(failed("flush", "the encoder was flushed or has failed")),
            Phase::Streaming { .. } => {}
        }
        // SAFETY: plain COM calls.
        let asked = unsafe {
            self.transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)
                .and_then(|()| self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0))
        };
        // An asynchronous encoder owes one "drain complete" per drain it accepted, after the
        // pictures it held: waiting for it is what gets the last pictures out.
        let drained = asked.map_err(|e| failed("drain", e)).and_then(|()| {
            loop {
                if self.next_event(MF_EVENT_FLAG_NONE)? == Some(Event::DrainComplete) {
                    return Ok(());
                }
            }
        });
        self.phase = Phase::Ended;
        drained
    }

    /// Takes one event from the encoder and acts on it. `None` when `flags` say not to wait
    /// and nothing is queued.
    fn next_event(
        &mut self,
        flags: windows::Win32::Media::MediaFoundation::MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
    ) -> Result<Option<Event>, HwError> {
        // SAFETY: plain COM call.
        let event = match unsafe { self.events.GetEvent(flags) } {
            Ok(event) => event,
            Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(None),
            Err(e) => return Err(self.fail(failed("GetEvent", e))),
        };
        self.handle(&event)
            .map(Some)
            .map_err(|error| self.fail(error))
    }

    /// An error ends the encoder: nothing after it can be trusted.
    fn fail(&mut self, error: HwError) -> HwError {
        self.phase = Phase::Ended;
        error
    }

    fn handle(&mut self, event: &IMFMediaEvent) -> Result<Event, HwError> {
        // An asynchronous failure arrives as an event with a failed status.
        // SAFETY: plain COM calls.
        unsafe { event.GetStatus() }
            .map_err(|e| failed("event status", e))?
            .ok()
            .map_err(|e| failed("the encoder reported", e))?;
        // SAFETY: as above.
        let kind = unsafe { event.GetType() }.map_err(|e| failed("event type", e))?;
        if kind == METransformNeedInput.0.unsigned_abs() {
            let requested = self.requested()?;
            *requested = requested.saturating_add(1);
            Ok(Event::NeedInput)
        } else if kind == METransformHaveOutput.0.unsigned_abs() {
            self.take_output()?;
            Ok(Event::HaveOutput)
        } else if kind == METransformDrainComplete.0.unsigned_abs() {
            Ok(Event::DrainComplete)
        } else {
            Ok(Event::Other)
        }
    }

    /// The NV12 picture as an input sample stamped `time`.
    fn input_sample(&self, nv12: &[u8], time: i64) -> Result<IMFSample, HwError> {
        let len = u32::try_from(nv12.len()).map_err(|_| failed("picture", "over 4 GiB"))?;
        let buffer = self.mf.memory_buffer(len)?;
        Locked::new(&buffer)?
            .data_mut(nv12.len())?
            .copy_from_slice(nv12);
        let sample = self.mf.sample()?;
        // SAFETY: plain COM calls on objects just created.
        unsafe {
            buffer
                .SetCurrentLength(len)
                .map_err(|e| failed("buffer length", e))?;
            sample
                .AddBuffer(&buffer)
                .map_err(|e| failed("AddBuffer", e))?;
            sample
                .SetSampleTime(time)
                .map_err(|e| failed("sample time", e))?;
            sample
                .SetSampleDuration(self.tick())
                .map_err(|e| failed("sample duration", e))?;
        }
        Ok(sample)
    }

    /// Takes the access unit the encoder announced and queues it as a packet.
    fn take_output(&mut self) -> Result<(), HwError> {
        let Phase::Streaming { output, .. } = self.phase else {
            return Ok(());
        };
        let own = match output {
            Output::Provided => None,
            Output::Allocated(size) => {
                let buffer = self.mf.memory_buffer(size)?;
                let sample = self.mf.sample()?;
                // SAFETY: plain COM call on objects just created.
                unsafe { sample.AddBuffer(&buffer) }.map_err(|e| failed("output AddBuffer", e))?;
                Some(sample)
            }
        };
        let mut data = [MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: 0,
            pSample: ManuallyDrop::new(own),
            dwStatus: 0,
            pEvents: ManuallyDrop::new(None),
        }];
        let mut status = 0_u32;
        // SAFETY: `data` holds one output slot, with Caramel's sample or none as the encoder
        // asked; `status` is a valid out pointer.
        let result = unsafe { self.transform.ProcessOutput(0, &mut data, &raw mut status) };
        // SAFETY: the two slots are read exactly once, here, whatever the call returned:
        // taking them hands their references (Caramel's sample or the encoder's, and any
        // event collection) to values that release them on drop.
        let (sample, _events) = unsafe {
            (
                ManuallyDrop::take(&mut data[0].pSample),
                ManuallyDrop::take(&mut data[0].pEvents),
            )
        };
        match result {
            Ok(()) => {}
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                // The encoder revised its output format: give it ours again and go on.
                let media = h264_type(self.mf, &self.config, self.color, self.bitrate)?;
                // SAFETY: plain COM call.
                unsafe { self.transform.SetOutputType(0, &media, 0) }
                    .map_err(|e| failed("output type after a stream change", e))?;
                let output = self.output_info()?;
                if let Phase::Streaming { output: slot, .. } = &mut self.phase {
                    *slot = output;
                }
                return Ok(());
            }
            Err(e) => return Err(failed("ProcessOutput", e)),
        }
        let Some(sample) = sample else {
            return Ok(());
        };
        // SAFETY: plain COM calls.
        let time = unsafe { sample.GetSampleTime() }.ok();
        // SAFETY: as above.
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }
            .map_err(|e| failed("output buffer", e))?;
        let locked = Locked::new(&buffer)?;
        let stream = locked.data();

        for nal in annexb::nal_units(stream) {
            // The MP4 writer numbers pictures in the order they come out: a B picture would
            // be shown at the wrong moment.
            if matches!(nal[0] & 0x1F, 1 | 5) && sps::is_b_slice(nal) == Some(true) {
                return Err(failed("output", "the encoder made B pictures"));
            }
        }
        let unit = annexb::access_unit(stream);
        if self.avcc.is_none()
            && let (Some(written), Some(pps)) = (&unit.sps, &unit.pps)
        {
            let tagged = sps::with_color(written, self.config.color)
                .ok_or_else(|| failed("output", "unreadable SPS"))?;
            self.avcc = avcc_record(&tagged, pps);
        }
        // A sample without a picture (parameter sets sent apart) uses up no index.
        if !unit.data.is_empty()
            && let Some(index) = self.index_of(time)
        {
            self.ready.push(Packet {
                index,
                keyframe: unit.keyframe,
                data: unit.data,
            });
        }
        Ok(())
    }

    /// The caller's index of the picture that went in at `time`; the oldest picture still
    /// inside when the encoder gives no usable time (it encodes in order). `None` when the
    /// encoder hands out more pictures than it was given.
    fn index_of(&mut self, time: Option<i64>) -> Option<i64> {
        let at = time
            .and_then(|time| self.pending.iter().position(|(fed, _)| *fed == time))
            .unwrap_or(0);
        self.pending.remove(at).map(|(_, index)| index)
    }

    fn finished(&mut self) -> Finished {
        Finished {
            packets: std::mem::take(&mut self.ready),
            avcc: self.avcc.clone(),
        }
    }
}

impl Drop for Session {
    /// An asynchronous encoder and its event queue keep each other alive until the encoder is
    /// shut down: without this, every segment would leave one driver session behind.
    fn drop(&mut self) {
        if let Ok(shutdown) = self.transform.cast::<IMFShutdown>() {
            // SAFETY: plain COM call on a live object of this thread, before its release.
            let _ = unsafe { shutdown.Shutdown() };
        }
    }
}

/// What an event from the encoder was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    NeedInput,
    HaveOutput,
    DrainComplete,
    Other,
}

/// The hardware H.264 encoders registered on this machine (NV12 in, H.264 out), best first.
fn hardware_encoders(mf: &MfPlat) -> Result<Vec<IMFActivate>, HwError> {
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_NV12,
    };
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0_u32;
    let flags = (MFT_ENUM_FLAG_HARDWARE.0 | MFT_ENUM_FLAG_SORTANDFILTER.0).unsigned_abs();
    // SAFETY: the type filters live for the call and the two out pointers are valid.
    unsafe {
        (mf.enumerate)(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            &raw const input,
            &raw const output,
            &raw mut activates,
            &raw mut count,
        )
    }
    .ok()
    .map_err(|e| failed("MFTEnumEx", e))?;
    if activates.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: Media Foundation returned `count` activation objects in one block it allocated
    // with CoTaskMemAlloc and gave to the caller: each object is moved out, then the block
    // is freed, once.
    let found = unsafe {
        let found = std::slice::from_raw_parts_mut(activates, count as usize)
            .iter_mut()
            .filter_map(Option::take)
            .collect();
        CoTaskMemFree(Some(activates.cast::<std::ffi::c_void>().cast_const()));
        found
    };
    Ok(found)
}

/// Unlocks the encoder's asynchronous interface, sets its codec settings and its output
/// type. A size or rate the encoder refuses fails here, before any picture.
fn configure(
    mf: &MfPlat,
    transform: &IMFTransform,
    config: &EncoderConfig,
    color: MfColor,
) -> Result<IMFMediaEventGenerator, HwError> {
    // Hardware encoders are asynchronous and locked until the caller says it knows.
    // SAFETY: plain COM calls.
    unsafe {
        transform
            .GetAttributes()
            .map_err(|e| failed("encoder attributes", e))?
            .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
            .map_err(|e| failed("asynchronous unlock", e))?;
    }
    let events = transform
        .cast::<IMFMediaEventGenerator>()
        .map_err(|e| failed("the encoder sends no events", e))?;
    let codec = transform
        .cast::<ICodecAPI>()
        .map_err(|e| failed("the encoder has no codec settings", e))?;
    let bitrate = average_bitrate(config);
    let set = |setting: &GUID, value: VARIANT| {
        // SAFETY: plain COM call; both pointers are valid for it.
        unsafe { codec.SetValue(setting, &raw const value) }
    };
    // All advisory: the stream is still right if the encoder ignores one of these. B pictures
    // are checked for in the output.
    let _ = set(&CODECAPI_AVLowLatencyMode, variant_true());
    let _ = set(&CODECAPI_AVEncMPVDefaultBPictureCount, variant_u32(0));
    let _ = set(&CODECAPI_AVEncMPVGOPSize, variant_u32(GOP));
    // An average with room for busy scenes where the encoder has that mode, a constant
    // bitrate otherwise.
    let capped = set(
        &CODECAPI_AVEncCommonRateControlMode,
        variant_u32(
            eAVEncCommonRateControlMode_PeakConstrainedVBR
                .0
                .unsigned_abs(),
        ),
    )
    .is_ok();
    if !capped {
        let _ = set(
            &CODECAPI_AVEncCommonRateControlMode,
            variant_u32(eAVEncCommonRateControlMode_CBR.0.unsigned_abs()),
        );
    }
    // The output type carries the bitrate too: an encoder that takes it only there still
    // encodes at the right size.
    let _ = set(&CODECAPI_AVEncCommonMeanBitRate, variant_u32(bitrate));
    if capped {
        let _ = set(
            &CODECAPI_AVEncCommonMaxBitRate,
            variant_u32(bitrate.saturating_mul(PEAK_FACTOR)),
        );
    }
    let _ = set(&CODECAPI_AVEncVideoMinQP, variant_u32(MIN_QP));

    let media = h264_type(mf, config, color, bitrate)?;
    // SAFETY: plain COM call.
    unsafe { transform.SetOutputType(0, &media, 0) }.map_err(|e| failed("output type", e))?;
    Ok(events)
}

/// A progressive video type of `config`'s size, rate and colour.
fn video_type(
    mf: &MfPlat,
    subtype: &GUID,
    config: &EncoderConfig,
    color: MfColor,
) -> Result<IMFMediaType, HwError> {
    let media = mf.media_type()?;
    let progressive = MFVideoInterlace_Progressive.0.unsigned_abs();
    let limited = MFNominalRange_16_235.0.unsigned_abs();
    let set = || {
        // SAFETY: plain COM calls on the attribute store just created.
        unsafe {
            media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media.SetGUID(&MF_MT_SUBTYPE, subtype)?;
            media.SetUINT32(&MF_MT_INTERLACE_MODE, progressive)?;
            media.SetUINT64(&MF_MT_FRAME_SIZE, pack(config.width, config.height))?;
            media.SetUINT64(&MF_MT_FRAME_RATE, pack(config.fps_num, config.fps_den))?;
            media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            media.SetUINT32(&MF_MT_VIDEO_PRIMARIES, color.primaries)?;
            media.SetUINT32(&MF_MT_TRANSFER_FUNCTION, color.transfer)?;
            media.SetUINT32(&MF_MT_YUV_MATRIX, color.matrix)?;
            media.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, limited)
        }
    };
    set().map_err(|e: windows::core::Error| failed("media type", e))?;
    Ok(media)
}

/// The H.264 High profile output type.
fn h264_type(
    mf: &MfPlat,
    config: &EncoderConfig,
    color: MfColor,
    bitrate: u32,
) -> Result<IMFMediaType, HwError> {
    let media = video_type(mf, &MFVideoFormat_H264, config, color)?;
    let profile = eAVEncH264VProfile_High.0.unsigned_abs();
    // SAFETY: plain COM calls.
    unsafe {
        media
            .SetUINT32(&MF_MT_AVG_BITRATE, bitrate)
            .and_then(|()| media.SetUINT32(&MF_MT_MPEG2_PROFILE, profile))
    }
    .map_err(|e| failed("output media type", e))?;
    Ok(media)
}

/// What the caller's thread asks the encoder's thread.
enum Command {
    /// One NV12 picture and its index. The buffer comes back with the answer.
    Encode(Vec<u8>, i64),
    Flush,
}

/// The encoder thread's answer to one command.
struct Answer {
    result: Result<Finished, HwError>,
    /// The picture buffer of an `Encode`, to use again.
    buffer: Vec<u8>,
}

/// The body of the encoder's thread: opens the session, says how that went, then serves
/// commands until the [`MfEncoder`] is dropped.
fn serve(
    config: EncoderConfig,
    color: MfColor,
    opened: &Sender<Result<(), HwError>>,
    commands: &Receiver<Command>,
    answers: &Sender<Answer>,
) {
    let mut session = match Session::open(config, color) {
        Ok(session) => session,
        Err(error) => {
            let _ = opened.send(Err(error));
            return;
        }
    };
    if opened.send(Ok(())).is_err() {
        return;
    }
    for command in commands {
        let (result, buffer) = match command {
            Command::Encode(nv12, index) => (session.encode(&nv12, index), nv12),
            Command::Flush => (session.flush(), Vec::new()),
        };
        let answer = Answer {
            result: result.map(|()| session.finished()),
            buffer,
        };
        if answers.send(answer).is_err() {
            return;
        }
    }
}

pub(crate) struct MfEncoder {
    commands: Sender<Command>,
    answers: Receiver<Answer>,
    config: EncoderConfig,
    /// NV12 copy of the picture being encoded, reused from one picture to the next.
    nv12: Vec<u8>,
    avcc: Option<Vec<u8>>,
    /// The encoder thread stopped answering or is gone.
    lost: bool,
}

impl MfEncoder {
    pub(crate) fn new(config: EncoderConfig) -> Result<Self, HwError> {
        let color = mf_color(config.color)?;
        let (commands, received) = channel();
        let (answer, answers) = channel();
        let (opened, open_result) = channel();
        std::thread::Builder::new()
            .name("caramel-mf-encoder".to_owned())
            .spawn(move || serve(config, color, &opened, &received, &answer))
            .map_err(|e| failed("encoder thread", e))?;
        match open_result.recv_timeout(ANSWER_TIMEOUT) {
            Ok(result) => result?,
            Err(RecvTimeoutError::Timeout) => return Err(no_answer()),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(failed("open", "the encoder thread stopped"));
            }
        }
        Ok(Self {
            commands,
            answers,
            config,
            nv12: Vec::new(),
            avcc: None,
            lost: false,
        })
    }

    /// Sends one command and waits for its answer.
    fn ask(&mut self, command: Command) -> Result<Vec<Packet>, HwError> {
        if self.lost {
            return Err(failed("encode", "the encoder stopped earlier"));
        }
        let answer = self
            .commands
            .send(command)
            .map_err(|_| RecvTimeoutError::Disconnected)
            .and_then(|()| self.answers.recv_timeout(ANSWER_TIMEOUT));
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                self.lost = true;
                return Err(match error {
                    RecvTimeoutError::Timeout => no_answer(),
                    RecvTimeoutError::Disconnected => {
                        failed("encode", "the encoder thread stopped")
                    }
                });
            }
        };
        self.nv12 = answer.buffer;
        let finished = answer.result?;
        if finished.avcc.is_some() {
            self.avcc = finished.avcc;
        }
        Ok(finished.packets)
    }

    pub(crate) fn encode(
        &mut self,
        picture: Yuv420<'_>,
        index: i64,
    ) -> Result<Vec<Packet>, HwError> {
        check_planes(&picture, self.config.width, self.config.height)?;
        let mut nv12 = std::mem::take(&mut self.nv12);
        annexb::nv12(&picture, self.config.width, self.config.height, &mut nv12);
        self.ask(Command::Encode(nv12, index))
    }

    pub(crate) fn flush(&mut self) -> Result<Vec<Packet>, HwError> {
        self.ask(Command::Flush)
    }

    pub(crate) fn avcc(&self) -> Option<Vec<u8>> {
        self.avcc.clone()
    }
}

/// What looking for a chip does (once per process): opens an encoder for `config`, encodes one
/// grey picture and waits for it. An encoder that opens but refuses pictures from memory, or
/// writes something Caramel cannot use, is reported here instead of failing every film.
pub(crate) fn probe(config: EncoderConfig) -> Result<(), HwError> {
    let mut encoder = MfEncoder::new(config)?;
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
        return Err(failed(
            "test picture",
            "the encoder gave no picture or no SPS and PPS",
        ));
    }
    Ok(())
}

fn no_answer() -> HwError {
    failed(
        "encoder",
        format!("no answer in {} s", ANSWER_TIMEOUT.as_secs()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(primaries: u8, transfer: u8, matrix: u8) -> EncoderConfig {
        EncoderConfig {
            width: 640,
            height: 360,
            fps_num: 25,
            fps_den: 1,
            color: ColorTags {
                primaries,
                transfer,
                matrix,
            },
        }
    }

    #[test]
    fn common_tags_have_a_media_foundation_word() {
        let hd = mf_color(config(1, 1, 1).color).unwrap();
        assert_eq!((hd.primaries, hd.transfer, hd.matrix), (2, 5, 1));
        let ntsc = mf_color(config(6, 6, 6).color).unwrap();
        assert_eq!((ntsc.primaries, ntsc.transfer, ntsc.matrix), (5, 5, 2));
        let pal = mf_color(config(5, 6, 5).color).unwrap();
        assert_eq!((pal.primaries, pal.transfer, pal.matrix), (4, 5, 2));
        let wide = mf_color(config(9, 14, 9).color).unwrap();
        assert_eq!((wide.primaries, wide.transfer, wide.matrix), (9, 13, 4));
    }

    /// Unspecified tags, HDR curves, matrices Media Foundation has no word for: refused
    /// before any system call, so the software encoder takes the film.
    #[test]
    fn other_tags_are_left_to_the_software_encoder() {
        for (primaries, transfer, matrix) in [
            (2, 2, 2),
            (1, 16, 1),
            (1, 18, 1),
            (1, 1, 0),
            (12, 1, 1),
            (1, 1, 4),
        ] {
            assert!(
                matches!(
                    MfEncoder::new(config(primaries, transfer, matrix)),
                    Err(HwError::InvalidConfig(_))
                ),
                "{primaries}/{transfer}/{matrix}"
            );
        }
    }

    #[test]
    fn sizes_and_rates_are_packed_high_then_low() {
        assert_eq!(pack(1920, 1080), 0x0000_0780_0000_0438);
        assert_eq!(pack(24_000, 1001), (24_000_u64 << 32) | 1001);
    }

    /// On a PC with an NVIDIA, Intel or AMD chip and its driver this encodes for real, and
    /// the stream says the colour that was asked; anywhere else (the CI has no video chip)
    /// the encoder must refuse to open with a reason, not panic or hang.
    #[test]
    fn opens_on_a_real_chip_or_says_why_not() {
        let config = config(5, 6, 5);
        let mut encoder = match MfEncoder::new(config) {
            Ok(encoder) => encoder,
            Err(HwError::Encoder(why)) => {
                assert!(why.starts_with("Media Foundation"), "{why}");
                eprintln!("no Media Foundation hardware H.264 encoder here: {why}");
                return;
            }
            Err(other) => panic!("unexpected error: {other}"),
        };
        let mut packets = crate::tests::encode_test_pictures(
            |picture, index| encoder.encode(picture, index),
            640,
            360,
        );
        packets.extend(encoder.flush().unwrap());
        let avcc = encoder.avcc();
        crate::tests::assert_stream(&packets, avcc.as_deref());
        // The SPS in the record carries the tags that were asked, whatever the driver wrote.
        let avcc = avcc.unwrap();
        let sps_len = usize::from(u16::from_be_bytes([avcc[6], avcc[7]]));
        assert_eq!(
            sps::color(&avcc[8..8 + sps_len]),
            Some((Some(config.color), false))
        );
        // A flushed encoder takes nothing more, and says so.
        assert!(encoder.flush().is_err());
    }
}
