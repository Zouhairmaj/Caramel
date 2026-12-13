---
name: Images processed in the background
category: background-jobs
audience: internal
status: stable
verified: tests
since: 0.2.0-beta.3
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Images processed in the background

## In one line

Resizing posters and reading .nfo files never slows the interface or a film.

## What it does

Posters, backdrops and episode images are resized to WebP and cached on disk by background tasks, and .nfo files are read there too, so browsing and playback never wait for them.

## How it works

SIMD ARMv8 NEON / x86 AVX WebP resizing (`fast_image_resize`, `CatmullRom` filter) off the async thread (`spawn_blocking`), 24 h TMDB negative cache, O(E) episode thumbnails (`crates/caramel-metadata`)

## Where in the code

- `crates/caramel-metadata`
- `crates/caramel-metadata/src/cache.rs`
- Entry points: `CatmullRom`, `spawn_blocking`
- Tests: `crates/caramel-metadata/tests/metadata_integration.rs`

## Limits

None known.

## Verified

Automated tests only: `crates/caramel-metadata/tests/metadata_integration.rs`; unit tests: `crates/caramel-metadata/src/cache.rs`. Not tried on a real device as part of this catalog.
