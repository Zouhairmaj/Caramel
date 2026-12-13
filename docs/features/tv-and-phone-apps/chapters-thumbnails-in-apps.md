---
name: Chapters and thumbnails in apps
category: tv-and-phone-apps
audience: user
status: stable
verified: tests
since: 0.4.0-beta.3
tickets: [CAR-226]
docs: 
depends_on: [thumbnail-engine, jellyfin-api-layer]
related: [scrub-preview]
platforms: [Jellyfin apps]
---

# Chapters and thumbnails in apps

## In one line

Jellyfin apps get the film's chapters and the same preview thumbnails as the web player.

## What it does

Opening a title in an app starts preparing its thumbnails.

## How it works

`Chapters` in the details of a film or episode, read from the file's headers (kept in memory per file version); `Trickplay` describes Caramel's 10 s thumbnails as 10 × 10 sheets like Jellyfin, `GET /Videos/{id}/Trickplay/{width}/{n}.jpg` assembles a sheet from the thumbnails already on disk (once, kept next to them), `tiles.m3u8` too. Opening a film's details in an app starts preparing its thumbnails in the background; they are offered once all of them are ready. Both wait at most 400 ms so as not to slow the details down when the disk is asleep (`crates/caramel-server/src/jellyfin/trickplay.rs`). Compared with a real Jellyfin 12.4 (`tools/jellyfin-compat`, test film with 3 chapters and thumbnails on both sides)

## Where in the code

- `crates/caramel-server/src/jellyfin/trickplay.rs`
- `tools/jellyfin-compat`

## Compared to Plex / Jellyfin

Jellyfin apps used to get an empty chapter list and no thumbnails although Caramel already has them

## Limits

Thumbnails are offered once all of them are ready.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/jellyfin/trickplay.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Thumbnail decoder](../engine/thumbnail-engine.md), [Jellyfin-compatible API layer](../apis/jellyfin-api-layer.md)
- Related: [Preview thumbnails on the progress bar](../web-app/scrub-preview.md)
