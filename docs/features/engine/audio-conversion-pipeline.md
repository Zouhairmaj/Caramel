---
name: Audio conversion pipeline
category: engine
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.7
tickets: [CAR-379, CAR-388]
docs: 
depends_on: []
related: []
platforms: [server]
---

# Audio conversion pipeline

## In one line

Decodes AC-3, E-AC-3, DTS, TrueHD, AAC, FLAC, ALAC, MPEG audio (MP1, MP2, MP3), Vorbis, PCM and Opus, mixes channels, and encodes Opus, AAC, FLAC or LPCM, in pure Rust.

## What it does

Used whenever a player cannot take the original sound, and for night mode. Keeps the sound on its own frame grid so segments join without gaps.

## How it works

`crates/caramel-streamer/src/remux/audio_transcode.rs` (`AudioOutputCodec`, `NightModeDsp`, `OpusLayout`), DTS core split in `dts.rs`, AC-3 passthrough in `ac3.rs`. Tests `audio_transcode_71_tests.rs`, `audio_transcode_layout_tests.rs` and `crates/caramel-streamer/tests/dolby_audio_hls.rs`, `crates/caramel-streamer/tests/quicktime_sound_hls.rs`.

## Where in the code

- `crates/caramel-streamer/src/remux/audio_transcode.rs`
- `crates/caramel-streamer/src/remux/dts.rs`
- `crates/caramel-streamer/src/remux/ac3.rs`
- Entry points: `AudioOutputCodec`, `NightModeDsp`, `OpusLayout`
- Tests: `crates/caramel-streamer/src/remux/audio_transcode_71_tests.rs`, `crates/caramel-streamer/src/remux/audio_transcode_layout_tests.rs`, `crates/caramel-streamer/tests/dolby_audio_hls.rs`

## Limits

DTS-HD MA gives its 5.1 core; the 7.1 of ALAC is folded to 5.1; the converted sound costs CPU on a small NAS.

## Verified

Automated tests only: `crates/caramel-streamer/src/remux/audio_transcode_71_tests.rs`, `crates/caramel-streamer/src/remux/audio_transcode_layout_tests.rs`, `crates/caramel-streamer/tests/dolby_audio_hls.rs`; unit tests: `crates/caramel-streamer/src/remux/audio_transcode.rs`, `crates/caramel-streamer/src/remux/dts.rs`, `crates/caramel-streamer/src/remux/ac3.rs`. Not tried on a real device as part of this catalog.
