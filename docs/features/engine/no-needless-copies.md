---
name: Half the memory for a 4K remux
category: engine
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.6
tickets: []
docs: 
depends_on: []
related: [memory-guard, nas-disk-sleep, small-footprint, catalog-in-memory, fewer-disk-calls]
platforms: [server]
---

# Half the memory for a 4K remux

## In one line

HLS pieces and Direct Play avoid needless copies.

## What it does

HLS pieces and Direct Play avoid needless copies.

## How it works

An fMP4 segment is allocated only once, at its exact size, and each frame is copied into it only once and then freed (`build_media_segment`, `crates/caramel-streamer/src/remux/fmp4.rs`): the bytes produced are identical (checksum of every segment of 4 test films, one of them also with audio conversion). Direct play: the 256 KiB blocks read ahead are handed as they are to the HTTP layer, without zeroing or a second copy (`ReadAheadStream`, `crates/caramel-streamer/src/stream.rs`). Measured with a musl binary like the NAS one, on a 4-core cloud machine, not on the NAS: film at 70 Mbit/s, 34 MB segment built in 30 ms instead of 43, peak memory 44 MB instead of 81 (54 instead of 84 with audio conversion); direct play 1,270 MB/s instead of 1,000, CPU time −17 %

## Where in the code

- `crates/caramel-streamer/src/remux/fmp4.rs`
- `crates/caramel-streamer/src/stream.rs`
- Entry points: `build_media_segment`, `ReadAheadStream`

## Limits

Measured on a cloud machine, not on the NAS.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/fmp4.rs`, `crates/caramel-streamer/src/stream.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Playback first on a small NAS](../performance/memory-guard.md), [NAS disks stay asleep while browsing](../performance/nas-disk-sleep.md), [Small memory footprint, one binary](../performance/small-footprint.md), [Catalogue served from memory](../engine/catalog-in-memory.md), [Fewer disk calls](../engine/fewer-disk-calls.md)
