---
name: Conversion on PC and NAS video chips
category: playback
audience: user
status: planned
verified: none
since: 
tickets: [CAR-18, CAR-295, CAR-315, CAR-319]
docs: 
depends_on: [video-conversion-pipeline]
related: [fallback-video-conversion, mac-video-chip-encoding, linux-video-chip-encoding, synology-video-chip-encoding, windows-video-chip-encoding, conversion-for-jellyfin-apps, hdr-to-sdr, unplayable-reason]
platforms: [Windows, Linux, Docker, Synology, Mac]
---

# Conversion on PC and NAS video chips

## In one line

Planned. Video chips used without a setting on PCs and NAS, an AMD driver pack for Docker, and hardware decoding.

## What it does

The Mac's encoder is used; Linux, Windows, Docker and the Synology package on Intel models have chip encoding as an experiment you turn on. What remains: turning it on by default once it has run on real NVIDIA, Intel and AMD chips (`CAR-319`), an AMD driver pack for Docker (`CAR-315`), and hardware decoding.

## How it works

Not started.

## Where in the code

- Not in the code yet.

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Not in the code yet.

## Verified

Not checked by a test or on a device. Not built yet.

## Links

- Depends on: [Video conversion pipeline](../engine/video-conversion-pipeline.md)
- Related: [Fallback video conversion to H.264, without FFmpeg](../playback/fallback-video-conversion.md), [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [Conversion on NVIDIA, Intel and AMD video chips (Linux, Docker)](../playback/linux-video-chip-encoding.md), [Intel video chip in the Synology package](../playback/synology-video-chip-encoding.md), [Conversion on NVIDIA, Intel and AMD video chips (Windows)](../playback/windows-video-chip-encoding.md), [Video conversion for Jellyfin apps](../playback/conversion-for-jellyfin-apps.md), [HDR → SDR with true colours](../picture-hdr/hdr-to-sdr.md), [A clear reason when a film cannot play](../playback/unplayable-reason.md)
