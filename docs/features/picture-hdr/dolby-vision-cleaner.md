---
name: Dolby Vision clean-up for older and HDR10 TVs
category: picture-hdr
audience: user
status: stable
verified: tests
since: 0.2.0
tickets: []
docs: 
depends_on: [dolby-vision-toolkit]
related: [dolby-vision-7-to-8-hls, dolby-vision-7-direct-play, dolby-vision-auto-profile, dolby-vision-to-hdr10plus-samsung, hdr10plus-to-dolby-vision]
platforms: [web app, Jellyfin apps]
---

# Dolby Vision clean-up for older and HDR10 TVs

## In one line

Grey bars, Dolby Vision bugs on older TVs and green or purple pictures on HDR10 TVs are fixed on the fly.

## What it does

Caramel resets letterbox offsets (L5), downgrades CM v4.0 metadata to v2.9 for older Dolby Vision TVs, and removes the Dolby Vision layer cleanly for HDR10-only TVs, picked from the app's profile.

## How it works

Pure Rust RPU sanitizer (`crates/caramel-streamer/src/remux/dolby_vision.rs`, `hls.rs`) and automatic detection of HDR10-only TVs in `PlaybackInfo` (`crates/caramel-server/src/jellyfin/playback.rs`, `routes/hls.rs`): L5 offsets reset to zero, CMv4.0 → CMv2.9 downgrade (`?dv=cm29`) and clean removal of the RPU/EL NALUs + `dvcC`/`dvvC` (`?dv=hdr10`)

## Where in the code

- `crates/caramel-streamer/src/remux/dolby_vision.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-server/src/jellyfin/playback.rs`
- `crates/caramel-server/src/routes/hls.rs`
- Entry points: `PlaybackInfo`

## Compared to Plex / Jellyfin

Removes grey letterbox bars (L5), CMv4.0 bugs on older DV TVs and green/purple screens on HDR10 TVs, without ever transcoding the video

## Limits

None known beyond what the app reports about itself.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/dolby_vision.rs`, `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-server/src/jellyfin/playback.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Dolby Vision and HDR10+ metadata toolkit](../engine/dolby-vision-toolkit.md)
- Related: [Dolby Vision Profile 7 → 8.1 over HLS](../picture-hdr/dolby-vision-7-to-8-hls.md), [Dolby Vision Profile 7 → 8.1 in Direct Play](../picture-hdr/dolby-vision-7-direct-play.md), [Dolby Vision profile picked for each TV](../picture-hdr/dolby-vision-auto-profile.md), [Dolby Vision → HDR10+ for Samsung TVs](../picture-hdr/dolby-vision-to-hdr10plus-samsung.md), [HDR10+ → Dolby Vision 8.1](../picture-hdr/hdr10plus-to-dolby-vision.md)
