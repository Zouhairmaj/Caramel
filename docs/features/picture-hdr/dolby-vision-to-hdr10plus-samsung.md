---
name: Dolby Vision → HDR10+ for Samsung TVs
category: picture-hdr
audience: user
status: beta
verified: tests
since: 0.5.0-beta.1
tickets: [CAR-91]
docs: 
depends_on: [dolby-vision-toolkit, jellyfin-api-layer]
related: [dolby-vision-7-to-8-hls, dolby-vision-7-direct-play, dolby-vision-auto-profile, dolby-vision-cleaner, hdr10plus-to-dolby-vision]
platforms: [Samsung TV (Jellyfin app)]
---

# Dolby Vision → HDR10+ for Samsung TVs

## In one line

Samsung TVs, which have no Dolby Vision, get Dolby Vision films as HDR10+ with each frame's brightness, instead of plain HDR10.

## What it does

Chosen automatically for a Samsung TV (Tizen) or any app that accepts HDR10+ without Dolby Vision. Profiles 7 and 8.1 only.

## How it works

Reads the Level 1 brightness (`min_pq`, `max_pq`, `avg_pq`) of each Dolby Vision RPU, writes it as an HDR10+ (ST 2094-40) SEI in front of the picture and removes the Dolby Vision layer, profile 7 and 8.1 only (HDR10 base layer), in pure Rust (`crates/caramel-streamer/src/remux/dv_hdr10plus.rs`, `?dv=dv2hdr10plus`); chosen in `PlaybackInfo` for a Samsung TV (Tizen `User-Agent`) or any `DeviceProfile` that accepts HDR10+ without Dolby Vision (`crates/caramel-server/src/jellyfin/playback.rs`); test `tests/dv_to_hdr10plus.rs` (`ffprobe` sees HDR10+ on every frame with the source brightness, same decoded frames as the plain remux)

## Where in the code

- `crates/caramel-streamer/src/remux/dv_hdr10plus.rs`
- `crates/caramel-server/src/jellyfin/playback.rs`
- Entry points: `min_pq`, `max_pq`, `avg_pq`, `PlaybackInfo`, `DeviceProfile`
- Tests: `crates/caramel-streamer/tests/dv_to_hdr10plus.rs`

## Compared to Plex / Jellyfin

Samsung TVs have no Dolby Vision: Plex/Jellyfin/Emby show them the static HDR10 base layer of a Dolby Vision film. Not yet tried on a real Samsung TV

## Limits

Never tried on a real Samsung TV. A Profile 8.2 or 8.4 film only loses its Dolby Vision layer.

## Verified

Automated tests only: `crates/caramel-streamer/tests/dv_to_hdr10plus.rs`; unit tests: `crates/caramel-streamer/src/remux/dv_hdr10plus.rs`, `crates/caramel-server/src/jellyfin/playback.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Dolby Vision and HDR10+ metadata toolkit](../engine/dolby-vision-toolkit.md), [Jellyfin-compatible API layer](../apis/jellyfin-api-layer.md)
- Related: [Dolby Vision Profile 7 → 8.1 over HLS](../picture-hdr/dolby-vision-7-to-8-hls.md), [Dolby Vision Profile 7 → 8.1 in Direct Play](../picture-hdr/dolby-vision-7-direct-play.md), [Dolby Vision profile picked for each TV](../picture-hdr/dolby-vision-auto-profile.md), [Dolby Vision clean-up for older and HDR10 TVs](../picture-hdr/dolby-vision-cleaner.md), [HDR10+ → Dolby Vision 8.1](../picture-hdr/hdr10plus-to-dolby-vision.md)
