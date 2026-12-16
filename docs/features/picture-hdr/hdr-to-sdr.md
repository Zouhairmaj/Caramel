---
name: HDR → SDR with true colours
category: picture-hdr
audience: user
status: beta
verified: tests
since: 0.5.0-beta.2
tickets: [CAR-172]
docs: 
depends_on: [video-conversion-pipeline]
related: [fallback-video-conversion, mac-video-chip-encoding, conversion-for-jellyfin-apps, gpu-conversion, unplayable-reason]
platforms: [web app, Jellyfin apps]
---

# HDR → SDR with true colours

## In one line

When a film must be converted, HDR10, HDR10+, HLG and Dolby Vision come out in SDR with their real colours and brightness.

## What it does

Part of the fallback conversion: the picture is tone-mapped (BT.2390) from the film's own peak brightness instead of looking washed out.

## How it works

On the scaled planes, at full bit depth: BT.2020 Y'CbCr → ST 2084 PQ EOTF (or HLG inverse OETF + BT.2100 OOTF for a 1000 cd/m² display), ITU-R BT.2390 EETF on the largest of R, G, B in the PQ domain (the film's peak read from `MaxCLL`, else the mastering display SEI, else 1000 cd/m²; HDR reference white 203 cd/m² = SDR white), BT.2020 → BT.709 primaries with a hue-keeping desaturation of colours too bright for SDR, BT.1886 inverse EOTF, BT.709 Y'CbCr; output tagged BT.709 (`crates/caramel-streamer/src/remux/tone_map.rs`, `video_transcode.rs`); every transfer function read from a table built once per film. 10-bit H.264 (`rust_h264`, whose pictures carry no colour tags) is recognised as HDR from its SPS. Tests in `tests/video_transcode_hls.rs`: an SDR picture lifted to PQ by ffmpeg's `zscale` comes back at 37 / 39 / 34 dB (Y / Cb / Cr) against the original (15 / 13 / 11 dB before), the same in 10-bit H.264 at 44 / 43 / 38 dB, and HLG greys at 55 dB Cost measured on a 4 vCPU Xeon, HEVC 1080p → 720p: under 2 %

## Where in the code

- `crates/caramel-streamer/src/remux/tone_map.rs`
- `crates/caramel-streamer/src/remux/video_transcode.rs`
- Entry points: `MaxCLL`
- Tests: `crates/caramel-streamer/tests/video_transcode_hls.rs`

## Compared to Plex / Jellyfin

Plex (Plex Pass) and Jellyfin call FFmpeg filters or the GPU; Caramel does it in the same pure Rust pipeline, with no extra binary

## Limits

Not tried on a real HDR film in a browser yet. Only applies when the video is converted.

## Verified

Automated tests only: `crates/caramel-streamer/tests/video_transcode_hls.rs`; unit tests: `crates/caramel-streamer/src/remux/tone_map.rs`, `crates/caramel-streamer/src/remux/video_transcode.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Video conversion pipeline](../engine/video-conversion-pipeline.md)
- Related: [Fallback video conversion to H.264, without FFmpeg](../playback/fallback-video-conversion.md), [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [Video conversion for Jellyfin apps](../playback/conversion-for-jellyfin-apps.md), [Conversion on PC and NAS video chips](../playback/gpu-conversion.md), [A clear reason when a film cannot play](../playback/unplayable-reason.md)
