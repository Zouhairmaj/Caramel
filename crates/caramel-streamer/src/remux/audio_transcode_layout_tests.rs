//! Surround PCM sources heard in stereo (CAR-277): each source channel must land on the
//! right side of the stereo mix (a voice in the centre on both sides, a left surround on the
//! left only…), for every channel count Caramel maps, and every PCM sample format a film
//! can carry must decode. Synthetic PCM, no external tool.

use super::*;

const SR: u32 = 48_000;
/// 20 ms packets, 300 ms in all.
const PACKET_SAMPLES: usize = 960;
const PACKETS: u64 = 15;

/// One sample of a 440 Hz tone at -10 dBFS, as `f64` in [-1, 1].
fn tone(n: usize) -> f64 {
    (2.0 * std::f64::consts::PI * 440.0 * n as f64 / f64::from(SR)).sin() * 0.3
}

/// How a PCM sample is written in the Matroska block.
#[derive(Clone, Copy, Debug)]
enum Format {
    U8,
    S16Le,
    S16Be,
    S24Le,
    S24Be,
    S32Le,
    S32Be,
    F32Le,
    F64Le,
}

impl Format {
    fn codec(self) -> MkvCodec {
        match self {
            Self::S16Be | Self::S24Be | Self::S32Be => MkvCodec::PcmIntBe,
            Self::F32Le | Self::F64Le => MkvCodec::PcmFloatLe,
            Self::U8 | Self::S16Le | Self::S24Le | Self::S32Le => MkvCodec::PcmIntLe,
        }
    }

    fn bits(self) -> u16 {
        match self {
            Self::U8 => 8,
            Self::S16Le | Self::S16Be => 16,
            Self::S24Le | Self::S24Be => 24,
            Self::S32Le | Self::S32Be | Self::F32Le => 32,
            Self::F64Le => 64,
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "samples are in [-1, 1], scaled to the integer range of their format"
    )]
    fn write(self, v: f64, out: &mut Vec<u8>) {
        match self {
            Self::U8 => out.push((v * 127.0 + 128.0) as u8),
            Self::S16Le => out.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes()),
            Self::S16Be => out.extend_from_slice(&((v * 32767.0) as i16).to_be_bytes()),
            Self::S24Le => out.extend_from_slice(&((v * 8_388_607.0) as i32).to_le_bytes()[..3]),
            Self::S24Be => out.extend_from_slice(&((v * 8_388_607.0) as i32).to_be_bytes()[1..]),
            Self::S32Le => out.extend_from_slice(&((v * 2_147_483_647.0) as i32).to_le_bytes()),
            Self::S32Be => out.extend_from_slice(&((v * 2_147_483_647.0) as i32).to_be_bytes()),
            Self::F32Le => out.extend_from_slice(&(v as f32).to_le_bytes()),
            Self::F64Le => out.extend_from_slice(&v.to_le_bytes()),
        }
    }
}

/// `channels` interleaved PCM channels: the tone on `active`, silence elsewhere.
fn pcm_frames(channels: u16, active: usize, format: Format) -> Vec<MkvFrame> {
    (0..PACKETS)
        .map(|p| {
            let mut data = Vec::new();
            for i in 0..PACKET_SAMPLES {
                let n = usize::try_from(p).expect("small") * PACKET_SAMPLES + i;
                for ch in 0..usize::from(channels) {
                    format.write(if ch == active { tone(n) } else { 0.0 }, &mut data);
                }
            }
            MkvFrame {
                track_number: 2,
                kind: TrackKind::Audio,
                pts_ns: p * 20_000_000,
                duration_ns: Some(20_000_000),
                is_keyframe: true,
                data,
            }
        })
        .collect()
}

fn source(channels: u16, format: Format) -> AudioSourceConfig {
    AudioSourceConfig {
        codec: format.codec(),
        codec_private: Vec::new(),
        sample_rate: SR,
        channels,
        bit_depth: Some(format.bits()),
        timeline_origin_ns: None,
        codec_delay_ns: 0,
    }
}

/// Transcodes to stereo Opus (no Night Mode) and returns the energy of the left and right
/// channels once decoded, after the encoder's first packet.
fn stereo_energy(channels: u16, active: usize, format: Format) -> (f64, f64) {
    let frames = pcm_frames(channels, active, format);
    let out = transcode_segment(
        &frames,
        2,
        &source(channels, format),
        &OpusLayout::stereo(),
        0,
        300,
        false,
    )
    .unwrap_or_else(|err| panic!("{channels} ch {format:?}: {err}"));
    assert_eq!(out.len(), 15, "300 ms = 15 Opus packets of 20 ms");
    let mut decoder = opus_pure::OpusDecoder::new(48_000, 2).expect("decoder");
    let mut pcm = vec![0.0_f32; 960 * 2];
    let (mut left, mut right) = (0.0_f64, 0.0_f64);
    for packet in &out[1..] {
        let n = decoder
            .decode(&packet.data, 960, &mut pcm)
            .expect("decode packet");
        for frame in pcm[..n * 2].as_chunks::<2>().0 {
            left += f64::from(frame[0]).powi(2);
            right += f64::from(frame[1]).powi(2);
        }
    }
    (left, right)
}

#[derive(Debug)]
enum Side {
    Left,
    Right,
    Both,
}

fn assert_side(channels: u16, active: usize, side: Side) {
    let (l, r) = stereo_energy(channels, active, Format::S16Le);
    let what = format!("{channels} ch, channel {active}: L={l:.1} R={r:.1}, expected {side:?}");
    match side {
        Side::Left => assert!(l > 1.0 && r < l * 0.01, "{what}"),
        Side::Right => assert!(r > 1.0 && l < r * 0.01, "{what}"),
        Side::Both => assert!(l > 1.0 && r > 1.0 && (l / r - 1.0).abs() < 0.1, "{what}"),
    }
}

#[test]
fn surround_pcm_channels_land_on_the_right_side_of_the_stereo_mix() {
    // 3.0: L R C.
    assert_side(3, 0, Side::Left);
    assert_side(3, 1, Side::Right);
    assert_side(3, 2, Side::Both);
    // Quad: L R RL RR (no centre).
    assert_side(4, 2, Side::Left);
    assert_side(4, 3, Side::Right);
    // 5.0: L R C RL RR.
    assert_side(5, 2, Side::Both);
    assert_side(5, 3, Side::Left);
    assert_side(5, 4, Side::Right);
    // 5.1: L R C LFE RL RR.
    assert_side(6, 2, Side::Both);
    assert_side(6, 4, Side::Left);
    assert_side(6, 5, Side::Right);
    // 6.1: L R C LFE BC SL SR (CAR-278), the back centre on both sides.
    assert_side(7, 0, Side::Left);
    assert_side(7, 1, Side::Right);
    assert_side(7, 2, Side::Both);
    assert_side(7, 4, Side::Both);
    assert_side(7, 5, Side::Left);
    assert_side(7, 6, Side::Right);
    // 7.1: L R C LFE RL RR SL SR, side and back surrounds folded on their own side.
    assert_side(8, 4, Side::Left);
    assert_side(8, 5, Side::Right);
    assert_side(8, 6, Side::Left);
    assert_side(8, 7, Side::Right);
    assert_side(8, 2, Side::Both);
}

#[test]
fn the_lfe_channel_is_left_out_of_the_stereo_mix() {
    for channels in [6, 7, 8] {
        let (l, r) = stereo_energy(channels, 3, Format::S16Le);
        assert!(l < 0.01 && r < 0.01, "{channels} ch: L={l} R={r}");
    }
}

#[test]
fn every_pcm_sample_format_decodes_to_the_same_sound() {
    for format in [
        Format::U8,
        Format::S16Le,
        Format::S16Be,
        Format::S24Le,
        Format::S24Be,
        Format::S32Le,
        Format::S32Be,
        Format::F32Le,
        Format::F64Le,
    ] {
        let mut decoder = AudioDecoderBackend::new(&source(2, format))
            .unwrap_or_else(|err| panic!("{format:?}: {err}"));
        // Two steps of the format's integer range (rounding when written, scale when
        // read); floats are exact.
        let tolerance = match format.bits() {
            8 => 2.0 / 127.0,
            16 => 2.0 / 32_767.0,
            _ => 1e-6,
        };
        let mut n = 0usize;
        for frame in pcm_frames(2, 0, format) {
            let (planes, layout, sample_rate) = decoder
                .decode_packet(&frame.data)
                .unwrap_or_else(|| panic!("{format:?}: packet not decoded"));
            assert_eq!(planes.len(), 2, "{format:?}");
            assert_eq!(layout.acmod, 2, "{format:?}");
            assert!(sample_rate == 0 || sample_rate == SR, "{format:?}");
            for (left, right) in planes[0].iter().zip(&planes[1]) {
                let expected = tone(n);
                assert!(
                    (f64::from(*left) - expected).abs() <= tolerance,
                    "{format:?} sample {n}: {left} instead of {expected}"
                );
                assert!(
                    right.abs() <= tolerance as f32,
                    "{format:?}: right channel silent"
                );
                n += 1;
            }
        }
        assert_eq!(n, PACKET_SAMPLES * PACKETS as usize, "{format:?}");
    }
}

#[test]
fn unsupported_pcm_bit_depths_are_refused() {
    for (codec, bits) in [(MkvCodec::PcmIntLe, 12), (MkvCodec::PcmIntBe, 20)] {
        let config = AudioSourceConfig {
            codec: codec.clone(),
            codec_private: Vec::new(),
            sample_rate: SR,
            channels: 2,
            bit_depth: Some(bits),
            timeline_origin_ns: None,
            codec_delay_ns: 0,
        };
        let err = transcode_segment(
            &pcm_frames(2, 0, Format::S16Le),
            2,
            &config,
            &OpusLayout::stereo(),
            0,
            300,
            false,
        )
        .expect_err("unsupported bit depth");
        assert!(
            matches!(&err, CaramelError::Validation(msg) if msg.contains(&bits.to_string())),
            "{codec:?} {bits}: {err}"
        );
    }
}

#[test]
fn flac_and_vorbis_tracks_without_their_headers_are_refused() {
    for codec in [MkvCodec::Flac, MkvCodec::Vorbis] {
        let config = AudioSourceConfig {
            codec: codec.clone(),
            codec_private: vec![1, 2, 3],
            sample_rate: SR,
            channels: 2,
            bit_depth: None,
            timeline_origin_ns: None,
            codec_delay_ns: 0,
        };
        let err = transcode_segment(
            &pcm_frames(2, 0, Format::S16Le),
            2,
            &config,
            &OpusLayout::stereo(),
            0,
            300,
            false,
        )
        .expect_err("missing codec headers");
        // Refused with an error the segment request reports, never a panic.
        assert!(
            matches!(err, CaramelError::Validation(_) | CaramelError::Internal(_)),
            "{codec:?}: {err}"
        );
    }
}
