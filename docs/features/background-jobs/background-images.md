---
name: Images processed in the background
category: background-jobs
audience: internal
status: stable
verified: none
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

Resizing posters and reading .nfo files never slows the interface or a film.

## How it works

SIMD ARMv8 NEON / x86 AVX WebP resizing (`fast_image_resize`, `CatmullRom` filter) off the async thread (`spawn_blocking`), 24 h TMDB negative cache, O(E) episode thumbnails (`crates/caramel-metadata`)

## Where in the code

- `crates/caramel-metadata`
- Entry points: `CatmullRom`, `spawn_blocking`

## Limits

None known.

## Verified

Not checked by a test or on a device. To check: try it on a real device, or add a test.
