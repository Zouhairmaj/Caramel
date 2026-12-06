//! AC-3 / E-AC-3 (Dolby Digital / Dolby Digital Plus) syncframe header parsing.
//!
//! Matroska stores AC-3 and E-AC-3 tracks without any `CodecPrivate`, while ISOBMFF requires an
//! `AC3SpecificBox` (`dac3`) or `EC3SpecificBox` (`dec3`) describing the channel layout. Without
//! them a player has to guess, and guessing "stereo" turns a 5.1 track into 2.0. This module
//! reads the first real syncframe(s) of the track (ATSC A/52:2018 §5.3 and Annex E §E.2) and
//! builds those boxes exactly as ETSI TS 102 366 Annex F describes.

/// AC-3 sample rates by `fscod` (A/52 Table 5.6).
const AC3_SAMPLE_RATES: [u32; 3] = [48_000, 44_100, 32_000];
/// Full-bandwidth channels per `acmod` (A/52 Table 5.8).
const ACMOD_CHANNELS: [u16; 8] = [2, 1, 2, 3, 3, 4, 4, 5];
/// AC-3 nominal bit rates in kbit/s by `frmsizecod >> 1` (A/52 Table 5.18).
const AC3_BITRATES_KBPS: [u16; 19] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
];
/// Audio blocks per syncframe by E-AC-3 `numblkscod` (Annex E Table E2.3).
const EAC3_BLOCKS: [u16; 4] = [1, 2, 3, 6];

/// Audio description read from the first syncframes of an AC-3 / E-AC-3 track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ac3Config {
    /// `dac3` (3 bytes) or `dec3` (5 bytes) payload, ready to embed in the sample entry.
    pub specific_box: Vec<u8>,
    /// Total output channels (full bandwidth + LFE + dependent substream channels).
    pub channels: u16,
    /// Output sample rate in Hz.
    pub sample_rate: u32,
    /// PCM samples per channel carried by one Matroska block (one access unit).
    pub samples_per_block: u32,
    /// Audio coding mode of the core (independent substream 0), A/52 Table 5.8.
    pub acmod: u8,
    /// Whether the core carries an LFE channel.
    pub lfeon: bool,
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
        self.read(n).map(|_| ())
    }
}

/// Builds the `dac3` / `dec3` payload from the data of one Matroska block (one access unit,
/// which for E-AC-3 holds the independent substream followed by any dependent substreams).
/// Returns `None` if the data does not start with a valid syncframe.
#[must_use]
pub fn parse_access_unit(data: &[u8], eac3: bool) -> Option<Ac3Config> {
    if eac3 {
        parse_eac3(data)
    } else {
        parse_ac3(data)
    }
}

fn parse_ac3(data: &[u8]) -> Option<Ac3Config> {
    let mut b = Bits::new(data);
    if b.read(16)? != 0x0B77 {
        return None;
    }
    b.skip(16)?; // crc1
    let fscod = b.read(2)? as u8;
    let frmsizecod = b.read(6)? as u8;
    let bsid = b.read(5)? as u8;
    // bsid 9 and 10 are the half/quarter-rate AC-3 variants; >10 is E-AC-3.
    if fscod == 3 || bsid > 10 || usize::from(frmsizecod >> 1) >= AC3_BITRATES_KBPS.len() {
        return None;
    }
    let bsmod = b.read(3)? as u8;
    let acmod = b.read(3)? as u8;
    if acmod & 1 != 0 && acmod != 1 {
        b.skip(2)?; // cmixlev
    }
    if acmod & 4 != 0 {
        b.skip(2)?; // surmixlev
    }
    if acmod == 2 {
        b.skip(2)?; // dsurmod
    }
    let lfeon = b.read(1)? as u8;

    // AC3SpecificBox: fscod(2) bsid(5) bsmod(3) acmod(3) lfeon(1) bit_rate_code(5) reserved(5)
    let bit_rate_code = u32::from(frmsizecod >> 1);
    let packed: u32 = (u32::from(fscod) << 22)
        | (u32::from(bsid) << 17)
        | (u32::from(bsmod) << 14)
        | (u32::from(acmod) << 11)
        | (u32::from(lfeon) << 10)
        | (bit_rate_code << 5);
    let specific_box = vec![(packed >> 16) as u8, (packed >> 8) as u8, packed as u8];

    let shift = bsid.saturating_sub(8).min(2);
    Some(Ac3Config {
        specific_box,
        channels: ACMOD_CHANNELS[usize::from(acmod)] + u16::from(lfeon),
        sample_rate: AC3_SAMPLE_RATES[usize::from(fscod)] >> shift,
        samples_per_block: 1536,
        acmod,
        lfeon: lfeon == 1,
    })
}

/// One parsed E-AC-3 syncframe (Annex E `syncinfo` + the start of `bsi`).
struct Eac3Frame {
    strmtyp: u8,
    substreamid: u8,
    frame_bytes: usize,
    fscod: u8,
    sample_rate: u32,
    blocks: u16,
    acmod: u8,
    lfeon: u8,
    bsid: u8,
    chanmap: Option<u16>,
}

fn parse_eac3_frame(data: &[u8]) -> Option<Eac3Frame> {
    let mut b = Bits::new(data);
    if b.read(16)? != 0x0B77 {
        return None;
    }
    let strmtyp = b.read(2)? as u8;
    let substreamid = b.read(3)? as u8;
    let frmsiz = b.read(11)? as usize;
    let fscod = b.read(2)? as u8;
    let (sample_rate, blocks) = if fscod == 3 {
        let fscod2 = b.read(2)? as usize;
        let rate = [24_000, 22_050, 16_000].get(fscod2).copied()?;
        (rate, 6)
    } else {
        let numblkscod = b.read(2)? as usize;
        (
            AC3_SAMPLE_RATES[usize::from(fscod)],
            EAC3_BLOCKS[numblkscod],
        )
    };
    let acmod = b.read(3)? as u8;
    let lfeon = b.read(1)? as u8;
    let bsid = b.read(5)? as u8;
    if !(11..=16).contains(&bsid) || strmtyp == 3 {
        return None;
    }
    b.skip(5)?; // dialnorm
    if b.read(1)? == 1 {
        b.skip(8)?; // compr
    }
    if acmod == 0 {
        b.skip(5)?; // dialnorm2
        if b.read(1)? == 1 {
            b.skip(8)?; // compr2
        }
    }
    let chanmap = if strmtyp == 1 && b.read(1)? == 1 {
        Some(b.read(16)? as u16)
    } else {
        None
    };
    Some(Eac3Frame {
        strmtyp,
        substreamid,
        frame_bytes: (frmsiz + 1) * 2,
        fscod,
        sample_rate,
        blocks,
        acmod,
        lfeon,
        bsid,
        chanmap,
    })
}

/// Channels carried by each `chan_loc` bit, most significant first (TS 102 366 Table F.6.1):
/// Lc/Rc, Lrs/Rrs, Cs, Ts, Lsd/Rsd, Lw/Rw, Lvh/Rvh, Cvh, LFE2.
const CHAN_LOC_CHANNELS: [u16; 9] = [2, 2, 1, 1, 2, 2, 2, 1, 1];

fn parse_eac3(data: &[u8]) -> Option<Ac3Config> {
    let mut offset = 0usize;
    let mut primary: Option<Eac3Frame> = None;
    let mut num_dep_sub = 0u8;
    let mut chan_loc = 0u16;
    let mut total_bytes = 0usize;

    // Walk the syncframes of this access unit: independent substream 0, then its dependent
    // substreams. A further independent substream starts another program and is not counted.
    while offset + 8 <= data.len() {
        let Some(frame) = parse_eac3_frame(&data[offset..]) else {
            break;
        };
        let independent = frame.strmtyp != 1;
        match (&primary, independent) {
            (None, true) if frame.substreamid == 0 => {}
            (None, _) => return None,
            (Some(_), true) => break,
            (Some(_), false) => {
                num_dep_sub = num_dep_sub.saturating_add(1);
                if let Some(map) = frame.chanmap {
                    chan_loc |= (map >> 5) & 0x1FF;
                }
            }
        }
        total_bytes += frame.frame_bytes;
        offset += frame.frame_bytes;
        if primary.is_none() {
            primary = Some(frame);
        }
    }

    let p = primary?;
    let samples_per_frame = u32::from(p.blocks) * 256;
    let data_rate_kbps =
        (total_bytes as u64 * 8 * u64::from(p.sample_rate)) / (u64::from(samples_per_frame) * 1000);
    let data_rate = data_rate_kbps.min(0x1FFF) as u16;

    // EC3SpecificBox with one independent substream:
    // data_rate(13) num_ind_sub(3)=0 | fscod(2) bsid(5) reserved(1) asvc(1) bsmod(3) acmod(3)
    // lfeon(1) reserved(3) num_dep_sub(4) [chan_loc(9) | reserved(1)]
    let mut out = Vec::with_capacity(6);
    out.extend_from_slice(&(data_rate << 3).to_be_bytes());
    let fscod = if p.fscod == 3 { 3 } else { p.fscod };
    out.push((fscod << 6) | (p.bsid << 1));
    // asvc = 0, bsmod = 0 (complete main audio service).
    out.push((p.acmod << 1) | p.lfeon);
    if num_dep_sub > 0 {
        out.push(((num_dep_sub & 0x0F) << 1) | ((chan_loc >> 8) as u8 & 1));
        out.push(chan_loc as u8);
    } else {
        out.push(0);
    }

    let dep_channels: u16 = (0..9)
        .filter(|i| chan_loc & (0x100 >> i) != 0)
        .map(|i| CHAN_LOC_CHANNELS[i])
        .sum();

    Some(Ac3Config {
        specific_box: out,
        channels: ACMOD_CHANNELS[usize::from(p.acmod)] + u16::from(p.lfeon) + dep_channels,
        sample_rate: p.sample_rate,
        samples_per_block: samples_per_frame,
        acmod: p.acmod,
        lfeon: p.lfeon == 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MSB-first bit writer used to build synthetic syncframe headers.
    struct W {
        bytes: Vec<u8>,
        bits: usize,
    }
    impl W {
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

    fn eac3_frame(
        strmtyp: u32,
        acmod: u32,
        lfeon: u32,
        chanmap: Option<u16>,
        bytes: usize,
    ) -> Vec<u8> {
        let mut w = W::new();
        w.put(16, 0x0B77);
        w.put(2, strmtyp);
        w.put(3, 0);
        w.put(11, (bytes / 2 - 1) as u32);
        w.put(2, 0); // 48 kHz
        w.put(2, 3); // 6 blocks
        w.put(3, acmod);
        w.put(1, lfeon);
        w.put(5, 16);
        w.put(5, 31); // dialnorm
        w.put(1, 0); // compre
        if let Some(map) = chanmap {
            w.put(1, 1);
            w.put(16, u32::from(map));
        }
        let mut out = w.bytes;
        out.resize(bytes, 0);
        out
    }

    #[test]
    fn eac3_51_reports_six_channels_and_51_dec3() {
        let au = eac3_frame(0, 7, 1, None, 2560);
        let cfg = parse_access_unit(&au, true).expect("valid E-AC-3");
        assert_eq!(cfg.channels, 6);
        assert_eq!(cfg.sample_rate, 48_000);
        assert_eq!(cfg.samples_per_block, 1536);
        // 2560 bytes per 1536 samples at 48 kHz = 640 kbit/s.
        let data_rate = u16::from_be_bytes([cfg.specific_box[0], cfg.specific_box[1]]) >> 3;
        assert_eq!(data_rate, 640);
        assert_eq!(cfg.specific_box[2], 16 << 1); // fscod 0, bsid 16
        assert_eq!(cfg.specific_box[3], (7 << 1) | 1); // acmod 3/2, LFE
        assert_eq!(cfg.specific_box.len(), 5);
    }

    #[test]
    fn eac3_71_counts_dependent_substream_channels() {
        let mut au = eac3_frame(0, 7, 1, None, 1024);
        // Dependent substream carrying Lrs/Rrs (chanmap bit 6 from the MSB).
        au.extend(eac3_frame(1, 2, 0, Some(1 << (15 - 6)), 512));
        let cfg = parse_access_unit(&au, true).expect("valid E-AC-3");
        assert_eq!(cfg.channels, 8);
        assert_eq!(cfg.specific_box.len(), 6);
        assert_eq!(cfg.specific_box[4] >> 1, 1); // num_dep_sub
    }

    #[test]
    fn ac3_51_builds_dac3() {
        let mut w = W::new();
        w.put(16, 0x0B77);
        w.put(16, 0); // crc1
        w.put(2, 0); // 48 kHz
        w.put(6, 30); // 448 kbit/s
        w.put(5, 8); // bsid
        w.put(3, 0); // bsmod
        w.put(3, 7); // 3/2
        w.put(2, 0); // cmixlev
        w.put(2, 0); // surmixlev
        w.put(1, 1); // lfeon
        let cfg = parse_access_unit(&w.bytes, false).expect("valid AC-3");
        assert_eq!(cfg.channels, 6);
        assert_eq!(cfg.specific_box, vec![0x10, 0x3D, 0xE0]);
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(parse_access_unit(&[0u8; 32], true).is_none());
        assert!(parse_access_unit(&[0x0B, 0x77], false).is_none());
    }
}
