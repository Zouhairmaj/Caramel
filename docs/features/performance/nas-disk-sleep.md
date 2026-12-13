---
name: NAS disks stay asleep while browsing
category: performance
audience: user
status: stable
verified: tests
since: 0.2.0-beta.7
tickets: []
docs: 
depends_on: [disk-prewake, mkv-reader]
related: [memory-guard, small-footprint, catalog-in-memory, fewer-disk-calls, no-needless-copies]
platforms: [all]
---

# NAS disks stay asleep while browsing

## In one line

Disks are woken only when a film page opens, so playback starts without waiting.

## What it does

Disks are woken only when a film page opens, so playback starts without waiting.

## How it works

Deduplicated 4 KB HDD pre-wake on film/episode details pages only (`crates/caramel-server/src/prewake.rs`, `routes/media.rs`, `jellyfin/items.rs`), MKV `Cues` binary index in SQLite (`0008_mkv_cues.sql`, `crates/caramel-probe/src/mkv.rs`, `crates/caramel-streamer/src/remux/mkv_reader.rs`), 4 MB bounded ring buffer (`CARAMEL_STREAM_READAHEAD_BYTES`, `crates/caramel-streamer/src/stream.rs`)

## Where in the code

- `crates/caramel-server/src/prewake.rs`
- `crates/caramel-server/src/routes/media.rs`
- `crates/caramel-server/src/jellyfin/items.rs`
- `crates/caramel-db/migrations/0008_mkv_cues.sql`
- `crates/caramel-probe/src/mkv.rs`
- `crates/caramel-streamer/src/remux/mkv_reader.rs`
- `crates/caramel-streamer/src/stream.rs`
- Environment: `CARAMEL_STREAM_READAHEAD_BYTES`

## Compared to Plex / Jellyfin

The NAS disks stay asleep while browsing, wake up as soon as a details page opens, and 4K HLS start/seek avoids any seek to the end of an 80 GB file

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/prewake.rs`, `crates/caramel-server/src/routes/media.rs`, `crates/caramel-probe/src/mkv.rs`, `crates/caramel-streamer/src/remux/mkv_reader.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Disk pre-wake](../background-jobs/disk-prewake.md), [MKV block reader with its index](../engine/mkv-reader.md)
- Related: [Playback first on a small NAS](../performance/memory-guard.md), [Small memory footprint, one binary](../performance/small-footprint.md), [Catalogue served from memory](../engine/catalog-in-memory.md), [Fewer disk calls](../engine/fewer-disk-calls.md), [Half the memory for a 4K remux](../engine/no-needless-copies.md)
