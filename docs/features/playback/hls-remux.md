---
name: MKV/MP4 → HLS remux without re-encoding
category: playback
audience: user
status: stable
verified: tests
since: 0.1.0-beta.2
tickets: []
docs: https://caramel.video/docs/formats
depends_on: [fmp4-hls-writer, mkv-reader, playback-decision]
related: []
platforms: [web app, Jellyfin apps]
---

# MKV/MP4 → HLS remux without re-encoding

## In one line

Films a browser or TV cannot open as they are play over HLS, with the video copied, never re-encoded, and no FFmpeg.

## What it does

A film in MKV plays in Chrome, Safari or a TV app: Caramel repackages it on the fly into small HLS pieces (fMP4) that the device understands. The picture is the original one, bit for bit.

## How it works

Pure Rust remuxer (HEVC, H.264), zero FFmpeg (`crates/caramel-streamer/src/remux/hls.rs`, `fmp4.rs`)

## Where in the code

- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-streamer/src/remux/fmp4.rs`

## Compared to Plex / Jellyfin

Plex/Jellyfin call FFmpeg for every remux, use CPU/RAM and write temporary files to disk

## Limits

Only the container changes: if the device cannot decode the codec itself (HEVC in Firefox, MPEG-2), the fallback conversion takes over.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-streamer/src/remux/fmp4.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md), [MKV block reader with its index](../engine/mkv-reader.md), [Playback decision](../engine/playback-decision.md)
