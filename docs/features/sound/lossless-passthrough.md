---
name: Lossless tracks untouched in Direct Play
category: sound
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
docs: 
depends_on: [range-streaming]
related: [flac-bridge, lpcm-bridge, seven-one]
platforms: [Jellyfin apps]
---

# Lossless tracks untouched in Direct Play

## In one line

TrueHD Atmos, DTS-HD MA and DTS:X reach Infuse, Kodi, Android TV and Shield bit for bit.

## What it does

In Direct Play the sound is never touched, so an AV receiver gets the original lossless track.

## How it works

Pure zero-copy HTTP Range streaming with HMAC-SHA256 signed tickets (`crates/caramel-server/src/routes/stream.rs`, `crates/caramel-streamer/src/stream.rs`)

## Where in the code

- `crates/caramel-server/src/routes/stream.rs`
- `crates/caramel-streamer/src/stream.rs`

## Compared to Plex / Jellyfin

Raw, untouched bitstream on Infuse, Kodi, Android TV / Shield and Wholphin

## Limits

Needs a player that can pass the track to the receiver.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/routes/stream.rs`, `crates/caramel-streamer/src/stream.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Range streaming with read-ahead](../engine/range-streaming.md)
- Related: [Lossless FLAC bridge](../sound/flac-bridge.md), [Lossless LPCM bridge](../sound/lpcm-bridge.md), [7.1 kept as 7.1](../sound/seven-one.md)
