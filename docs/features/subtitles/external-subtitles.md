---
name: Subtitle files next to the film
category: subtitles
audience: user
status: stable
verified: tests
since: 0.2.0-beta.8
tickets: [CAR-96, CAR-210, CAR-170, CAR-377]
docs: https://caramel.video/docs/libraries
depends_on: [subtitle-engine, library-scanner]
related: [embedded-text-subtitles, pgs-ass-styled, vobsub-dvd, subtitle-download, subtitle-sync-offset]
platforms: [web app, Jellyfin apps]
---

# Subtitle files next to the film

## In one line

`.srt`, `.vtt`, `.ass` and `.ssa` files next to the film or in a `Subs/` folder show up, with language and "forced" read from the name; `.ass` keeps its styling in the web player.

## What it does

Adding or removing a file is picked up without reading the video again. In Jellyfin apps (Infuse, Swiftfin…) since 0.4.0-beta.2.

`.ass` and `.ssa` files (since 0.6.0-beta.1, beta): the web player draws them with their styling (positions, colours, fonts installed on the viewer's device), like an ASS track inside an MKV; if the browser cannot, it shows them as plain text. Jellyfin apps get them as plain text (SRT or WebVTT), italics kept.

## How it works

Detected at scan time (`Film.fr.srt`, `Film.eng.forced.srt`, `Subs/` folder, `Subs/<episode>/`), language (Persian included) and "forced" read from the name, an added/removed `.srt` is picked up without probing the video again (`crates/caramel-scanner/src/sidecar.rs`, `0012_external_subtitles.sql`), UTF-8/UTF-16/Windows-1252 reading (`read_external_subtitle_cues`, `crates/caramel-streamer/src/subtitles.rs`). `.ass`/`.ssa`: the `[Events]` lines are read with the fields named by their `Format:` line for text cues; `GET /api/v1/media/{id}/subtitles/{track_id}.ass` serves the whole script as UTF-8 (`read_external_ass_script`, at most 16 MiB, `ETag` from the file's size and date, nothing kept in the extraction cache) for JASSUB in the web player.

Each file has an id (used by the web player) and a number from 10,000 up (used by Jellyfin apps). Both stay the same while the file is there, whatever other subtitle files come or go, so a film being played keeps its subtitles when one is added or removed next to it. A new file takes a number after the others (`replace_external_subtitle_tracks`, `crates/caramel-db/src/repo.rs`).

## Where in the code

- `crates/caramel-scanner/src/sidecar.rs`
- `crates/caramel-db/migrations/0012_external_subtitles.sql`
- `crates/caramel-db/src/repo.rs`: `replace_external_subtitle_tracks`
- `crates/caramel-streamer/src/subtitles.rs`
- `crates/caramel-server/src/routes/subtitles.rs`
- Entry points: `read_external_subtitle_cues`, `read_external_ass_script`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

An `.ass` file next to the film uses only the fonts installed on the viewer's device (or the fonts of the MKV it sits next to): fonts stored as separate files in the folder are not loaded. Jellyfin apps get `.ass` files without their styling. Idx/sub VobSub files next to the film are not read. When the video file itself changes, its subtitle files get new ids and are numbered again by name; a subtitle file that is renamed counts as a new one.

## Verified

Automated tests only: unit tests: `crates/caramel-scanner/src/sidecar.rs`, `crates/caramel-streamer/src/subtitles.rs`; `crates/caramel-server/tests/embedded_subtitles.rs` (`.ass` file served whole and as text cues), `crates/caramel-server/tests/external_subtitles.rs` (`.ass` file handed to a Jellyfin app as SubRip), `crates/caramel-scanner/tests/scanner_integration.rs` (a file keeps its number and id when others come and go). Not tried on a real device as part of this catalog. Tried on a real device before: Web player against ZouNAS on 2026-12-09 (`.srt` next to a film shown); the code changed since, so that check no longer counts.

## Links

- Depends on: [Subtitle extraction and cache](../engine/subtitle-engine.md), [Library scanner and file watcher](../background-jobs/library-scanner.md)
- Related: [Subtitles inside the MKV, fast](../subtitles/embedded-text-subtitles.md), [Blu-ray PGS and styled ASS subtitles](../subtitles/pgs-ass-styled.md), [DVD subtitles (VobSub)](../subtitles/vobsub-dvd.md), [Subtitle download](../subtitles/subtitle-download.md), [Subtitle timing offset](../subtitles/subtitle-sync-offset.md)
