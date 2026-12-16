---
name: HDR10+ → Dolby Vision 8.1
category: picture-hdr
audience: user
status: stable
verified: tests
since: 0.2.0-beta.6
tickets: [CAR-86, CAR-336]
docs: 
depends_on: [dolby-vision-toolkit]
related: [dolby-vision-7-to-8-hls, dolby-vision-7-direct-play, dolby-vision-auto-profile, dolby-vision-cleaner, dolby-vision-to-hdr10plus-samsung]
platforms: [web app, Jellyfin apps]
---

# HDR10+ → Dolby Vision 8.1

## In one line

On Dolby Vision screens without HDR10+ (Sony TVs, for example), HDR10+ films play in Dolby Vision instead of static HDR10.

## What it does

Caramel reads the HDR10+ brightness of each frame and builds matching Dolby Vision 8.1 metadata on the fly.

## How it works

Reads the ST 2094-40 dynamic metadata and builds a DV 8.1 RPU frame by frame in pure Rust (`crates/caramel-streamer/src/remux/hdr10plus_dv.rs`). A scene start is flagged where the statistics change and on the first picture of each segment; every segment build keeps its own memory of the previous picture, so a segment comes out the same whether it is prepared alone, again, or beside another one.

## Where in the code

- `crates/caramel-streamer/src/remux/hdr10plus_dv.rs`

## Compared to Plex / Jellyfin

A feature almost nowhere to be found in Plex/Jellyfin/Emby: on Dolby Vision screens without HDR10+ (Sony TVs, for example), HDR10+ films fall back to static HDR10. The Apple TV 4K plays HDR10+ itself from the 3rd generation on

## Limits

Not yet checked on an LG TV.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/hdr10plus_dv.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Dolby Vision and HDR10+ metadata toolkit](../engine/dolby-vision-toolkit.md)
- Related: [Dolby Vision Profile 7 → 8.1 over HLS](../picture-hdr/dolby-vision-7-to-8-hls.md), [Dolby Vision Profile 7 → 8.1 in Direct Play](../picture-hdr/dolby-vision-7-direct-play.md), [Dolby Vision profile picked for each TV](../picture-hdr/dolby-vision-auto-profile.md), [Dolby Vision clean-up for older and HDR10 TVs](../picture-hdr/dolby-vision-cleaner.md), [Dolby Vision → HDR10+ for Samsung TVs](../picture-hdr/dolby-vision-to-hdr10plus-samsung.md)
