---
name: DTS and TrueHD in the browser
category: sound
audience: user
status: stable
verified: tests
since: 0.2.0-beta.8
tickets: []
docs: 
depends_on: [audio-conversion-pipeline]
related: [dolby-in-browser, aac-output, night-mode]
platforms: [web app, Jellyfin apps]
---

# DTS and TrueHD in the browser

## In one line

DTS, DTS-HD MA, DTS:X, TrueHD and Atmos films play with sound in the web player, converted on the fly.

## What it does

No browser plays DTS or TrueHD: Caramel decodes them in pure Rust and sends Opus, with seamless joins between pieces.

## How it works

Pure Rust decoding of the DTS 5.1 Core (also the one inside DTS-HD MA / DTS:X) with `oxideav-dts` and of the 5.1 presentation of TrueHD / TrueHD Atmos with `truehd`, then `opus-pure` (`crates/caramel-streamer/src/remux/audio_transcode.rs`, `hls.rs`); segment joins aligned on the exact frame grid (Matroska timestamps rounded to the ms); tests `dts_51_converts_to_seamless_opus_51` and `truehd_51_converts_to_seamless_opus_51`

## Where in the code

- `crates/caramel-streamer/src/remux/audio_transcode.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- Entry points: `dts_51_converts_to_seamless_opus_51`, `truehd_51_converts_to_seamless_opus_51`

## Compared to Plex / Jellyfin

No browser plays DTS or TrueHD: Plex/Jellyfin start FFmpeg to transcode the audio

## Limits

DTS-HD MA gives its DTS 5.1 core, not the lossless 7.1.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/audio_transcode.rs`, `crates/caramel-streamer/src/remux/hls.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Audio conversion pipeline](../engine/audio-conversion-pipeline.md)
- Related: [Dolby Digital and Dolby Digital Plus in the browser](../sound/dolby-in-browser.md), [AAC sound for Apple and smart TVs](../sound/aac-output.md), [Night mode (clear voices)](../sound/night-mode.md)
