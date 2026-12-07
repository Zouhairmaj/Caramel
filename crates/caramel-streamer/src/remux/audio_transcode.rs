//! On-the-fly AC-3 / E-AC-3 → Opus audio conversion for clients that cannot decode Dolby audio
//! (Chrome, Firefox). The video is never touched: only the audio samples of each HLS segment are
//! decoded and re-encoded, in pure Rust, inside the server process.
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
use opus_pure::multistream::OpusMSEncoder;

use crate::remux::mkv_reader::MkvFrame;

/// Opus always runs at 48 kHz in ISOBMFF.
pub const OPUS_SAMPLE_RATE: u32 = 48_000;
/// Samples per Opus packet (20 ms at 48 kHz).
pub const OPUS_FRAME_SAMPLES: u64 = 960;
/// Packets encoded before a segment's first packet and dropped, to warm the encoder up.
pub const WARMUP_PACKETS: u64 = 4;
/// Nanoseconds per Opus packet.
const OPUS_FRAME_NS: u64 = 20_000_000;
/// Extra source audio read before the warm-up (decoder overlap + Matroska jitter), in ms.
pub const READ_MARGIN_MS: u64 = 100;
/// Encoder complexity: 8 to 10 are within noise of each other; 5 saves CPU on small NAS CPUs.
const OPUS_COMPLEXITY: i32 = 5;

/// Output layout chosen for a source channel layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpusLayout {
    /// Output channels (1, 2, 5 or 6).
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
                    _ => out.extend_from_slice(&[l, 0.0, r, 0.0, 0.0, 0.0]),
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

/// AC-3 audio coding mode of a decoded frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SourceLayout {
    acmod: u8,
    lfeon: bool,
}

impl SourceLayout {
    fn has_center(self) -> bool {
        matches!(self.acmod, 3 | 5 | 7)
    }

    fn surrounds(self) -> usize {
        match self.acmod {
            4 | 5 => 1,
            6 | 7 => 2,
            _ => 0,
        }
    }
}

/// Range of source audio a segment needs, in milliseconds `[start, end)`.
#[must_use]
pub fn source_window_ms(start_ms: u64, end_ms: u64) -> (u64, u64) {
    let first_packet = (start_ms * 48).div_ceil(OPUS_FRAME_SAMPLES);
    let warm_start = first_packet.saturating_sub(WARMUP_PACKETS) * OPUS_FRAME_SAMPLES / 48;
    (
        warm_start.saturating_sub(READ_MARGIN_MS),
        end_ms.saturating_add(READ_MARGIN_MS),
    )
}

/// Decodes the AC-3 / E-AC-3 `frames` (in timestamp order, covering at least
/// [`source_window_ms`]) and encodes the Opus packets of the segment `[start_ms, end_ms)`.
///
/// `end_ms == u64::MAX` means "up to the end of the decoded audio" (last segment).
///
/// # Errors
/// Returns [`CaramelError::Internal`] if the Opus encoder cannot be created or fails.
pub fn transcode_segment(
    frames: &[MkvFrame],
    track_number: u64,
    layout: &OpusLayout,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Vec<MkvFrame>> {
    let ch = usize::from(layout.channels);

    // 1. Decode into one contiguous 48 kHz buffer starting at `pcm_start` (sample index).
    let mut decoder = filmcraft_ac3::Decoder::new();
    let mut pcm: Vec<f32> = Vec::new();
    let mut pcm_start: Option<u64> = None;
    for frame in frames {
        let Some((chans, src_layout)) = decode_access_unit(&mut decoder, &frame.data) else {
            continue;
        };
        let frame_samples = chans.first().map_or(0, Vec::len) as u64;
        if frame_samples == 0 {
            continue;
        }
        let at = frame.pts_ns.saturating_mul(48) / 1_000_000;
        let start = *pcm_start.get_or_insert(at);
        let cursor = start + (pcm.len() / ch) as u64;
        if at > cursor + frame_samples / 2 {
            // Gap in the source timeline: keep it as silence so the grid stays in sync.
            let gap = (at - cursor) as usize * ch;
            pcm.resize(pcm.len() + gap, 0.0);
        }
        push_interleaved(&mut pcm, &chans, src_layout, layout);
    }
    let Some(pcm_start) = pcm_start else {
        return Ok(Vec::new());
    };
    let pcm_end = pcm_start + (pcm.len() / ch) as u64;

    // 2. Packet range of this segment on the global 20 ms grid.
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

    // 3. Encode, advancing the input by the encoder lookahead.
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

/// Decodes the primary syncframe of one Matroska access unit. A frame that fails to decode
/// (corrupt data, unsupported E-AC-3 tool) yields silence of the right length instead of a gap.
fn decode_access_unit(
    decoder: &mut filmcraft_ac3::Decoder,
    data: &[u8],
) -> Option<(Vec<Vec<f32>>, SourceLayout)> {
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
            return Some((chans, src));
        }
        offset = end;
    }
    None
}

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
}
