---
name: Faster memory allocator on the static builds
category: engine
audience: internal
status: beta
verified: tests
since: 0.5.0-beta.8
tickets: [CAR-342]
docs: 
depends_on: []
related: [no-needless-copies, segment-once]
platforms: [Synology, Linux, Docker]
---

# Faster memory allocator on the static builds

## In one line

The static Linux builds (Synology package, Linux arm64, Docker arm64) use jemalloc instead of musl's allocator, which makes HLS pieces about 3 times faster.

## What it does

musl, the C library of the static builds, maps and unmaps every large buffer with the kernel and serialises threads on one lock. Caramel builds a new buffer of several MB for each HLS piece and each Direct Play block, so the allocator, not the film, set the pace. With jemalloc the same work runs about 3 times faster, without changing a byte of what is sent.

## How it works

`#[global_allocator]` in `crates/caramel-server/src/main.rs`, behind `#[cfg(target_env = "musl")]`, with the `tikv-jemallocator` crate as a musl-only dependency of `caramel-server`. The Mac app, the Windows app and the glibc Linux builds (Linux x86_64, Docker amd64, the video chip build of the x86_64 Synology package) keep their system allocator.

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

## Where in the code

- `crates/caramel-server/src/main.rs`
- `crates/caramel-server/Cargo.toml`
- Entry points: `GLOBAL`

## Limits

Not measured on ZouNAS (ARM): the gain there is expected to be smaller, since reading a cold disk and converting audio take most of a piece's time on a DS223j. jemalloc keeps freed memory a little longer before handing it back: about 70 to 120 MB more than musl during and just after HLS playback. The binary grows by about 0.5 MB. jemalloc fixes its page size at build time: the arm64 build uses 64 KiB (`JEMALLOC_SYS_WITH_LG_PAGE=16` in `build-spk.yml`), so it starts on 4K, 16K (Raspberry Pi 5, Asahi) and 64K (RHEL arm64) kernels, at a small memory cost; with the default 4 KiB it would abort at start on larger pages. On a 1 GB DS223j the extra HLS memory counts against the memory guard (CAR-224), which holds back background work when RAM runs low; to be read on ZouNAS after the next beta.

## Verified

Built for x86_64 and aarch64 musl with the Zig version the release uses; bench above on x86_64. Not tried on a real device.

## Links

- Related: [Half the memory for a 4K remux](../engine/no-needless-copies.md), [Each HLS piece prepared once](../engine/segment-once.md)
