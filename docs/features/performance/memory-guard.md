---
name: Playback first on a small NAS
category: performance
audience: user
status: stable
verified: tests
since: 0.4.0-beta.3
tickets: [CAR-224, CAR-362, CAR-373]
docs: 
depends_on: []
related: [nas-disk-sleep, small-footprint, catalog-in-memory, fewer-disk-calls, no-needless-copies]
platforms: [all]
---

# Playback first on a small NAS

## In one line

Scans, thumbnails and TMDB downloads wait when memory is short and slow down while a film plays.

## What it does

Scans, thumbnails and TMDB downloads wait when memory is short and slow down while a film plays.

## How it works

Before each batch of analysed files, each preview thumbnail made in advance and each TMDB record, `caramel_core::load_guard::wait_turn` reads the free memory (`MemAvailable` from `/proc/meminfo`, capped by the container limit `memory.max` under Docker, reclaimable page cache deducted) and the current swap (`pswpin` + `pswpout` from `/proc/vmstat`, two reads 0.5 s apart). Less memory than the task needs plus a 64 MB reserve, or more than 1 MB/s of swap: the task waits and checks again every 3 s, at most 60 s, then goes ahead anyway (an analysis always finishes); after that, for 5 min, waits are cut to 3 s, so that a NAS that is always tight does not pay 60 s per file. Also guarded: episode images (one season at a time) and catching up on old logos. During a film (a direct play block or an HLS segment served less than 30 s ago), the analysis reads its files one by one and each task pauses (0.5 s, 2 s for thumbnails) between two pieces of work (`crates/caramel-core/src/load_guard.rs`). Linux only for memory (NAS, Docker); on Mac and Windows only the pause during playback applies. `CARAMEL_LOAD_GUARD=off` turns everything off, `CARAMEL_LOAD_GUARD_RESERVE_MB` changes the reserve. Playback itself is never slowed down, but when memory is short or the machine swaps, no HLS segment is prepared ahead of the player (`room_to_prefetch`, asked before each segment ahead starts through `SegmentJobs::prefetch_if`, wanting the size of that segment in the file plus the reserve, 48 MB when unknown or for an MP4; `serve_hls_segment_session` in `crates/caramel-streamer/src/remux/hls.rs`, `CAR-362`; the log says when preparing ahead stops and when it starts again): the player then waits for each segment to be prepared when it asks, instead of holding segments prepared ahead (about 40 MB each for a 4K film). While a film plays, swap is read every 2 s off the playback path (`keep_swap_sampled`): HLS segments come about every 6 s, and readings taken only then were too far apart to give a swap rate, so a machine that swapped all along kept preparing ahead (CAR-373). Measured on a test server with memory reported short (2 cores, musl build): peak of 4 players of a 60 Mbit/s 4K film 753 → 609 MB, 8 players with Opus audio 329 → 282 MB; no change for 8 players of a 1080p film with copied audio. Not measured on a DS223j yet; how often a 1 GB NAS stops preparing ahead during a 4K film is to be read in its log at the beta.9 (if it is most of the time, the pauses that CAR-296 removed come back)

## Where in the code

- `crates/caramel-core/src/load_guard.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- Entry points: `caramel_core::load_guard::wait_turn`, `caramel_core::load_guard::room_to_prefetch`, `HlsSession::segment_source_bytes`, `MemAvailable`
- Environment: `CARAMEL_LOAD_GUARD`, `CARAMEL_LOAD_GUARD_RESERVE_MB`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Linux only for the memory part. Not measured on a DS223j yet.

## Verified

Automated tests only: unit tests: `crates/caramel-core/src/load_guard.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [NAS disks stay asleep while browsing](../performance/nas-disk-sleep.md), [Small memory footprint, one binary](../performance/small-footprint.md), [Catalogue served from memory](../engine/catalog-in-memory.md), [Fewer disk calls](../engine/fewer-disk-calls.md), [Half the memory for a 4K remux](../engine/no-needless-copies.md)
