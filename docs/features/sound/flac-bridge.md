---
name: Lossless FLAC bridge
category: sound
audience: user
status: stable
verified: tests
since: 0.2.0-beta.10
tickets: []
docs: 
depends_on: [audio-conversion-pipeline]
related: [lpcm-bridge, seven-one, lossless-passthrough]
platforms: [Jellyfin apps]
---

# Lossless FLAC bridge

## In one line

Players that take FLAC get TrueHD, DTS-HD or PCM converted to FLAC without any loss.

## What it does

For AV receivers and hi-fi clients that read FLAC in fMP4.

## How it works

Pure Rust lossless FLAC encoder (`rusty_flac`, `AudioOutputCodec::Flac`, `?audio_codec=flac`, ISO BMFF `fLaC` + `dfLa` `STREAMINFO` boxes) in `crates/caramel-streamer/src/remux/audio_transcode.rs`, `fmp4.rs` & `hls.rs`; converts TrueHD / DTS-HD / PCM to 16/24-bit FLAC without loss, validated against `ffprobe`/`ffmpeg` (`tests/aac_flac_hls.rs`)

## Where in the code

- `crates/caramel-streamer/src/remux/audio_transcode.rs`
- `crates/caramel-streamer/src/remux/fmp4.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- Entry points: `AudioOutputCodec::Flac`
- Tests: `crates/caramel-streamer/tests/aac_flac_hls.rs`

## Compared to Plex / Jellyfin

Lets AV receivers and Hi-Fi clients that support FLAC-in-fMP4 receive a 100 % lossless stream without FFmpeg or disk writes

## Limits

The player must ask for it (`?audio_codec=flac`).

## Verified

Automated tests only: `crates/caramel-streamer/tests/aac_flac_hls.rs`; unit tests: `crates/caramel-streamer/src/remux/audio_transcode.rs`, `crates/caramel-streamer/src/remux/fmp4.rs`, `crates/caramel-streamer/src/remux/hls.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Audio conversion pipeline](../engine/audio-conversion-pipeline.md)
- Related: [Lossless LPCM bridge](../sound/lpcm-bridge.md), [7.1 kept as 7.1](../sound/seven-one.md), [Lossless tracks untouched in Direct Play](../sound/lossless-passthrough.md)
