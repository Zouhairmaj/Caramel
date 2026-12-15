---
name: Catalogue served from memory
category: engine
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.5
tickets: [CAR-351, CAR-352]
docs: https://caramel.video/docs/architecture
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

Change counters kept by SQLite triggers (`0013_list_indexes_and_versions.sql`, never stale: every write moves them forward in its own transaction), light lists `GET /api/v1/media?fields=card` kept gzipped with `ETag`/`304`, series/seasons/episodes tree shared between Jellyfin requests, in-memory session, composite indexes + `PRAGMA optimize` (`crates/caramel-server/src/catalog_cache.rs`). Measured on 1,500 films + 10,000 episodes (4 vCPU test server, musl binary like the NAS package, not on a NAS): home list 11 MB / 0.9 s → 2.4 MB (245 KB gzipped) / 5 ms once in memory (0.05 s after a saved playback position, 0.4 s after a scan), Jellyfin series screens 240–280 ms → 6–9 ms per request. Memory given back after 5 min without use.

Each list keeps to a byte budget (`CAR-351`, chosen by Zouhair on 2026-12-14): 15 MiB for the Jellyfin lists per 2 GiB of RAM, at least 15 MiB (a 1 GB NAS) and at most 120 MiB (60 MiB on 8 GiB), shared 7 / 6 / 2 between titles, series/seasons/episodes tree and genres, or the amount set in MiB by `CARAMEL_LIST_CACHE_MB` (1 to 1024); and 10 MiB for the web app (cards 9 MiB, gzipped answers 1 MiB). The size of a list is counted by `crates/caramel-server/src/heap_size.rs` (string and vector buffers, map slots), within 5 % of the bytes really allocated in a measurement with 2,000 movies and 1,500 episodes. A list bigger than its budget is not kept: the next request reads the database again, as without the cache.

Settings › Playback › Lists for TV apps (`CAR-352`, admins, Kite 5.3k Option 3) shows the Jellyfin lists' budget and what they hold right now (`GET /api/v1/settings/list-cache`, read again every 10 s), lets an admin pick Auto, 64 MB, 256 MB, 512 MB or 1 GB (`PUT`, applied at once, saved in `<data>/.list_cache_mb`; a smaller budget lets go of what no longer fits) and clear the lists (`POST /api/v1/settings/list-cache/clear`). `CARAMEL_LIST_CACHE_MB` wins over Settings, which then shows the value locked.

## Where in the code

- `crates/caramel-db/migrations/0013_list_indexes_and_versions.sql`
- `crates/caramel-server/src/catalog_cache.rs`
- `crates/caramel-server/src/heap_size.rs`
- `crates/caramel-server/src/routes/settings.rs`
- `web/src/components/ListCacheCard.tsx`

## Limits

Measured on a 4 vCPU test server, not on a NAS.

On a 1 GB NAS, past about 5,000 movies the Jellyfin titles list no longer fits in its 7 MiB, so the Jellyfin apps' lists are read from the database at each request again: with 10,000 movies and 9,000 episodes, three Jellyfin list requests took 0.85 s instead of 0.25 s on the test server (glibc build). Machines with more RAM keep it (from 4 GiB for 10,000 movies).

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/catalog_cache.rs`, `web/src/lib/listCache.test.ts`; routes: `crates/caramel-server/tests/multi_user.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Playback first on a small NAS](../performance/memory-guard.md), [NAS disks stay asleep while browsing](../performance/nas-disk-sleep.md), [Small memory footprint, one binary](../performance/small-footprint.md), [Fewer disk calls](../engine/fewer-disk-calls.md), [Half the memory for a 4K remux](../engine/no-needless-copies.md)
