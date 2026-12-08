//! DTS Coherent Acoustics core frame header parsing, `EXSS` stripping, and ISO BMFF `ddts` box
//! generation (ETSI TS 102 114 §5.3–5.4 & Annex E §E.5.4).
//!
//! A DTS-HD Master Audio, DTS-HD High Resolution Audio, or DTS:X packet stored in Matroska
//! (`A_DTS`) consists of a standard backward-compatible DTS 5.1 Core frame immediately followed
//! by an Extension Substream (`EXSS`, sync word `0x64582025`):
//!
//! ```text
//! [ DTS Core frame (0x7FFE8001, FSIZE + 1 bytes) ][ EXSS substream (0x64582025, ...) ]
//! ```
//!
//! Slicing `&packet[..core_frame_len]` strips the `EXSS` extension at 0 % CPU and zero audio
//! decoding, yielding a standards-compliant DTS 5.1 Core bitstream (`dtsc`) playable over
//! HDMI ARC / optical S/PDIF on TVs and soundbars that support DTS without DTS-HD.

/// Big-endian 16-bit raw DTS Core sync word (ETSI TS 102 114 §5.3).
pub const DTS_CORE_SYNC: u32 = 0x7FFE_8001;
/// Big-endian bytes of [`DTS_CORE_SYNC`].
pub const DTS_CORE_SYNC_BYTES: [u8; 4] = DTS_CORE_SYNC.to_be_bytes();

/// DTS Extension Substream (`EXSS`) sync word (ETSI TS 102 114 §7.4.1).
pub const DTS_EXSS_SYNC: u32 = 0x6458_2025;
/// Big-endian bytes of [`DTS_EXSS_SYNC`].
pub const DTS_EXSS_SYNC_BYTES: [u8; 4] = DTS_EXSS_SYNC.to_be_bytes();

/// Minimum valid DTS Core primary frame size in bytes (`FSIZE >= 94`, so `FSIZE + 1 >= 95`).
pub const DTS_CORE_MIN_FRAME_BYTES: usize = 95;
/// Maximum valid DTS Core primary frame size in bytes (`FSIZE <= 16383`, so `FSIZE + 1 <= 16384`).
pub const DTS_CORE_MAX_FRAME_BYTES: usize = 16_384;

/// DTS Core sampling frequency table in Hz by 4-bit `SFREQ` (ETSI TS 102 114 Table 5-6).
const DTS_SAMPLE_RATES: [u32; 16] = [
    0, 8_000, 16_000, 32_000, 0, 0, 11_025, 22_050, 44_100, 0, 0, 12_000, 24_000, 48_000, 0, 0,
];

/// Full-bandwidth channel count by 6-bit `AMODE` for standard arrangements `0..=15`
/// (ETSI TS 102 114 Table 5-5).
const DTS_AMODE_CHANNELS: [u16; 16] = [1, 2, 2, 2, 2, 3, 3, 4, 4, 5, 6, 6, 6, 7, 8, 8];

/// Speaker bitmask (`ChannelLayout`) by `AMODE` `0..=15` (ETSI TS 102 114 Table E.5-3 / Table 7-5).
/// LFE (`0x0008`) is ORed in separately when `LFF` is 1 or 2.
const DTS_AMODE_CHANNEL_LAYOUT: [u16; 16] = [
    0x0001, // 0: C (mono)
    0x0002, // 1: A + B (dual mono)
    0x0002, // 2: L + R (stereo)
    0x0002, // 3: (L+R) + (L-R)
    0x0002, // 4: LT + RT
    0x0003, // 5: C + L + R
    0x0012, // 6: L + R + Cs
    0x0013, // 7: C + L + R + Cs
    0x0006, // 8: L + R + Ls + Rs
    0x0007, // 9: C + L + R + Ls + Rs (5.0; + LFE = 0x000F = 5.1)
    0x0206, // 10: Lc + Rc + L + R + Ls + Rs
    0x0143, // 11: C + L + R + Lsr + Rsr + Oh
    0x0053, // 12: C + Cs + L + R + Lsr + Rsr
    0x0207, // 13: Lc + C + Rc + L + R + Ls + Rs
    0x0246, // 14: Lc + Rc + L + R + Ls + Rs + Lsr + Rsr
    0x0217, // 15: Lc + C + Rc + L + R + Ls + Cs + Rs
];

/// Transmission bit rate in bits/s by 5-bit `RATE` (ETSI TS 102 114 Table 5-7).
/// Entries 29–31 are Open / Variable / Lossless and report `0` here (computed from frame size).
const DTS_BITRATES_BPS: [u32; 32] = [
    32_000, 56_000, 64_000, 96_000, 112_000, 128_000, 192_000, 224_000, 256_000, 320_000, 384_000,
    448_000, 512_000, 576_000, 640_000, 768_000, 960_000, 1_024_000, 1_152_000, 1_280_000,
    1_344_000, 1_408_000, 1_411_200, 1_472_000, 1_536_000, 1_920_000, 2_048_000, 3_072_000,
    3_840_000, 0, 0, 0,
];

/// Parsed DTS Coherent Acoustics core frame header (ETSI TS 102 114 §5.4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DtsCoreHeader {
    /// Number of PCM sample blocks (`NBLKS`, 7 bits).
    pub nblks: u8,
    /// PCM samples per channel in this core frame: `(nblks + 1) * 32` (typically 512).
    pub samples_per_frame: u32,
    /// Primary core frame byte length (`FSIZE + 1`, in `95..=16384`).
    pub frame_size: usize,
    /// Audio channel arrangement code (`AMODE`, 6 bits, `0..=15`).
    pub amode: u8,
    /// Core sampling frequency in Hz (from `SFREQ`).
    pub sample_rate: u32,
    /// Nominal transmission bit rate in bits/s (computed from `frame_size` if `RATE` is open/VBR).
    pub bitrate_bps: u32,
    /// Low Frequency Effects flag (`LFF`, 2 bits: 0 = absent, 1 or 2 = present).
    pub lff: u8,
    /// Whether an LFE channel is present (`lff == 1 || lff == 2`).
    pub lfe_present: bool,
    /// Total core output channels (full-bandwidth + LFE).
    pub channels: u16,
}

/// Audio description built from a DTS Core frame for fMP4 `dtsc` / `ddts` muxing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DtsConfig {
    /// 20-byte `DTSSpecificBox` (`ddts`) payload ready to embed in a `dtsc` sample entry.
    pub specific_box: Vec<u8>,
    /// Total core output channels (e.g. 6 for 5.1).
    pub channels: u16,
    /// Core sampling frequency in Hz (e.g. 48 000).
    pub sample_rate: u32,
    /// PCM samples per channel per core frame (typically 512).
    pub samples_per_frame: u32,
}

impl DtsConfig {
    /// Builds a [`DtsConfig`] from a parsed [`DtsCoreHeader`].
    #[must_use]
    pub fn from_core_header(header: &DtsCoreHeader) -> Self {
        Self {
            specific_box: build_ddts_box(header),
            channels: header.channels,
            sample_rate: header.sample_rate,
            samples_per_frame: header.samples_per_frame,
        }
    }

    /// Fallback built from container metadata when no core syncframe could be probed early
    /// enough (e.g. 6 channels → 5.1 `AMODE=9` + LFE, 2 channels → stereo `AMODE=2`).
    #[must_use]
    pub fn from_container(channels: u16, sample_rate: u32) -> Self {
        let (amode, lfe_present) = match channels {
            1 => (0u8, false),
            3 => (5, false),
            4 => (8, false),
            5 => (9, false),
            6.. => (9, true),
            _ => (2, false),
        };
        let sr = if sample_rate > 0 { sample_rate } else { 48_000 };
        let header = DtsCoreHeader {
            nblks: 15,
            samples_per_frame: 512,
            frame_size: 2012, // typical 1509.75 kbps 48 kHz 5.1 core frame
            amode,
            sample_rate: sr,
            bitrate_bps: 1_536_000,
            lff: u8::from(lfe_present) * 2,
            lfe_present,
            channels: DTS_AMODE_CHANNELS[usize::from(amode)] + u16::from(lfe_present),
        };
        Self::from_core_header(&header)
    }
}

/// Minimal MSB-first bit reader over a byte slice.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = *self.data.get(self.pos / 8)?;
            let bit = (byte >> (7 - (self.pos % 8))) & 1;
            v = (v << 1) | u32::from(bit);
            self.pos += 1;
        }
        Some(v)
    }

    fn skip(&mut self, n: u32) -> Option<()> {
        let end = self.pos.checked_add(n as usize)?;
        if end > self.data.len().saturating_mul(8) {
            return None;
        }
        self.pos = end;
        Some(())
    }
}

/// Parses a big-endian 16-bit raw DTS Core frame header (requires at least 11 bytes).
///
/// Returns `None` if `data` does not start with `0x7FFE8001` (including pure `EXSS`-only
/// packets starting with `0x64582025`) or if any header field is out of spec.
#[must_use]
pub fn parse_core_header(data: &[u8]) -> Option<DtsCoreHeader> {
    if data.len() < 11 {
        return None;
    }
    let mut b = Bits::new(data);
    if b.read(32)? != DTS_CORE_SYNC {
        return None;
    }
    let _ftype = b.read(1)?;
    let _short = b.read(5)?;
    let _cpf = b.read(1)?;
    let nblks = b.read(7)? as u8;
    let fsize = b.read(14)? as usize;
    let amode = b.read(6)? as u8;
    let sfreq = b.read(4)? as usize;
    let rate = b.read(5)? as usize;
    b.skip(10)?; // fixedbit(1), dynf(1), timef(1), auxf(1), hdcd(1), ext_audio_id(3), ext_audio(1), aspf(1)
    let lff = b.read(2)? as u8;

    let frame_size = fsize + 1;
    if nblks < 5 || !(DTS_CORE_MIN_FRAME_BYTES..=DTS_CORE_MAX_FRAME_BYTES).contains(&frame_size) {
        return None;
    }
    let sample_rate = *DTS_SAMPLE_RATES.get(sfreq).filter(|&&r| r > 0)?;
    let base_channels = *DTS_AMODE_CHANNELS.get(usize::from(amode))?;
    if lff == 3 {
        return None;
    }
    let lfe_present = lff == 1 || lff == 2;
    let samples_per_frame = (u32::from(nblks) + 1) * 32;

    let table_bitrate = DTS_BITRATES_BPS[rate];
    let bitrate_bps = if table_bitrate > 0 {
        table_bitrate
    } else {
        let computed =
            (frame_size as u64 * 8 * u64::from(sample_rate)) / u64::from(samples_per_frame.max(1));
        u32::try_from(computed).unwrap_or(u32::MAX)
    };

    Some(DtsCoreHeader {
        nblks,
        samples_per_frame,
        frame_size,
        amode,
        sample_rate,
        bitrate_bps,
        lff,
        lfe_present,
        channels: base_channels + u16::from(lfe_present),
    })
}

/// Extracts the pure DTS Core frame from a DTS / DTS-HD MA / DTS-HD HRA / DTS:X packet
/// at 0 % CPU by slicing `&packet[..core_frame_len]`.
///
/// - If `packet` is `[Core][EXSS ...]`, returns `Some(&packet[..core_frame_len])` with the
///   `EXSS` extension cleanly stripped.
/// - If `packet` is already plain DTS Core (no trailing bytes), returns `Some(packet)`.
/// - If `packet` is pure `EXSS`-only (`0x64582025`, no core substream), truncated, or
///   malformed, returns `None` without panicking.
#[must_use]
pub fn extract_dts_core(packet: &[u8]) -> Option<&[u8]> {
    let header = parse_core_header(packet)?;
    if packet.len() < header.frame_size {
        return None;
    }
    Some(&packet[..header.frame_size])
}

/// Returns `true` when `packet` carries a DTS Core frame followed by an `EXSS` (`0x64582025`)
/// extension substream (DTS-HD MA, DTS-HD HRA, or DTS:X).
#[must_use]
pub fn has_exss_extension(packet: &[u8]) -> bool {
    let Some(header) = parse_core_header(packet) else {
        return false;
    };
    packet
        .get(header.frame_size..header.frame_size + 4)
        .is_some_and(|sync| sync == DTS_EXSS_SYNC_BYTES)
}

/// Parses the first DTS Core packet into a [`DtsConfig`] ready for fMP4 `dtsc` / `ddts` muxing.
#[must_use]
pub fn parse_access_unit(data: &[u8]) -> Option<DtsConfig> {
    let header = parse_core_header(data)?;
    Some(DtsConfig::from_core_header(&header))
}

/// Builds the 20-byte ISO BMFF `DTSSpecificBox` (`ddts`) payload for a pure DTS Core (`dtsc`)
/// stream according to ETSI TS 102 114 Annex E §E.5.4.
#[must_use]
pub fn build_ddts_box(header: &DtsCoreHeader) -> Vec<u8> {
    let mut out = Vec::with_capacity(20);

    // DTSSamplingFrequency (32 bits)
    out.extend_from_slice(&header.sample_rate.to_be_bytes());
    // maxBitrate (32 bits)
    out.extend_from_slice(&header.bitrate_bps.to_be_bytes());
    // avgBitrate (32 bits)
    out.extend_from_slice(&header.bitrate_bps.to_be_bytes());
    // pcmSampleDepth (8 bits) — standard 16-bit core output
    out.push(16u8);

    // FrameDuration(2) | StreamConstruction(5) | CoreLFEPresent(1)
    let frame_duration: u8 = match header.samples_per_frame {
        ..=512 => 0,
        513..=1024 => 1,
        1025..=2048 => 2,
        _ => 3,
    };
    // StreamConstruction = 1: Core substream only (ETSI TS 102 114 Table E.5-1).
    let stream_construction: u8 = 1;
    let core_lfe: u8 = u8::from(header.lfe_present);
    out.push((frame_duration << 6) | ((stream_construction & 0x1F) << 1) | core_lfe);

    // CoreLayout(6) | CoreSize(14) | StereoDownmix(1) | RepresentationType(3) = 24 bits
    let core_layout = u32::from(header.amode & 0x3F);
    let core_size = (header.frame_size.min(0x3FFF)) as u32;
    let stereo_downmix: u32 = 0;
    let representation_type: u32 = 0;
    let packed_24: u32 =
        (core_layout << 18) | (core_size << 4) | (stereo_downmix << 3) | representation_type;
    out.push(((packed_24 >> 16) & 0xFF) as u8);
    out.push(((packed_24 >> 8) & 0xFF) as u8);
    out.push((packed_24 & 0xFF) as u8);

    // ChannelLayout (16 bits, Table E.5-3)
    let base_layout = DTS_AMODE_CHANNEL_LAYOUT
        .get(usize::from(header.amode))
        .copied()
        .unwrap_or(0x0002);
    let channel_layout = if header.lfe_present {
        base_layout | 0x0008
    } else {
        base_layout
    };
    out.extend_from_slice(&channel_layout.to_be_bytes());

    // MultiAssetFlag(1)=0 | LBRDurationMod(1)=0 | ReservedBoxPresent(1)=0 | Reserved(5)=0
    out.push(0u8);

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MSB-first bit writer for constructing synthetic DTS Core frames in unit tests.
    struct BitWriter {
        bytes: Vec<u8>,
        bits: usize,
    }

    impl BitWriter {
        fn new() -> Self {
            Self {
                bytes: Vec::new(),
                bits: 0,
            }
        }

        fn put(&mut self, n: u32, v: u32) {
            for i in (0..n).rev() {
                if self.bits.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let bit = ((v >> i) & 1) as u8;
                let last = self.bytes.last_mut().unwrap();
                *last |= bit << (7 - (self.bits % 8));
                self.bits += 1;
            }
        }
    }

    /// Builds a synthetic big-endian DTS Core frame of `frame_size` bytes.
    fn synthetic_dts_core(
        nblks: u32,
        frame_size: usize,
        amode: u32,
        sfreq: u32,
        rate: u32,
        lff: u32,
    ) -> Vec<u8> {
        let mut w = BitWriter::new();
        w.put(32, DTS_CORE_SYNC);
        w.put(1, 1); // FTYPE = normal
        w.put(5, 31); // SHORT = 31
        w.put(1, 0); // CPF = 0
        w.put(7, nblks);
        w.put(14, (frame_size - 1) as u32); // FSIZE = frame_size - 1
        w.put(6, amode);
        w.put(4, sfreq);
        w.put(5, rate);
        w.put(10, 0); // fixedbit..aspf
        w.put(2, lff);
        w.put(1, 0); // HFLAG
        let mut out = w.bytes;
        assert_eq!(out.len(), 11);
        out.resize(frame_size, 0xAA);
        out
    }

    /// Appends a synthetic `EXSS` (`0x64582025`) extension substream to a DTS Core frame.
    fn append_exss(mut core: Vec<u8>, exss_payload_len: usize) -> Vec<u8> {
        core.extend_from_slice(&DTS_EXSS_SYNC_BYTES);
        core.resize(core.len() + exss_payload_len, 0x55);
        core
    }

    #[test]
    fn parses_51_48khz_dts_core_header() {
        // 5.1 (amode=9, lff=2), 48 kHz (sfreq=13), 1536 kbps (rate=24), 512 samples (nblks=15)
        let core = synthetic_dts_core(15, 2012, 9, 13, 24, 2);
        let hdr = parse_core_header(&core).expect("valid DTS Core header");
        assert_eq!(hdr.nblks, 15);
        assert_eq!(hdr.samples_per_frame, 512);
        assert_eq!(hdr.frame_size, 2012);
        assert_eq!(hdr.amode, 9);
        assert_eq!(hdr.sample_rate, 48_000);
        assert_eq!(hdr.bitrate_bps, 1_536_000);
        assert_eq!(hdr.lff, 2);
        assert!(hdr.lfe_present);
        assert_eq!(hdr.channels, 6);
    }

    #[test]
    fn parses_stereo_44100hz_open_bitrate_core_header() {
        // Stereo (amode=2, lff=0), 44.1 kHz (sfreq=8), open bitrate (rate=29), 1024 samples (nblks=31)
        let core = synthetic_dts_core(31, 1024, 2, 8, 29, 0);
        let hdr = parse_core_header(&core).expect("valid stereo DTS Core header");
        assert_eq!(hdr.samples_per_frame, 1024);
        assert_eq!(hdr.frame_size, 1024);
        assert_eq!(hdr.sample_rate, 44_100);
        assert!(!hdr.lfe_present);
        assert_eq!(hdr.channels, 2);
        // 1024 bytes * 8 * 44100 / 1024 samples = 352_800 bps
        assert_eq!(hdr.bitrate_bps, 352_800);
    }

    #[test]
    fn strips_exss_extension_by_exact_byte_slice() {
        let core = synthetic_dts_core(15, 2012, 9, 13, 24, 2);
        let dts_hd_ma = append_exss(core.clone(), 4096);
        assert_eq!(dts_hd_ma.len(), 2012 + 4 + 4096);
        assert!(has_exss_extension(&dts_hd_ma));

        let stripped = extract_dts_core(&dts_hd_ma).expect("must extract DTS core");
        assert_eq!(stripped.len(), 2012);
        assert_eq!(stripped, core.as_slice());
        assert!(!has_exss_extension(stripped));
    }

    #[test]
    fn passes_plain_dts_core_through_untouched() {
        let core = synthetic_dts_core(15, 1006, 9, 13, 15, 1);
        assert!(!has_exss_extension(&core));
        let extracted = extract_dts_core(&core).expect("plain core must succeed");
        assert_eq!(extracted, core.as_slice());
    }

    #[test]
    fn handles_exss_only_and_malformed_packets_gracefully() {
        // Pure EXSS-only packet (e.g. DTS:X lossless without core): no panic, returns None.
        let mut exss_only = DTS_EXSS_SYNC_BYTES.to_vec();
        exss_only.resize(512, 0x11);
        assert!(parse_core_header(&exss_only).is_none());
        assert!(extract_dts_core(&exss_only).is_none());
        assert!(!has_exss_extension(&exss_only));

        // Truncated packet (header claims 2012 bytes, only 100 present).
        let core = synthetic_dts_core(15, 2012, 9, 13, 24, 2);
        assert!(parse_core_header(&core[..100]).is_some());
        assert!(extract_dts_core(&core[..100]).is_none());

        // Empty / garbage / invalid SFREQ / invalid LFF.
        assert!(extract_dts_core(&[]).is_none());
        assert!(extract_dts_core(&[0u8; 32]).is_none());
        let bad_sfreq = synthetic_dts_core(15, 2012, 9, 0, 24, 2);
        assert!(parse_core_header(&bad_sfreq).is_none());
        let bad_lff = synthetic_dts_core(15, 2012, 9, 13, 24, 3);
        assert!(parse_core_header(&bad_lff).is_none());
        let too_small = synthetic_dts_core(15, 64, 9, 13, 24, 2);
        assert!(parse_core_header(&too_small).is_none());
    }

    #[test]
    fn serializes_ddts_box_per_etsi_ts_102_114_annex_e() {
        let core = synthetic_dts_core(15, 2012, 9, 13, 24, 2);
        let cfg = parse_access_unit(&core).expect("valid DTS Core");
        assert_eq!(cfg.channels, 6);
        assert_eq!(cfg.sample_rate, 48_000);
        assert_eq!(cfg.samples_per_frame, 512);

        let ddts = &cfg.specific_box;
        assert_eq!(ddts.len(), 20);
        // DTSSamplingFrequency = 48000
        assert_eq!(
            u32::from_be_bytes([ddts[0], ddts[1], ddts[2], ddts[3]]),
            48_000
        );
        // maxBitrate = avgBitrate = 1_536_000
        assert_eq!(
            u32::from_be_bytes([ddts[4], ddts[5], ddts[6], ddts[7]]),
            1_536_000
        );
        assert_eq!(
            u32::from_be_bytes([ddts[8], ddts[9], ddts[10], ddts[11]]),
            1_536_000
        );
        // pcmSampleDepth = 16
        assert_eq!(ddts[12], 16);
        // FrameDuration=0 (512), StreamConstruction=1 (Core), CoreLFEPresent=1 => 0b00_00001_1 = 0x03
        assert_eq!(ddts[13], 0x03);
        // CoreLayout=9 (0b001001), CoreSize=2012 (0x07DC), StereoDownmix=0, RepType=0
        let packed = (u32::from(ddts[14]) << 16) | (u32::from(ddts[15]) << 8) | u32::from(ddts[16]);
        assert_eq!(packed >> 18, 9);
        assert_eq!((packed >> 4) & 0x3FFF, 2012);
        assert_eq!(packed & 0x0F, 0);
        // ChannelLayout = C(1) | L/R(2) | Ls/Rs(4) | LFE(8) = 0x000F
        assert_eq!(u16::from_be_bytes([ddts[17], ddts[18]]), 0x000F);
        // MultiAssetFlag=0, LBRDurationMod=0, Reserved=0
        assert_eq!(ddts[19], 0x00);
    }
}
