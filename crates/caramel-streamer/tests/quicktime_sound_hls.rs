//! ALAC and uncompressed sound of `.mov`, `.m4v` and `.mp4` files through the HLS remux
//! (`CAR-388`): `ffmpeg` (test-only) writes the files and says what they sound like.
//!
//! The conversion is asked to stay lossless (FLAC) where samples are compared, on noise: a piece
//! off by one sample, a wrong byte order or two swapped channels all show.

use std::fs;
use std::path::Path;
use std::process::Command;

use caramel_streamer::{AudioOutputCodec, HlsOptions, HlsSession};
use tempfile::tempdir;

fn ffmpeg(args: &[&str], out: &Path) {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(out)
        .output()
        .expect("ffmpeg must be installed for tests");
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `secs` seconds of H.264 with the sound `source` (a lavfi graph) written in `codec`.
fn make_film(out: &Path, secs: &str, source: &str, sound: &[&str]) {
    let video = format!("testsrc2=size=160x120:rate=24:duration={secs}");
    #[rustfmt::skip]
    let mut args = vec![
        "-f", "lavfi", "-i", &video, "-f", "lavfi", "-i", source,
        "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "48",
    ];
    args.extend_from_slice(sound);
    ffmpeg(&args, out);
}

fn noise(rate: u32, secs: &str) -> String {
    format!("anoisesrc=sample_rate={rate}:amplitude=0.3:seed=7:duration={secs}")
}

fn lossless(path: &Path) -> HlsSession {
    HlsSession::open_with_options(
        path,
        HlsOptions {
            audio_output_codec: AudioOutputCodec::Flac,
            ..HlsOptions::default()
        },
    )
    .unwrap()
}

/// The pieces `pieces` of `session`, joined after the init segment.
fn write_pieces(session: &HlsSession, pieces: std::ops::Range<u32>, out: &Path) {
    let mut bytes = session.generate_init_segment().unwrap();
    for i in pieces {
        bytes.extend(session.generate_media_segment(i).unwrap());
    }
    fs::write(out, bytes).unwrap();
}

fn write_all(session: &HlsSession, out: &Path) {
    write_pieces(session, 0..session.segments().len() as u32, out);
}

/// The first audio track of `path` as interleaved 16-bit samples, with its own channels.
fn decode_s16(path: &Path) -> Vec<i16> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-f", "s16le", "-"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (samples, _) = output.stdout.as_chunks::<2>();
    samples.iter().map(|b| i16::from_le_bytes(*b)).collect()
}

/// Index of the first sample of `played` that is not the one of `source`.
fn first_difference(source: &[i16], played: &[i16]) -> Option<usize> {
    assert!(
        source.iter().any(|s| s.unsigned_abs() > 1000),
        "the source is silent"
    );
    source
        .iter()
        .zip(played)
        .position(|(a, b)| (i32::from(*a) - i32::from(*b)).abs() > 1)
}

#[test]
fn every_quicktime_sound_comes_out_sample_for_sample() {
    let dir = tempdir().unwrap();
    for (codec, ext) in [
        ("alac", "m4v"),
        ("alac", "mov"),
        ("alac", "mkv"),
        ("pcm_s16le", "mov"),
        ("pcm_s16be", "mov"),
        ("pcm_s24le", "mov"),
        ("pcm_s24be", "mov"),
        ("pcm_s32le", "mov"),
        ("pcm_s32be", "mov"),
        ("pcm_f32le", "mov"),
        ("pcm_f32be", "mov"),
        ("pcm_f64le", "mov"),
        ("pcm_f64be", "mov"),
        ("pcm_alaw", "mov"),
        ("pcm_mulaw", "mov"),
        ("pcm_u8", "mov"),
        ("pcm_s8", "mov"),
    ] {
        let film = dir.path().join(format!("{codec}.{ext}"));
        make_film(
            &film,
            "9.555",
            &noise(48_000, "9.555"),
            &["-c:a", codec, "-ac", "2"],
        );

        let session = HlsSession::open(&film).unwrap();
        assert_eq!(
            session.output_audio_codec(),
            Some(AudioOutputCodec::Opus),
            "{codec} in {ext}"
        );
        let out = dir.path().join("out.mp4");
        write_all(&lossless(&film), &out);
        let (source, played) = (decode_s16(&film), decode_s16(&out));
        assert!(played.len() >= source.len(), "{codec} in {ext}: cut short");
        assert_eq!(
            first_difference(&source, &played),
            None,
            "{codec} in {ext}: first wrong sample"
        );
    }
}

/// 5.1 keeps each channel in its place: ALAC stores the centre first.
#[test]
fn surround_channels_stay_in_their_place() {
    let dir = tempdir().unwrap();
    let source: String = (0..6)
        .map(|n| format!("anoisesrc=sample_rate=48000:amplitude=0.3:seed={n}:duration=5[c{n}];"))
        .chain(std::iter::once(
            "[c0][c1][c2][c3][c4][c5]join=inputs=6:channel_layout=5.1".to_owned(),
        ))
        .collect();
    for (codec, ext) in [("alac", "m4v"), ("pcm_s16le", "mov"), ("pcm_s24be", "mov")] {
        let film = dir.path().join(format!("{codec}.{ext}"));
        make_film(&film, "5", &source, &["-c:a", codec]);
        let out = dir.path().join("out.mp4");
        write_all(&lossless(&film), &out);
        assert_eq!(
            first_difference(&decode_s16(&film), &decode_s16(&out)),
            None,
            "{codec}"
        );
    }
}

/// The 7.1 of ALAC has two more front channels, not two back ones: they play from the front.
#[test]
fn the_front_centre_pair_of_a_7_1_alac_plays_from_the_front() {
    let dir = tempdir().unwrap();
    let film = dir.path().join("wide.m4v");
    // 7.1(wide): FL FR FC LFE BL BR FLC FRC. Only the last pair makes a sound.
    let silent = |n: usize| format!("anullsrc=r=48000:cl=mono:d=5[c{n}];");
    let source: String = (0..6)
        .map(silent)
        .chain((6..8).map(|n| format!("sine=frequency=440:sample_rate=48000:duration=5[c{n}];")))
        .chain(std::iter::once(
            "[c0][c1][c2][c3][c4][c5][c6][c7]join=inputs=8:channel_layout=7.1(wide)".to_owned(),
        ))
        .collect();
    make_film(&film, "5", &source, &["-c:a", "alac"]);
    let out = dir.path().join("out.mp4");
    write_all(&lossless(&film), &out);
    let played = decode_s16(&out);
    let peak = |channel: usize| {
        played
            .iter()
            .skip(channel)
            .step_by(8)
            .map(|s| s.unsigned_abs())
            .max()
            .unwrap()
    };
    let peaks: Vec<u16> = (0..8).map(peak).collect();
    assert!(peaks[..3].iter().all(|p| *p > 1000), "{peaks:?}");
    assert!(peaks[3..].iter().all(|p| *p <= 1), "{peaks:?}");
}

/// Two minutes of uncompressed sound hold more samples than any other track of a long film, and
/// a viewer who jumps to the middle gets the sound of that moment.
#[test]
fn a_jump_into_a_long_film_lands_on_the_right_samples() {
    let dir = tempdir().unwrap();
    for (codec, ext, rate) in [
        ("pcm_s16le", "mov", 48_000),
        ("pcm_s24be", "mov", 48_000),
        ("alac", "m4v", 48_000),
    ] {
        let film = dir.path().join(format!("{codec}.{ext}"));
        make_film(
            &film,
            "140",
            &noise(rate, "140"),
            &["-c:a", codec, "-ac", "1"],
        );
        let session = lossless(&film);
        let source = decode_s16(&film);
        for piece in [1, session.segments().len() as u32 / 2] {
            let out = dir.path().join("piece.mp4");
            write_pieces(&session, piece..piece + 1, &out);
            let played = decode_s16(&out);
            // Converted sound is cut on a grid of 4096 samples.
            let from = (session.segments()[piece as usize].start_ms * 48).div_ceil(4096) * 4096;
            assert!(played.len() > 48_000, "{codec}: piece {piece} is too short");
            assert_eq!(
                first_difference(&source[from as usize..], &played),
                None,
                "{codec}: piece {piece}"
            );
        }
    }
}

/// Rates other than 48 kHz, with frames that last longer than what is read ahead of a piece:
/// the tone goes on through the joins, at the right pitch and without a click.
#[test]
fn other_sample_rates_play_without_a_gap() {
    let dir = tempdir().unwrap();
    for (codec, ext, rate) in [
        ("alac", "m4v", 44_100),
        ("alac", "m4v", 22_050),
        ("alac", "m4v", 96_000),
        ("pcm_s16be", "mov", 44_100),
        ("pcm_s24le", "mov", 96_000),
        ("pcm_mulaw", "mov", 8_000),
    ] {
        let film = dir.path().join(format!("{codec}-{rate}.{ext}"));
        make_film(
            &film,
            "10",
            &format!("sine=frequency=440:sample_rate={rate}:duration=10"),
            &["-c:a", codec, "-ac", "1"],
        );
        let out = dir.path().join("out.mp4");
        write_all(&HlsSession::open(&film).unwrap(), &out);
        let played = decode_s16(&out);
        assert!(played.len() >= 10 * 48_000, "{codec} {rate}: cut short");
        let body = &played[4_800..9 * 48_000];
        let (biggest, at) = body
            .windows(2)
            .enumerate()
            .map(|(i, w)| ((i32::from(w[1]) - i32::from(w[0])).abs(), i))
            .max()
            .unwrap();
        // The tone (1/8 of full scale) moves by 236 at most from one sample to the next.
        assert!(
            biggest < 420,
            "{codec} {rate}: a click of {biggest} at {at}"
        );
        for (i, second) in body.as_chunks::<4_800>().0.iter().enumerate() {
            let rising = second.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
            assert!(
                (43..=45).contains(&rising),
                "{codec} {rate}: {rising} periods in tenth {i} instead of 44"
            );
        }
    }
}

/// A cut film starts its sound in the middle of the track (edit list): the picture and the
/// sound both start where the cut was asked. Compared with the whole film, not with ffmpeg's
/// reading of the cut one: FFmpeg 8 drops the wrong ALAC samples there with several threads.
#[test]
fn a_trimmed_file_keeps_its_sound_in_step() {
    let dir = tempdir().unwrap();
    for (codec, ext) in [("alac", "m4v"), ("pcm_s16le", "mov")] {
        let whole = dir.path().join(format!("whole-{codec}.{ext}"));
        make_film(
            &whole,
            "20",
            &noise(48_000, "20"),
            &["-c:a", codec, "-ac", "1"],
        );
        let source = decode_s16(&whole);
        let cut = dir.path().join(format!("cut-{codec}.{ext}"));
        let whole = whole.to_str().unwrap();
        ffmpeg(&["-ss", "7.31", "-i", whole, "-c", "copy"], &cut);
        let out = dir.path().join("out.mp4");
        write_all(&lossless(&cut), &out);
        let played = decode_s16(&out);
        assert!(played.len() > 12 * 48_000, "{codec}: cut short");
        // 7.31 s at 48 kHz.
        assert_eq!(
            first_difference(&source[350_880..], &played),
            None,
            "{codec}"
        );
    }
}
