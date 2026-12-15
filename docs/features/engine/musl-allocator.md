---
name: Faster memory allocator on the static builds
category: engine
audience: internal
status: beta
verified: tests
since: 0.5.0-beta.8
tickets: [CAR-342, CAR-355, CAR-363, CAR-372]
docs: 
depends_on: []
related: [no-needless-copies, segment-once, glibc-malloc]
platforms: [Synology, Linux, Docker, Mac]
---

# Faster memory allocator on the static builds

## In one line

The static Linux builds (Synology package, Linux arm64, Docker arm64) use jemalloc instead of musl's allocator, which makes HLS pieces about 3 times faster, and hand unused freed pages back to the system after about 1 s, or as soon as they can on a machine with 2 GB of RAM or less.

## What it does

musl, the C library of the static builds, maps and unmaps every large buffer with the kernel and serialises threads on one lock. Caramel builds a new buffer of several MB for each HLS piece and each Direct Play block, so the allocator, not the film, set the pace. With jemalloc the same work runs about 3 times faster, without changing a byte of what is sent.

Out of the box jemalloc has no background thread: freed pages only go back to the system when the program allocates again, so an idle server kept about 200 MB one minute after 8 HLS players stopped. At start-up Caramel starts one background thread and sets how long freed pages wait (CAR-355): 1 s on a machine with more than 2 GB of RAM, no wait on a machine with 2 GB or less (a 1 GB DS223j), where it lowers the peaks by a quarter to a third. `CARAMEL_MEMORY_RETURN_MS` (0 to 60000) sets the wait by hand. The wait is jemalloc's decay policy for unused pages, so it is approximate, and a few small blocks held in an idle thread's cache can stay until that thread allocates again.

The Mac app uses jemalloc too (CAR-363). macOS's own allocator kept the memory of a film: one minute after 4 HLS players stopped, the server still held 186 to 252 MB; with jemalloc it is back to 40 to 44 MB, and 33 MB at rest instead of 37. jemalloc has no background thread on macOS, and an arena purges only when a thread using it allocates again: the threads of a scan then go idle, and with 3 000 titles their arenas kept about 35 MB at rest (CAR-372). So on macOS Caramel runs its own purge thread, which asks every arena once per wait to hand back the pages freed longer ago than the wait (none with no wait, where an arena purges as it frees).

## How it works

`#[global_allocator]` in `crates/caramel-server/src/main.rs`, behind `#[cfg(any(target_env = "musl", target_os = "macos"))]`, with the `tikv-jemallocator` crate as a dependency of `caramel-server` on those targets. The Mac's arm64 binary is built with `JEMALLOC_SYS_WITH_LG_PAGE=14` (16 KiB pages) and its x86_64 binary with `JEMALLOC_SYS_WITH_LG_PAGE=12` (4 KiB, also right under Rosetta), both in `build-macos.yml`. The Windows app and the glibc Linux builds (Linux x86_64, Docker amd64, the video chip build of the x86_64 Synology package) keep their system allocator; the glibc builds tune it instead ([Memory handed back on the glibc Linux builds](glibc-malloc.md), CAR-357).

Measured on a static x86_64 musl release build (server pinned to 2 cores, 1080p H.264 + AC-3 5.1 film, median of 3 rounds, musl allocator → jemalloc):

| Work | musl | jemalloc |
| --- | --- | --- |
| HLS pieces without conversion, 4 players, 75 pieces each | 3.8 s | 1.2 s |
| HLS pieces with audio converted to Opus, 4 players | 16.3 s | 13.4 s |
| Direct Play, 8 clients | 1.8 GB/s | 3.1 GB/s |
| Film page (`/api/v1/media/{id}`), 32 clients | 2 100 req/s | 3 400 req/s |
| Scan of 2 000 films, lists, home, search | same | same |
| Memory at rest | 14 MB | 13 MB |
| Memory 60 s after 4 HLS players | 43 MB | 116 MB |

mimalloc was as fast but kept about twice the memory (23 MB at rest, 215 MB after the same players), so it was left out.

Handing memory back (CAR-355), same build and bench, 2 000 films, alpha before and after:

| Memory (MiB) | Before | After (1 s) | After, no wait (2 GB machine) |
| :--- | ---: | ---: | ---: |
| At rest after the scan | 68 | 51 | 50 |
| At rest 60 s after the lists | 85 | 69 | 68 |
| Peak, 8 HLS players (audio copied) | 350 | 305 | 204 |
| 60 s after those 8 players | 212 | 71 | 71 |
| Peak, 8 HLS players with Opus audio | 391 | 361 | 286 |
| 60 s after them | 211 | 74 | 72 |
| Peak, 4 players of a 60 Mbit/s 4K film | 745 | 736 | 563 |
| 60 s after them | 113 | 74 | 73 |
| 3 min after them | 113 | 68 | 67 |

With no wait (`CARAMEL_MEMORY_RETURN_MS=0`, the setting of a 2 GB machine) the peaks drop by a quarter to a third more, and an HLS piece without conversion takes about 8 ms instead of 3 ms on 2 cores: hidden on a NAS, where reading the disk takes 0.4 to 1.6 s per piece.

Purge thread on the Mac (CAR-372), owner's iMac (Apple Silicon, 16 GB, release build, 3 000 fake titles, footprint, median of 3 rounds, one server at a time):

| Memory (MB) | 0.4.0 | 0.5.0-beta.8 | With the purge thread |
| :--- | ---: | ---: | ---: |
| At rest after the scan | 58 | 97 | 66 |
| 6 min later | 58 | 86 | 64 |
| Peak, 4 HLS players | 227 | 139 | 120 |
| 1 min after them | 140 | 54 | 45 |

The 4 HLS players took 0.28 s with and without the thread (0.39 s on 0.4.0), and the idle server used 0.04 s of CPU in 60 s on all three. The 8 MB left above 0.4.0 at rest are memory in use: beta.8 with no wait also stayed at 63 MB.

## Where in the code

- `crates/caramel-server/src/main.rs`
- `crates/caramel-server/src/allocator.rs`: when to hand memory back (RAM, `CARAMEL_MEMORY_RETURN_MS`)
- `crates/caramel-hwcodec/src/memory.rs`: the jemalloc control calls (`unsafe`, no safe wrapper for the decay keys) and the Mac purge thread (`return_freed_memory`, test `memory_freed_by_a_thread_that_went_idle_goes_back`)
- `crates/caramel-server/Cargo.toml`, `crates/caramel-hwcodec/Cargo.toml`
- Entry points: `GLOBAL`, `allocator::tune`, `memory::tune_jemalloc`, `memory::return_freed_memory`

## Limits

Not measured on ZouNAS (ARM): the gain there is expected to be smaller, since reading a cold disk and converting audio take most of a piece's time on a DS223j. The binary grows by about 0.5 MB. jemalloc fixes its page size at build time: the arm64 build uses 64 KiB (`JEMALLOC_SYS_WITH_LG_PAGE=16` in `build-spk.yml`), so it starts on 4K, 16K (Raspberry Pi 5, Asahi) and 64K (RHEL arm64) kernels, at a small memory cost; with the default 4 KiB it would abort at start on larger pages. On a 1 GB DS223j the extra HLS memory counts against the memory guard (CAR-224), which holds back background work when RAM runs low; to be read on ZouNAS after the next beta.

## Verified

Built for x86_64 and aarch64 musl with the Zig version the release uses; bench above on x86_64. Mac: built, tested and measured on the owner's iMac (Apple Silicon, release build, 4 HLS players of a 1080p MKV, 2 rounds): no warning at start, same speed; the peak was 25 to 40 MB higher in one series and lower in the other, and fell back within a second. Purge thread (CAR-372): built, tested and measured on the same iMac on 2026-12-15 (table above); its test fails without the thread (71.5 MB kept) and passes with it. Not tried on ZouNAS.

## Links

- Related: [Half the memory for a 4K remux](../engine/no-needless-copies.md), [Each HLS piece prepared once](../engine/segment-once.md)
