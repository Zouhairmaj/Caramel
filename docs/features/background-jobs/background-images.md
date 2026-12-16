---
name: Images processed in the background
category: background-jobs
audience: internal
status: stable
verified: tests
since: 0.2.0-beta.3
tickets: [CAR-337]
docs: 
depends_on: []
related: []
platforms: [server]
---

# Images processed in the background

## In one line

Resizing posters and reading .nfo files never slows the interface or a film.

## What it does

Posters, backdrops and episode images are resized, stored as light JPEG files and cached on disk by background tasks, and .nfo files are read there too, so browsing and playback never wait for them.

## How it works

SIMD ARMv8 NEON / x86 AVX resizing (`fast_image_resize`, `CatmullRom` filter), then JPEG quality 85 for photographs (5 to 6 times lighter than lossless WebP: a 600 px poster goes from about 410 KB to 70 KB) and lossless WebP for transparent title logos, off the async thread (`spawn_blocking`), 24 h TMDB negative cache, O(E) episode thumbnails (`crates/caramel-metadata`). On the first scan of a season, the TMDB episode images download three at a time (`EPISODE_STILLS_AT_ONCE`), still one season request and one download per episode, with the client's 50 ms pause between the start of two calls: 20 episodes against a fake TMDB answering in 100 to 300 ms went from 4.7 s to 1.8 s (CAR-339)

## Where in the code

- `crates/caramel-metadata`
- `crates/caramel-metadata/src/cache.rs`
- Entry points: `CatmullRom`, `spawn_blocking`
- Tests: `crates/caramel-metadata/tests/metadata_integration.rs`

## Limits

Images cached as lossless WebP by a version older than 0.5.0-beta.7 are rewritten as JPEG during the next library scan, without downloading anything; until then they are served as they are. An old `.webp` address a browser or an app still holds keeps answering afterwards, with the JPEG. A poster with transparent areas gets a black background. Title logos stay lossless WebP.

## Verified

Automated tests only: `crates/caramel-metadata/tests/metadata_integration.rs`; unit tests: `crates/caramel-metadata/src/cache.rs`. Not tried on a real device as part of this catalog.
