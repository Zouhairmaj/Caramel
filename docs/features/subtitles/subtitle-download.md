---
name: Subtitle download
category: subtitles
audience: user
status: beta
verified: tests
since: 0.6.0-beta.1
tickets: [CAR-16, CAR-169]
docs: 
depends_on: [subtitle-engine]
related: [embedded-text-subtitles, external-subtitles, pgs-ass-styled, subtitle-sync-offset]
platforms: [server]
---

# Subtitle download

## In one line

An admin searches OpenSubtitles.com and SubDL for a film or an episode and saves the subtitle they pick next to the video (server API only for now).

## What it does

Finds subtitles for a title that has none in the right language, without a separate tool such as Bazarr. The search lists the files both services offer, those timed for this exact file (same OpenSubtitles hash) first, then the most downloaded. The chosen file is saved next to the video as `<film>.<language>.<service>.srt` (or `.vtt`), so every player lists it at once, the web player and the Jellyfin apps alike, and it stays there like the owner's own files. A file already there is never replaced: a second download of the same language gets `-2`, `-3`… in its name.

The screen that uses it is not built yet (it is drawn in Kite first). Release builds do not carry Caramel's keys for the two services yet, so they search nothing until they do.

## How it works

1. `GET /api/v1/media/{id}/online-subtitles?languages=fr,en` (admins only) computes the OpenSubtitles hash of the file (its size plus the first and last 64 KiB) and asks both services at the same time: OpenSubtitles by hash and TMDB id (series TMDB id, season and episode for an episode), SubDL by TMDB id (it has no hash search). A service that fails is reported in `errors`; the other still answers.
2. `POST /api/v1/media/{id}/online-subtitles` with `{provider, downloadId, language, hearingImpaired}` downloads the file (SubDL sends a `.zip`, Caramel takes the subtitle out of it), writes it to a temporary file next to the video, links it under the first free name (never over an existing file; on a disk without hard links such as exFAT, it creates the file under a free name directly), and updates the video's subtitle tracks right away.
3. Downloads follow only HTTPS addresses of the service itself (`opensubtitles.com`, `opensubtitles.org`, `subdl.com` and their subdomains, default port), redirects included; any other address, such as one on the local network, is refused. Errors never show the address, which holds the key for SubDL.
4. Each service needs an application key. Caramel uses its own, built into release builds like its TMDB key (`CARAMEL_OPENSUBTITLES_DEFAULT_KEY`, `CARAMEL_SUBDL_DEFAULT_KEY` at build time); `CARAMEL_OPENSUBTITLES_API_KEY` / `CARAMEL_SUBDL_API_KEY` in the environment replace them.

Only the file hash, the TMDB id (plus season and episode) and the wanted languages leave the server, and only when an admin searches.

## Where in the code

- `crates/caramel-metadata/src/subtitle_search.rs`: hash, OpenSubtitles and SubDL clients, `.zip` reader.
- `crates/caramel-server/src/routes/online_subtitles.rs`: the two routes, keys, file naming and track update.

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- No screen yet: only the API.
- Release builds carry no service key yet.
- Without a key of the owner's own account, OpenSubtitles allows 5 downloads a day per address (10 with a free account, which Caramel does not take yet).
- SubDL needs the title's TMDB id: without it only OpenSubtitles is asked, by hash.
- Only `.srt` and `.vtt` are saved; `.ass`/`.ssa` wait for the styled subtitles of `CAR-170`. A subtitle split over several CDs and SubDL season packs are left out. From a `.zip`, the first `.srt` (else `.vtt`) is taken.
- A language that the scanner does not know (for example `pt-br`) is not shown as a language: the player shows the file's name.
- Each download rebuilds the video's list of subtitle files, so their track ids change.
- The film's folder must be writable by Caramel.

## Verified

Automated tests only: unit tests in `crates/caramel-metadata/src/subtitle_search.rs` (hash, both clients against fake services, allowed addresses, redirect to the local network refused, `.zip` reading, season packs, refused download ids) and `crates/caramel-server/src/routes/online_subtitles.rs` (an existing file is never replaced); `crates/caramel-server/tests/online_subtitles.rs` (search, download, file saved, track listed, members refused). Not tried against the real services or on a device.

## Links

- Depends on: [Subtitle extraction and cache](../engine/subtitle-engine.md)
- Related: [Subtitles inside the MKV, fast](../subtitles/embedded-text-subtitles.md), [Subtitle files next to the film](../subtitles/external-subtitles.md), [Blu-ray PGS and styled ASS subtitles](../subtitles/pgs-ass-styled.md), [Subtitle timing offset](../subtitles/subtitle-sync-offset.md)
