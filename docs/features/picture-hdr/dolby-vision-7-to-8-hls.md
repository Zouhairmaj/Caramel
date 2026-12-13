---
name: Dolby Vision Profile 7 → 8.1 over HLS
category: picture-hdr
audience: user
status: stable
verified: device
since: 0.1.0-beta.2
tickets: []
docs: https://caramel.video/docs/formats
depends_on: [dolby-vision-toolkit, fmp4-hls-writer]
related: [dolby-vision-7-direct-play, dolby-vision-auto-profile, dolby-vision-cleaner, dolby-vision-to-hdr10plus-samsung, hdr10plus-to-dolby-vision]
platforms: [web app, Jellyfin apps]
---

# Dolby Vision Profile 7 → 8.1 over HLS

## In one line

UHD Blu-ray rips (Dolby Vision Profile 7) play in Dolby Vision on Android TV boxes instead of a green or purple picture.

## What it does

The Dolby Vision metadata of each frame is rewritten to Profile 8.1 on the fly during the HLS remux; the video itself is not re-encoded.

## How it works

Pure Rust rewrite of the RPU NALUs with `dolby_vision` (`crates/caramel-streamer/src/remux/dolby_vision.rs`), zero video re-encoding

## Where in the code

- `crates/caramel-streamer/src/remux/dolby_vision.rs`

## Compared to Plex / Jellyfin

On most Android TV sets/boxes, a DV P7 remux shows a green/purple screen or forces an SDR fallback; Plex/Jellyfin do not convert P7 → 8.1 on the fly

## Limits

Checked on a real Android TV with Wholphin on 2026-12-12 (picture correct).

## Verified

Android TV with Wholphin on 2026-12-12: the TV reported `dvh1.08.06` and the picture was right.

## Links

- Depends on: [Dolby Vision and HDR10+ metadata toolkit](../engine/dolby-vision-toolkit.md), [fMP4 and HLS writer](../engine/fmp4-hls-writer.md)
- Related: [Dolby Vision Profile 7 → 8.1 in Direct Play](../picture-hdr/dolby-vision-7-direct-play.md), [Dolby Vision profile picked for each TV](../picture-hdr/dolby-vision-auto-profile.md), [Dolby Vision clean-up for older and HDR10 TVs](../picture-hdr/dolby-vision-cleaner.md), [Dolby Vision → HDR10+ for Samsung TVs](../picture-hdr/dolby-vision-to-hdr10plus-samsung.md), [HDR10+ → Dolby Vision 8.1](../picture-hdr/hdr10plus-to-dolby-vision.md)
