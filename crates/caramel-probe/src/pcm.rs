//! Uncompressed sound in QuickTime and MP4 files (`CAR-388`): what the sample entry of an audio
//! track says about its samples.
//!
//! The four-letter code alone is not enough. `twos` holds 8 or 16 bits, `in24` is big-endian
//! unless an `enda` box says otherwise, and `lpcm` says everything in fields of its own. The
//! scanner names the format from here and the HLS remux decodes it from here, so both agree.

/// How one sample is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcmEncoding {
    SignedInt,
    /// 8 bits only.
    UnsignedInt,
    Float,
    ALaw,
    MuLaw,
}

/// The samples of an uncompressed audio track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcmFormat {
    pub encoding: PcmEncoding,
    /// Bits of one stored sample: 8, 16, 24, 32 or 64.
    pub bits: u16,
    pub little_endian: bool,
    pub channels: u16,
    /// `None` when the entry gives no usable rate.
    pub sample_rate: Option<u32>,
    /// Where to find each channel of the WAV order (`L R C LFE Ls Rs`) in the file; empty when
    /// the file already follows it, or does not say.
    pub channel_order: Vec<u8>,
}

/// Most channels taken from a sample entry.
const MAX_CHANNELS: u32 = 64;

impl PcmFormat {
    /// Reads the `body` of an audio sample entry (after its size and `fourcc`). `None` when it
    /// is not uncompressed sound, or not a layout Caramel reads.
    #[must_use]
    pub fn from_sample_entry(fourcc: &[u8; 4], body: &[u8]) -> Option<Self> {
        let version = be16(body, 8)?;
        let children = body
            .get(
                match version {
                    0 => 28,
                    1 => 44,
                    2 => 64,
                    _ => return None,
                }..,
            )
            .unwrap_or_default();
        let (channels, sample_rate) = if version == 2 {
            let rate = f64::from_be_bytes(body.get(32..40)?.try_into().ok()?);
            // A float to integer conversion saturates: a rate out of range is dropped below.
            (be32(body, 40)?, rate.round() as u32)
        } else {
            (u32::from(be16(body, 16)?), be32(body, 24)? >> 16)
        };
        if !(1..=MAX_CHANNELS).contains(&channels) {
            return None;
        }

        let coded_bits = be16(body, 18)?;
        let (encoding, bits, little_endian) = match fourcc {
            b"sowt" => (PcmEncoding::SignedInt, coded_bits, true),
            b"twos" => (PcmEncoding::SignedInt, coded_bits, little_endian(children)),
            b"raw " | b"NONE" if coded_bits == 8 => (PcmEncoding::UnsignedInt, 8, false),
            b"raw " | b"NONE" => (PcmEncoding::SignedInt, coded_bits, little_endian(children)),
            b"in24" => (PcmEncoding::SignedInt, 24, little_endian(children)),
            b"in32" => (PcmEncoding::SignedInt, 32, little_endian(children)),
            b"fl32" => (PcmEncoding::Float, 32, little_endian(children)),
            b"fl64" => (PcmEncoding::Float, 64, little_endian(children)),
            b"alaw" => (PcmEncoding::ALaw, 8, false),
            b"ulaw" => (PcmEncoding::MuLaw, 8, false),
            b"lpcm" if version == 2 => lpcm_fields(body, channels)?,
            b"ipcm" | b"fpcm" => {
                // ISO/IEC 23003-5 `pcmC`: version and flags, format flags, bits per sample.
                let config = child(children, b"pcmC")?;
                let encoding = if fourcc == b"ipcm" {
                    PcmEncoding::SignedInt
                } else {
                    PcmEncoding::Float
                };
                (
                    encoding,
                    u16::from(*config.get(5)?),
                    config.get(4)? & 1 == 1,
                )
            }
            _ => return None,
        };
        let known = match encoding {
            PcmEncoding::SignedInt => matches!(bits, 8 | 16 | 24 | 32),
            PcmEncoding::Float => matches!(bits, 32 | 64),
            PcmEncoding::UnsignedInt | PcmEncoding::ALaw | PcmEncoding::MuLaw => bits == 8,
        };
        known.then(|| Self {
            encoding,
            bits,
            little_endian,
            channels: channels as u16,
            sample_rate: (1..=768_000).contains(&sample_rate).then_some(sample_rate),
            channel_order: child(children, b"chan")
                .and_then(|chan| wav_channel_order(chan, channels))
                .unwrap_or_default(),
        })
    }

    /// Bytes of one moment of sound, all channels together.
    #[must_use]
    pub fn frame_bytes(&self) -> u32 {
        u32::from(self.bits / 8) * u32::from(self.channels)
    }

    /// The name `ffprobe` and Jellyfin give the format, such as `pcm_s24be`.
    #[must_use]
    pub fn codec_name(&self) -> String {
        let kind = match self.encoding {
            PcmEncoding::ALaw => return "pcm_alaw".to_owned(),
            PcmEncoding::MuLaw => return "pcm_mulaw".to_owned(),
            PcmEncoding::SignedInt => 's',
            PcmEncoding::UnsignedInt => 'u',
            PcmEncoding::Float => 'f',
        };
        let order = match (self.bits, self.little_endian) {
            (8, _) => "",
            (_, true) => "le",
            (_, false) => "be",
        };
        format!("pcm_{kind}{}{order}", self.bits)
    }
}

/// The fields of a version 2 `lpcm` entry (QuickTime File Format, `SoundDescriptionV2`).
fn lpcm_fields(body: &[u8], channels: u32) -> Option<(PcmEncoding, u16, bool)> {
    const FLOAT: u32 = 1;
    const BIG_ENDIAN: u32 = 1 << 1;
    const SIGNED: u32 = 1 << 2;
    const NOT_INTERLEAVED: u32 = 1 << 5;
    let bits = be32(body, 48)?;
    let flags = be32(body, 52)?;
    let packet_bytes = be32(body, 56)?;
    // Samples with padding (24 bits stored in 32) or one channel after the other are not read.
    if flags & NOT_INTERLEAVED != 0 || packet_bytes.checked_mul(8)? != bits.checked_mul(channels)? {
        return None;
    }
    let bits = u16::try_from(bits).ok()?;
    let encoding = if flags & FLOAT != 0 {
        PcmEncoding::Float
    } else if flags & SIGNED != 0 {
        PcmEncoding::SignedInt
    } else {
        PcmEncoding::UnsignedInt
    };
    Some((encoding, bits, flags & BIG_ENDIAN == 0))
}

/// Whether an `enda` box says the samples are little-endian; QuickTime puts it inside `wave`.
fn little_endian(children: &[u8]) -> bool {
    child(children, b"enda")
        .or_else(|| child(child(children, b"wave")?, b"enda"))
        .and_then(|b| be16(b, 0))
        == Some(1)
}

/// The place in the file of each channel of the WAV order, from a `chan` box. Only layouts made
/// of the six channels of 5.1 are read; `None` for any other, and when the order is WAV's.
fn wav_channel_order(chan: &[u8], channels: u32) -> Option<Vec<u8>> {
    // `AudioChannelLabel`: 1 left, 2 right, 3 centre, 4 LFE, 5 and 6 the surround pair.
    let labels: Vec<u32> = match be32(chan, 4)? {
        // `kAudioChannelLayoutTag_UseChannelDescriptions`: 20 bytes for each channel.
        0 => {
            if be32(chan, 12)? != channels || channels > 6 {
                return None;
            }
            (0..channels as usize)
                .map(|n| be32(chan, 16 + n * 20))
                .collect::<Option<_>>()?
        }
        0x0076_0005 => vec![1, 2, 5, 6, 3],
        0x0077_0005 => vec![1, 3, 2, 5, 6],
        0x0078_0005 => vec![3, 1, 2, 5, 6],
        0x007A_0006 => vec![1, 2, 5, 6, 3, 4],
        0x007B_0006 => vec![1, 3, 2, 5, 6, 4],
        0x007C_0006 => vec![3, 1, 2, 5, 6, 4],
        _ => return None,
    };
    if labels.len() != channels as usize || labels.iter().any(|l| !(1..=6).contains(l)) {
        return None;
    }
    let mut order: Vec<u8> = (0..labels.len() as u8).collect();
    order.sort_by_key(|&n| labels[usize::from(n)]);
    let distinct = order
        .windows(2)
        .all(|w| labels[usize::from(w[0])] != labels[usize::from(w[1])]);
    (distinct && !order.is_sorted()).then_some(order)
}

/// The first child box `kind` of `data`.
fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let mut rest = data;
    loop {
        let size = be32(rest, 0)? as usize;
        let body = rest.get(8..size)?;
        if rest.get(4..8)? == kind {
            return Some(body);
        }
        rest = rest.get(size..)?;
    }
}

fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    fn entry(channels: u16, bits: u16, children: &[u8]) -> Vec<u8> {
        let mut body = vec![0u8; 28];
        body[16..18].copy_from_slice(&channels.to_be_bytes());
        body[18..20].copy_from_slice(&bits.to_be_bytes());
        body[24..28].copy_from_slice(&(48_000u32 << 16).to_be_bytes());
        body.extend_from_slice(children);
        body
    }

    fn name(fourcc: &[u8; 4], body: &[u8]) -> Option<String> {
        PcmFormat::from_sample_entry(fourcc, body).map(|f| f.codec_name())
    }

    #[test]
    fn iso_pcm_says_its_order_and_size_in_pcmc() {
        let config = |flags: u8, bits: u8| boxed(b"pcmC", &[0, 0, 0, 0, flags, bits]);
        let named = |fourcc, flags, bits| name(fourcc, &entry(2, 16, &config(flags, bits)));
        assert_eq!(named(b"ipcm", 1, 16).as_deref(), Some("pcm_s16le"));
        assert_eq!(named(b"ipcm", 0, 24).as_deref(), Some("pcm_s24be"));
        assert_eq!(named(b"fpcm", 1, 32).as_deref(), Some("pcm_f32le"));
        assert_eq!(named(b"ipcm", 1, 20), None);
        assert_eq!(name(b"ipcm", &entry(2, 16, &[])), None);
    }

    #[test]
    fn a_chan_box_gives_the_place_of_each_channel() {
        let tag = |tag: u32| {
            boxed(
                b"chan",
                &[&[0; 4][..], &tag.to_be_bytes(), &[0; 8]].concat(),
            )
        };
        let order = |channels, children: &[u8]| {
            PcmFormat::from_sample_entry(b"sowt", &entry(channels, 16, children))
                .expect("sowt")
                .channel_order
        };
        // L R C LFE Ls Rs is the WAV order already.
        assert!(order(6, &tag(0x0079_0006)).is_empty());
        // L R Ls Rs C LFE.
        assert_eq!(order(6, &tag(0x007A_0006)), [0, 1, 4, 5, 2, 3]);
        // C L R Ls Rs LFE.
        assert_eq!(order(6, &tag(0x007C_0006)), [1, 2, 0, 5, 3, 4]);
        // A layout of another channel count is not followed.
        assert!(order(2, &tag(0x007C_0006)).is_empty());

        // The same, one label for each channel: R then L.
        let mut chan = [0u8; 16].to_vec();
        chan[15] = 2;
        for label in [2u32, 1] {
            chan.extend_from_slice(&label.to_be_bytes());
            chan.extend_from_slice(&[0; 16]);
        }
        assert_eq!(order(2, &boxed(b"chan", &chan)), [1, 0]);
        // Two channels with the same label, or a list cut short: left as they come.
        chan[39] = 2;
        assert!(order(2, &boxed(b"chan", &chan)).is_empty());
        assert!(order(2, &boxed(b"chan", &chan[..30])).is_empty());
    }

    #[test]
    fn what_cannot_be_read_is_refused() {
        assert_eq!(name(b"mp4a", &entry(2, 16, &[])), None);
        assert_eq!(name(b"sowt", &entry(0, 16, &[])), None);
        assert_eq!(name(b"sowt", &entry(2, 12, &[])), None);
        // `lpcm` needs the fields of version 2, whole and packed.
        assert_eq!(name(b"lpcm", &entry(2, 16, &[])), None);
        let mut lpcm = entry(3, 16, &[0; 36]);
        lpcm[8..10].copy_from_slice(&2u16.to_be_bytes());
        lpcm[32..40].copy_from_slice(&96_000f64.to_be_bytes());
        lpcm[40..44].copy_from_slice(&2u32.to_be_bytes());
        lpcm[48..52].copy_from_slice(&24u32.to_be_bytes());
        lpcm[52..56].copy_from_slice(&4u32.to_be_bytes());
        lpcm[56..60].copy_from_slice(&6u32.to_be_bytes());
        assert_eq!(name(b"lpcm", &lpcm).as_deref(), Some("pcm_s24le"));
        lpcm[56..60].copy_from_slice(&8u32.to_be_bytes());
        assert_eq!(name(b"lpcm", &lpcm), None);
        // Cut anywhere, it is refused or read, never a panic.
        for end in 0..lpcm.len() {
            let _ = PcmFormat::from_sample_entry(b"lpcm", &lpcm[..end]);
        }
        // A box of size 0 does not loop.
        assert!(!little_endian(&[0; 64]));
    }
}
