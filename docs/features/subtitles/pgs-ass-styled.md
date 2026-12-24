---
name: Blu-ray PGS and styled ASS subtitles
category: subtitles
audience: user
status: stable
verified: tests
since: 0.3.0-beta.1
tickets: [CAR-16, CAR-377]
docs: 
depends_on: [subtitle-engine]
related: [embedded-text-subtitles, external-subtitles, vobsub-dvd, subtitle-download, subtitle-sync-offset]
platforms: [web app]
---

# Blu-ray PGS and styled ASS subtitles

## In one line

The web player shows Blu-ray PGS subtitles and styled ASS/SSA subtitles with the fonts stored in the MKV, without burning them in.

## What it does

No font is downloaded from the Internet; if the browser cannot render ASS, it falls back to plain text.

## How it works

`S_HDMV/PGS` PGS extraction (`.sup` + pure Rust RLE/YCbCr→RGBA PNG decoding with `libpgs`), MKV `Attachments` extraction without scanning the Clusters, validated by `ttf-parser`, and raw ASS serving (`crates/caramel-streamer/src/subtitles.rs`, `remux/mkv_reader.rs`, `crates/caramel-server/src/routes/subtitles.rs`: `/api/v1/media/{id}/fonts`, `/subtitles/{track_id}.sup`, `/pgs`, `.ass`); web player: ASS rendered by JASSUB 2.5.38 (libass WebAssembly, MKV fonts loaded on demand, no font downloaded from the Internet, text fallback if the browser cannot) and PGS drawn on a `<canvas>` in 2 min windows (`web/src/components/GraphicSubtitles.tsx`, `web/src/lib/subtitleRender.ts`)

## Where in the code

- `crates/caramel-streamer/src/subtitles.rs`
- `crates/caramel-streamer/src/remux/mkv_reader.rs`
- `crates/caramel-server/src/routes/subtitles.rs`
- `web/src/components/GraphicSubtitles.tsx`
- `web/src/lib/subtitleRender.ts`

## Compared to Plex / Jellyfin

Plex/Jellyfin often burn PGS/ASS in through video transcoding; Caramel serves the PGS bitmaps and embedded fonts directly in pure Rust at 0 % video transcoding

## Limits

Jellyfin apps render these subtitles themselves.

A window (2 minutes in the web player) decodes at most 64 Mpx of subtitle pictures, about 32 full-screen Full HD ones; past that, pictures of that window are left out and the player is not told. Ordinary dialogue stays far below; long animated signs or karaoke stored as pictures may reach it.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/subtitles.rs`, `crates/caramel-streamer/src/remux/mkv_reader.rs`, `crates/caramel-server/src/routes/subtitles.rs`, `web/src/lib/subtitleRender.test.ts`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Subtitle extraction and cache](../engine/subtitle-engine.md)
- Related: [Subtitles inside the MKV, fast](../subtitles/embedded-text-subtitles.md), [Subtitle files next to the film](../subtitles/external-subtitles.md), [DVD subtitles (VobSub)](../subtitles/vobsub-dvd.md), [Subtitle download](../subtitles/subtitle-download.md), [Subtitle timing offset](../subtitles/subtitle-sync-offset.md)
