---
name: Thumbnail decoder
category: engine
audience: internal
status: stable
verified: tests
since: 0.2.0-beta.8
tickets: [CAR-71]
docs: 
depends_on: []
related: []
platforms: [server]
---

# Thumbnail decoder

## In one line

Decodes one keyframe every 10 s of H.264 or HEVC, 8 or 10-bit, and tone-maps HDR to SDR, without FFmpeg.

## What it does

Feeds the web player's preview and the Jellyfin apps' trickplay sheets; keeps a RAM cache and a disk cache.

## How it works

`crates/caramel-streamer/src/trickplay.rs`; routes in `crates/caramel-server/src/routes/trickplay.rs` and `crates/caramel-server/src/jellyfin/trickplay.rs`. Tests `crates/caramel-server/tests/trickplay.rs`, `jellyfin_trickplay.rs`.

## Where in the code

- `crates/caramel-streamer/src/trickplay.rs`
- `crates/caramel-server/src/routes/trickplay.rs`
- `crates/caramel-server/src/jellyfin/trickplay.rs`
- Tests: `crates/caramel-server/tests/trickplay.rs`, `crates/caramel-server/tests/jellyfin_trickplay.rs`

## Limits

About 7 MB of disk per 2-hour film.

## Verified

Automated tests only: `crates/caramel-server/tests/trickplay.rs`, `crates/caramel-server/tests/jellyfin_trickplay.rs`; unit tests: `crates/caramel-streamer/src/trickplay.rs`, `crates/caramel-server/src/routes/trickplay.rs`, `crates/caramel-server/src/jellyfin/trickplay.rs`. Not tried on a real device as part of this catalog.
