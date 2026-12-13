---
name: Catalogue served from memory
category: engine
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.5
tickets: []
docs: 
depends_on: []
related: [memory-guard, nas-disk-sleep, small-footprint, fewer-disk-calls, no-needless-copies]
platforms: [server]
---

# Catalogue served from memory

## In one line

Lists are kept ready in memory as long as nothing changes.

## What it does

Lists are kept ready in memory as long as nothing changes.

## How it works

Change counters kept by SQLite triggers (`0013_list_indexes_and_versions.sql`, never stale: every write moves them forward in its own transaction), light lists `GET /api/v1/media?fields=card` kept gzipped with `ETag`/`304`, series/seasons/episodes tree shared between Jellyfin requests, in-memory session, composite indexes + `PRAGMA optimize` (`crates/caramel-server/src/catalog_cache.rs`). Measured on 1,500 films + 10,000 episodes (4 vCPU test server, musl binary like the NAS package, not on a NAS): home list 11 MB / 0.9 s → 2.4 MB (245 KB gzipped) / 5 ms once in memory (0.05 s after a saved playback position, 0.4 s after a scan), Jellyfin series screens 240–280 ms → 6–9 ms per request. Memory given back after 5 min without use

## Where in the code

- `crates/caramel-db/migrations/0013_list_indexes_and_versions.sql`
- `crates/caramel-server/src/catalog_cache.rs`

## Limits

Measured on a 4 vCPU test server, not on a NAS.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/catalog_cache.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Playback first on a small NAS](../performance/memory-guard.md), [NAS disks stay asleep while browsing](../performance/nas-disk-sleep.md), [Small memory footprint, one binary](../performance/small-footprint.md), [Fewer disk calls](../engine/fewer-disk-calls.md), [Half the memory for a 4K remux](../engine/no-needless-copies.md)
