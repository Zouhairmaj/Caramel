---
name: Dolby Atmos kept over HLS
category: sound
audience: user
status: stable
verified: tests
since: 0.2.0-beta.6
tickets: []
docs: 
depends_on: [fmp4-hls-writer, media-probe]
related: []
platforms: [web app, Jellyfin apps]
---

# Dolby Atmos kept over HLS

## In one line

Dolby Digital Plus with Atmos is sent as it is over HLS, with a Dolby Atmos badge on the title page.

## What it does

Devices that read E-AC-3 get Atmos untouched, without any audio conversion.

## How it works

Detection of the `complexity_index_type_a` / JOC flag at scan time (`crates/caramel-probe/src/bitstream.rs`) and E-AC-3/Atmos passthrough in HLS fMP4 (`crates/caramel-streamer/src/remux/ac3.rs`, `fmp4.rs`)

## Where in the code

- `crates/caramel-probe/src/bitstream.rs`
- `crates/caramel-streamer/src/remux/ac3.rs`
- `crates/caramel-streamer/src/remux/fmp4.rs`
- Entry points: `complexity_index_type_a`

## Compared to Plex / Jellyfin

Keeps Atmos in HLS without starting an audio transcode, with a Dolby Atmos badge on the details page

## Limits

Only E-AC-3 Atmos (JOC); TrueHD Atmos goes through Direct Play or is converted.

## Verified

Automated tests only: unit tests: `crates/caramel-probe/src/bitstream.rs`, `crates/caramel-streamer/src/remux/ac3.rs`, `crates/caramel-streamer/src/remux/fmp4.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md), [MKV and MP4 reader (probe)](../engine/media-probe.md)
