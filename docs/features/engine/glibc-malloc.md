---
name: Memory handed back on the glibc Linux builds
category: engine
audience: internal
status: beta
verified: tests
since: 0.5.0-beta.8
tickets: [CAR-357]
docs: /docs/architecture
depends_on: []
related: [musl-allocator, segment-once]
platforms: [Linux, Docker, Synology]
---

# Memory handed back on the glibc Linux builds

## In one line

The glibc Linux builds (Linux x86_64 download, Docker amd64, the video chip build of the x86_64 Synology package) cap the system allocator to 2 memory pools and return free memory above 1 MB, so a server no longer keeps half a gigabyte after a few 4K players.

## What it does

glibc's allocator opens up to 8 memory pools (arenas) per core, and each one keeps the memory freed in it. It also raises, on its own, the size above which a buffer gets its own mapping, so the large HLS pieces ended up inside those pools and stayed there. At start-up Caramel sets 2 pools at most and a 1 MB trim threshold, which also keeps each large buffer in its own mapping, returned to the system as soon as it is freed. The variables `MALLOC_ARENA_MAX` and `MALLOC_TRIM_THRESHOLD_`, when set, win.

## How it works

`allocator::tune` (`crates/caramel-server/src/allocator.rs`) runs in `main.rs` before the async runtime starts, so the runtime's threads share the 2 pools. On `target_os = "linux"` with `target_env = "gnu"` it calls `caramel_hwcodec::memory::tune_glibc_malloc` (`crates/caramel-hwcodec/src/memory.rs`), which calls glibc's `mallopt` (`M_ARENA_MAX` = 2, `M_TRIM_THRESHOLD` = 1 MiB); `mallopt` is a C call, so it lives in the crate that may use `unsafe`. The start-up log prints what was set. The static musl builds use jemalloc instead (see the link below); the Mac and Windows apps keep their system allocator.

Measured on an x86_64 glibc release build (server pinned to 2 cores, 2 000 films, HLS clients reading 10 to 20 pieces), alpha before and after:

| Memory (MiB) | Before | After |
| :--- | ---: | ---: |
| At rest after the scan | 64 | 42 |
| At rest 60 s after the lists | 93 | 55 |
| Peak, 8 HLS players (audio copied) | 400 | 192 |
| 60 s after them | 179 | 63 |
| Peak, 8 HLS players with Opus audio | 437 | 277 |
| 60 s after them | 435 | 117 |
| Peak, 4 players of a 60 Mbit/s 4K film | 1 036 | 568 |
| 3 min after them | 540 | 113 |

8 players fetching 40 pieces: median 1.11 s before, 1.31 s after (spread 0.97 to 1.39 s on both); with Opus audio 7.89 s before, 7.96 s after.

## Where in the code

- `crates/caramel-server/src/allocator.rs`
- `crates/caramel-hwcodec/src/memory.rs`
- `crates/caramel-server/src/main.rs`
- Entry points: `allocator::tune`, `allocator::glibc_settings`, `memory::tune_glibc_malloc`

## Limits

Not measured on a real PC or NAS yet, only on a cloud test server. With 2 pools, many threads allocating at once wait a little more for each other: not seen in the speed test above, within its spread.

## Verified

Automated tests only: unit tests in `crates/caramel-server/src/allocator.rs` (glibc variables set by hand win, each build tunes its own allocator). Not tried on a real device as part of this catalog.

## Links

- Related: [Faster memory allocator on the static builds](../engine/musl-allocator.md), [Each HLS piece prepared once](../engine/segment-once.md)
