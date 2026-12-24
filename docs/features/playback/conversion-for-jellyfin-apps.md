---
name: Video conversion for Jellyfin apps
category: playback
audience: user
status: beta
verified: tests
since: 0.5.0-beta.3
tickets: [CAR-173, CAR-387]
docs: 
depends_on: [video-conversion-pipeline, jellyfin-api-layer, playback-decision]
related: [fallback-video-conversion, mac-video-chip-encoding, hdr-to-sdr, gpu-conversion, unplayable-reason]
platforms: [Jellyfin apps]
---

# Video conversion for Jellyfin apps

## In one line

Jellyfin apps that say they cannot decode a film's video get it converted to H.264, like the web player.

## What it does

Caramel reads the app's own device profile (codecs, sizes, bit depth, HDR range) the way Jellyfin does, and offers an H.264 HLS stream only when the original would fail. Apps that can play the original keep Direct Play.

## How it works

`PlaybackInfo` reads the app's `DeviceProfile` like Jellyfin's `ConditionProcessor` (`crates/caramel-server/src/jellyfin/video_profile.rs`): video codec missing from `DirectPlayProfiles`, or a `CodecProfiles` condition broken (`Width`, `Height`, `VideoBitDepth`, `VideoProfile` including Android TV's `equals none`, `VideoRangeType` with HDR10+ falling back to HDR10 when one range passes every condition, `ApplyConditions`, `Container`; the `Container` of `DirectPlayProfiles` is not checked); the source then gets an HLS `TranscodingUrl` with `&video=h264` (`jellyfin/playback.rs`), which takes priority over the Dolby Vision remux, and keeps Direct Play when the server refuses the conversion (Dolby Vision Profile 5, above 1080p on an ARM NAS), when the streamer would pick another video track, when the app would not decode the conversion either (8-bit SDR H.264 High at the output size, checked against its `DirectPlayProfiles`/`TranscodingProfiles` and H.264 `CodecProfiles`), or when no audio track can go through HLS (DTS, TrueHD, FLAC, ALAC, MP1/2/3, Vorbis, Opus or PCM sound alone is converted with the picture: to Opus, or to AAC for an app that lists AAC without Opus). From an MP4 or MOV the URL always names the sound track the answer announces (`&audio_track=`), as the remux would take the first one. A value Caramel does not store (profile and bit depth of an SDR track, level, reference frames) passes, and an app sending no `DeviceProfile` keeps the original file. Tests `jellyfin::video_profile::tests` (Android TV profile shape from `jellyfin-androidtv`), `tests/jellyfin_compat.rs` and `tests/video_transcode_e2e.rs` (a DVD rip played from `PlaybackInfo` to a segment `ffprobe` reads as H.264, and a ProRes MOV whose second sound track is the default)

## Where in the code

- `crates/caramel-server/src/jellyfin/video_profile.rs`
- `crates/caramel-server/src/jellyfin/playback.rs`
- Entry points: `PlaybackInfo`, `DeviceProfile`, `ConditionProcessor`, `DirectPlayProfiles`, `CodecProfiles`, `VideoBitDepth`, `VideoProfile`, `VideoRangeType`
- Tests: `crates/caramel-server/tests/jellyfin_compat.rs`, `crates/caramel-server/tests/video_transcode_e2e.rs`

## Compared to Plex / Jellyfin

Jellyfin starts FFmpeg; Caramel converts in the same pure Rust pipeline as the web player

## Limits

Not tried on a real app yet. Caramel does not store the profile and bit depth of an SDR track, so an SDR HEVC Main 10 film on an app without Main 10 is sent as is. An app that sends no device profile keeps the original file.

## Verified

Automated tests only: `crates/caramel-server/tests/jellyfin_compat.rs`, `crates/caramel-server/tests/video_transcode_e2e.rs`; unit tests: `crates/caramel-server/src/jellyfin/video_profile.rs`, `crates/caramel-server/src/jellyfin/playback.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Video conversion pipeline](../engine/video-conversion-pipeline.md), [Jellyfin-compatible API layer](../apis/jellyfin-api-layer.md), [Playback decision](../engine/playback-decision.md)
- Related: [Fallback video conversion to H.264, without FFmpeg](../playback/fallback-video-conversion.md), [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [HDR → SDR with true colours](../picture-hdr/hdr-to-sdr.md), [Conversion on PC and NAS video chips](../playback/gpu-conversion.md), [A clear reason when a film cannot play](../playback/unplayable-reason.md)
