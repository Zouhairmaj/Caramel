//! On-the-fly pure-Rust audio conversion (`CAR-89`):
//! - AC-3 / E-AC-3 → Opus / AAC-LC / FLAC (5.1 or Night Mode 2.0) via `filmcraft-ac3`
//! - DTS (the 5.1 Core of DTS, DTS-HD MA and DTS:X) → Opus / AAC-LC / FLAC via `oxideav-dts`
//! - Dolby TrueHD / TrueHD Atmos (its 5.1 presentation) → Opus / AAC-LC / FLAC via `truehd`
//! - AAC (1..=8 ch LC / Main / HE-AAC v1/v2 / PCE) → Night Mode 2.0 / Opus / AAC-LC / FLAC via `rusty_aac`
//! - FLAC, ALAC, MP3, Vorbis, PCM (integers, floats, A-law, µ-law) → Night Mode 2.0 / Opus /
//!   AAC-LC / FLAC via `symphonia`
//! - Opus → Night Mode 2.0 / Opus / AAC-LC / FLAC via `opus-pure`
//!
//! Output encoders (100% pure Rust, zero FFmpeg, zero C/FFI):
//! - **Opus** (`opus-pure`): default for web browsers (Chrome, Firefox, Safari 17+)
//! - **AAC-LC** (`rusty_aac`): universal HLS compatibility (`mp4a.40.2`) for Apple TV, Safari,
//!   Samsung Tizen, LG webOS, Roku
//! - **FLAC** (`rusty_flac`): lossless HLS bridge (`fLaC` + `dfLa`) for TrueHD / DTS-HD MA / PCM
//!   on Hi-Fi & AVR clients
//!
//! The video is never touched: only the audio samples of each HLS segment are decoded,
//! resampled to 48 kHz when needed, optionally processed through [`NightModeDsp`], and
//! re-encoded in pure Rust inside the server process.
//!
//! # Timeline
//!
//! Opus packets sit on a fixed 20 ms grid counted from timestamp 0, so the packets of consecutive
//! segments join without a gap or an overlap whatever segment boundaries the MKV Cues produce: a
//! segment `[start, end)` carries packets `j` with `j * 960` (in 48 kHz samples) inside it.
//!
//! Each segment is generated independently (players seek), so its encoder starts cold. To keep
//! the joins inaudible the encoder first runs over [`WARMUP_PACKETS`] packets of the preceding
//! audio whose output is dropped, and the input is advanced by the encoder's lookahead so that a
//! decoded packet `j` lines up with samples `j * 960 ..` of the source (`dOps` `PreSkip` is 0).

use caramel_core::{CaramelError, CaramelResult, TrackKind};
use opus_pure::Application;
use opus_pure::multistream::{OpusMSDecoder, OpusMSEncoder};
use symphonia::core::audio::{Channels, Position};
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3, CODEC_ID_PCM_ALAW,
    CODEC_ID_PCM_F32BE, CODEC_ID_PCM_F32LE, CODEC_ID_PCM_F64BE, CODEC_ID_PCM_F64LE,
    CODEC_ID_PCM_MULAW, CODEC_ID_PCM_S8, CODEC_ID_PCM_S16BE, CODEC_ID_PCM_S16LE,
    CODEC_ID_PCM_S24BE, CODEC_ID_PCM_S24LE, CODEC_ID_PCM_S32BE, CODEC_ID_PCM_S32LE,
    CODEC_ID_PCM_U8, CODEC_ID_VORBIS,
};
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::packet::PacketRef;
use symphonia::core::units::{Duration as SymphoniaDuration, Timestamp as SymphoniaTimestamp};

use crate::remux::mkv_reader::{MkvCodec, MkvFrame};

/// Opus always runs at 48 kHz in ISOBMFF.
pub const OPUS_SAMPLE_RATE: u32 = 48_000;
/// Samples per Opus packet (20 ms at 48 kHz).
pub const OPUS_FRAME_SAMPLES: u64 = 960;
/// Samples per AAC-LC access unit (1024 samples at 48 kHz).
pub const AAC_FRAME_SAMPLES: u64 = 1024;
/// Samples per lossless FLAC frame (4096 samples at 48 kHz).
pub const FLAC_BLOCK_SAMPLES: u64 = 4096;
/// Packets encoded before a segment's first packet and dropped, to warm the Opus encoder up.
pub const WARMUP_PACKETS: u64 = 4;
/// AAC-LC frames encoded before a segment's first frame to prime the MDCT overlap.
const AAC_WARMUP_FRAMES: u64 = 2;
/// Nanoseconds per Opus packet.
const OPUS_FRAME_NS: u64 = 20_000_000;
/// Extra source audio read before the warm-up (decoder overlap + Matroska jitter), in ms.
pub const READ_MARGIN_MS: u64 = 100;
/// Longest `CodecDelay` taken from a file (80 ms); real encoders prime with 5 to 45 ms. The
/// delay moves the audio earlier, so a segment needs that much audio past its end: it must stay
/// under [`READ_MARGIN_MS`].
pub(crate) const MAX_CODEC_DELAY_NS: u64 = 80_000_000;
/// Encoder complexity: 8 to 10 are within noise of each other; 5 saves CPU on small NAS CPUs.
const OPUS_COMPLEXITY: i32 = 5;
/// FLAC compression level for on-the-fly streaming (fast on NAS ARM CPUs, solid lossless ratio).
const FLAC_COMPRESSION_LEVEL: u32 = 2;
/// PCM frames per LPCM sample in the fMP4 output: 20 ms at 48 kHz, like an Opus packet.
pub const LPCM_FRAME_SAMPLES: u64 = 960;

/// Target audio codec for pure-Rust on-the-fly HLS audio transcoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioOutputCodec {
    /// Opus in ISOBMFF (`Opus` + `dOps`, 48 kHz, 20 ms frames) — default for web browsers.
    #[default]
    Opus,
    /// AAC-LC in ISOBMFF (`mp4a` + `esds`, 48 kHz, 1024-sample frames, `mp4a.40.2`) — universal
    /// compatibility for Apple TV, Safari, Samsung Tizen, LG webOS, and Roku.
    Aac,
    /// Lossless FLAC in ISOBMFF (`fLaC` + `dfLa`, 48 kHz, 4096-sample frames) — lossless bridge
    /// for TrueHD / DTS-HD MA / PCM on Hi-Fi & AVR clients.
    Flac,
    /// Uncompressed little-endian integer PCM in ISOBMFF (`ipcm` + `pcmC`, ISO/IEC 23003-5,
    /// 48 kHz, 16 or 24 bits, 960-frame samples): lossless bridge for clients that play PCM but
    /// not FLAC, at the cost of bandwidth (about 9.2 Mbit/s for 7.1 in 24 bits).
    Lpcm,
}

impl AudioOutputCodec {
    /// Parses `?audio_codec=opus|aac|flac|lpcm` (case-insensitive).
    #[must_use]
    pub fn from_query(value: Option<&str>) -> Option<Self> {
        match value?.trim().to_ascii_lowercase().as_str() {
            "opus" => Some(Self::Opus),
            "aac" | "aac-lc" | "mp4a" => Some(Self::Aac),
            "flac" => Some(Self::Flac),
            "lpcm" | "pcm" | "ipcm" => Some(Self::Lpcm),
            _ => None,
        }
    }

    /// Canonical `audio_codec=...` query fragment to propagate in HLS playlists when non-default.
    #[must_use]
    pub const fn query_param(self) -> Option<&'static str> {
        match self {
            Self::Opus => None,
            Self::Aac => Some("audio_codec=aac"),
            Self::Flac => Some("audio_codec=flac"),
            Self::Lpcm => Some("audio_codec=lpcm"),
        }
    }

    /// Fixed frame size in samples at 48 kHz.
    #[must_use]
    pub const fn frame_samples(self) -> u64 {
        match self {
            Self::Opus => OPUS_FRAME_SAMPLES,
            Self::Aac => AAC_FRAME_SAMPLES,
            Self::Flac => FLAC_BLOCK_SAMPLES,
            Self::Lpcm => LPCM_FRAME_SAMPLES,
        }
    }

    /// Whether this output keeps 7.1 as 7.1. AAC-LC stops at 5.1 here: its 8-channel
    /// configuration is a front-wide layout, not the 7.1 of films.
    #[must_use]
    pub const fn keeps_7_1(self) -> bool {
        !matches!(self, Self::Aac)
    }
}

/// Bit depth of the LPCM output: the same 16 or 24 bits as the FLAC bridge.
#[must_use]
pub fn lpcm_bits_per_sample(source: &AudioSourceConfig) -> u32 {
    flac_bits_per_sample(source)
}

/// Payload of the ISO/IEC 23003-5 `pcmC` box: `format_flags` (bit 0 set: little endian) and
/// `PCM_sample_size`.
#[must_use]
pub fn lpcm_pcmc_payload(bits_per_sample: u32) -> Vec<u8> {
    vec![1, u8::try_from(bits_per_sample).unwrap_or(24)]
}

/// Chooses the lossless FLAC bit depth (16 or 24) for a given source audio track.
#[must_use]
pub fn flac_bits_per_sample(source: &AudioSourceConfig) -> u32 {
    if matches!(source.codec, MkvCodec::TrueHd | MkvCodec::Dts)
        || source.bit_depth.is_some_and(|b| b > 16)
    {
        24
    } else {
        16
    }
}

/// Builds the 38-byte ISO BMFF `dfLa` box payload (`STREAMINFO` metadata block with `is_last = 1`).
#[must_use]
pub fn flac_dfla_payload(sample_rate: u32, channels: u16, bits_per_sample: u32) -> Vec<u8> {
    let info = rusty_flac::StreamInfo {
        min_block_size: FLAC_BLOCK_SAMPLES as u32,
        max_block_size: FLAC_BLOCK_SAMPLES as u32,
        min_frame_size: 0,
        max_frame_size: 0,
        sample_rate,
        channels: u32::from(channels.clamp(1, 8)),
        bits_per_sample,
        total_samples: 0,
        md5: [0; 16],
    };
    info.metadata_block().to_vec()
}

/// Builds the ISO 14496-3 AAC-LC `AudioSpecificConfig` bytes for `esds`.
#[must_use]
pub fn aac_lc_config_bytes(sample_rate: u32, channels: u16) -> Vec<u8> {
    rusty_aac::audio_specific_config_bytes(sample_rate, channels.clamp(1, 6))
}

/// Converts sample ticks at `sample_rate` to nanoseconds, rounding up so integer division back
/// to `sample_rate` ticks in `fmp4.rs` (`ns * sample_rate / 1_000_000_000`) is exact.
fn ticks_to_ns_ceil(ticks: u64, sample_rate: u32) -> u64 {
    ((u128::from(ticks) * 1_000_000_000u128).div_ceil(u128::from(sample_rate))) as u64
}

/// Output layout chosen for a source channel layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpusLayout {
    /// Output channels (1, 2, 5, 6 or 8).
    pub channels: u8,
    /// RFC 7845 channel mapping family (0 for mono/stereo, 1 for surround).
    pub mapping_family: u8,
    pub stream_count: u8,
    pub coupled_count: u8,
    pub mapping: Vec<u8>,
    /// Total bitrate in bit/s.
    pub bitrate: i32,
}

impl OpusLayout {
    /// Fixed 2.0 stereo Opus layout (used for Night Mode / Clear Dialogue downmix).
    #[must_use]
    pub fn stereo() -> Self {
        Self {
            channels: 2,
            mapping_family: 0,
            stream_count: 1,
            coupled_count: 1,
            mapping: vec![0, 1],
            bitrate: 160_000,
        }
    }

    /// 7.1 Opus layout (RFC 7845 §5.1.1.2, Vorbis order `L C R SL SR BL BR LFE`).
    #[must_use]
    pub fn seven_one() -> Self {
        Self {
            channels: 8,
            mapping_family: 1,
            stream_count: 5,
            coupled_count: 3,
            mapping: vec![0, 6, 1, 2, 3, 4, 5, 7],
            bitrate: 448_000,
        }
    }

    /// Picks the Opus layout for an AC-3 audio coding mode (`acmod`, A/52 Table 5.8). 3/2 (5.0)
    /// and 3/2 + LFE (5.1) stay surround, mono stays mono, everything else becomes stereo.
    #[must_use]
    pub fn for_source(acmod: u8, lfeon: bool) -> Self {
        let (channels, family, streams, coupled, mapping, bitrate): (u8, u8, u8, u8, Vec<u8>, i32) =
            match (acmod, lfeon) {
                (1, _) => (1, 0, 1, 0, vec![0], 96_000),
                (7, false) => (5, 1, 3, 2, vec![0, 4, 1, 2, 3], 256_000),
                (7, true) => (6, 1, 4, 2, vec![0, 4, 1, 2, 3, 5], 320_000),
                _ => (2, 0, 1, 1, vec![0, 1], 160_000),
            };
        Self {
            channels,
            mapping_family: family,
            stream_count: streams,
            coupled_count: coupled,
            mapping,
            bitrate,
        }
    }

    /// Builds the `OpusSpecificBox` (`dOps`) payload (Opus in ISOBMFF, §4.3.2).
    #[must_use]
    pub fn dops(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(11 + self.mapping.len());
        out.push(0); // Version
        out.push(self.channels); // OutputChannelCount
        out.extend_from_slice(&0u16.to_be_bytes()); // PreSkip (alignment is done server-side)
        out.extend_from_slice(&OPUS_SAMPLE_RATE.to_be_bytes()); // InputSampleRate
        out.extend_from_slice(&0i16.to_be_bytes()); // OutputGain
        out.push(self.mapping_family);
        if self.mapping_family != 0 {
            out.push(self.stream_count);
            out.push(self.coupled_count);
            out.extend_from_slice(&self.mapping);
        }
        out
    }
}

/// Converts decoded WAV-ordered channels (as produced by `filmcraft_ac3`) into interleaved
/// samples in the Opus layout's channel order.
fn push_interleaved(
    out: &mut Vec<f32>,
    chans: &[Vec<f32>],
    src_layout: SourceLayout,
    layout: &OpusLayout,
) {
    let n = chans.first().map_or(0, Vec::len);
    let src = (src_layout.acmod, src_layout.lfeon, chans.len());
    for i in 0..n {
        match (layout.channels, src) {
            // WAV L R C LFE BL BR SL SR → Vorbis L C R SL SR BL BR LFE
            (8, (ACMOD_7_1, true, 8)) => {
                for idx in [0, 2, 1, 6, 7, 4, 5, 3] {
                    out.push(chans[idx][i]);
                }
            }
            // 5.1 or 5.0 inside a 7.1 output (a trailer before a 7.1 film): surrounds on the
            // sides, silent backs (and LFE).
            (8, (7, true, 6)) => {
                let s = |idx: usize| chans[idx][i];
                out.extend_from_slice(&[s(0), s(2), s(1), s(4), s(5), 0.0, 0.0, s(3)]);
            }
            (8, (7, false, 5)) => {
                let s = |idx: usize| chans[idx][i];
                out.extend_from_slice(&[s(0), s(2), s(1), s(3), s(4), 0.0, 0.0, 0.0]);
            }
            // WAV L R C LFE Ls Rs → Vorbis L C R Ls Rs LFE
            (6, (7, true, 6)) => {
                for idx in [0, 2, 1, 4, 5, 3] {
                    out.push(chans[idx][i]);
                }
            }
            // WAV L R C Ls Rs → Vorbis L C R Ls Rs
            (5, (7, false, 5)) => {
                for idx in [0, 2, 1, 3, 4] {
                    out.push(chans[idx][i]);
                }
            }
            (1, (1, _, _)) => out.push(chans[0][i]),
            (2, (_, _, 1)) => {
                out.push(chans[0][i]);
                out.push(chans[0][i]);
            }
            (2, (0 | 2, false, 2)) => {
                out.push(chans[0][i]);
                out.push(chans[1][i]);
            }
            // Any other combination, including a layout change in the middle of the stream
            // (a 2.0 trailer before a 5.1 film): fold to stereo, then place it in the output
            // layout so the interleaving always has `layout.channels` samples per frame.
            _ => {
                let (l, r) = downmix_stereo(chans, src_layout, i);
                match layout.channels {
                    1 => out.push(0.5 * (l + r)),
                    2 => out.extend_from_slice(&[l, r]),
                    5 => out.extend_from_slice(&[l, 0.0, r, 0.0, 0.0]),
                    8 => out.extend_from_slice(&[l, 0.0, r, 0.0, 0.0, 0.0, 0.0, 0.0]),
                    _ => out.extend_from_slice(&[l, 0.0, r, 0.0, 0.0, 0.0]),
                }
            }
        }
    }
}

/// Converts decoded WAV-ordered channels into interleaved samples in standard WAV channel order
/// (`L R C LFE BL BR SL SR` for 7.1, `L R C LFE Ls Rs` for 5.1, `L R C Ls Rs` for 5.0, `L R` for
/// 2.0, `C` for 1.0) — the order expected by `rusty_aac::AacEncoder`, `rusty_flac::Encoder` and
/// LPCM players.
fn push_interleaved_wav(
    out: &mut Vec<f32>,
    chans: &[Vec<f32>],
    src_layout: SourceLayout,
    target_channels: u8,
) {
    let n = chans.first().map_or(0, Vec::len);
    let src = (src_layout.acmod, src_layout.lfeon, chans.len());
    for i in 0..n {
        match (target_channels, src) {
            // WAV L R C LFE BL BR SL SR
            (8, (ACMOD_7_1, true, 8)) => {
                for chan in chans.iter().take(8) {
                    out.push(chan[i]);
                }
            }
            // 5.1 or 5.0 inside a 7.1 output: surrounds on the sides, silent backs (and LFE).
            (8, (7, true, 6)) => {
                let s = |idx: usize| chans[idx][i];
                out.extend_from_slice(&[s(0), s(1), s(2), s(3), 0.0, 0.0, s(4), s(5)]);
            }
            (8, (7, false, 5)) => {
                let s = |idx: usize| chans[idx][i];
                out.extend_from_slice(&[s(0), s(1), s(2), 0.0, 0.0, 0.0, s(3), s(4)]);
            }
            // WAV L R C LFE Ls Rs
            (6, (7, true, 6)) => {
                for chan in chans.iter().take(6) {
                    out.push(chan[i]);
                }
            }
            // WAV L R C Ls Rs
            (5, (7, false, 5)) => {
                for chan in chans.iter().take(5) {
                    out.push(chan[i]);
                }
            }
            (1, (1, _, _)) => out.push(chans[0][i]),
            (2, (_, _, 1)) => {
                out.push(chans[0][i]);
                out.push(chans[0][i]);
            }
            (2, (0 | 2, false, 2)) => {
                out.push(chans[0][i]);
                out.push(chans[1][i]);
            }
            _ => {
                let (l, r) = downmix_stereo(chans, src_layout, i);
                match target_channels {
                    1 => out.push(0.5 * (l + r)),
                    2 => out.extend_from_slice(&[l, r]),
                    5 => out.extend_from_slice(&[l, r, 0.0, 0.0, 0.0]),
                    8 => out.extend_from_slice(&[l, r, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
                    _ => out.extend_from_slice(&[l, r, 0.0, 0.0, 0.0, 0.0]),
                }
            }
        }
    }
}

/// ITU-R BS.775 stereo downmix of a WAV-ordered layout (`L R [C] [LFE] [S | Ls Rs]`, as
/// produced by `filmcraft_ac3`); the LFE is dropped.
fn downmix_stereo(chans: &[Vec<f32>], src: SourceLayout, i: usize) -> (f32, f32) {
    const K: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let l = chans[0][i];
    let r = chans.get(1).map_or(l, |c| c[i]);
    let mut idx = 2;
    let c = if src.has_center() {
        idx += 1;
        chans.get(idx - 1).map_or(0.0, |c| c[i])
    } else {
        0.0
    };
    if src.lfeon {
        idx += 1;
    }
    let (sl, sr) = match src.surrounds() {
        1 => {
            let s = chans.get(idx).map_or(0.0, |c| c[i]);
            (K * s, K * s)
        }
        2 => (
            chans.get(idx).map_or(0.0, |c| c[i]),
            chans.get(idx + 1).map_or(0.0, |c| c[i]),
        ),
        _ => (0.0, 0.0),
    };
    let norm = 1.0 / (1.0 + K + if src.surrounds() > 0 { K } else { 0.0 });
    (
        ((l + K * c + K * sl) * norm).clamp(-1.0, 1.0),
        ((r + K * c + K * sr) * norm).clamp(-1.0, 1.0),
    )
}

/// `acmod` of a 7.1 source (8 planes in WAV order `L R C LFE BL BR SL SR`). AC-3 itself stops at
/// 7 (3/2), so 8 is free; a 7.1 layout is folded to 5.1 before any code that reads `acmod`
/// as AC-3 ([`fit_to_output`]).
const ACMOD_7_1: u8 = 8;

/// AC-3 audio coding mode of a decoded frame ([`ACMOD_7_1`] for 7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SourceLayout {
    acmod: u8,
    lfeon: bool,
}

impl SourceLayout {
    fn has_center(self) -> bool {
        matches!(self.acmod, 3 | 5 | 7 | ACMOD_7_1)
    }

    fn surrounds(self) -> usize {
        match self.acmod {
            4 | 5 => 1,
            6 | 7 => 2,
            ACMOD_7_1 => 4,
            _ => 0,
        }
    }
}

/// Folds a 7.1 source (WAV `L R C LFE BL BR SL SR`) into 5.1 (`L R C LFE Ls Rs`), each side
/// and back pair summed at -3 dB, unless the output keeps 7.1.
fn fit_to_output(
    chans: Vec<Vec<f32>>,
    layout: SourceLayout,
    out_channels: u8,
) -> (Vec<Vec<f32>>, SourceLayout) {
    if layout.acmod != ACMOD_7_1 || out_channels == 8 || chans.len() != 8 {
        return (chans, layout);
    }
    const K: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let mut planes = chans.into_iter();
    let mut next = || planes.next().unwrap_or_default();
    let (l, r, c, lfe) = (next(), next(), next(), next());
    let (bl, br, sl, sr) = (next(), next(), next(), next());
    let fold = |back: Vec<f32>, side: Vec<f32>| -> Vec<f32> {
        back.iter().zip(&side).map(|(&b, &s)| K * (b + s)).collect()
    };
    (
        vec![l, r, c, lfe, fold(bl, sl), fold(br, sr)],
        SourceLayout {
            acmod: 7,
            lfeon: true,
        },
    )
}

/// Pure-Rust stateful Night Mode / Clear Dialogue DSP (`CAR-89`):
/// linked stereo Dynamic Range Compression (DRC) with soft knee + makeup gain + soft limiter.
///
/// Designed for 48 kHz stereo PCM (`f32` in `[-1.0, 1.0]`):
/// - Attack ~5 ms, release ~120 ms (linked stereo envelope so imaging never shifts)
/// - Threshold `-18 dBFS`, ratio `4:1`, soft knee `6 dB`
/// - Makeup gain `+4 dB` (lifts quiet whispers/dialogue)
/// - Soft `tanh` ceiling limiter at `-1 dBFS` (prevents clipping on explosions/transients)
#[derive(Debug, Clone)]
pub struct NightModeDsp {
    envelope: f32,
    attack_coeff: f32,
    release_coeff: f32,
    threshold_db: f32,
    ratio: f32,
    knee_db: f32,
    makeup_linear: f32,
    limiter_ceiling: f32,
}

impl Default for NightModeDsp {
    fn default() -> Self {
        Self::new()
    }
}

impl NightModeDsp {
    /// Creates a new Night Mode DSP processor tuned for 48 kHz stereo audio.
    #[must_use]
    pub fn new() -> Self {
        let sr = OPUS_SAMPLE_RATE as f32;
        Self {
            envelope: 0.0,
            attack_coeff: (-1.0_f32 / (0.005 * sr)).exp(),
            release_coeff: (-1.0_f32 / (0.120 * sr)).exp(),
            threshold_db: -18.0,
            ratio: 4.0,
            knee_db: 6.0,
            makeup_linear: 10.0_f32.powf(4.0 / 20.0), // +4.0 dB
            limiter_ceiling: 10.0_f32.powf(-1.0 / 20.0), // -1.0 dBFS (~0.891)
        }
    }

    /// Processes a single stereo sample pair `(l, r)` through the DRC and soft limiter.
    #[must_use]
    pub fn process_stereo_sample(&mut self, l: f32, r: f32) -> (f32, f32) {
        let l = if l.is_finite() { l } else { 0.0 };
        let r = if r.is_finite() { r } else { 0.0 };

        // Linked stereo peak detector so L/R balance stays rock-solid.
        let peak = l.abs().max(r.abs());
        let coeff = if peak > self.envelope {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.envelope = coeff * self.envelope + (1.0 - coeff) * peak;

        // Soft-knee gain computer in dB.
        let gain_linear = if self.envelope > 1.0e-6 {
            let level_db = 20.0 * self.envelope.log10();
            let half_knee = self.knee_db * 0.5;
            let slope = 1.0 - (1.0 / self.ratio);
            let reduction_db = if level_db <= self.threshold_db - half_knee {
                0.0
            } else if level_db >= self.threshold_db + half_knee {
                (level_db - self.threshold_db) * slope
            } else {
                let x = level_db - self.threshold_db + half_knee;
                slope * x * x / (2.0 * self.knee_db)
            };
            10.0_f32.powf(-reduction_db / 20.0) * self.makeup_linear
        } else {
            self.makeup_linear
        };

        (
            self.soft_limit(l * gain_linear),
            self.soft_limit(r * gain_linear),
        )
    }

    /// Processes an interleaved stereo PCM buffer in place.
    pub fn process_buffer(&mut self, interleaved_stereo: &mut [f32]) {
        for pair in interleaved_stereo.as_chunks_mut::<2>().0 {
            let (l, r) = self.process_stereo_sample(pair[0], pair[1]);
            pair[0] = l;
            pair[1] = r;
        }
    }

    /// Smooth `tanh` soft-knee limiter capping output strictly within `[-ceiling, +ceiling]`.
    fn soft_limit(&self, sample: f32) -> f32 {
        let ceiling = self.limiter_ceiling;
        let knee_start = ceiling * 0.75;
        let abs = sample.abs();
        if abs <= knee_start {
            sample
        } else {
            let headroom = ceiling - knee_start;
            let excess = (abs - knee_start) / headroom;
            let shaped = knee_start + headroom * excess.tanh();
            sample.signum() * shaped.min(ceiling)
        }
    }
}

/// Center-boost stereo downmix for Night Mode (`CAR-89`).
///
/// For multi-channel surround (`>= 3` channels, WAV order `L R [C] [LFE] [S | Ls Rs]`):
/// - Boosts the Center (dialogue) channel by `+4.5 dB` (`~1.68×` power) relative to L/R
/// - Attenuates Surrounds (`-6 dB` relative to L/R) so ambient effects don't mask speech
/// - Attenuates LFE (`-12 dB` folded into L/R, i.e. `-6 dB` below surrounds) to tame explosions
///
/// For stereo (`2` channels) or mono (`1` channel), passes through phase-coherently for DRC.
fn downmix_night_mode(chans: &[Vec<f32>], src: SourceLayout, i: usize) -> (f32, f32) {
    if chans.len() == 1 {
        let m = chans[0][i];
        return (m, m);
    }
    if chans.len() == 2 && !src.has_center() {
        return (chans[0][i], chans[1][i]);
    }

    const K: f32 = std::f32::consts::FRAC_1_SQRT_2;
    // +4.5 dB center boost (10^(4.5/20) ≈ 1.6788), folded equally into L and R at K * boost.
    const CENTER_BOOST: f32 = 1.678_804;
    const CENTER_COEFF: f32 = K * CENTER_BOOST;
    // Surrounds attenuated to -6 dB relative to fronts.
    const SURROUND_COEFF: f32 = 0.5;
    // LFE heavily tamed (-12 dB power) so explosions stay controlled.
    const LFE_COEFF: f32 = K * 0.25;

    let l = chans[0][i];
    let r = chans.get(1).map_or(l, |c| c[i]);
    let mut idx = 2;
    let c = if src.has_center() {
        idx += 1;
        chans.get(idx - 1).map_or(0.0, |c| c[i])
    } else {
        0.0
    };
    let lfe = if src.lfeon {
        idx += 1;
        chans.get(idx - 1).map_or(0.0, |c| c[i])
    } else {
        0.0
    };
    let (sl, sr) = match src.surrounds() {
        1 => {
            let s = chans.get(idx).map_or(0.0, |c| c[i]);
            (K * s, K * s)
        }
        2 => (
            chans.get(idx).map_or(0.0, |c| c[i]),
            chans.get(idx + 1).map_or(0.0, |c| c[i]),
        ),
        _ => (0.0, 0.0),
    };

    // Keep nominal level well-scaled before DRC + makeup gain.
    let norm = 1.0
        / (1.0
            + K
            + if src.surrounds() > 0 {
                SURROUND_COEFF
            } else {
                0.0
            });
    let out_l = (l + CENTER_COEFF * c + SURROUND_COEFF * sl + LFE_COEFF * lfe) * norm;
    let out_r = (r + CENTER_COEFF * c + SURROUND_COEFF * sr + LFE_COEFF * lfe) * norm;
    (out_l, out_r)
}

/// Appends Night Mode center-boosted stereo samples to `out`.
fn push_night_mode_stereo(out: &mut Vec<f32>, chans: &[Vec<f32>], src_layout: SourceLayout) {
    let n = chans.first().map_or(0, Vec::len);
    for i in 0..n {
        let (l, r) = downmix_night_mode(chans, src_layout, i);
        out.push(l);
        out.push(r);
    }
}

/// Range of source audio a segment needs for Opus, in milliseconds `[start, end)`.
#[must_use]
pub fn source_window_ms(start_ms: u64, end_ms: u64) -> (u64, u64) {
    source_window_ms_for_codec(start_ms, end_ms, AudioOutputCodec::Opus)
}

/// Range of source audio a segment needs for `codec`, in milliseconds `[start, end)`.
#[must_use]
pub fn source_window_ms_for_codec(
    start_ms: u64,
    end_ms: u64,
    codec: AudioOutputCodec,
) -> (u64, u64) {
    let frame_samples = codec.frame_samples();
    let warmup_frames = match codec {
        AudioOutputCodec::Opus => WARMUP_PACKETS,
        AudioOutputCodec::Aac => AAC_WARMUP_FRAMES,
        AudioOutputCodec::Flac | AudioOutputCodec::Lpcm => 0,
    };
    let first_packet = (start_ms * 48).div_ceil(frame_samples);
    let warm_start = first_packet.saturating_sub(warmup_frames) * frame_samples / 48;
    (
        warm_start.saturating_sub(READ_MARGIN_MS),
        end_ms.saturating_add(READ_MARGIN_MS),
    )
}

/// Maximum samples per channel in a single Opus packet (120 ms at 48 kHz).
const MAX_OPUS_PACKET_SAMPLES: usize = 5760;

/// Source audio track metadata used to initialize the pure-Rust decoder backend.
#[derive(Debug, Clone)]
pub struct AudioSourceConfig {
    pub codec: MkvCodec,
    pub codec_private: Vec<u8>,
    pub sample_rate: u32,
    pub channels: u16,
    pub bit_depth: Option<u16>,
    /// Timestamp of the track's first frame, for codecs whose frames do not last a whole number
    /// of milliseconds (DTS: 512 samples, TrueHD: 1/1200 s, AAC: 1024 samples) and lossless
    /// sources. Matroska rounds their timestamps to the millisecond, so a segment anchored on
    /// its first frame's timestamp could start up to half a millisecond off and click against
    /// its neighbour. With an origin, each frame's position is snapped to the exact frame grid
    /// that starts there.
    pub timeline_origin_ns: Option<u64>,
    /// Matroska `CodecDelay` of the track, in nanoseconds: the encoder's priming samples at
    /// the start of the decoded audio (256 for AC-3 / E-AC-3, 1024 for AAC, Opus's pre-skip).
    /// Every frame plays this much before its timestamp, and the audio that falls before 0 is
    /// dropped, or the converted sound would lag the picture by as much (CAR-285).
    pub codec_delay_ns: u64,
}

/// Multi-codec pure-Rust audio decoder backend (`CAR-89`).
enum AudioDecoderBackend {
    /// AC-3 / E-AC-3 via `filmcraft-ac3`.
    Ac3(Box<filmcraft_ac3::Decoder>),
    /// DTS Core (also the core of DTS-HD MA / DTS:X) via `oxideav-dts`.
    Dts(Box<DtsCoreBackend>),
    /// Dolby TrueHD via `truehd`.
    TrueHd(Box<TrueHdBackend>),
    /// AAC (1..=8 ch LC / Main / HE-AAC v1/v2 / PCE) via `rusty_aac`.
    Aac {
        decoder: Box<rusty_aac::AacDecoder>,
        asc: Vec<u8>,
    },
    /// FLAC, ALAC, MP3, Vorbis, PCM via `symphonia`.
    Symphonia {
        decoder: Box<dyn AudioDecoder>,
        planar_scratch: Vec<Vec<f32>>,
        /// Where each channel of the WAV order is in the file, when it has its own order.
        channel_order: Vec<u8>,
    },
    /// Opus via `opus-pure` multistream decoder.
    Opus {
        decoder: OpusMSDecoder,
        channels: usize,
        interleaved_scratch: Vec<f32>,
    },
}

impl AudioDecoderBackend {
    fn new(source: &AudioSourceConfig) -> CaramelResult<Self> {
        match source.codec {
            MkvCodec::Ac3 | MkvCodec::Eac3 => {
                Ok(Self::Ac3(Box::new(filmcraft_ac3::Decoder::new())))
            }
            MkvCodec::Dts => Ok(Self::Dts(Box::default())),
            MkvCodec::TrueHd => Ok(Self::TrueHd(Box::new(TrueHdBackend::new(source.channels)?))),
            MkvCodec::Aac => {
                let sr = if source.sample_rate > 0 {
                    source.sample_rate
                } else {
                    OPUS_SAMPLE_RATE
                };
                let ch = source.channels.max(1);
                let asc = if source.codec_private.len() >= 2 {
                    source.codec_private.clone()
                } else {
                    rusty_aac::audio_specific_config_bytes(sr, ch)
                };
                let decoder = rusty_aac::AacDecoder::with_config_bytes(&asc).map_err(|err| {
                    CaramelError::Internal(format!("AAC decoder setup failed: {err}"))
                })?;
                Ok(Self::Aac {
                    decoder: Box::new(decoder),
                    asc,
                })
            }
            MkvCodec::Opus => {
                let (channels, mapping_family) =
                    parse_opus_config(&source.codec_private, source.channels);
                let decoder = OpusMSDecoder::new(OPUS_SAMPLE_RATE as i32, channels, mapping_family)
                    .map_err(|err| {
                        CaramelError::Internal(format!("Opus decoder setup failed: {err:?}"))
                    })?;
                Ok(Self::Opus {
                    decoder,
                    channels,
                    interleaved_scratch: vec![0.0; MAX_OPUS_PACKET_SAMPLES * channels],
                })
            }
            MkvCodec::Flac
            | MkvCodec::Mp1
            | MkvCodec::Mp2
            | MkvCodec::Mp3
            | MkvCodec::Vorbis
            | MkvCodec::Alac
            | MkvCodec::PcmIntLe
            | MkvCodec::PcmIntBe
            | MkvCodec::PcmFloatLe
            | MkvCodec::PcmFloatBe
            | MkvCodec::PcmS8
            | MkvCodec::PcmALaw
            | MkvCodec::PcmMuLaw => {
                let params = build_symphonia_params(source)?;
                let decoder = symphonia::default::get_codecs()
                    .make_audio_decoder(&params, &AudioDecoderOptions::default())
                    .map_err(|err| {
                        CaramelError::Internal(format!(
                            "Symphonia decoder setup failed for {:?}: {err}",
                            source.codec
                        ))
                    })?;
                Ok(Self::Symphonia {
                    decoder,
                    planar_scratch: Vec::new(),
                    channel_order: if source.codec.is_pcm() {
                        source.codec_private.clone()
                    } else {
                        Vec::new()
                    },
                })
            }
            _ => Err(CaramelError::Validation(format!(
                "unsupported audio codec for pure-Rust transcoding: {:?}",
                source.codec
            ))),
        }
    }

    /// Decodes one container packet into `(wav_ordered_planar_channels, layout, sample_rate)`.
    fn decode_packet(&mut self, data: &[u8]) -> Option<(Vec<Vec<f32>>, SourceLayout, u32)> {
        match self {
            Self::Ac3(decoder) => decode_ac3_access_unit(decoder, data),
            Self::Dts(backend) => backend.decode(data),
            Self::TrueHd(backend) => backend.decode(data),
            Self::Aac { decoder, asc } => {
                let decoded = match decoder.decode(data, None) {
                    Ok(d) => d,
                    Err(_) => {
                        if let Ok(fresh) = rusty_aac::AacDecoder::with_config_bytes(asc) {
                            **decoder = fresh;
                        }
                        return None;
                    }
                };
                let channels = usize::from(decoded.channels.max(1));
                let frames = decoded.frames();
                if frames == 0 {
                    return None;
                }
                let mut planes = vec![Vec::with_capacity(frames); channels];
                for row in decoded.samples.chunks_exact(channels) {
                    for (plane, &sample) in planes.iter_mut().zip(row.iter()) {
                        plane.push(sample);
                    }
                }
                aac_61_to_wav_order(&mut planes);
                let (chans, layout) = normalize_symphonia_channels(
                    &planes,
                    &symphonia_channels_for_count(decoded.channels),
                );
                Some((chans, layout, decoded.sample_rate))
            }
            Self::Symphonia {
                decoder,
                planar_scratch,
                channel_order,
            } => {
                let pkt =
                    PacketRef::new(0, SymphoniaTimestamp::ZERO, SymphoniaDuration::ZERO, data);
                let decoded = match decoder.decode_ref(&pkt) {
                    Ok(buf) => buf,
                    Err(_) => {
                        decoder.reset();
                        return None;
                    }
                };
                if decoded.is_empty() {
                    return None;
                }
                let spec = decoded.spec().clone();
                let sr = spec.rate();
                decoded.copy_to_vecs_planar::<f32>(planar_scratch);
                if channel_order.len() == planar_scratch.len() {
                    *planar_scratch = channel_order
                        .iter()
                        .map(|&i| planar_scratch.get(usize::from(i)).cloned())
                        .collect::<Option<_>>()?;
                }
                let (chans, layout) = normalize_symphonia_channels(planar_scratch, spec.channels());
                Some((chans, layout, sr))
            }
            Self::Opus {
                decoder,
                channels,
                interleaved_scratch,
            } => {
                let samples =
                    match decoder.decode(data, MAX_OPUS_PACKET_SAMPLES, interleaved_scratch) {
                        Ok(n) if n > 0 => n,
                        _ => {
                            let _ = decoder.reset_state();
                            return None;
                        }
                    };
                let (chans, layout) = deinterleave_opus_to_wav(
                    &interleaved_scratch[..samples * *channels],
                    *channels,
                );
                Some((chans, layout, OPUS_SAMPLE_RATE))
            }
        }
    }
}

/// Full scale of the DTS Core decoder's `i32` output (same as FFmpeg's `s32`).
const DTS_FULL_SCALE: f32 = 2_147_483_648.0;
/// Full scale of the TrueHD decoder's `i32` output (24-bit samples).
const TRUEHD_FULL_SCALE: f32 = 8_388_608.0;

/// DTS Core decoder. Matroska `A_DTS` blocks hold one Core frame, followed in DTS-HD MA and
/// DTS:X by an extension substream that is skipped: only the backward-compatible 5.1 Core is
/// decoded. The decoder keeps its filter state from frame to frame and is rebuilt when the
/// channel count changes.
#[derive(Default)]
struct DtsCoreBackend {
    decoder: Option<oxideav_dts::CoreStreamDecoder>,
}

impl DtsCoreBackend {
    fn decode(&mut self, packet: &[u8]) -> Option<(Vec<Vec<f32>>, SourceLayout, u32)> {
        let core = crate::remux::dts::extract_dts_core(packet)?;
        let info = crate::remux::dts::parse_core_header(core)?;
        let header = oxideav_dts::parse_frame_header(core).ok()?;
        let primary = usize::from(header.channel_count()?);
        let (order, layout) = dts_wav_order(info.amode, info.lfe_present)?;
        let samples = info.samples_per_frame as usize;
        if self
            .decoder
            .as_ref()
            .is_none_or(|d| d.channel_count() != primary)
        {
            self.decoder = Some(oxideav_dts::CoreStreamDecoder::new(primary));
        }
        let decoder = self.decoder.as_mut()?;
        let decoded = decoder.decode_frame(core, &header).ok().and_then(|planes| {
            let lfe = decoder.take_last_lfe_pcm();
            (planes.len() == primary).then_some((planes, lfe))
        });
        let Some((mut planes, lfe)) = decoded else {
            // Corrupt frame: silence of the right length keeps the timeline, and the filter
            // state starts over.
            self.decoder = None;
            return Some((
                vec![vec![0.0; samples]; order.len()],
                layout,
                info.sample_rate,
            ));
        };
        if layout.lfeon {
            planes.push(lfe);
        }
        // The downmix indexes every plane up to the first one's length.
        let length = planes.first().map_or(samples, Vec::len);
        for plane in &mut planes {
            plane.resize(length, 0);
        }
        let chans = order
            .iter()
            .map(|&i| {
                planes.get(i).map_or_else(
                    || vec![0.0; samples],
                    |p| p.iter().map(|&v| v as f32 / DTS_FULL_SCALE).collect(),
                )
            })
            .collect();
        Some((chans, layout, info.sample_rate))
    }
}

/// For a DTS `AMODE` (ETSI TS 102 114 Table 5-4), the decoder planes to take, in WAV order
/// (`L R [C] [LFE] [surrounds]`), and the matching AC-3 style layout. The decoder emits the
/// primary channels in transmission order, then the LFE plane, which is pushed last.
/// Arrangements beyond 5 channels (`AMODE` > 9) return `None`.
fn dts_wav_order(amode: u8, lfe: bool) -> Option<(Vec<usize>, SourceLayout)> {
    let (mut order, acmod, lfe_at): (Vec<usize>, u8, usize) = match amode {
        0 => (vec![0], 1, 1),             // C
        1..=4 => (vec![0, 1], 2, 2),      // A B / L R / L+R L-R / Lt Rt
        5 => (vec![1, 2, 0], 3, 3),       // C L R
        6 => (vec![0, 1, 2], 4, 2),       // L R S
        7 => (vec![1, 2, 0, 3], 5, 3),    // C L R S
        8 => (vec![0, 1, 2, 3], 6, 2),    // L R SL SR
        9 => (vec![1, 2, 0, 3, 4], 7, 3), // C L R SL SR
        _ => return None,
    };
    let primary = order.len();
    if lfe {
        order.insert(lfe_at, primary);
    }
    Some((order, SourceLayout { acmod, lfeon: lfe }))
}

/// Dolby TrueHD decoder. A track the container calls 7.1 (or Atmos, which carries a 7.1 bed)
/// decodes its 8-channel presentation; a stream without one falls back to its highest, the
/// 6-channel one. Other surround tracks decode the 6-channel presentation, stereo streams their
/// 2-channel one. Decoding starts at the first major sync, a few milliseconds into a segment's
/// warm-up audio.
struct TrueHdBackend {
    decoder: truehd::process::stream::StreamDecoder,
}

impl TrueHdBackend {
    fn new(container_channels: u16) -> CaramelResult<Self> {
        let presentation = match container_channels {
            7.. => 2,
            3..=6 => 1,
            _ => 0,
        };
        let decoder = truehd::process::stream::StreamDecoder::for_presentation(presentation)
            .map_err(|err| CaramelError::Internal(format!("TrueHD decoder setup failed: {err}")))?;
        Ok(Self { decoder })
    }

    fn decode(&mut self, packet: &[u8]) -> Option<(Vec<Vec<f32>>, SourceLayout, u32)> {
        let frames = match self.decoder.push_bytes(packet) {
            Ok(frames) => frames,
            Err(_) => {
                // An error is final until `reset`: start again at the next major sync.
                self.decoder.reset();
                return None;
            }
        };
        let mut planes: Vec<Vec<f32>> = Vec::new();
        let mut labels = Vec::new();
        let mut sample_rate = 0;
        for frame in &frames {
            // Only one presentation is asked for. A stream that lacks it decodes its highest
            // one instead, in that one's own slot (a 5.1 stream the container calls 7.1):
            // take whichever came out, not the slot that was asked for.
            let Some(presentation) = frame.presentations.iter().last() else {
                continue;
            };
            let decoded = presentation.decoded;
            if decoded.is_duplicate || decoded.channel_count == 0 {
                continue;
            }
            let channels = decoded.channel_count.min(16);
            if planes.len() != channels {
                labels.clone_from(&decoded.channel_labels);
                // First access unit, or a layout change inside this packet: keep the latest.
                planes = vec![Vec::with_capacity(decoded.sample_length * frames.len()); channels];
            }
            sample_rate = decoded.sampling_frequency;
            let length = decoded.sample_length.min(decoded.pcm_data.len());
            for row in &decoded.pcm_data[..length] {
                for (plane, &sample) in planes.iter_mut().zip(row.iter()) {
                    plane.push(sample as f32 / TRUEHD_FULL_SCALE);
                }
            }
        }
        if planes.first().is_none_or(Vec::is_empty) {
            return None;
        }
        if let Some((order, acmod)) = truehd_wav_order(&labels)
            && order.len() == planes.len()
        {
            let chans: Vec<Vec<f32>> = order
                .iter()
                .map(|&i| std::mem::take(&mut planes[i]))
                .collect();
            if chans.len() == 7 {
                let (chans, layout) = upmix_6_1(chans);
                return Some((chans, layout, sample_rate));
            }
            return Some((chans, SourceLayout { acmod, lfeon: true }, sample_rate));
        }
        let count = u16::try_from(planes.len()).unwrap_or(2);
        let (chans, layout) =
            normalize_symphonia_channels(&planes, &symphonia_channels_for_count(count));
        Some((chans, layout, sample_rate))
    }
}

/// For the channel labels of a decoded TrueHD presentation, the planes to take in WAV order and
/// the layout: 5.1 (`L R C LFE Ls Rs`), 6.1 (`L R C LFE BC SL SR`, its back centre `Cb`,
/// spread to 7.1 by the caller) and 7.1, where TrueHD's `Ls Rs` are the side pair and `Lb Rb`
/// the back pair (WAV `L R C LFE BL BR SL SR`). Any other set returns `None` and keeps the
/// channel-count rules.
fn truehd_wav_order(labels: &[truehd::structs::channel::ChannelLabel]) -> Option<(Vec<usize>, u8)> {
    use truehd::structs::channel::ChannelLabel as L;
    let (wanted, acmod): (&[L], u8) = match labels.len() {
        6 => (&[L::L, L::R, L::C, L::LFE, L::Ls, L::Rs], 7),
        7 => (&[L::L, L::R, L::C, L::LFE, L::Cb, L::Ls, L::Rs], ACMOD_7_1),
        8 => (
            &[L::L, L::R, L::C, L::LFE, L::Lb, L::Rb, L::Ls, L::Rs],
            ACMOD_7_1,
        ),
        _ => return None,
    };
    let order = wanted
        .iter()
        .map(|w| labels.iter().position(|l| l == w))
        .collect::<Option<Vec<usize>>>()?;
    Some((order, acmod))
}

/// Builds Symphonia [`AudioCodecParameters`] for FLAC, ALAC, MP3, Vorbis, or PCM.
fn build_symphonia_params(source: &AudioSourceConfig) -> CaramelResult<AudioCodecParameters> {
    let mut params = AudioCodecParameters::new();
    let sr = if source.sample_rate > 0 {
        source.sample_rate
    } else {
        OPUS_SAMPLE_RATE
    };
    let channels = source.channels.max(1);

    match source.codec {
        MkvCodec::Flac => {
            let streaminfo = extract_flac_streaminfo(&source.codec_private).ok_or_else(|| {
                CaramelError::Validation(
                    "FLAC track is missing valid STREAMINFO metadata in CodecPrivate".into(),
                )
            })?;
            params
                .for_codec(CODEC_ID_FLAC)
                .with_extra_data(streaminfo.to_vec().into_boxed_slice());
            if source.sample_rate > 0 {
                params.with_sample_rate(source.sample_rate);
            }
        }
        MkvCodec::Alac => {
            let cookie = alac_cookie(&source.codec_private).ok_or_else(|| {
                CaramelError::Validation("ALAC track has no readable configuration".into())
            })?;
            params
                .for_codec(CODEC_ID_ALAC)
                .with_extra_data(cookie.into());
        }
        MkvCodec::Mp3 => {
            params.for_codec(CODEC_ID_MP3).with_sample_rate(sr);
        }
        MkvCodec::Mp1 | MkvCodec::Mp2 => {
            params
                .for_codec(if source.codec == MkvCodec::Mp1 {
                    CODEC_ID_MP1
                } else {
                    CODEC_ID_MP2
                })
                .with_sample_rate(sr)
                .with_channels(symphonia_channels_for_count(channels));
        }
        MkvCodec::Vorbis => {
            if source.codec_private.is_empty() {
                return Err(CaramelError::Validation(
                    "Vorbis track is missing Xiph-laced headers in CodecPrivate".into(),
                ));
            }
            params
                .for_codec(CODEC_ID_VORBIS)
                .with_extra_data(source.codec_private.clone().into_boxed_slice());
        }
        MkvCodec::PcmIntLe => {
            let codec_id = match source.bit_depth.unwrap_or(16) {
                8 => CODEC_ID_PCM_U8,
                16 => CODEC_ID_PCM_S16LE,
                24 => CODEC_ID_PCM_S24LE,
                32 => CODEC_ID_PCM_S32LE,
                other => {
                    return Err(CaramelError::Validation(format!(
                        "unsupported little-endian PCM bit depth: {other}"
                    )));
                }
            };
            params
                .for_codec(codec_id)
                .with_sample_rate(sr)
                .with_channels(symphonia_channels_for_count(channels));
        }
        MkvCodec::PcmIntBe => {
            let codec_id = match source.bit_depth.unwrap_or(16) {
                8 => CODEC_ID_PCM_U8,
                16 => CODEC_ID_PCM_S16BE,
                24 => CODEC_ID_PCM_S24BE,
                32 => CODEC_ID_PCM_S32BE,
                other => {
                    return Err(CaramelError::Validation(format!(
                        "unsupported big-endian PCM bit depth: {other}"
                    )));
                }
            };
            params
                .for_codec(codec_id)
                .with_sample_rate(sr)
                .with_channels(symphonia_channels_for_count(channels));
        }
        MkvCodec::PcmFloatLe
        | MkvCodec::PcmFloatBe
        | MkvCodec::PcmS8
        | MkvCodec::PcmALaw
        | MkvCodec::PcmMuLaw => {
            let codec_id = match (&source.codec, source.bit_depth) {
                (MkvCodec::PcmS8, _) => CODEC_ID_PCM_S8,
                (MkvCodec::PcmALaw, _) => CODEC_ID_PCM_ALAW,
                (MkvCodec::PcmMuLaw, _) => CODEC_ID_PCM_MULAW,
                (MkvCodec::PcmFloatBe, Some(64)) => CODEC_ID_PCM_F64BE,
                (MkvCodec::PcmFloatBe, _) => CODEC_ID_PCM_F32BE,
                (_, Some(64)) => CODEC_ID_PCM_F64LE,
                _ => CODEC_ID_PCM_F32LE,
            };
            params
                .for_codec(codec_id)
                .with_sample_rate(sr)
                .with_channels(symphonia_channels_for_count(channels));
        }
        _ => {
            return Err(CaramelError::Validation(format!(
                "codec {:?} is not handled by Symphonia backend",
                source.codec
            )));
        }
    }

    Ok(params)
}

/// The `ALACSpecificConfig` at the start of `codec_private` (24 bytes), with the channel layout
/// that may follow it (24 more), as `symphonia` wants it.
fn alac_cookie(codec_private: &[u8]) -> Option<&[u8]> {
    const CONFIG_LEN: usize = 24;
    if codec_private.get(CONFIG_LEN + 4..CONFIG_LEN + 8) == Some(b"chan") {
        return codec_private.get(..2 * CONFIG_LEN);
    }
    codec_private.get(..CONFIG_LEN)
}

/// Extracts the raw 34-byte FLAC `STREAMINFO` body from MKV `CodecPrivate` (`fLaC` + metadata
/// blocks), MP4 `dfLa` payload (metadata blocks), or a bare 34-byte `STREAMINFO` slice.
fn extract_flac_streaminfo(codec_private: &[u8]) -> Option<&[u8]> {
    const STREAMINFO_LEN: usize = 34;
    if codec_private.len() == STREAMINFO_LEN && !codec_private.starts_with(b"fLaC") {
        return Some(codec_private);
    }
    let mut rest = codec_private.strip_prefix(b"fLaC").unwrap_or(codec_private);
    while rest.len() >= 4 {
        let header = rest[0];
        let is_last = (header & 0x80) != 0;
        let block_type = header & 0x7F;
        let block_len =
            (usize::from(rest[1]) << 16) | (usize::from(rest[2]) << 8) | usize::from(rest[3]);
        rest = &rest[4..];
        if rest.len() < block_len {
            return None;
        }
        if block_type == 0 && block_len == STREAMINFO_LEN {
            return Some(&rest[..STREAMINFO_LEN]);
        }
        rest = &rest[block_len..];
        if is_last {
            break;
        }
    }
    None
}

/// Parses `(channels, mapping_family)` from an RFC 7845 `OpusHead` (MKV `A_OPUS`), an ISOBMFF
/// `dOps` box (MP4 `Opus`), or falls back to container channel count.
fn parse_opus_config(codec_private: &[u8], fallback_channels: u16) -> (usize, u8) {
    if codec_private.starts_with(b"OpusHead") && codec_private.len() >= 19 {
        let ch = usize::from(codec_private[9]).max(1);
        let family = codec_private[18];
        return (ch, family);
    }
    if codec_private.len() >= 11 && codec_private[0] == 0 {
        let ch = usize::from(codec_private[1]).max(1);
        let family = codec_private[10];
        return (ch, family);
    }
    let ch = usize::from(fallback_channels.max(1));
    let family = if ch > 2 { 1 } else { 0 };
    (ch, family)
}

/// Builds a Symphonia [`Channels`] descriptor from a channel count (WAVE speaker order).
fn symphonia_channels_for_count(channels: u16) -> Channels {
    match channels {
        1 => Channels::Positioned(Position::FRONT_CENTER),
        2 => Channels::Positioned(Position::FRONT_LEFT | Position::FRONT_RIGHT),
        3 => Channels::Positioned(
            Position::FRONT_LEFT | Position::FRONT_RIGHT | Position::FRONT_CENTER,
        ),
        4 => Channels::Positioned(
            Position::FRONT_LEFT
                | Position::FRONT_RIGHT
                | Position::REAR_LEFT
                | Position::REAR_RIGHT,
        ),
        5 => Channels::Positioned(
            Position::FRONT_LEFT
                | Position::FRONT_RIGHT
                | Position::FRONT_CENTER
                | Position::REAR_LEFT
                | Position::REAR_RIGHT,
        ),
        6 => Channels::Positioned(
            Position::FRONT_LEFT
                | Position::FRONT_RIGHT
                | Position::FRONT_CENTER
                | Position::LFE1
                | Position::REAR_LEFT
                | Position::REAR_RIGHT,
        ),
        8 => Channels::Positioned(
            Position::FRONT_LEFT
                | Position::FRONT_RIGHT
                | Position::FRONT_CENTER
                | Position::LFE1
                | Position::REAR_LEFT
                | Position::REAR_RIGHT
                | Position::SIDE_LEFT
                | Position::SIDE_RIGHT,
        ),
        other => Channels::Discrete(other),
    }
}

/// Normalizes Symphonia planar channels (already in canonical WAVE order for `Positioned`) into
/// WAV-ordered `Vec<Vec<f32>>` + [`SourceLayout`] compatible with [`downmix_night_mode`].
fn normalize_symphonia_channels(
    planes: &[Vec<f32>],
    channels: &Channels,
) -> (Vec<Vec<f32>>, SourceLayout) {
    match planes.len() {
        0 => (
            Vec::new(),
            SourceLayout {
                acmod: 2,
                lfeon: false,
            },
        ),
        1 => (
            vec![planes[0].clone()],
            SourceLayout {
                acmod: 1,
                lfeon: false,
            },
        ),
        2 => (
            vec![planes[0].clone(), planes[1].clone()],
            SourceLayout {
                acmod: 2,
                lfeon: false,
            },
        ),
        3 => (
            planes[..3].to_vec(),
            SourceLayout {
                acmod: 3,
                lfeon: false,
            },
        ),
        4 => {
            let has_center = matches!(
                channels,
                Channels::Positioned(pos) if pos.contains(Position::FRONT_CENTER)
            );
            let acmod = if has_center { 5 } else { 6 };
            (
                planes[..4].to_vec(),
                SourceLayout {
                    acmod,
                    lfeon: false,
                },
            )
        }
        5 => (
            planes[..5].to_vec(),
            SourceLayout {
                acmod: 7,
                lfeon: false,
            },
        ),
        6 => (
            planes[..6].to_vec(),
            SourceLayout {
                acmod: 7,
                lfeon: true,
            },
        ),
        // 6.1 WAVE order: L R C LFE BC SL SR, spread to 7.1 (CAR-278).
        7 => upmix_6_1(planes.to_vec()),
        // ALAC's 7.1 has a pair between the centre and the sides of the screen, where films
        // have a back pair: L R C LFE Lc Rc Ls Rs.
        8 if matches!(
            channels,
            Channels::Positioned(pos) if pos.contains(Position::FRONT_LEFT_CENTER)
        ) =>
        {
            fold_front_centre_pair(planes)
        }
        // 7.1 WAVE order: L R C LFE BL BR SL SR, kept as is ([`fit_to_output`] folds it).
        8 => (
            planes[..8].to_vec(),
            SourceLayout {
                acmod: ACMOD_7_1,
                lfeon: true,
            },
        ),
        _ => (
            vec![planes[0].clone(), planes[1].clone()],
            SourceLayout {
                acmod: 2,
                lfeon: false,
            },
        ),
    }
}

/// Brings a front-wide 7.1 (`L R C LFE Lc Rc Ls Rs`) to 5.1: `Lc` and `Rc` play halfway between
/// the centre and their side, at -3 dB in both so their power is kept.
fn fold_front_centre_pair(planes: &[Vec<f32>]) -> (Vec<Vec<f32>>, SourceLayout) {
    const K: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let mut chans = planes[..4].to_vec();
    for (pair, side) in [(4, 0), (5, 1)] {
        for target in [side, 2] {
            for (out, &sample) in chans[target].iter_mut().zip(&planes[pair]) {
                *out += K * sample;
            }
        }
    }
    chans.extend_from_slice(&planes[6..8]);
    (
        chans,
        SourceLayout {
            acmod: 7,
            lfeon: true,
        },
    )
}

/// `rusty_aac`, like FFmpeg, gives AAC 6.1 (`channelConfiguration` 11, and the usual 6.1
/// program config) as `L R C LFE BL BR BC`, its surround pair on the back positions. Moves the
/// back centre ahead of that pair, into the WAV 6.1 order `L R C LFE BC SL SR` that
/// [`upmix_6_1`] reads. Any other channel count is left as is.
fn aac_61_to_wav_order(planes: &mut [Vec<f32>]) {
    if planes.len() == 7 {
        planes[4..].rotate_right(1);
    }
}

/// Spreads a 6.1 source (WAV `L R C LFE BC SL SR`) to 7.1 (`L R C LFE BL BR SL SR`): the back
/// centre goes to both back channels at -3 dB, so its power is kept and it stays centred. Every
/// later step (7.1 output, the fold to 5.1, the stereo mix) then treats it like any 7.1 source.
fn upmix_6_1(chans: Vec<Vec<f32>>) -> (Vec<Vec<f32>>, SourceLayout) {
    const K: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let mut planes = chans.into_iter();
    let mut next = || planes.next().unwrap_or_default();
    let (l, r, c, lfe, bc, sl, sr) = (next(), next(), next(), next(), next(), next(), next());
    let back: Vec<f32> = bc.iter().map(|&s| K * s).collect();
    (
        vec![l, r, c, lfe, back.clone(), back, sl, sr],
        SourceLayout {
            acmod: ACMOD_7_1,
            lfeon: true,
        },
    )
}

/// De-interleaves Opus multistream output (Vorbis channel order) into WAV-ordered planar channels.
fn deinterleave_opus_to_wav(interleaved: &[f32], channels: usize) -> (Vec<Vec<f32>>, SourceLayout) {
    let frames = interleaved.len().checked_div(channels).unwrap_or(0);
    let mut vorbis = vec![Vec::with_capacity(frames); channels];
    for frame in interleaved.chunks_exact(channels) {
        for (ch, &sample) in frame.iter().enumerate() {
            vorbis[ch].push(sample);
        }
    }
    match channels {
        1 => (
            vorbis,
            SourceLayout {
                acmod: 1,
                lfeon: false,
            },
        ),
        2 => (
            vorbis,
            SourceLayout {
                acmod: 2,
                lfeon: false,
            },
        ),
        // Vorbis 3ch: L C R → WAV L R C
        3 => (
            vec![
                std::mem::take(&mut vorbis[0]),
                std::mem::take(&mut vorbis[2]),
                std::mem::take(&mut vorbis[1]),
            ],
            SourceLayout {
                acmod: 3,
                lfeon: false,
            },
        ),
        // Vorbis 4ch: L R Ls Rs → WAV L R Ls Rs
        4 => (
            vorbis,
            SourceLayout {
                acmod: 6,
                lfeon: false,
            },
        ),
        // Vorbis 5ch: L C R Ls Rs → WAV L R C Ls Rs
        5 => (
            vec![
                std::mem::take(&mut vorbis[0]),
                std::mem::take(&mut vorbis[2]),
                std::mem::take(&mut vorbis[1]),
                std::mem::take(&mut vorbis[3]),
                std::mem::take(&mut vorbis[4]),
            ],
            SourceLayout {
                acmod: 7,
                lfeon: false,
            },
        ),
        // Vorbis 6ch: L C R Ls Rs LFE → WAV L R C LFE Ls Rs
        6 => (
            vec![
                std::mem::take(&mut vorbis[0]),
                std::mem::take(&mut vorbis[2]),
                std::mem::take(&mut vorbis[1]),
                std::mem::take(&mut vorbis[5]),
                std::mem::take(&mut vorbis[3]),
                std::mem::take(&mut vorbis[4]),
            ],
            SourceLayout {
                acmod: 7,
                lfeon: true,
            },
        ),
        // Vorbis 7ch: L C R SL SR BC LFE → WAV L R C LFE BC SL SR, spread to 7.1 (CAR-278)
        7 => upmix_6_1(
            [0, 2, 1, 6, 5, 3, 4]
                .iter()
                .map(|&i| std::mem::take(&mut vorbis[i]))
                .collect(),
        ),
        // Vorbis 8ch: L C R SL SR BL BR LFE → WAV L R C LFE BL BR SL SR
        8 => (
            [0, 2, 1, 7, 5, 6, 3, 4]
                .iter()
                .map(|&i| std::mem::take(&mut vorbis[i]))
                .collect(),
            SourceLayout {
                acmod: ACMOD_7_1,
                lfeon: true,
            },
        ),
        _ => (
            vec![
                std::mem::take(&mut vorbis[0]),
                std::mem::take(&mut vorbis[1]),
            ],
            SourceLayout {
                acmod: 2,
                lfeon: false,
            },
        ),
    }
}

/// Lowest and highest sample rate a source may declare: 7,350 Hz is the lowest AAC rate,
/// 192 kHz the highest of TrueHD, DTS-HD and FLAC on disc.
const MIN_SOURCE_SAMPLE_RATE: u32 = 7_350;
const MAX_SOURCE_SAMPLE_RATE: u32 = 192_000;

/// Most audio one segment converts. HLS segments last seconds; a file whose cue points are
/// minutes apart still fits, a made-up interval or timestamp jump of hours does not.
const MAX_SEGMENT_AUDIO_SECONDS: u64 = 300;

fn too_long_for_one_segment() -> CaramelError {
    CaramelError::Validation(format!(
        "more than {MAX_SEGMENT_AUDIO_SECONDS} seconds of audio in one segment"
    ))
}

/// Pure-Rust Catmull-Rom cubic Hermite resampler for interleaved `f32` PCM buffers.
///
/// Converts any source sample rate (e.g. 44.1 kHz, 32 kHz, 96 kHz) cleanly to `dst_rate`
/// (48 kHz for Opus) without packet-boundary clicks or external dependencies.
#[must_use]
pub fn resample_interleaved(
    input: &[f32],
    channels: usize,
    src_rate: u32,
    dst_rate: u32,
) -> Vec<f32> {
    if channels == 0 || src_rate == 0 || dst_rate == 0 || input.is_empty() {
        return Vec::new();
    }
    if src_rate == dst_rate {
        return input.to_vec();
    }
    let in_frames = input.len() / channels;
    if in_frames == 0 {
        return Vec::new();
    }
    let out_frames =
        ((in_frames as u128 * u128::from(dst_rate)) / u128::from(src_rate)).max(1) as usize;
    let mut out = Vec::with_capacity(out_frames * channels);
    let step = f64::from(src_rate) / f64::from(dst_rate);
    let max_idx = (in_frames - 1) as isize;

    let sample_at = |frame: isize, c: usize| -> f32 {
        let clamped = frame.clamp(0, max_idx) as usize;
        input[clamped * channels + c]
    };

    for o in 0..out_frames {
        let pos = (o as f64) * step;
        let base = pos.floor() as isize;
        let t = (pos - base as f64) as f32;
        let t2 = t * t;
        let t3 = t2 * t;
        for c in 0..channels {
            let p0 = sample_at(base - 1, c);
            let p1 = sample_at(base, c);
            let p2 = sample_at(base + 1, c);
            let p3 = sample_at(base + 2, c);
            let val = 0.5
                * ((2.0 * p1)
                    + (-p0 + p2) * t
                    + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                    + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
            out.push(val);
        }
    }
    out
}

/// Decodes the audio `frames` (in timestamp order, covering at least [`source_window_ms`]) using
/// the pure-Rust backend for `source`, resamples to 48 kHz if needed, and encodes the Opus packets
/// of the segment `[start_ms, end_ms)`.
///
/// Backwards-compatible wrapper around [`transcode_segment_with_codec`] targeting
/// [`AudioOutputCodec::Opus`].
pub fn transcode_segment(
    frames: &[MkvFrame],
    track_number: u64,
    source: &AudioSourceConfig,
    layout: &OpusLayout,
    start_ms: u64,
    end_ms: u64,
    night_mode: bool,
) -> CaramelResult<Vec<MkvFrame>> {
    transcode_segment_with_codec(
        frames,
        track_number,
        source,
        layout,
        start_ms,
        end_ms,
        night_mode,
        AudioOutputCodec::Opus,
    )
}

/// Decodes the audio `frames` (in timestamp order, covering at least
/// [`source_window_ms_for_codec`]) using the pure-Rust backend for `source`, resamples to 48 kHz
/// if needed, optionally applies [`NightModeDsp`], and encodes the packets of `[start_ms, end_ms)`
/// using `output_codec` (`Opus`, `Aac`, or lossless `Flac`).
///
/// When `night_mode` is `true`, `layout` must be 2-channel stereo (`OpusLayout::stereo()`):
/// multi-channel sources are downmixed with center-channel dialogue boost (`+4.5 dB`) and
/// processed through [`NightModeDsp`] (DRC + soft limiter) before encoding.
///
/// `end_ms == u64::MAX` means "up to the end of the decoded audio" (last segment).
///
/// # Errors
/// Returns [`CaramelError::Internal`] or [`CaramelError::Validation`] if the decoder or output
/// encoder cannot be created or fails.
#[expect(
    clippy::too_many_arguments,
    reason = "segment bounds, track and codec settings are independent inputs of one call"
)]
pub fn transcode_segment_with_codec(
    frames: &[MkvFrame],
    track_number: u64,
    source: &AudioSourceConfig,
    layout: &OpusLayout,
    start_ms: u64,
    end_ms: u64,
    night_mode: bool,
    output_codec: AudioOutputCodec,
) -> CaramelResult<Vec<MkvFrame>> {
    let ch = usize::from(layout.channels);
    let wav_order = !matches!(output_codec, AudioOutputCodec::Opus);

    // 1. Decode into one contiguous buffer at the source sample rate, then resample to 48 kHz
    //    if `src_sr != 48_000` (e.g. 44.1 kHz AAC/MP3/FLAC) so there are no packet-boundary clicks.
    let mut decoder = AudioDecoderBackend::new(source)?;
    let mut raw_pcm: Vec<f32> = Vec::new();
    let mut raw_start_sample: Option<u64> = None;
    let mut active_sr: u32 = if source.sample_rate > 0 {
        source.sample_rate
    } else {
        OPUS_SAMPLE_RATE
    };

    // How far each frame's timestamp is from where the decoded audio puts it, and the length of
    // a frame on the source's grid (see [`AudioSourceConfig::timeline_origin_ns`]).
    let mut rounding: Vec<i64> = Vec::new();
    let mut grid_unit = 0u64;
    let lossless_block = match source.codec {
        MkvCodec::Flac => flac_block_samples(&source.codec_private),
        // `frameLength`, the first field of the configuration.
        MkvCodec::Alac => source
            .codec_private
            .first_chunk()
            .map_or(0, |b| u64::from(u32::from_be_bytes(*b))),
        _ => 0,
    };
    for frame in frames {
        let Some((chans, src_layout, frame_sr)) = decoder.decode_packet(&frame.data) else {
            continue;
        };
        let (chans, src_layout) = fit_to_output(chans, src_layout, layout.channels);
        let frame_samples = chans.first().map_or(0, Vec::len) as u64;
        if frame_samples == 0 {
            continue;
        }
        let sr = if frame_sr > 0 { frame_sr } else { active_sr };
        if raw_start_sample.is_none() {
            active_sr = sr;
            // The rate comes from the file. Resampling to 48 kHz multiplies the audio by
            // 48,000 / rate, so a rate no codec uses is refused before it sizes anything.
            if !(MIN_SOURCE_SAMPLE_RATE..=MAX_SOURCE_SAMPLE_RATE).contains(&active_sr) {
                return Err(CaramelError::Validation(format!(
                    "audio sample rate of {active_sr} Hz is not supported"
                )));
            }
        }
        let at = (u128::from(frame.pts_ns) * u128::from(active_sr) / 1_000_000_000) as u64;
        let start = *raw_start_sample.get_or_insert(at);
        let cursor = start + (raw_pcm.len() / ch) as u64;
        // Matroska timestamps are rounded to the millisecond: allow that much jitter (TrueHD
        // access units last less than a millisecond).
        let tolerance = (frame_samples / 2).max(u64::from(active_sr) / 500);
        // Timestamps come from the file too: a jump of hours would be filled with as much
        // silence. One segment never holds more than a few minutes of audio.
        let frames_after = at
            .max(cursor)
            .saturating_sub(start)
            .saturating_add(frame_samples);
        if frames_after > u64::from(active_sr) * MAX_SEGMENT_AUDIO_SECONDS {
            return Err(too_long_for_one_segment());
        }
        if at > cursor + tolerance {
            // Gap in the source timeline: keep it as silence so the grid stays in sync.
            let gap = (at - cursor) as usize * ch;
            raw_pcm.resize(raw_pcm.len() + gap, 0.0);
        } else if source.timeline_origin_ns.is_some() || !raw_pcm.is_empty() {
            rounding.push(at as i64 - cursor as i64);
        }
        grid_unit = if source.codec == MkvCodec::TrueHd {
            // A TrueHD access unit holds 40 samples at 44.1 / 48 kHz, 80 at 88.2 / 96 kHz…;
            // a Matroska block may hold several of them.
            let base = if active_sr.is_multiple_of(44_100) {
                44_100
            } else {
                48_000
            };
            40 * u64::from(active_sr) / base
        } else {
            // The longest: the last frame of a file is often shorter than the others. In FLAC
            // and ALAC, whose frames are long, it can be the only one read.
            grid_unit.max(frame_samples).max(lossless_block)
        };
        if night_mode && layout.channels == 2 {
            push_night_mode_stereo(&mut raw_pcm, &chans, src_layout);
        } else if wav_order {
            push_interleaved_wav(&mut raw_pcm, &chans, src_layout, layout.channels);
        } else {
            push_interleaved(&mut raw_pcm, &chans, src_layout, layout);
        }
    }
    let Some(mut raw_start) = raw_start_sample else {
        return Ok(Vec::new());
    };
    if raw_start == 0
        && let Some(early) = clamped_start_samples(&mut rounding, active_sr)
    {
        // The first frame starts before 0 (an MP4 edit list that skips the encoder's
        // priming samples): its timestamp was clamped to 0, so the audio would sit that
        // much late in this segment only and jump back at the next one. Drop the samples
        // that come before 0, as the edit list asks (CAR-247). Done before the grid snap,
        // whose origin is then 0 too and would keep them.
        let drop = (early as usize).saturating_mul(ch).min(raw_pcm.len());
        raw_pcm.drain(..drop);
    }
    if let Some(origin_ns) = source.timeline_origin_ns {
        raw_start = grid_start(raw_start, &mut rounding, origin_ns, active_sr, grid_unit);
    }
    if source.codec_delay_ns > 0 {
        // The delay comes from the file: real encoders prime with a few thousand samples.
        let delay_ns = source.codec_delay_ns.min(MAX_CODEC_DELAY_NS);
        let delay = delay_ns.saturating_mul(u64::from(active_sr)) / 1_000_000_000;
        if delay > raw_start {
            // The start of the track: the priming samples play before 0.
            let drop = usize::try_from(delay - raw_start)
                .unwrap_or(usize::MAX)
                .saturating_mul(ch)
                .min(raw_pcm.len());
            raw_pcm.drain(..drop);
        }
        raw_start = raw_start.saturating_sub(delay);
    }
    let (mut pcm, pcm_start) = if active_sr == OPUS_SAMPLE_RATE {
        (raw_pcm, raw_start)
    } else {
        let resampled = resample_interleaved(&raw_pcm, ch, active_sr, OPUS_SAMPLE_RATE);
        let start_48k =
            (u128::from(raw_start) * u128::from(OPUS_SAMPLE_RATE) / u128::from(active_sr)) as u64;
        (resampled, start_48k)
    };
    if night_mode && layout.channels == 2 {
        let mut dsp = NightModeDsp::new();
        dsp.process_buffer(&mut pcm);
    }
    let pcm_end = pcm_start + (pcm.len() / ch) as u64;

    // The interval comes from the cue points of the file: the encoders size their buffers
    // on it and fill what the audio does not cover with silence.
    if end_ms != u64::MAX && end_ms.saturating_sub(start_ms) > MAX_SEGMENT_AUDIO_SECONDS * 1000 {
        return Err(too_long_for_one_segment());
    }

    match output_codec {
        AudioOutputCodec::Opus => encode_opus_segment(
            &pcm,
            pcm_start,
            pcm_end,
            track_number,
            layout,
            start_ms,
            end_ms,
        ),
        AudioOutputCodec::Aac => encode_aac_segment(
            &pcm,
            pcm_start,
            pcm_end,
            track_number,
            layout.channels,
            start_ms,
            end_ms,
        ),
        AudioOutputCodec::Flac => encode_flac_segment(
            &pcm,
            pcm_start,
            pcm_end,
            track_number,
            layout.channels,
            flac_bits_per_sample(source),
            start_ms,
            end_ms,
        ),
        AudioOutputCodec::Lpcm => encode_lpcm_segment(
            &pcm,
            pcm_start,
            pcm_end,
            track_number,
            layout.channels,
            lpcm_bits_per_sample(source),
            start_ms,
            end_ms,
        ),
    }
}

fn encode_opus_segment(
    pcm: &[f32],
    pcm_start: u64,
    pcm_end: u64,
    track_number: u64,
    layout: &OpusLayout,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Vec<MkvFrame>> {
    let ch = usize::from(layout.channels);
    // Packet range of this segment on the global 20 ms grid.
    let first_packet = (start_ms * 48).div_ceil(OPUS_FRAME_SAMPLES);
    let end_sample = if end_ms == u64::MAX {
        pcm_end
    } else {
        end_ms * 48
    };
    let end_packet = end_sample.div_ceil(OPUS_FRAME_SAMPLES);
    if end_packet <= first_packet {
        return Ok(Vec::new());
    }
    let warm_packet = first_packet.saturating_sub(WARMUP_PACKETS);

    // Encode, advancing the input by the encoder lookahead.
    let mut encoder = OpusMSEncoder::new(
        OPUS_SAMPLE_RATE as i32,
        ch,
        layout.mapping_family,
        Application::Audio,
    )
    .map_err(|err| CaramelError::Internal(format!("Opus encoder setup failed: {err:?}")))?;
    encoder.set_bitrate(layout.bitrate);
    for stream in encoder.streams_mut() {
        stream.complexity = OPUS_COMPLEXITY;
    }
    let lookahead = encoder
        .streams()
        .first()
        .map_or(312, opus_pure::OpusEncoder::lookahead) as u64;

    let frame_len = OPUS_FRAME_SAMPLES as usize * ch;
    let mut input = vec![0f32; frame_len];
    let mut packet = vec![0u8; 1275 * usize::from(layout.stream_count) + 16];
    let mut out = Vec::with_capacity((end_packet - first_packet) as usize);

    for j in warm_packet..end_packet {
        let from = j * OPUS_FRAME_SAMPLES + lookahead;
        for (n, slot) in input.chunks_exact_mut(ch).enumerate() {
            let s = from + n as u64;
            if s >= pcm_start && s < pcm_end {
                let base = (s - pcm_start) as usize * ch;
                slot.copy_from_slice(&pcm[base..base + ch]);
            } else {
                slot.fill(0.0);
            }
        }
        let len = encoder
            .encode(&input, OPUS_FRAME_SAMPLES as usize, &mut packet)
            .map_err(|err| CaramelError::Internal(format!("Opus encode failed: {err:?}")))?;
        if j >= first_packet {
            out.push(MkvFrame {
                track_number,
                kind: TrackKind::Audio,
                pts_ns: j * OPUS_FRAME_NS,
                duration_ns: Some(OPUS_FRAME_NS),
                is_keyframe: true,
                data: packet[..len].to_vec(),
            });
        }
    }
    Ok(out)
}

fn encode_aac_segment(
    pcm: &[f32],
    pcm_start: u64,
    pcm_end: u64,
    track_number: u64,
    channels: u8,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Vec<MkvFrame>> {
    let ch = usize::from(channels);
    let first_frame = (start_ms * 48).div_ceil(AAC_FRAME_SAMPLES);
    let end_sample = if end_ms == u64::MAX {
        pcm_end
    } else {
        end_ms * 48
    };
    let end_frame = end_sample.div_ceil(AAC_FRAME_SAMPLES);
    if end_frame <= first_frame {
        return Ok(Vec::new());
    }
    let warm_frame = first_frame.saturating_sub(AAC_WARMUP_FRAMES);
    let total_frames = (end_frame - warm_frame) as usize;
    let total_samples = total_frames * AAC_FRAME_SAMPLES as usize;
    let mut input = vec![0.0f32; total_samples * ch];

    let start_sample = warm_frame * AAC_FRAME_SAMPLES;
    for (n, slot) in input.chunks_exact_mut(ch).enumerate() {
        let s = start_sample + n as u64;
        if s >= pcm_start && s < pcm_end {
            let base = (s - pcm_start) as usize * ch;
            slot.copy_from_slice(&pcm[base..base + ch]);
        }
    }

    let bitrate_bps = match channels {
        1 => 96_000,
        2 => 192_000,
        5 => 320_000,
        _ => 384_000,
    };
    let cfg = rusty_aac::AacEncoderConfig {
        bitrate_bps,
        ..rusty_aac::AacEncoderConfig::default()
    };
    let mut encoder = rusty_aac::AacEncoder::new(cfg);
    encoder
        .push_pcm(&input, u16::from(channels), OPUS_SAMPLE_RATE)
        .map_err(|err| CaramelError::Internal(format!("AAC encode push_pcm failed: {err}")))?;
    encoder.finish();

    let skip_frames = (first_frame - warm_frame) as usize;
    let want_frames = (end_frame - first_frame) as usize;
    let mut out = Vec::with_capacity(want_frames);
    let mut pkt_idx = 0usize;
    let frame_dur_ns = ticks_to_ns_ceil(AAC_FRAME_SAMPLES, OPUS_SAMPLE_RATE);

    while let Ok(pkt) = encoder.next_packet() {
        if pkt_idx >= skip_frames && out.len() < want_frames {
            let j = first_frame + out.len() as u64;
            out.push(MkvFrame {
                track_number,
                kind: TrackKind::Audio,
                pts_ns: ticks_to_ns_ceil(j * AAC_FRAME_SAMPLES, OPUS_SAMPLE_RATE),
                duration_ns: Some(frame_dur_ns),
                is_keyframe: true,
                data: pkt.data,
            });
        }
        pkt_idx += 1;
        if out.len() == want_frames {
            break;
        }
    }
    Ok(out)
}

#[expect(
    clippy::too_many_arguments,
    reason = "segment bounds, track and codec settings are independent inputs of one call"
)]
fn encode_flac_segment(
    pcm: &[f32],
    pcm_start: u64,
    pcm_end: u64,
    track_number: u64,
    channels: u8,
    bits_per_sample: u32,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Vec<MkvFrame>> {
    let ch = usize::from(channels);
    let first_frame = (start_ms * 48).div_ceil(FLAC_BLOCK_SAMPLES);
    let end_sample = if end_ms == u64::MAX {
        pcm_end
    } else {
        end_ms * 48
    };
    let end_frame = end_sample.div_ceil(FLAC_BLOCK_SAMPLES);
    if end_frame <= first_frame {
        return Ok(Vec::new());
    }

    let total_samples = ((end_frame - first_frame) * FLAC_BLOCK_SAMPLES) as usize;
    let quantized = quantize_window(
        pcm,
        pcm_start,
        pcm_end,
        ch,
        first_frame * FLAC_BLOCK_SAMPLES,
        total_samples,
        bits_per_sample,
    );

    let mut encoder =
        rusty_flac::Encoder::new(OPUS_SAMPLE_RATE, u32::from(channels), bits_per_sample)
            .map_err(|err| CaramelError::Internal(format!("FLAC encoder setup failed: {err}")))?;
    encoder.set_compression_level(FLAC_COMPRESSION_LEVEL);
    encoder
        .set_block_size(FLAC_BLOCK_SAMPLES as u32)
        .map_err(|err| CaramelError::Internal(format!("FLAC block size setup failed: {err}")))?;
    encoder
        .push_interleaved(&quantized)
        .map_err(|err| CaramelError::Internal(format!("FLAC push_interleaved failed: {err}")))?;
    let (encoded_frames, _stream_info) = encoder.finish_frames();

    let mut out = Vec::with_capacity(encoded_frames.len());
    for (idx, ef) in encoded_frames.into_iter().enumerate() {
        let j = first_frame + idx as u64;
        out.push(MkvFrame {
            track_number,
            kind: TrackKind::Audio,
            pts_ns: ticks_to_ns_ceil(j * FLAC_BLOCK_SAMPLES, OPUS_SAMPLE_RATE),
            duration_ns: Some(ticks_to_ns_ceil(u64::from(ef.samples), OPUS_SAMPLE_RATE)),
            is_keyframe: true,
            data: ef.data,
        });
    }
    Ok(out)
}

/// Integer samples of `bits_per_sample` bits for `total_samples` frames from `start_sample` on
/// the 48 kHz grid; frames outside `pcm_start..pcm_end` are silence. A 16- or 24-bit source
/// comes back with its exact values (`f32` holds 24 bits without loss).
fn quantize_window(
    pcm: &[f32],
    pcm_start: u64,
    pcm_end: u64,
    ch: usize,
    start_sample: u64,
    total_samples: usize,
    bits_per_sample: u32,
) -> Vec<i32> {
    let scale = (1i64 << (bits_per_sample - 1)) as f32;
    let min_val = -scale;
    let max_val = scale - 1.0;
    let mut quantized = vec![0i32; total_samples * ch];
    for (n, slot) in quantized.chunks_exact_mut(ch).enumerate() {
        let s = start_sample + n as u64;
        if s >= pcm_start && s < pcm_end {
            let base = (s - pcm_start) as usize * ch;
            for (dst, &sample) in slot.iter_mut().zip(&pcm[base..base + ch]) {
                *dst = if sample.is_finite() {
                    (sample * scale).round().clamp(min_val, max_val) as i32
                } else {
                    0
                };
            }
        }
    }
    quantized
}

/// Cuts the segment into LPCM samples of [`LPCM_FRAME_SAMPLES`] frames on the global 48 kHz
/// grid: interleaved little-endian integers of 16 or 24 bits, as the `pcmC` box declares.
#[expect(
    clippy::too_many_arguments,
    reason = "segment bounds, track and codec settings are independent inputs of one call"
)]
fn encode_lpcm_segment(
    pcm: &[f32],
    pcm_start: u64,
    pcm_end: u64,
    track_number: u64,
    channels: u8,
    bits_per_sample: u32,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Vec<MkvFrame>> {
    let ch = usize::from(channels);
    let first_frame = (start_ms * 48).div_ceil(LPCM_FRAME_SAMPLES);
    let end_sample = if end_ms == u64::MAX {
        pcm_end
    } else {
        end_ms * 48
    };
    let end_frame = end_sample.div_ceil(LPCM_FRAME_SAMPLES);
    if end_frame <= first_frame {
        return Ok(Vec::new());
    }
    let frame_len = LPCM_FRAME_SAMPLES as usize;
    let quantized = quantize_window(
        pcm,
        pcm_start,
        pcm_end,
        ch,
        first_frame * LPCM_FRAME_SAMPLES,
        (end_frame - first_frame) as usize * frame_len,
        bits_per_sample,
    );
    let bytes = if bits_per_sample > 16 { 3 } else { 2 };
    let frame_ns = ticks_to_ns_ceil(LPCM_FRAME_SAMPLES, OPUS_SAMPLE_RATE);
    let out = quantized
        .chunks_exact(frame_len * ch)
        .enumerate()
        .map(|(idx, block)| {
            let j = first_frame + idx as u64;
            let mut data = Vec::with_capacity(block.len() * bytes);
            for &sample in block {
                data.extend_from_slice(&sample.to_le_bytes()[..bytes]);
            }
            MkvFrame {
                track_number,
                kind: TrackKind::Audio,
                pts_ns: ticks_to_ns_ceil(j * LPCM_FRAME_SAMPLES, OPUS_SAMPLE_RATE),
                duration_ns: Some(frame_ns),
                is_keyframe: true,
                data,
            }
        })
        .collect();
    Ok(out)
}

/// How many samples the first frame of a segment really starts before 0, when every later
/// frame says the decoded audio sits that much late (`rounding` holds each later frame's
/// timestamp minus where the decoded audio puts it). Only a first frame at 0 can be clamped,
/// and Matroska's millisecond rounding (a few samples either way) is not mistaken for it.
fn clamped_start_samples(rounding: &mut [i64], sample_rate: u32) -> Option<u64> {
    if rounding.len() < 2 {
        return None;
    }
    rounding.sort_unstable();
    let median = rounding[rounding.len() / 2];
    let jitter = i64::from(sample_rate / 500);
    (median < -jitter).then(|| median.unsigned_abs())
}

/// Samples in a FLAC frame, from the smallest and the biggest one in its `STREAMINFO` (which
/// leaves out the last). 0 when it cannot be read or when they do not all last the same time.
fn flac_block_samples(codec_private: &[u8]) -> u64 {
    match extract_flac_streaminfo(codec_private) {
        Some([a, b, c, d, ..]) if (a, b) == (c, d) => u64::from(u16::from_be_bytes([*a, *b])),
        _ => 0,
    }
}

/// Exact start, in samples, of audio whose first frame was placed at `first_at` from its rounded
/// timestamp. `rounding` holds, for every frame, its timestamp minus its position in the decoded
/// audio: their median is the first frame's own rounding error, and the corrected start is then
/// snapped to the grid of `grid`-sample frames that begins at `origin_ns`.
fn grid_start(
    first_at: u64,
    rounding: &mut [i64],
    origin_ns: u64,
    sample_rate: u32,
    grid: u64,
) -> u64 {
    let origin = (u128::from(origin_ns) * u128::from(sample_rate) / 1_000_000_000) as u64;
    if grid == 0 || rounding.is_empty() {
        return first_at;
    }
    rounding.sort_unstable();
    let estimate = first_at.saturating_add_signed(rounding[rounding.len() / 2]);
    if estimate < origin {
        return first_at;
    }
    let index = (estimate - origin + grid / 2) / grid;
    origin + index * grid
}

/// Decodes the primary syncframe of one Matroska AC-3 / E-AC-3 access unit. A frame that fails to
/// decode (corrupt data, unsupported E-AC-3 tool) yields silence of the right length instead of a gap.
fn decode_ac3_access_unit(
    decoder: &mut filmcraft_ac3::Decoder,
    data: &[u8],
) -> Option<(Vec<Vec<f32>>, SourceLayout, u32)> {
    let mut offset = 0usize;
    while offset + 8 <= data.len() {
        let header = filmcraft_ac3::parse_header(&data[offset..]).ok()?;
        let end = offset + header.frame_bytes;
        if end > data.len() {
            return None;
        }
        if !header.is_eac3() || header.is_primary() {
            let src = SourceLayout {
                acmod: header.acmod & 7,
                lfeon: header.lfeon,
            };
            let chans = match decoder.decode(&data[offset..end]) {
                Ok(decoded) if !decoded.channels.is_empty() => decoded.channels,
                _ => {
                    decoder.reset();
                    vec![vec![0.0; header.samples()]; header.channels()]
                }
            };
            return Some((chans, src, header.sample_rate));
        }
        offset = end;
    }
    None
}

#[cfg(test)]
#[path = "audio_transcode_layout_tests.rs"]
mod layout_tests;

#[cfg(test)]
#[path = "audio_transcode_71_tests.rs"]
mod seven_one_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dops_for_51_uses_vorbis_mapping() {
        let layout = OpusLayout::for_source(7, true);
        let dops = layout.dops();
        assert_eq!(dops[1], 6);
        assert_eq!(dops[10], 1); // mapping family
        assert_eq!(&dops[11..13], &[4, 2]);
        assert_eq!(&dops[13..], &[0, 4, 1, 2, 3, 5]);
    }

    #[test]
    fn stereo_dops_has_no_mapping_table() {
        let dops = OpusLayout::for_source(2, false).dops();
        assert_eq!(dops.len(), 11);
        assert_eq!(dops[10], 0);
    }

    #[test]
    fn layout_change_keeps_the_interleaving_width() {
        let layout = OpusLayout::for_source(7, true);
        let stereo = SourceLayout {
            acmod: 2,
            lfeon: false,
        };
        let mut out = Vec::new();
        push_interleaved(&mut out, &[vec![0.5; 4], vec![-0.5; 4]], stereo, &layout);
        assert_eq!(out.len(), 4 * 6);
        assert!(out[0] > 0.0 && out[2] < 0.0 && out[1] == 0.0);
    }

    #[test]
    fn mono_output_mixes_a_later_51_section_including_centre() {
        let layout = OpusLayout::for_source(1, false);
        let surround = SourceLayout {
            acmod: 7,
            lfeon: true,
        };
        // WAV order L R C LFE Ls Rs: only the centre (dialogue) carries signal.
        let chans = vec![
            vec![0.0],
            vec![0.0],
            vec![0.8],
            vec![0.0],
            vec![0.0],
            vec![0.0],
        ];
        let mut out = Vec::new();
        push_interleaved(&mut out, &chans, surround, &layout);
        assert_eq!(out.len(), 1);
        assert!(out[0] > 0.1, "centre lost in mono mix: {}", out[0]);
    }

    #[test]
    fn source_window_covers_warmup() {
        let (from, to) = source_window_ms(4_000, 8_000);
        assert!(from <= 4_000 - WARMUP_PACKETS * 20);
        assert!(to >= 8_000);
        assert_eq!(source_window_ms(0, 4_000).0, 0);
    }

    #[test]
    fn night_mode_downmix_boosts_center_over_surrounds_and_lfe() {
        let surround = SourceLayout {
            acmod: 7,
            lfeon: true,
        };
        // WAV order: L R C LFE Ls Rs
        let center_only = vec![
            vec![0.0],
            vec![0.0],
            vec![0.4],
            vec![0.0],
            vec![0.0],
            vec![0.0],
        ];
        let surround_only = vec![
            vec![0.0],
            vec![0.0],
            vec![0.0],
            vec![0.0],
            vec![0.4],
            vec![0.4],
        ];
        let lfe_only = vec![
            vec![0.0],
            vec![0.0],
            vec![0.0],
            vec![0.4],
            vec![0.0],
            vec![0.0],
        ];
        let front_l_only = vec![
            vec![0.4],
            vec![0.0],
            vec![0.0],
            vec![0.0],
            vec![0.0],
            vec![0.0],
        ];

        let (cl, cr) = downmix_night_mode(&center_only, surround, 0);
        let (sl, sr) = downmix_night_mode(&surround_only, surround, 0);
        let (bl, br) = downmix_night_mode(&lfe_only, surround, 0);
        let (fl, fr) = downmix_night_mode(&front_l_only, surround, 0);

        let center_power = cl * cl + cr * cr;
        let surround_power = sl * sl + sr * sr;
        let lfe_power = bl * bl + br * br;
        let front_power = fl * fl + fr * fr;

        // Center power is boosted +4.5 dB (~2.818x) over a single front channel.
        let center_vs_front_db = 10.0 * (center_power / front_power).log10();
        assert!(
            (center_vs_front_db - 4.5).abs() < 0.2,
            "expected ~+4.5 dB center boost, got {center_vs_front_db:.2} dB"
        );
        // Center is significantly louder than surrounds and LFE.
        assert!(center_power > surround_power * 4.0);
        assert!(center_power > lfe_power * 10.0);
        // LFE is attenuated relative to surrounds.
        assert!(lfe_power < surround_power);
    }

    #[test]
    fn night_mode_dsp_lifts_quiet_dialogue_and_tames_loud_bursts() {
        let mut dsp = NightModeDsp::new();

        // Feed 200 ms of quiet speech (-30 dBFS ≈ 0.0316).
        let quiet_in = 0.0316_f32;
        let mut quiet_out = 0.0_f32;
        for _ in 0..(48_000 / 5) {
            let (l, _) = dsp.process_stereo_sample(quiet_in, quiet_in);
            quiet_out = l;
        }
        // Below threshold (-18 dBFS), quiet speech gets ~+4 dB makeup gain (~1.58x).
        let lift_ratio = quiet_out / quiet_in;
        assert!(
            lift_ratio > 1.45 && lift_ratio < 1.65,
            "expected ~1.58x quiet lift, got {lift_ratio:.3}"
        );

        // Feed 200 ms of loud explosion (-2 dBFS ≈ 0.794).
        let loud_in = 0.794_f32;
        let mut loud_out = 0.0_f32;
        for _ in 0..(48_000 / 5) {
            let (l, _) = dsp.process_stereo_sample(loud_in, loud_in);
            loud_out = l;
        }
        // Loud burst must be compressed well below its input level.
        assert!(
            loud_out < loud_in * 0.6,
            "expected strong DRC peak reduction, in={loud_in:.3} out={loud_out:.3}"
        );
        // Dynamic range ratio (loud/quiet) is significantly narrowed compared to input.
        let input_ratio = loud_in / quiet_in;
        let output_ratio = loud_out / quiet_out;
        assert!(
            output_ratio < input_ratio * 0.4,
            "expected narrowed dynamic range: in_ratio={input_ratio:.2} out_ratio={output_ratio:.2}"
        );
    }

    #[test]
    fn night_mode_dsp_never_clips_or_produces_nan() {
        let mut dsp = NightModeDsp::new();
        let test_samples = [
            (0.0, 0.0),
            (1.0, -1.0),
            (4.5, -3.2),
            (100.0, -100.0),
            (f32::NAN, f32::INFINITY),
            (f32::NEG_INFINITY, 0.5),
        ];
        for (l, r) in test_samples {
            let (ol, or) = dsp.process_stereo_sample(l, r);
            assert!(
                ol.is_finite() && or.is_finite(),
                "non-finite output: {ol}, {or}"
            );
            assert!(
                (-1.0..=1.0).contains(&ol) && (-1.0..=1.0).contains(&or),
                "output clipped beyond [-1, 1]: {ol}, {or}"
            );
        }
    }

    #[test]
    fn resample_44100_to_48000_preserves_length_and_signal() {
        let src_rate = 44_100u32;
        let dst_rate = 48_000u32;
        let src_frames = 4410usize; // 100 ms
        let mut input = Vec::with_capacity(src_frames * 2);
        for i in 0..src_frames {
            let t = i as f32 / src_rate as f32;
            let s = (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.5;
            input.push(s);
            input.push(-s);
        }
        let out = resample_interleaved(&input, 2, src_rate, dst_rate);
        assert_eq!(out.len(), 4800 * 2);
        assert!(out.iter().all(|s| s.is_finite()));
        let peak = out.iter().fold(0.0_f32, |acc, &v| acc.max(v.abs()));
        assert!(
            (peak - 0.5).abs() < 0.05,
            "expected resampled peak ~0.5, got {peak}"
        );
    }

    /// 20 ms packets of 16-bit stereo PCM silence at `sample_rate`, at the given timestamps.
    fn pcm_frames(sample_rate: u32, at_ms: &[u64]) -> (Vec<MkvFrame>, AudioSourceConfig) {
        let frames = at_ms
            .iter()
            .map(|ms| MkvFrame {
                track_number: 2,
                kind: TrackKind::Audio,
                pts_ns: ms * 1_000_000,
                duration_ns: Some(20_000_000),
                is_keyframe: true,
                data: vec![0u8; (sample_rate as usize / 50).max(1) * 4],
            })
            .collect();
        let source = AudioSourceConfig {
            codec: MkvCodec::PcmIntLe,
            codec_private: Vec::new(),
            sample_rate,
            channels: 2,
            bit_depth: Some(16),
            timeline_origin_ns: None,
            codec_delay_ns: 0,
        };
        (frames, source)
    }

    #[test]
    fn a_timestamp_jump_of_hours_is_refused_instead_of_filled_with_silence() {
        let stereo = OpusLayout::stereo();
        // A two-second hole is kept as silence, as before.
        let (frames, source) = pcm_frames(48_000, &[0, 20, 2_000]);
        assert!(transcode_segment(&frames, 2, &source, &stereo, 0, 2_020, false).is_ok());

        // Ten hours later: 14 GiB of silence if it were filled.
        let (frames, source) = pcm_frames(48_000, &[0, 20, 36_000_000]);
        for codec in [
            AudioOutputCodec::Opus,
            AudioOutputCodec::Aac,
            AudioOutputCodec::Flac,
        ] {
            let result = transcode_segment_with_codec(
                &frames,
                2,
                &source,
                &stereo,
                0,
                u64::MAX,
                false,
                codec,
            );
            assert!(result.is_err(), "{codec:?}");
        }
    }

    #[test]
    fn a_segment_interval_of_hours_is_refused_before_any_encoder_sizes_on_it() {
        let stereo = OpusLayout::stereo();
        let (frames, source) = pcm_frames(48_000, &[0, 20, 40]);
        for codec in [
            AudioOutputCodec::Opus,
            AudioOutputCodec::Aac,
            AudioOutputCodec::Flac,
        ] {
            let result = transcode_segment_with_codec(
                &frames, 2, &source, &stereo, 0, 36_000_000, false, codec,
            );
            assert!(result.is_err(), "{codec:?}");
        }
        // A long but plausible segment still converts, padded with silence.
        assert!(transcode_segment(&frames, 2, &source, &stereo, 0, 10_000, false).is_ok());
    }

    #[test]
    fn a_sample_rate_no_codec_uses_is_refused() {
        let stereo = OpusLayout::stereo();
        for rate in [1, 100, 7_349, 192_001, 4_000_000] {
            let (frames, source) = pcm_frames(rate, &[0, 20]);
            assert!(
                transcode_segment(&frames, 2, &source, &stereo, 0, 40, false).is_err(),
                "{rate} Hz"
            );
        }
        for rate in [8_000, 44_100, 192_000] {
            let (frames, source) = pcm_frames(rate, &[0, 20]);
            assert!(
                transcode_segment(&frames, 2, &source, &stereo, 0, 40, false).is_ok(),
                "{rate} Hz"
            );
        }
    }

    #[test]
    fn transcode_pcm_44100_stereo_and_mono_in_night_mode() {
        // 200 ms of 44.1 kHz 16-bit LE stereo PCM sine wave split into 20 ms packets.
        let sr = 44_100u32;
        let samples_per_pkt = 882usize; // 20 ms at 44.1 kHz
        let mut frames = Vec::new();
        for p in 0..15u64 {
            let mut data = Vec::with_capacity(samples_per_pkt * 4);
            for i in 0..samples_per_pkt {
                let sample_idx = p as usize * samples_per_pkt + i;
                let t = sample_idx as f32 / sr as f32;
                let v = ((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.3 * 32767.0) as i16;
                data.extend_from_slice(&v.to_le_bytes());
                data.extend_from_slice(&v.to_le_bytes());
            }
            frames.push(MkvFrame {
                track_number: 2,
                kind: TrackKind::Audio,
                pts_ns: p * 20_000_000,
                duration_ns: Some(20_000_000),
                is_keyframe: true,
                data,
            });
        }
        let source = AudioSourceConfig {
            codec: MkvCodec::PcmIntLe,
            codec_private: Vec::new(),
            sample_rate: sr,
            channels: 2,
            bit_depth: Some(16),
            timeline_origin_ns: None,
            codec_delay_ns: 0,
        };
        let out = transcode_segment(&frames, 2, &source, &OpusLayout::stereo(), 0, 200, true)
            .expect("PCM 44.1 kHz Night Mode transcode must succeed");
        assert_eq!(out.len(), 10, "200 ms = 10 Opus 20 ms packets");

        // Verify the encoded Opus packets decode cleanly back to non-silent 48 kHz stereo PCM.
        let mut dec = opus_pure::OpusDecoder::new(48_000, 2).unwrap();
        let mut pcm = vec![0.0_f32; 960 * 2];
        let mut max_abs = 0.0_f32;
        for pkt in &out {
            let n = dec.decode(&pkt.data, 960, &mut pcm).unwrap();
            assert_eq!(n, 960);
            for &s in &pcm {
                max_abs = max_abs.max(s.abs());
            }
        }
        assert!(
            max_abs > 0.1,
            "expected audible signal after decode, peak={max_abs}"
        );

        // Mono 48 kHz PCM duplicates cleanly to stereo Opus in Night Mode.
        let mut mono_frames = Vec::new();
        for p in 0..8u64 {
            let mut data = Vec::with_capacity(960 * 2);
            for i in 0..960usize {
                let t = (p as usize * 960 + i) as f32 / 48_000.0;
                let v = ((2.0 * std::f32::consts::PI * 300.0 * t).sin() * 0.25 * 32767.0) as i16;
                data.extend_from_slice(&v.to_le_bytes());
            }
            mono_frames.push(MkvFrame {
                track_number: 2,
                kind: TrackKind::Audio,
                pts_ns: p * 20_000_000,
                duration_ns: Some(20_000_000),
                is_keyframe: true,
                data,
            });
        }
        let mono_src = AudioSourceConfig {
            codec: MkvCodec::PcmIntLe,
            codec_private: Vec::new(),
            sample_rate: 48_000,
            channels: 1,
            bit_depth: Some(16),
            timeline_origin_ns: None,
            codec_delay_ns: 0,
        };
        let mono_out = transcode_segment(
            &mono_frames,
            2,
            &mono_src,
            &OpusLayout::stereo(),
            0,
            120,
            true,
        )
        .expect("Mono PCM Night Mode transcode must succeed");
        assert_eq!(mono_out.len(), 6);
    }

    #[test]
    fn transcode_opus_51_to_night_mode_stereo_opus() {
        // Encode 200 ms of 5.1 Opus (Vorbis order L C R Ls Rs LFE) using opus-pure,
        // then feed it through Night Mode transcode_segment and verify stereo Opus output.
        let layout_51 = OpusLayout::for_source(7, true);
        let mut enc = OpusMSEncoder::new(48_000, 6, 1, Application::Audio).unwrap();
        enc.set_bitrate(256_000);
        let mut pkt_buf = vec![0u8; 4096];
        let mut frames = Vec::new();
        for p in 0..12u64 {
            let mut input = vec![0.0_f32; 960 * 6];
            for i in 0..960usize {
                let t = (p as usize * 960 + i) as f32 / 48_000.0;
                // Put dialogue tone on center channel (index 1 in Vorbis 5.1 order).
                input[i * 6 + 1] = (2.0 * std::f32::consts::PI * 500.0 * t).sin() * 0.2;
            }
            let len = enc.encode(&input, 960, &mut pkt_buf).unwrap();
            frames.push(MkvFrame {
                track_number: 2,
                kind: TrackKind::Audio,
                pts_ns: p * 20_000_000,
                duration_ns: Some(20_000_000),
                is_keyframe: true,
                data: pkt_buf[..len].to_vec(),
            });
        }

        let source = AudioSourceConfig {
            codec: MkvCodec::Opus,
            codec_private: layout_51.dops(),
            sample_rate: 48_000,
            channels: 6,
            bit_depth: None,
            timeline_origin_ns: None,
            codec_delay_ns: 0,
        };
        let out = transcode_segment(&frames, 2, &source, &OpusLayout::stereo(), 0, 160, true)
            .expect("Opus 5.1 Night Mode transcode must succeed");
        assert_eq!(out.len(), 8);

        let mut dec = opus_pure::OpusDecoder::new(48_000, 2).unwrap();
        let mut pcm = vec![0.0_f32; 960 * 2];
        let mut peak = 0.0_f32;
        for pkt in &out {
            let n = dec.decode(&pkt.data, 960, &mut pcm).unwrap();
            assert_eq!(n, 960);
            for &s in &pcm {
                peak = peak.max(s.abs());
            }
        }
        assert!(peak > 0.1, "expected audible stereo output, peak={peak}");
    }

    #[test]
    fn extract_flac_streaminfo_and_parse_opus_config_variants() {
        let raw_si = [0x42u8; 34];
        assert_eq!(extract_flac_streaminfo(&raw_si), Some(raw_si.as_slice()));

        // MKV A_FLAC CodecPrivate: "fLaC" + 4-byte STREAMINFO header (last=1, type=0, len=34) + 34 bytes
        let mut mkv_priv = b"fLaC".to_vec();
        mkv_priv.extend_from_slice(&[0x80, 0x00, 0x00, 34]);
        mkv_priv.extend_from_slice(&raw_si);
        assert_eq!(extract_flac_streaminfo(&mkv_priv), Some(raw_si.as_slice()));

        // MP4 dfLa payload (without version+flags): 4-byte header + 34 bytes
        assert_eq!(
            extract_flac_streaminfo(&mkv_priv[4..]),
            Some(raw_si.as_slice())
        );

        // OpusHead (MKV A_OPUS)
        let mut opus_head = b"OpusHead".to_vec();
        opus_head.push(1); // version
        opus_head.push(6); // channels
        opus_head.extend_from_slice(&[0; 8]); // pre_skip, sr, gain
        opus_head.push(1); // mapping_family
        assert_eq!(parse_opus_config(&opus_head, 2), (6, 1));

        // dOps (MP4 Opus)
        let dops = OpusLayout::for_source(7, true).dops();
        assert_eq!(parse_opus_config(&dops, 2), (6, 1));
    }

    #[test]
    fn dts_amode_9_with_lfe_maps_to_wav_51() {
        // Decoder planes: C L R SL SR, then LFE pushed last (index 5).
        let (order, layout) = dts_wav_order(9, true).unwrap();
        assert_eq!(order, vec![1, 2, 0, 5, 3, 4]);
        assert_eq!(
            layout,
            SourceLayout {
                acmod: 7,
                lfeon: true
            }
        );
        let (order, layout) = dts_wav_order(2, false).unwrap();
        assert_eq!(order, vec![0, 1]);
        assert_eq!(
            layout,
            SourceLayout {
                acmod: 2,
                lfeon: false
            }
        );
        assert!(dts_wav_order(12, true).is_none());
    }

    #[test]
    fn grid_start_cancels_millisecond_rounding() {
        // TrueHD at 48 kHz: 40-sample access units, timestamps rounded to the ms. Access unit
        // 4 really starts at 160 samples (3.33 ms) but its timestamp says 3 ms (144 samples).
        let true_starts: Vec<u64> = (4..400).map(|k| k * 40).collect();
        let rounded: Vec<u64> = true_starts
            .iter()
            .map(|&s| ((s as f64 / 48.0).round() * 48.0) as u64)
            .collect();
        let first_at = rounded[0];
        let mut rounding: Vec<i64> = rounded
            .iter()
            .zip(&true_starts)
            .map(|(&at, &t)| at as i64 - (first_at + (t - true_starts[0])) as i64)
            .collect();
        assert_eq!(grid_start(first_at, &mut rounding, 0, 48_000, 40), 160);
        // No origin information: unchanged.
        assert_eq!(grid_start(144, &mut [], 0, 48_000, 40), 144);
    }

    #[test]
    fn mpeg_audio_layer_1_is_decoded() {
        // One 384 kbit/s stereo frame at 48 kHz: the lowest subband of both channels has 2-bit
        // samples (allocation 1), full scale, all at their highest value.
        let mut frame = vec![0_u8; 384];
        frame[..4].copy_from_slice(&[0xFF, 0xFF, 0xC4, 0x00]);
        frame[4] = 0x11; // allocation of subband 0, left and right
        // After 32 bytes of allocations: two 6-bit scale factors (0), then the samples.
        frame[37] = 0x0A;
        frame[38..49].fill(0xAA);
        frame[49] = 0xA0;
        let source = AudioSourceConfig {
            codec: MkvCodec::Mp1,
            codec_private: Vec::new(),
            sample_rate: 48_000,
            channels: 2,
            bit_depth: None,
            timeline_origin_ns: None,
            codec_delay_ns: 0,
        };
        let mut decoder = AudioDecoderBackend::new(&source).unwrap();
        let (planes, _, rate) = decoder.decode_packet(&frame).unwrap();
        assert_eq!((planes.len(), planes[0].len(), rate), (2, 384, 48_000));
        let loudest = planes[0].iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!(loudest > 0.1, "{loudest}");
    }
}
