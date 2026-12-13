---
name: Subtitle files next to the film
category: subtitles
audience: user
status: stable
verified: device
since: 0.2.0-beta.8
tickets: [CAR-96, CAR-210]
docs: https://caramel.video/docs/libraries
depends_on: [subtitle-engine, library-scanner]
related: [embedded-text-subtitles, pgs-ass-styled, subtitle-download, subtitle-sync-offset]
platforms: [web app, Jellyfin apps]
---

# Subtitle files next to the film

## In one line

`.srt` and `.vtt` files next to the film or in a `Subs/` folder show up, with language and "forced" read from the name.

## What it does

Adding or removing a file is picked up without reading the video again. In Jellyfin apps (Infuse, Swiftfin…) since 0.4.0-beta.2.

## How it works

Detected at scan time (`Film.fr.srt`, `Film.eng.forced.srt`, `Subs/` folder, `Subs/<episode>/`), language and "forced" read from the name, an added/removed `.srt` is picked up without probing the video again (`crates/caramel-scanner/src/sidecar.rs`, `0012_external_subtitles.sql`), UTF-8/UTF-16/Windows-1252 reading (`read_external_subtitle_cues`, `crates/caramel-streamer/src/subtitles.rs`)

## Where in the code

- `crates/caramel-scanner/src/sidecar.rs`
- `crates/caramel-db/migrations/0012_external_subtitles.sql`
- `crates/caramel-streamer/src/subtitles.rs`
- Entry points: `read_external_subtitle_cues`

## Compared to Plex / Jellyfin

Shown right away in the web player without remuxing the video; in Jellyfin apps (Infuse, Swiftfin…) since `CAR-210`: `IsExternal` track in `PlaybackInfo` with a signed `DeliveryUrl`, served by `GET /Videos/{id}/{source}/Subtitles/{index}/Stream.srt|vtt` (`jellyfin/playback.rs`), compared with the real Jellyfin 12.4 (`tools/jellyfin-compat`); external `.ass` to come

## Limits

External `.ass` files are not offered yet.

## Verified

Web player against ZouNAS on 2026-12-09 (`.srt` next to a film shown).

## Links

- Depends on: [Subtitle extraction and cache](../engine/subtitle-engine.md), [Library scanner and file watcher](../background-jobs/library-scanner.md)
- Related: [Subtitles inside the MKV, fast](../subtitles/embedded-text-subtitles.md), [Blu-ray PGS and styled ASS subtitles](../subtitles/pgs-ass-styled.md), [Subtitle download](../subtitles/subtitle-download.md), [Subtitle timing offset](../subtitles/subtitle-sync-offset.md)
