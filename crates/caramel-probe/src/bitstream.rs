//! Elementary-stream signalling that container headers do not carry.
//!
//! Dolby Atmos and HDR10+ are invisible in Matroska / ISOBMFF track headers: they live in the
//! first bytes of the coded frames. These parsers read just enough of one frame to tell:
//!
//! - **Dolby Atmos in E-AC-3** (Dolby Digital Plus JOC): the `addbsi` field of the independent
//!   substream carries `flag_ec3_extension_type_a` and `complexity_index_type_a`
//!   (ETSI TS 103 420 §8.3; same reading as FFmpeg's `eac3_parse_header`).
//! - **Dolby Atmos in TrueHD**: a major sync announcing 4 substreams whose `substream_info`
//!   has its top bit set, i.e. a 16-channel presentation (same test as FFmpeg's `mlpdec`).
//! - **HDR10+** (SMPTE ST 2094-40): an ITU-T T.35 user-data SEI in the HEVC access unit with
//!   country `0xB5`, provider `0x003C`, provider-oriented code `0x0001`, application 4
//!   (CTA-861-H Annex S).
//!
//! Nothing here decodes audio or video.

/// Audio blocks per syncframe by E-AC-3 `numblkscod` (ATSC A/52 Annex E Table E2.3).
const EAC3_BLOCKS: [u32; 4] = [1, 2, 3, 6];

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

    fn flag(&mut self) -> Option<bool> {
        self.read(1).map(|b| b == 1)
    }

    fn skip(&mut self, n: u32) -> Option<()> {
        let end = self.pos.checked_add(n as usize)?;
        if end > self.data.len() * 8 {
            return None;
        }
        self.pos = end;
        Some(())
    }
}

/// Dolby Atmos signalling read from an E-AC-3 syncframe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Eac3Extension {
    /// `flag_ec3_extension_type_a`: the stream carries Joint Object Coding (Dolby Atmos).
    pub atmos: bool,
    /// `complexity_index_type_a`: number of decodable objects (16 for a typical Atmos mix),
    /// 0 when [`Self::atmos`] is false.
    pub complexity_index: u8,
}

/// Reads the Atmos (JOC) extension from the start of an E-AC-3 access unit.
///
/// `data` must start at the syncword of independent substream 0. Returns `None` when the
/// data is not such a frame or is too short to reach `addbsi`; returns an extension with
/// `atmos == false` for a plain Dolby Digital Plus frame.
#[must_use]
pub fn eac3_extension(data: &[u8]) -> Option<Eac3Extension> {
    let mut b = Bits::new(data);
    if b.read(16)? != 0x0B77 {
        return None;
    }
    let strmtyp = b.read(2)?;
    let substreamid = b.read(3)?;
    // Only the first independent substream carries the extension (strmtyp 1 = dependent,
    // 3 = reserved).
    if strmtyp == 1 || strmtyp == 3 || substreamid != 0 {
        return None;
    }
    b.skip(11)?; // frmsiz
    let fscod = b.read(2)?;
    let blocks = if fscod == 3 {
        b.skip(2)?; // fscod2
        6
    } else {
        EAC3_BLOCKS[b.read(2)? as usize]
    };
    let acmod = b.read(3)?;
    let lfeon = b.flag()?;
    let bsid = b.read(5)?;
    if !(11..=16).contains(&bsid) {
        return None;
    }
    // Dual mono (acmod 0) repeats per-programme fields.
    let programmes = if acmod == 0 { 2 } else { 1 };
    for _ in 0..programmes {
        b.skip(5)?; // dialnorm
        if b.flag()? {
            b.skip(8)?; // compr
        }
    }

    // Mixing metadata.
    if b.flag()? {
        if acmod > 2 {
            b.skip(2)?; // dmixmod
            if acmod & 1 != 0 {
                b.skip(6)?; // ltrtcmixlev, lorocmixlev
            }
            if acmod & 4 != 0 {
                b.skip(6)?; // ltrtsurmixlev, lorosurmixlev
            }
        }
        if lfeon && b.flag()? {
            b.skip(5)?; // lfemixlevcod
        }
        if strmtyp == 0 {
            for _ in 0..programmes {
                if b.flag()? {
                    b.skip(6)?; // pgmscl
                }
            }
            if b.flag()? {
                b.skip(6)?; // extpgmscl
            }
            match b.read(2)? {
                1 => b.skip(5)?,
                2 => b.skip(12)?,
                3 => {
                    let mixdeflen = b.read(5)?;
                    b.skip((mixdeflen + 2) * 8)?;
                }
                _ => {}
            }
            if acmod < 2 {
                for _ in 0..programmes {
                    if b.flag()? {
                        b.skip(14)?; // panmean, paninfo
                    }
                }
            }
            if b.flag()? {
                for _ in 0..blocks {
                    if blocks == 1 || b.flag()? {
                        b.skip(5)?; // blkmixcfginfo
                    }
                }
            }
        }
    }

    // Informational metadata.
    if b.flag()? {
        b.skip(3 + 2)?; // bsmod, copyrightb, origbs
        if acmod == 2 {
            b.skip(4)?; // dsurmod, dheadphonmod
        }
        if acmod >= 6 {
            b.skip(2)?; // dsurexmod
        }
        for _ in 0..programmes {
            if b.flag()? {
                b.skip(8)?; // mixlevel, roomtyp, adconvtyp
            }
        }
        if fscod != 3 {
            b.skip(1)?; // sourcefscod
        }
    }

    if strmtyp == 0 && blocks != 6 {
        b.skip(1)?; // convsync
    }
    if strmtyp == 2 && (blocks == 6 || b.flag()?) {
        b.skip(6)?; // frmsizecod
    }

    // Additional bitstream information: its first byte ends with the Atmos flag.
    if !b.flag()? {
        return Some(Eac3Extension {
            atmos: false,
            complexity_index: 0,
        });
    }
    let addbsil = b.read(6)?;
    b.skip(7)?; // reserved
    if !b.flag()? {
        return Some(Eac3Extension {
            atmos: false,
            complexity_index: 0,
        });
    }
    // The complexity index is the second addbsi byte; a one-byte addbsi cannot hold it.
    let complexity_index = if addbsil >= 1 { b.read(8)? as u8 } else { 0 };
    Some(Eac3Extension {
        atmos: true,
        complexity_index,
    })
}

/// Tells whether a TrueHD access unit announces a Dolby Atmos presentation.
///
/// Returns `None` when the access unit has no major sync (most do not: only one in a while
/// restarts the stream), `Some(true)` for Atmos, `Some(false)` for plain TrueHD.
#[must_use]
pub fn truehd_atmos(access_unit: &[u8]) -> Option<bool> {
    // 4 bytes of access-unit header, then the major sync: 0xF8726F, stream type 0xBA.
    let sync = access_unit.get(4..22)?;
    if sync[..4] != [0xF8, 0x72, 0x6F, 0xBA] {
        return None;
    }
    // Bits into the major sync: 32 sync + 32 format + 48 signature/flags + 16 rate
    // = byte 16: num_substreams(4) reserved(2) extended_substream_info(2); byte 17:
    // substream_info, whose top bit announces the 16-channel presentation.
    let num_substreams = sync[16] >> 4;
    let substream_info = sync[17];
    Some(num_substreams == 4 && substream_info & 0x80 != 0)
}

/// HEVC NAL unit types this module cares about (ITU-T H.265 Table 7-1).
const HEVC_NAL_PREFIX_SEI: u8 = 39;
/// SEI payload type of `user_data_registered_itu_t_t35`.
const SEI_USER_DATA_T35: u32 = 4;

/// Tells whether a length-prefixed HEVC access unit (the Matroska / ISOBMFF sample layout)
/// carries HDR10+ dynamic metadata.
///
/// `nal_length_size` is the size in bytes of each NAL length prefix (`lengthSizeMinusOne + 1`
/// from the `hvcC` record, almost always 4). `data` may be truncated: prefix SEI messages
/// come before the picture, so the first kilobytes of a frame are enough.
#[must_use]
pub fn hevc_has_hdr10_plus(data: &[u8], nal_length_size: usize) -> bool {
    if !(1..=4).contains(&nal_length_size) {
        return false;
    }
    let mut pos = 0usize;
    while pos + nal_length_size + 2 <= data.len() {
        let len = data[pos..pos + nal_length_size]
            .iter()
            .fold(0usize, |acc, &b| (acc << 8) | usize::from(b));
        pos += nal_length_size;
        if len < 2 {
            return false;
        }
        let nal_type = (data[pos] >> 1) & 0x3F;
        // Coded slices (types 0..=31) end the prefix part of the access unit.
        if nal_type < 32 {
            return false;
        }
        // `data` may stop inside this NAL: what is there is still looked at, then the walk
        // ends, since the next length would be read past the end (and, on a 32-bit target,
        // a position pushed to the maximum would overflow the loop's own check).
        let truncated = len > data.len() - pos;
        let end = if truncated { data.len() } else { pos + len };
        if nal_type == HEVC_NAL_PREFIX_SEI && sei_has_hdr10_plus(&data[pos + 2..end]) {
            return true;
        }
        if truncated {
            return false;
        }
        pos = end;
    }
    false
}

/// Walks the SEI messages of one SEI NAL payload (after the 2-byte NAL header).
fn sei_has_hdr10_plus(nal_payload: &[u8]) -> bool {
    let rbsp = strip_emulation_prevention(nal_payload);
    let mut pos = 0usize;
    // Each message: payload type and size coded as runs of 0xFF plus a final byte.
    while pos < rbsp.len() {
        let Some(payload_type) = read_sei_varint(&rbsp, &mut pos) else {
            return false;
        };
        let Some(payload_size) = read_sei_varint(&rbsp, &mut pos) else {
            return false;
        };
        let end = pos.saturating_add(payload_size as usize).min(rbsp.len());
        if payload_type == SEI_USER_DATA_T35 && is_hdr10_plus_t35(&rbsp[pos..end]) {
            return true;
        }
        if end >= rbsp.len() {
            return false;
        }
        pos = end;
        // Only the RBSP trailing bits (0x80) may follow the last message.
        if rbsp[pos..] == [0x80] {
            return false;
        }
    }
    false
}

fn read_sei_varint(data: &[u8], pos: &mut usize) -> Option<u32> {
    let mut value = 0u32;
    loop {
        let byte = *data.get(*pos)?;
        *pos += 1;
        value = value.checked_add(u32::from(byte))?;
        if byte != 0xFF {
            return Some(value);
        }
    }
}

/// ITU-T T.35 header of an HDR10+ message: country `0xB5` (USA), terminal provider `0x003C`
/// (Samsung), provider-oriented code `0x0001`, application identifier 4.
fn is_hdr10_plus_t35(payload: &[u8]) -> bool {
    payload.len() >= 7 && payload[..6] == [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04]
}

/// Removes the `emulation_prevention_three_byte` of every `00 00 03` sequence (H.265 §7.4.2).
fn strip_emulation_prevention(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0u8;
    for &byte in data {
        if zeros >= 2 && byte == 0x03 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 {
            zeros.saturating_add(1)
        } else {
            0
        };
        out.push(byte);
    }
    out
}

#[cfg(test)]
pub(crate) mod test_support {
    /// MSB-first bit writer used to build synthetic frames.
    #[derive(Default)]
    pub struct BitWriter {
        pub bytes: Vec<u8>,
        bits: usize,
    }

    impl BitWriter {
        pub fn put(&mut self, n: u32, v: u32) {
            for i in (0..n).rev() {
                if self.bits.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let bit = ((v >> i) & 1) as u8;
                if let Some(last) = self.bytes.last_mut() {
                    *last |= bit << (7 - (self.bits % 8));
                }
                self.bits += 1;
            }
        }
    }

    /// A 5.1 E-AC-3 independent frame header, with or without the Atmos extension.
    pub fn eac3_frame(complexity_index: Option<u8>) -> Vec<u8> {
        let mut w = BitWriter::default();
        w.put(16, 0x0B77);
        w.put(2, 0); // strmtyp: independent
        w.put(3, 0); // substreamid
        w.put(11, 767); // frmsiz: 1536 bytes
        w.put(2, 0); // 48 kHz
        w.put(2, 3); // 6 blocks
        w.put(3, 7); // acmod 3/2
        w.put(1, 1); // lfeon
        w.put(5, 16); // bsid
        w.put(5, 31); // dialnorm
        w.put(1, 0); // compre
        w.put(1, 0); // mixmdate
        w.put(1, 0); // infomdate
        match complexity_index {
            Some(index) => {
                w.put(1, 1); // addbsie
                w.put(6, 1); // addbsil: 2 bytes
                w.put(7, 0);
                w.put(1, 1); // flag_ec3_extension_type_a
                w.put(8, u32::from(index));
            }
            None => w.put(1, 0),
        }
        let mut out = w.bytes;
        out.resize(64, 0);
        out
    }

    /// A TrueHD access unit starting with a major sync.
    pub fn truehd_access_unit(atmos: bool) -> Vec<u8> {
        let mut au = vec![0u8; 4];
        au.extend_from_slice(&[0xF8, 0x72, 0x6F, 0xBA]);
        au.extend_from_slice(&[0u8; 12]);
        if atmos {
            au.extend_from_slice(&[0x40, 0x80]);
        } else {
            au.extend_from_slice(&[0x30, 0x00]);
        }
        au.extend_from_slice(&[0u8; 16]);
        au
    }

    /// A length-prefixed HEVC access unit: AUD, optional HDR10+ SEI, then a slice.
    pub fn hevc_access_unit(hdr10_plus: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut push = |nal: &[u8]| {
            out.extend_from_slice(&(nal.len() as u32).to_be_bytes());
            out.extend_from_slice(nal);
        };
        push(&[35 << 1, 1, 0x50]); // access unit delimiter
        // Mastering display SEI (type 137), always present on HDR10 video.
        let mut sei = vec![39 << 1, 1, 137, 24];
        sei.extend_from_slice(&[0x11; 24]);
        sei.push(0x80);
        push(&sei);
        if hdr10_plus {
            let t35 = [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04, 0x01, 0x40, 0x00, 0x0C];
            let mut sei = vec![39 << 1, 1, 4, t35.len() as u8];
            sei.extend_from_slice(&t35);
            sei.push(0x80);
            push(&sei);
        }
        push(&[19 << 1, 1, 0xAF, 0x00, 0x00, 0x03, 0x00, 0x42]); // IDR slice
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{BitWriter, eac3_frame, hevc_access_unit, truehd_access_unit};
    use super::*;

    #[test]
    fn eac3_atmos_flag_and_complexity_are_read() {
        assert_eq!(
            eac3_extension(&eac3_frame(Some(16))),
            Some(Eac3Extension {
                atmos: true,
                complexity_index: 16
            })
        );
    }

    #[test]
    fn plain_eac3_is_not_atmos() {
        assert_eq!(
            eac3_extension(&eac3_frame(None)),
            Some(Eac3Extension {
                atmos: false,
                complexity_index: 0
            })
        );
    }

    #[test]
    fn eac3_metadata_before_addbsi_is_skipped() {
        // Same 5.1 frame with mixing and informational metadata filled in.
        let mut w = BitWriter::default();
        w.put(16, 0x0B77);
        w.put(2, 0);
        w.put(3, 0);
        w.put(11, 767);
        w.put(2, 0);
        w.put(2, 3);
        w.put(3, 7);
        w.put(1, 1);
        w.put(5, 16);
        w.put(5, 27);
        w.put(1, 1); // compre
        w.put(8, 0xAA);
        w.put(1, 1); // mixmdate
        w.put(2, 1); // dmixmod
        w.put(6, 0); // centre mix levels
        w.put(6, 0); // surround mix levels
        w.put(1, 1); // lfemixlevcode
        w.put(5, 10);
        w.put(1, 0); // pgmscle
        w.put(1, 0); // extpgmscle
        w.put(2, 0); // mixdef
        w.put(1, 0); // frmmixcfginfoe
        w.put(1, 1); // infomdate
        w.put(3, 0); // bsmod
        w.put(2, 0); // copyrightb, origbs
        w.put(2, 0); // dsurexmod (acmod >= 6)
        w.put(1, 0); // audprodie
        w.put(1, 0); // sourcefscod
        w.put(1, 1); // addbsie
        w.put(6, 1);
        w.put(7, 0);
        w.put(1, 1);
        w.put(8, 12);
        let mut frame = w.bytes;
        frame.resize(64, 0);
        assert_eq!(
            eac3_extension(&frame),
            Some(Eac3Extension {
                atmos: true,
                complexity_index: 12
            })
        );
    }

    #[test]
    fn eac3_rejects_other_data() {
        assert_eq!(eac3_extension(&[0u8; 64]), None);
        assert_eq!(eac3_extension(&[0x0B, 0x77]), None);
        // A dependent substream never carries the extension.
        let mut dependent = eac3_frame(Some(16));
        dependent[2] |= 0x40;
        assert_eq!(eac3_extension(&dependent), None);
    }

    #[test]
    fn truehd_atmos_needs_four_substreams_and_the_16ch_flag() {
        assert_eq!(truehd_atmos(&truehd_access_unit(true)), Some(true));
        assert_eq!(truehd_atmos(&truehd_access_unit(false)), Some(false));
        assert_eq!(truehd_atmos(&[0u8; 64]), None);
        assert_eq!(truehd_atmos(&[0u8; 8]), None);
    }

    #[test]
    fn hdr10_plus_sei_is_found_before_the_slice() {
        assert!(hevc_has_hdr10_plus(&hevc_access_unit(true), 4));
        assert!(!hevc_has_hdr10_plus(&hevc_access_unit(false), 4));
        assert!(!hevc_has_hdr10_plus(&[], 4));
        assert!(!hevc_has_hdr10_plus(&hevc_access_unit(true), 0));
    }

    #[test]
    fn a_nal_length_past_the_end_of_the_sample_ends_the_walk() {
        // An access unit delimiter (type 35) that claims four gigabytes, then what would be
        // an HDR10+ SEI if the walk went on reading lengths from the middle of that NAL.
        let mut data = vec![0xFF, 0xFF, 0xFF, 0xFF, 35 << 1, 1];
        data.extend(hevc_access_unit(true));
        assert!(!hevc_has_hdr10_plus(&data, 4));

        // A NAL that ends exactly at the end of the sample is still walked past.
        let mut data = vec![0, 0, 0, 2, 35 << 1, 1];
        data.extend(hevc_access_unit(true));
        assert!(hevc_has_hdr10_plus(&data, 4));
    }

    #[test]
    fn hdr10_plus_survives_truncation_after_the_sei() {
        let au = hevc_access_unit(true);
        assert!(hevc_has_hdr10_plus(&au[..au.len() - 6], 4));
    }

    #[test]
    fn emulation_prevention_bytes_are_removed() {
        assert_eq!(
            strip_emulation_prevention(&[1, 0, 0, 3, 1, 0, 0, 3, 0, 0, 3]),
            vec![1, 0, 0, 1, 0, 0, 0, 0]
        );
    }
}
