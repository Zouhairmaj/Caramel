---
name: fMP4 and HLS writer
category: engine
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.2
tickets: []
docs: 
depends_on: []
related: [segment-once, segment-prefetch]
platforms: [server]
---

# fMP4 and HLS writer

## In one line

Builds HLS playlists and fMP4 init and media segments, with exact codec strings, from frames read in the source.

## What it does

Every HLS playback (web player and Jellyfin apps) goes through it: one `HlsSession` per playback, segments cut on keyframes.

## How it works

`HlsConfig`, `HlsOptions`, `HlsSession` in `crates/caramel-streamer/src/remux/hls.rs`; boxes and `rfc6381_codec_string` in `fmp4.rs`; AV1/VP9 entries in `av1_vp9.rs`; MP4 sources in `mp4_reader.rs`. Track names written in a playlist go through `quoted_attribute_text`, so a file cannot add lines to it.

## Where in the code

- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-streamer/src/remux/fmp4.rs`
- `crates/caramel-streamer/src/remux/av1_vp9.rs`
- `crates/caramel-streamer/src/remux/mp4_reader.rs`
- Entry points: `HlsConfig`, `HlsOptions`, `HlsSession`, `rfc6381_codec_string`, `quoted_attribute_text`

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-streamer/src/remux/fmp4.rs`, `crates/caramel-streamer/src/remux/av1_vp9.rs`, `crates/caramel-streamer/src/remux/mp4_reader.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Each HLS piece prepared once](../engine/segment-once.md), [Next 2 HLS pieces prepared ahead](../engine/segment-prefetch.md)
