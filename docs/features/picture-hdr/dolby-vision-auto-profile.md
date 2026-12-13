---
name: Dolby Vision profile picked for each TV
category: picture-hdr
audience: user
status: stable
verified: tests
since: 0.2.0-beta.5
tickets: [CAR-298]
docs: 
depends_on: [jellyfin-api-layer, playback-decision]
related: [dolby-vision-7-to-8-hls, dolby-vision-7-direct-play, dolby-vision-cleaner, dolby-vision-to-hdr10plus-samsung, hdr10plus-to-dolby-vision]
platforms: [Jellyfin apps]
---

# Dolby Vision profile picked for each TV

## In one line

Caramel reads what the TV app says about Dolby Vision and sends Profile 8.1, the original, or HLS without anyone choosing.

## What it does

An app that cannot do Profile 7 gets 8.1; Infuse and compatible boxes get Direct Play. Since 0.5.0-beta.4, an app that refuses Profile 7 but can open the file (Wholphin) gets it directly as 8.1 instead of through HLS.

## How it works

Inspection of `DeviceProfile.CodecProfiles` (`DOVIWithEL`) in `PlaybackInfo` (`crates/caramel-server/src/jellyfin/playback.rs`): automatic switch to DV 8.1 HLS when the player does not handle P7, Direct Play on Infuse/compatible boxes (served as 8.1 too since `v0.5.0-beta.1`); since `v0.5.0-beta.4` (`CAR-298`) an app that refuses P7 but whose `DirectPlayProfiles` take the container, HEVC and the sound it will play (Wholphin) gets that Direct Play file, announced as `DOVIWithHDR10` / `DvProfile` 8, instead of the HLS remux (`dv81_direct_play_refusal` in `video_profile.rs`, test `dv_profile_7_mkv_plays_directly_as_profile_8_1_when_the_app_takes_the_file`)

## Where in the code

- `crates/caramel-server/src/jellyfin/playback.rs`
- `crates/caramel-server/src/jellyfin/video_profile.rs`
- Entry points: `DOVIWithEL`, `PlaybackInfo`, `DirectPlayProfiles`, `DOVIWithHDR10`, `DvProfile`, `dv81_direct_play_refusal`, `dv_profile_7_mkv_plays_directly_as_profile_8_1_when_the_app_takes_the_file`

## Compared to Plex / Jellyfin

Other servers leave the user to diagnose the problem and switch track or player by hand

## Limits

Night mode, DTS Core, the HDR10 / HDR10+ conversions and the H.264 fallback still go through HLS. The 0.5.0-beta.4 change has not been tried on a real TV yet.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/jellyfin/playback.rs`, `crates/caramel-server/src/jellyfin/video_profile.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Jellyfin-compatible API layer](../apis/jellyfin-api-layer.md), [Playback decision](../engine/playback-decision.md)
- Related: [Dolby Vision Profile 7 → 8.1 over HLS](../picture-hdr/dolby-vision-7-to-8-hls.md), [Dolby Vision Profile 7 → 8.1 in Direct Play](../picture-hdr/dolby-vision-7-direct-play.md), [Dolby Vision clean-up for older and HDR10 TVs](../picture-hdr/dolby-vision-cleaner.md), [Dolby Vision → HDR10+ for Samsung TVs](../picture-hdr/dolby-vision-to-hdr10plus-samsung.md), [HDR10+ → Dolby Vision 8.1](../picture-hdr/hdr10plus-to-dolby-vision.md)
