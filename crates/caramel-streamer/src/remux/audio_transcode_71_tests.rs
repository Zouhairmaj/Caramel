//! 7.1 sound kept as 7.1 and the lossless LPCM bridge (CAR-249): every channel of a 7.1
//! source must come out on its own Opus channel instead of being folded into 5.1, and LPCM
//! output must hand back the source samples unchanged. Synthetic PCM, no external tool.

use super::*;

const SR: u32 = 48_000;
/// 20 ms packets, 300 ms in all.
const PACKET_SAMPLES: usize = 960;
const PACKETS: u64 = 15;

/// A tone of `hz` at -10 dBFS, as a 24-bit integer.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the tone is in [-0.3, 0.3], scaled to the 24-bit range"
)]
fn tone_s24(hz: f64, n: usize) -> i32 {
    ((2.0 * std::f64::consts::PI * hz * n as f64 / f64::from(SR)).sin() * 0.3 * 8_388_607.0) as i32
}

/// Interleaved 24-bit little-endian PCM blocks; `sample(ch, n)` gives each sample.
fn pcm_s24_frames(channels: u16, sample: impl Fn(usize, usize) -> i32) -> Vec<MkvFrame> {
    (0..PACKETS)
        .map(|p| {
            let mut data = Vec::new();
            for i in 0..PACKET_SAMPLES {
                let n = usize::try_from(p).expect("small") * PACKET_SAMPLES + i;
                for ch in 0..usize::from(channels) {
                    data.extend_from_slice(&sample(ch, n).to_le_bytes()[..3]);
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

fn pcm_source(channels: u16, bits: u16) -> AudioSourceConfig {
    AudioSourceConfig {
        codec: MkvCodec::PcmIntLe,
        codec_private: Vec::new(),
        sample_rate: SR,
        channels,
        bit_depth: Some(bits),
        timeline_origin_ns: None,
        codec_delay_ns: 0,
    }
}

#[test]
fn opus_71_layout_uses_the_vorbis_71_mapping() {
    let layout = OpusLayout::seven_one();
    assert_eq!(layout.channels, 8);
    assert_eq!(
        layout.dops(),
        [
            0, 8, 0, 0, 0, 0, 0xBB, 0x80, 0, 0, // version, channels, pre-skip, 48 kHz, gain
            1, 5, 3, // family 1, 5 streams, 3 coupled
            0, 6, 1, 2, 3, 4, 5, 7, // RFC 7845 §5.1.1.2, 7.1
        ]
    );
}

/// Which Opus output channel (Vorbis order `L C R SL SR BL BR LFE`) holds most of the energy
/// when only source channel `active` (WAV order `L R C LFE BL BR SL SR`) plays.
fn loudest_opus_channel(active: usize) -> (usize, Vec<f64>) {
    // 100 Hz stays inside the band the LFE stream keeps.
    let frames = pcm_s24_frames(8, |ch, n| if ch == active { tone_s24(100.0, n) } else { 0 });
    let layout = OpusLayout::seven_one();
    let out = transcode_segment(&frames, 2, &pcm_source(8, 24), &layout, 0, 300, false)
        .unwrap_or_else(|err| panic!("channel {active}: {err}"));
    assert_eq!(out.len(), 15, "300 ms = 15 Opus packets of 20 ms");
    let mut decoder = OpusMSDecoder::new(48_000, 8, 1).expect("decoder");
    let mut pcm = vec![0.0_f32; 960 * 8];
    let mut energy = vec![0.0_f64; 8];
    for packet in &out[1..] {
        let n = decoder
            .decode(&packet.data, 960, &mut pcm)
            .expect("decode packet");
        for frame in pcm[..n * 8].as_chunks::<8>().0 {
            for (e, &s) in energy.iter_mut().zip(frame) {
                *e += f64::from(s).powi(2);
            }
        }
    }
    let loudest = energy
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
        .expect("8 channels");
    (loudest, energy)
}

#[test]
fn each_71_channel_keeps_its_own_opus_channel() {
    // WAV L R C LFE BL BR SL SR → Vorbis L C R SL SR BL BR LFE
    let expected = [0, 2, 1, 7, 5, 6, 3, 4];
    for (active, &want) in expected.iter().enumerate() {
        let (loudest, energy) = loudest_opus_channel(active);
        assert_eq!(loudest, want, "source channel {active}: {energy:?}");
        let others = energy
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != want)
            .map(|(_, e)| *e)
            .fold(0.0_f64, f64::max);
        assert!(
            energy[want] > 1.0 && others < energy[want] * 0.05,
            "source channel {active} leaks into another channel: {energy:?}"
        );
    }
}

#[test]
fn a_61_source_keeps_every_channel_in_a_71_output() {
    // WAV 6.1 L R C LFE BC SL SR (CAR-278) → 7.1 L R C LFE BL BR SL SR, the back centre
    // spread to both backs at -3 dB.
    let hz = [440.0, 554.0, 659.0, 80.0, 880.0, 988.0, 1175.0];
    let frames = pcm_s24_frames(7, |ch, n| tone_s24(hz[ch], n));
    let out = transcode_segment_with_codec(
        &frames,
        2,
        &pcm_source(7, 24),
        &OpusLayout::seven_one(),
        0,
        300,
        false,
        AudioOutputCodec::Lpcm,
    )
    .expect("transcode");
    let output: Vec<u8> = out.iter().flat_map(|f| f.data.clone()).collect();
    assert_eq!(output.len(), 15 * 960 * 8 * 3, "8 channels out");
    let sample = |n: usize, ch: usize| {
        let at = (n * 8 + ch) * 3;
        i32::from_le_bytes([0, output[at], output[at + 1], output[at + 2]]) >> 8
    };
    let back = |n: usize| f64::from(tone_s24(880.0, n)) * std::f64::consts::FRAC_1_SQRT_2;
    for n in (0..15 * 960).step_by(37) {
        for (out_ch, src_ch) in [(0, 0), (1, 1), (2, 2), (3, 3), (6, 5), (7, 6)] {
            assert!(
                (sample(n, out_ch) - tone_s24(hz[src_ch], n)).abs() <= 1,
                "sample {n}, channel {out_ch}"
            );
        }
        for out_ch in [4, 5] {
            assert!(
                (f64::from(sample(n, out_ch)) - back(n)).abs() <= 2.0,
                "sample {n}, back channel {out_ch}"
            );
        }
    }
}

#[test]
fn aac_61_surrounds_land_on_the_71_sides_and_its_back_centre_on_both_backs() {
    // rusty_aac order for AAC 6.1: L R C LFE BL BR BC (CAR-278).
    let mut planes: Vec<Vec<f32>> = (0..7).map(|c| vec![c as f32]).collect();
    aac_61_to_wav_order(&mut planes);
    let (chans, layout) = normalize_symphonia_channels(&planes, &Channels::Discrete(7));
    assert_eq!(layout.acmod, ACMOD_7_1);
    let back = 6.0 * std::f32::consts::FRAC_1_SQRT_2;
    // 7.1 out: L R C LFE BL BR SL SR.
    let expected = [0.0, 1.0, 2.0, 3.0, back, back, 4.0, 5.0];
    let got: Vec<f32> = chans.iter().map(|c| c[0]).collect();
    assert_eq!(got, expected);
}

#[test]
fn a_71_source_still_folds_to_51_for_a_51_output() {
    // A side surround (SL, WAV 6) lands on the 5.1 left surround (Vorbis 3).
    let frames = pcm_s24_frames(8, |ch, n| if ch == 6 { tone_s24(440.0, n) } else { 0 });
    let layout = OpusLayout::for_source(7, true);
    let out = transcode_segment(&frames, 2, &pcm_source(8, 24), &layout, 0, 300, false)
        .expect("transcode");
    let mut decoder = OpusMSDecoder::new(48_000, 6, 1).expect("decoder");
    let mut pcm = vec![0.0_f32; 960 * 6];
    let mut energy = [0.0_f64; 6];
    for packet in &out[1..] {
        let n = decoder.decode(&packet.data, 960, &mut pcm).expect("decode");
        for frame in pcm[..n * 6].as_chunks::<6>().0 {
            for (e, &s) in energy.iter_mut().zip(frame) {
                *e += f64::from(s).powi(2);
            }
        }
    }
    let loudest = energy
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i);
    assert_eq!(loudest, Some(3), "{energy:?}");
}

#[test]
fn lpcm_hands_back_the_24_bit_source_samples_unchanged() {
    let hz = [440.0, 554.0, 659.0, 80.0, 880.0, 988.0, 1175.0, 1319.0];
    let frames = pcm_s24_frames(8, |ch, n| tone_s24(hz[ch], n));
    let layout = OpusLayout::seven_one();
    let out = transcode_segment_with_codec(
        &frames,
        2,
        &pcm_source(8, 24),
        &layout,
        0,
        300,
        false,
        AudioOutputCodec::Lpcm,
    )
    .expect("transcode");
    assert_eq!(out.len(), 15, "300 ms = 15 LPCM samples of 960 frames");
    for (j, frame) in out.iter().enumerate() {
        assert_eq!(frame.pts_ns, j as u64 * 20_000_000);
        assert_eq!(frame.duration_ns, Some(20_000_000));
        assert_eq!(frame.data.len(), 960 * 8 * 3);
    }
    let source: Vec<u8> = frames.iter().flat_map(|f| f.data.clone()).collect();
    let output: Vec<u8> = out.iter().flat_map(|f| f.data.clone()).collect();
    assert!(
        source == output,
        "LPCM output differs from the 24-bit source"
    );
}

#[test]
fn lpcm_of_a_16_bit_source_stays_16_bit() {
    let frames = pcm_s24_frames(2, |ch, n| tone_s24(if ch == 0 { 440.0 } else { 660.0 }, n));
    // Same samples written as 16-bit: keep the top 16 bits of each 24-bit sample.
    let frames16: Vec<MkvFrame> = frames
        .into_iter()
        .map(|mut f| {
            f.data = f
                .data
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|s| [s[1], s[2]])
                .collect();
            f
        })
        .collect();
    let source = pcm_source(2, 16);
    assert_eq!(lpcm_bits_per_sample(&source), 16);
    let out = transcode_segment_with_codec(
        &frames16,
        2,
        &source,
        &OpusLayout::stereo(),
        0,
        300,
        false,
        AudioOutputCodec::Lpcm,
    )
    .expect("transcode");
    let input: Vec<u8> = frames16.iter().flat_map(|f| f.data.clone()).collect();
    let output: Vec<u8> = out.iter().flat_map(|f| f.data.clone()).collect();
    assert!(
        input == output,
        "LPCM output differs from the 16-bit source"
    );
}

#[test]
fn lpcm_is_described_by_a_little_endian_pcmc_box() {
    assert_eq!(lpcm_pcmc_payload(24), [1, 24]);
    assert_eq!(lpcm_pcmc_payload(16), [1, 16]);
    assert_eq!(
        AudioOutputCodec::from_query(Some("LPCM")),
        Some(AudioOutputCodec::Lpcm)
    );
    assert_eq!(
        AudioOutputCodec::Lpcm.query_param(),
        Some("audio_codec=lpcm")
    );
}

#[test]
fn truehd_71_channels_are_put_in_wav_order() {
    use truehd::structs::channel::ChannelLabel as L;
    // TrueHD names the side pair Ls/Rs and the back pair Lb/Rb.
    let labels = [L::L, L::R, L::C, L::LFE, L::Ls, L::Rs, L::Lb, L::Rb];
    assert_eq!(
        truehd_wav_order(&labels),
        Some((vec![0, 1, 2, 3, 6, 7, 4, 5], ACMOD_7_1))
    );
    // 5.1 keeps its order.
    let labels = [L::L, L::R, L::C, L::LFE, L::Ls, L::Rs];
    assert_eq!(truehd_wav_order(&labels), Some((vec![0, 1, 2, 3, 4, 5], 7)));
    // 6.1: the back centre Cb after the LFE, then the side pair (CAR-278).
    let labels = [L::L, L::R, L::C, L::LFE, L::Ls, L::Rs, L::Cb];
    assert_eq!(
        truehd_wav_order(&labels),
        Some((vec![0, 1, 2, 3, 6, 4, 5], ACMOD_7_1))
    );
    // A layout Caramel does not place falls back to the channel-count rules.
    let labels = [L::L, L::R, L::C, L::LFE, L::Ls, L::Rs, L::Tfl, L::Tfr];
    assert_eq!(truehd_wav_order(&labels), None);
}

#[test]
fn a_51_truehd_stream_the_container_calls_71_still_plays_its_51() {
    // Raw TrueHD 5.1 from ffmpeg (test-only tool), decoded as if Matroska said 8 channels:
    // the stream has no 8-channel presentation, so its 6-channel one must come out, not silence.
    let dir = tempfile::tempdir().expect("tempdir");
    let raw = dir.path().join("51.thd");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("sine=frequency=440:sample_rate=48000:duration=1")
        .args(["-af", "pan=5.1(side)|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0"])
        .args(["-c:a", "truehd", "-strict", "-2", "-f", "truehd"])
        .arg(&raw)
        .status()
        .expect("ffmpeg must be installed for tests");
    assert!(status.success());
    let bytes = std::fs::read(&raw).expect("read raw TrueHD");
    let mut backend = TrueHdBackend::new(8).expect("decoder");
    let (mut frames, mut energy) = (0usize, 0.0_f64);
    for chunk in bytes.chunks(4096) {
        if let Some((chans, layout, rate)) = backend.decode(chunk) {
            assert_eq!(chans.len(), 6, "5.1 planes");
            assert_eq!((layout.acmod, layout.lfeon, rate), (7, true, 48_000));
            frames += chans[0].len();
            energy += chans[0].iter().map(|&s| f64::from(s).powi(2)).sum::<f64>();
        }
    }
    assert!(frames > 40_000, "decoded {frames} frames of 48,000");
    assert!(energy > 1.0, "the 5.1 presentation came out silent");
}
