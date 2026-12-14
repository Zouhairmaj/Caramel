---
name: Preview thumbnails on the progress bar
category: web-app
audience: user
status: stable
verified: tests
since: 0.2.0-beta.8
tickets: [CAR-71, CAR-344]
docs: 
depends_on: [thumbnail-engine]
related: [chapters-thumbnails-in-apps]
platforms: [web app]
---

# Preview thumbnails on the progress bar

## In one line

Hovering the progress bar shows a picture of the film at that point, HDR included.

## What it does

Thumbnails arrive from the first hover; the film being played is prepared in the background.

## How it works

One thumbnail every 10 s: reads a single I-frame through MKV `Cues` / SQLite (`CAR-90`) or MP4 `stss`/`stco`, pure Rust 8 & 10-bit H.264/HEVC decoding (`rust_h264`, `rust_h265`), YUV downscale before conversion, ST 2084 PQ + BT.2020 → BT.709 Hable → sRGB tone mapping (`crates/caramel-streamer/src/trickplay.rs`). RAM cache of 128 thumbnails and at most 5 MiB (`CAR-344`) + disk cache `<data>/cache/trickplay` (~10 KB per thumbnail, ~7 MB per 2 h film), the film being played is prepared in the background, 1 background decode + 2 on demand (`crates/caramel-server/src/routes/trickplay.rs`, `GET /api/v1/media/{id}/thumbnail`). Hover preview in the web player (`web/src/components/ScrubPreview.tsx`)

## Where in the code

- `crates/caramel-streamer/src/trickplay.rs`
- `crates/caramel-server/src/routes/trickplay.rs`
- `web/src/components/ScrubPreview.tsx`
- Tests: `web/src/components/ScrubPreview.test.ts`

## Compared to Plex / Jellyfin

No FFmpeg and no heavy sprite generation: thumbnails arrive on demand from the first hover, and HDR10 films are not washed out

## Limits

About 7 MB of disk per 2-hour film.

## Verified

Automated tests only: `web/src/components/ScrubPreview.test.ts`; unit tests: `crates/caramel-streamer/src/trickplay.rs`, `crates/caramel-server/src/routes/trickplay.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Thumbnail decoder](../engine/thumbnail-engine.md)
- Related: [Chapters and thumbnails in apps](../tv-and-phone-apps/chapters-thumbnails-in-apps.md)
