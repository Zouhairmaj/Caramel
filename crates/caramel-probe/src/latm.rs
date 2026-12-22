//! AAC in LATM / LOAS (ISO/IEC 14496-3 § 1.7), the sound of HD channels in DVB-T2 and of other
//! broadcasts (`CAR-379`): stream type `0x11` of a transport stream.
//!
//! Each LOAS frame is a sync word, a length and an `AudioMuxElement`: now and then a
//! `StreamMuxConfig` (which holds the `AudioSpecificConfig`), then the AAC access units, which
//! do not start on a byte boundary. Read here: one program with one layer, the only form
//! broadcasters and FFmpeg write. Nothing is decoded.

use crate::es::Bits;

/// Sample rates by `samplingFrequencyIndex`.
const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];
/// Bytes before the `AudioMuxElement` of a LOAS frame: sync word (11 bits) and length (13).
const LOAS_HEADER: usize = 3;

/// The last `StreamMuxConfig` read: how to cut the next elements, and what the sound is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamMux {
    /// The `AudioSpecificConfig`, moved to a byte boundary.
    pub config: Vec<u8>,
    /// Rate of the AAC core (half the output rate in HE-AAC): an access unit lasts 1024
    /// samples of it.
    pub sample_rate: u32,
    /// Output channels.
    pub channels: u16,
    /// Access units in each element.
    units: u32,
    /// Bytes of each access unit when the config fixes it, else they are in the element.
    fixed_len: Option<usize>,
}

/// Whole length of the LOAS frame that starts at `data[0]`; `None` when none does.
#[must_use]
pub fn loas_len(data: &[u8]) -> Option<usize> {
    let head = data.get(..LOAS_HEADER)?;
    (head[0] == 0x56 && head[1] & 0xE0 == 0xE0)
        .then(|| (usize::from(head[1] & 0x1F) << 8 | usize::from(head[2])) + LOAS_HEADER)
}

/// The first configuration in the start of a LATM stream.
#[must_use]
pub fn first_mux(data: &[u8]) -> Option<StreamMux> {
    let mut at = 0;
    while at + LOAS_HEADER <= data.len() {
        let Some(len) = loas_len(&data[at..]) else {
            at += 1;
            continue;
        };
        let mut mux = None;
        if let Some(frame) = data.get(at..at + len)
            && access_units(frame, &mut mux).is_some()
        {
            return mux;
        }
        // Not a frame, or one that relies on a configuration sent before: the sync word may
        // also be chance bytes, so look again right after it.
        at += 1;
    }
    None
}

/// The AAC access units of one whole LOAS frame, as MP4 and Matroska store them. `mux` is the
/// configuration read so far; a frame that carries a new one replaces it. `None` for a damaged
/// frame, or one before any configuration.
pub fn access_units(frame: &[u8], mux: &mut Option<StreamMux>) -> Option<Vec<Vec<u8>>> {
    let mut b = Bits::new(frame.get(LOAS_HEADER..)?);
    if !b.flag()? {
        // useSameStreamMux is 0: a new configuration.
        *mux = Some(stream_mux(&mut b)?);
    }
    let mux = mux.as_ref()?;
    let mut units = Vec::new();
    for _ in 0..mux.units {
        let len = match mux.fixed_len {
            Some(len) => len,
            None => {
                let mut len = 0_usize;
                loop {
                    let part = b.read(8)?;
                    len += part as usize;
                    if part != 255 {
                        break len;
                    }
                }
            }
        };
        units.push(b.bytes(len)?);
    }
    Some(units)
}

/// `StreamMuxConfig()`, from after `useSameStreamMux` to its end.
fn stream_mux(b: &mut Bits<'_>) -> Option<StreamMux> {
    let version = b.flag()?;
    if version && b.flag()? {
        return None; // audioMuxVersionA 1 is reserved
    }
    if version {
        latm_value(b)?; // taraBufferFullness
    }
    if !b.flag()? {
        return None; // allStreamsSameTimeFraming
    }
    let units = b.read(6)? + 1;
    if b.read(4)? != 0 || b.read(3)? != 0 {
        return None; // several programs or layers
    }
    let known_len = if version {
        Some(usize::try_from(latm_value(b)?).ok()?)
    } else {
        None
    };
    let start = b.position();
    let sound = audio_specific_config(b)?;
    let read = b.position() - start;
    // Version 1 gives the length of the configuration, which may end with an extension.
    let len = known_len.unwrap_or(read);
    if len < read {
        return None;
    }
    b.seek(start);
    let config = b.bits_to_bytes(len)?;
    let fixed_len = match b.read(3)? {
        0 => {
            b.skip(8)?; // latmBufferFullness
            None
        }
        1 => Some(b.read(9)? as usize + 20),
        _ => return None, // CELP and HVXC
    };
    if b.flag()? {
        // otherDataPresent: its length.
        if version {
            latm_value(b)?;
        } else {
            while b.flag()? {
                b.skip(8)?;
            }
            b.skip(8)?;
        }
    }
    if b.flag()? {
        b.skip(8)?; // crcCheckSum
    }
    Some(StreamMux {
        config,
        sample_rate: sound.0,
        channels: sound.1,
        units,
        fixed_len,
    })
}

/// `LatmGetValue()`.
fn latm_value(b: &mut Bits<'_>) -> Option<u32> {
    let bytes = b.read(2)? + 1;
    b.read(bytes * 8)
}

/// Core sample rate and output channels of an `AudioSpecificConfig`; `None` for a codec other
/// than AAC, 960-sample frames, or a channel layout the header does not name.
fn audio_specific_config(b: &mut Bits<'_>) -> Option<(u32, u16)> {
    let mut object_type = b.read(5)?;
    let sample_rate = sampling_frequency(b)?;
    let channel_config = b.read(4)?;
    // SBR (HE-AAC) and SBR with parametric stereo (HE-AAC v2) wrap the core's own type.
    let parametric_stereo = object_type == 29;
    if object_type == 5 || parametric_stereo {
        sampling_frequency(b)?;
        object_type = b.read(5)?;
    }
    if !(1..=4).contains(&object_type) {
        return None;
    }
    if b.flag()? {
        return None; // frameLengthFlag: 960 samples (DAB+)
    }
    if b.flag()? {
        b.skip(14)?; // coreCoderDelay
    }
    if b.flag()? {
        b.skip(1)?; // extensionFlag3
    }
    let channels = match channel_config {
        1 if parametric_stereo => 2,
        1..=6 => u16::try_from(channel_config).ok()?,
        7 | 12 => 8,
        11 => 7,
        _ => return None,
    };
    Some((sample_rate, channels))
}

fn sampling_frequency(b: &mut Bits<'_>) -> Option<u32> {
    match b.read(4)? {
        15 => b.read(24).filter(|rate| *rate > 0),
        index => RATES.get(index as usize).copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bits, most significant first, as `(value, count)`.
    fn loas(fields: &[(u32, u32)]) -> Vec<u8> {
        let mut bits = Vec::new();
        for &(value, count) in fields {
            bits.extend((0..count).rev().map(|i| value >> i & 1 == 1));
        }
        let body: Vec<u8> = bits
            .chunks(8)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0, |byte, (i, &bit)| byte | u8::from(bit) << (7 - i))
            })
            .collect();
        let mut out = vec![0x56, 0xE0 | (body.len() >> 8) as u8, body.len() as u8];
        out.extend(body);
        out
    }

    /// useSameStreamMux 0, version 0, same framing, one unit, one program, one layer.
    const START: [(u32, u32); 6] = [(0, 1), (0, 1), (1, 1), (0, 6), (0, 4), (0, 3)];
    /// Variable unit length with its buffer fullness, no other data, no CRC.
    const END: [(u32, u32); 4] = [(0, 3), (0xFF, 8), (0, 1), (0, 1)];
    /// AAC-LC, 48 kHz, stereo.
    const LC_STEREO: [(u32, u32); 4] = [(2, 5), (3, 4), (2, 4), (0, 3)];

    #[test]
    fn a_frame_with_its_configuration_then_one_without() {
        let unit = [(3, 8), (0xAB, 8), (0xCD, 8), (0xEF, 8)];
        let first = loas(&[&START[..], &LC_STEREO, &END, &unit].concat());
        assert_eq!(loas_len(&first), Some(first.len()));
        let mut mux = None;
        assert_eq!(
            access_units(&first, &mut mux).unwrap(),
            [[0xAB, 0xCD, 0xEF]]
        );
        let read = mux.clone().unwrap();
        assert_eq!((read.sample_rate, read.channels), (48_000, 2));
        assert_eq!(read.config, [0x11, 0x90], "the usual AAC-LC stereo bytes");

        let next = loas(&[(1, 1), (2, 8), (0x12, 8), (0x34, 8)]);
        assert_eq!(access_units(&next, &mut mux).unwrap(), [[0x12, 0x34]]);
        // Tuned in between two configurations: this one cannot be read alone.
        assert_eq!(access_units(&next, &mut None), None);
        assert_eq!(first_mux(&[next, first].concat()), Some(read));
    }

    #[test]
    fn he_aac_keeps_the_core_rate_and_v2_is_stereo() {
        // Object type 5, core 24 kHz, stereo, output 48 kHz, core type 2.
        let he = [(5, 5), (6, 4), (2, 4), (3, 4), (2, 5), (0, 3)];
        let frame = loas(&[&START[..], &he, &END, &[(1, 8), (9, 8)]].concat());
        let mux = first_mux(&frame).unwrap();
        assert_eq!((mux.sample_rate, mux.channels), (24_000, 2));
        assert_eq!(mux.config[0] >> 3, 5);
        let v2 = [(29, 5), (6, 4), (1, 4), (3, 4), (2, 5), (0, 3)];
        let frame = loas(&[&START[..], &v2, &END, &[(1, 8), (9, 8)]].concat());
        assert_eq!(first_mux(&frame).unwrap().channels, 2);
    }

    #[test]
    fn version_1_and_a_long_unit() {
        let start = [
            (0, 1),
            (1, 1),
            (0, 1),
            (0, 2),
            (7, 8), // taraBufferFullness
            (1, 1),
            (0, 6),
            (0, 4),
            (0, 3),
            (0, 2),
            (16, 8), // length of the configuration
        ];
        let mut unit = vec![(255, 8), (45, 8)];
        unit.extend((0..300).map(|i| (i & 0xFF, 8)));
        let frame = loas(&[&start[..], &LC_STEREO, &END, &unit].concat());
        let mut mux = None;
        let units = access_units(&frame, &mut mux).unwrap();
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].len(), 300);
        assert_eq!(units[0][299], 43);
        assert_eq!(mux.unwrap().config, [0x11, 0x90]);
    }

    #[test]
    fn what_cannot_be_read_gives_nothing() {
        let two_programs = [(0, 1), (0, 1), (1, 1), (0, 6), (1, 4), (0, 3)];
        assert_eq!(
            first_mux(&loas(&[&two_programs[..], &LC_STEREO, &END].concat())),
            None
        );
        // A unit longer than its frame.
        let cut = loas(&[&START[..], &LC_STEREO, &END, &[(200, 8), (1, 8)]].concat());
        assert_eq!(access_units(&cut, &mut None), None);
        for garbage in [&[][..], &[0x56], &[0x56, 0xE0, 0x00], &[0xFF; 64]] {
            assert_eq!(first_mux(garbage), None);
        }
    }
}
