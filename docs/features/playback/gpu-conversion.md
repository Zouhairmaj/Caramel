---
name: Conversion on PC and NAS video chips
category: playback
audience: user
status: planned
verified: none
since: 
tickets: [CAR-18]
docs: 
depends_on: [video-conversion-pipeline]
related: [fallback-video-conversion, mac-video-chip-encoding, conversion-for-jellyfin-apps, hdr-to-sdr, unplayable-reason]
platforms: [Windows, Linux, Docker, Mac]
---

# Conversion on PC and NAS video chips

## In one line

Planned. Faster conversion with NVIDIA, Intel or AMD video chips, and hardware decoding on the Mac.

## What it does

The Mac's encoder is already used; this adds the others and hardware decoding.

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
- Related: [Fallback video conversion to H.264, without FFmpeg](../playback/fallback-video-conversion.md), [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [Video conversion for Jellyfin apps](../playback/conversion-for-jellyfin-apps.md), [HDR → SDR with true colours](../picture-hdr/hdr-to-sdr.md), [A clear reason when a film cannot play](../playback/unplayable-reason.md)
