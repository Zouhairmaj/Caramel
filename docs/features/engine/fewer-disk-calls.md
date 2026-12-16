---
name: Fewer disk calls
category: engine
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.5
tickets: [CAR-350]
docs: 
depends_on: []
related: [memory-guard, nas-disk-sleep, small-footprint, catalog-in-memory, no-needless-copies]
platforms: [server]
---

# Fewer disk calls

## In one line

Files are read with far fewer system calls, and scans run in batches.

## What it does

Files are read with far fewer system calls, and scans run in batches.

## How it works

A reader that knows its position (`TrackedReader`, `crates/caramel-core/src/io.rs`) in the analysis, the MKV/MP4 reader, HLS, thumbnails and subtitles; MKV blocks of other tracks skipped without being loaded into memory; scan sorted by path, in batches of 64 on a small separate thread pool (half of the cores, 1 to 4, `CARAMEL_SCAN_PROBE_THREADS`); whole `.ass`/`.sup` tracks kept in `<data_dir>/cache/subtitles` (256 MB max) with `ETag`. Measured on a 4 vCPU test server, not on a NAS: analysis of an MKV 10,024 `lseek` + 1,272 `read` → 1 + 7 (1.25 → 0.08 ms), 150 HLS segments 657,005 `lseek` → 316 (2.3 → 1.6 ms per segment), whole ASS track 451,854 `lseek` → 1,694 then read again from disk. The reader fills its buffer the way the kernel reads ahead (`CAR-350`): one 4 KiB page after a jump, doubling up to 64 KiB while the caller reads on, so hopping from element header to element header no longer reads a whole buffer at each stop: the index of an MKV without Cues read 472 MB of a 641 MB film, now 59 MB (62 → 15 ms), with the same speed on files with Cues. Reading the subtitles of a file whose Cues do not list them walks the clusters and skips the picture blocks: that walk now reads their headers, not the picture (16 times fewer bytes in the unit test). Scanning 3,000 films takes the same time (3.6 → 3.4 s) but no longer keeps every result in memory, and films show up as they go

## Where in the code

- `crates/caramel-core/src/io.rs`
- Entry points: `TrackedReader`
- Environment: `CARAMEL_SCAN_PROBE_THREADS`

## Limits

Measured on a 4 vCPU test server, not on a NAS.

## Verified

Automated tests only: unit tests: `crates/caramel-core/src/io.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Playback first on a small NAS](../performance/memory-guard.md), [NAS disks stay asleep while browsing](../performance/nas-disk-sleep.md), [Small memory footprint, one binary](../performance/small-footprint.md), [Catalogue served from memory](../engine/catalog-in-memory.md), [Half the memory for a 4K remux](../engine/no-needless-copies.md)
