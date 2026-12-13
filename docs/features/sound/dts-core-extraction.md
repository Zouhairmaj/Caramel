---
name: DTS core for TVs and sound bars
category: sound
audience: user
status: stable
verified: tests
since: 0.2.0-beta.7
tickets: []
docs: 
depends_on: [fmp4-hls-writer]
related: []
platforms: [Jellyfin apps]
---

# DTS core for TVs and sound bars

## In one line

TVs and sound bars that only decode plain DTS get the DTS 5.1 core of DTS-HD MA and DTS:X, at 0 % CPU.

## What it does

Picked automatically when the app says it reads DTS but not DTS-HD.

## How it works

Pure Rust DTS Coherent Acoustics parser + `EXSS` splitting (`0x64582025`) and ISO BMFF `ddts` / `dtsc` box (`crates/caramel-streamer/src/remux/dts.rs`, `fmp4.rs`, `hls.rs`), automatic `DeviceProfile` detection (`dts` without `dtshd`) in `PlaybackInfo` (`crates/caramel-server/src/jellyfin/playback.rs`, `routes/hls.rs`)

## Where in the code

- `crates/caramel-streamer/src/remux/dts.rs`
- `crates/caramel-streamer/src/remux/fmp4.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-server/src/jellyfin/playback.rs`
- `crates/caramel-server/src/routes/hls.rs`
- Entry points: `DeviceProfile`, `PlaybackInfo`

## Compared to Plex / Jellyfin

Lets TVs / soundbars over HDMI ARC & optical play pure DTS 5.1 at 0 % CPU with zero audio transcoding, where Plex/Jellyfin start FFmpeg

## Limits

Goes through HLS.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/dts.rs`, `crates/caramel-streamer/src/remux/fmp4.rs`, `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-server/src/jellyfin/playback.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md)
