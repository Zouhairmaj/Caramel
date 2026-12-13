---
name: AAC sound for Apple and smart TVs
category: sound
audience: user
status: stable
verified: tests
since: 0.2.0-beta.10
tickets: []
docs: 
depends_on: [audio-conversion-pipeline]
related: [dolby-in-browser, dts-truehd-in-browser, night-mode]
platforms: [web app, Jellyfin apps]
---

# AAC sound for Apple and smart TVs

## In one line

Safari, Apple TV, Samsung, LG and Roku get AAC sound over HLS when they do not take Opus.

## What it does

Chosen automatically from the app's profile when it lists AAC without Opus.

## How it works

Pure Rust AAC-LC encoder (`rusty_aac`, `AudioOutputCodec::Aac`, `?audio_codec=aac`, `mp4a` + `esds` boxes) in `crates/caramel-streamer/src/remux/audio_transcode.rs`, `hls.rs` & `routes/hls.rs`; automatic routing in `PlaybackInfo` (`crates/caramel-server/src/jellyfin/playback.rs`) to `&audio_codec=aac` as soon as the `DeviceProfile` declares `aac` without `opus`

## Where in the code

- `crates/caramel-streamer/src/remux/audio_transcode.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-server/src/routes/hls.rs`
- `crates/caramel-server/src/jellyfin/playback.rs`
- Entry points: `AudioOutputCodec::Aac`, `PlaybackInfo`, `DeviceProfile`

## Compared to Plex / Jellyfin

Safari, Apple TV, Samsung Tizen, LG webOS and Roku get an AAC-LC HLS stream (normal 5.1 or Night Mode 2.0) without Opus-in-HLS and without ever starting FFmpeg

## Limits

AAC output stays 5.1, even for 7.1 sources.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/audio_transcode.rs`, `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-server/src/jellyfin/playback.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Audio conversion pipeline](../engine/audio-conversion-pipeline.md)
- Related: [Dolby Digital and Dolby Digital Plus in the browser](../sound/dolby-in-browser.md), [DTS and TrueHD in the browser](../sound/dts-truehd-in-browser.md), [Night mode (clear voices)](../sound/night-mode.md)
