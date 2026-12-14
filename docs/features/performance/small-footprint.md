---
name: Small memory footprint, one binary
category: performance
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: [CAR-358, CAR-365]
docs: 
depends_on: [embedded-web-app]
related: [memory-guard, nas-disk-sleep, catalog-in-memory, fewer-disk-calls, no-needless-copies]
platforms: [all]
---

# Small memory footprint, one binary

## In one line

One self-contained program with the web app inside; no FFmpeg, Node.js or .NET at runtime.

## What it does

Caramel is a single program: the server, the web app and the audio and video code are all inside it. It needs no FFmpeg, Node.js, .NET or OpenSSL at runtime, so it starts in under a second and stays small at rest.

## How it works

100 % Rust, with `unsafe_code = "forbid"` in `Cargo.toml`. Two small crates copy the same rules with `unsafe_code = "deny"`: `crates/caramel-macos-menu` (the Swift menu of the Mac app) and `crates/caramel-hwcodec` (the video chip encoders, the RAM reading and the allocator settings), built into every binary; the Mac menu crate is only in the Mac app. The web app is built to static files and embedded with `rust-embed` (`crates/caramel-server/src/routes/spa.rs`). Settings › Server shows the memory Caramel uses right now (`ramUsageMb` of `/api/v1/status`, `hardware::caramel_memory_bytes` in `crates/caramel-server/src/hardware.rs`, shared with the hardware card, `CAR-365`): `VmRSS` on Linux, read in kB so it is right on 16K and 64K page kernels too; the physical footprint on macOS (what Activity Monitor shows) and the working set on Windows (`process_memory_bytes`, `crates/caramel-hwcodec/src/memory.rs`). Before, macOS and Windows showed 0 MB and Linux counted 4 KiB per page. The SQLite pool keeps at most 4 connections (`MAX_CONNECTIONS`) with a 512 KiB page cache each (`PAGE_CACHE_SIZE`, `crates/caramel-db/src/lib.rs`, `CAR-358`): with 8 connections and SQLite's 2 MiB default, a test server kept 71 MB at rest after the lists of 2 000 films, 50 MB now, with the scan, lists and film pages as fast.

## Where in the code

- `crates/caramel-macos-menu`
- `crates/caramel-hwcodec`
- `crates/caramel-server/src/routes/spa.rs`
- `crates/caramel-db/src/lib.rs`
- `crates/caramel-server/src/hardware.rs`
- `crates/caramel-hwcodec/src/memory.rs`
- Tests: `crates/caramel-db/tests/database_integration.rs` (`file_database_keeps_its_caches_small`)

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

The 50 MB target at rest varies with the library and usage; checked on every Rust PR by the Performance budget job.

## Verified

Measured on every Rust pull request by the `Performance budget` CI check: start-up under 1 s and under 50 MiB at rest, on a release build of a test server. Not measured on ZouNAS as part of this catalog.

## Links

- Depends on: [Embedded web app](../apis/embedded-web-app.md)
- Related: [Playback first on a small NAS](../performance/memory-guard.md), [NAS disks stay asleep while browsing](../performance/nas-disk-sleep.md), [Catalogue served from memory](../engine/catalog-in-memory.md), [Fewer disk calls](../engine/fewer-disk-calls.md), [Half the memory for a 4K remux](../engine/no-needless-copies.md)
