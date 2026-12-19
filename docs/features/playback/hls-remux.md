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

A film in MKV (or a TV recording in TS / M2TS, `CAR-104`) plays in Chrome, Safari or a TV app: Caramel repackages it on the fly into small HLS pieces (fMP4) that the device understands. The picture is the original one, bit for bit, except for an MPEG-2 TV recording, whose picture is converted to H.264 (no browser plays MPEG-2).

## How it works

Pure Rust remuxer (HEVC, H.264), zero FFmpeg (`crates/caramel-streamer/src/remux/hls.rs`, `fmp4.rs`)

## Where in the code

- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-streamer/src/remux/fmp4.rs`
- `crates/caramel-streamer/src/remux/ts_reader.rs`: frames of TS / M2TS recordings ([TS and M2TS files](../library/ts-m2ts-files.md))

## Compared to Plex / Jellyfin

Plex/Jellyfin call FFmpeg for every remux, use CPU/RAM and write temporary files to disk

## Limits

Only the container changes: if the device cannot decode the codec itself (HEVC in Firefox, MPEG-2), the fallback conversion takes over.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-streamer/src/remux/fmp4.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md), [MKV block reader with its index](../engine/mkv-reader.md), [Playback decision](../engine/playback-decision.md)
