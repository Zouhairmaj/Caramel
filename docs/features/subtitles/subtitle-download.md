---
name: Subtitle download
category: subtitles
audience: user
status: beta
verified: tests
since: 0.6.0-beta.1
tickets: [CAR-16, CAR-169]
docs: https://caramel.video/docs/libraries#subtitle-files
depends_on: [subtitle-engine]
related: [automatic-subtitles, embedded-text-subtitles, external-subtitles, pgs-ass-styled, subtitle-sync-offset]
platforms: [web app, server]
---

# Subtitle download

## In one line

An admin searches OpenSubtitles.com and SubDL for a film or an episode and saves the subtitle they pick next to the video, from the web player's Audio & Subtitles panel.

## What it does

Finds subtitles for a title that has none in the right language, without a separate tool such as Bazarr. The search lists the files both services offer, those timed for this exact file (same OpenSubtitles hash) first, then the most downloaded. The chosen file is saved next to the video as `<film>.<language>.<service>.srt` (or `.vtt`, `.ass`, `.ssa`), so every player lists it at once, the web player and the Jellyfin apps alike, and it stays there like the owner's own files. A file already there is never replaced: a second download of the same language gets `-2`, `-3`… in its name.

In the web player, admins open **Audio & Subtitles › Find subtitles online…**: a window with language chips (the browser's language first, "Add a language" for more), the list of files (language, release name, "Fits your file" for a hash match, SDH, service, download count) and an **Add** button on each. Once added, the subtitle is turned on at once. The window also shows when nothing was found, when a service did not answer, when OpenSubtitles' daily limit is reached (with "Show SubDL only" when SubDL has files) and when the build has no service key. Release builds do not carry Caramel's keys for the two services yet, so they search nothing until they do.

The owner can add their own OpenSubtitles.com account, so that downloads count against it and not against the address of the network (a free account may download more a day): **Settings › Subtitles & Audio › Online subtitles**, with the username, the daily limit OpenSubtitles gives, and what to do when it refuses the password. The card shows only on a server with a key for at least one of the services.

## How it works

1. `GET /api/v1/media/{id}/online-subtitles?languages=fr,en` (admins only) computes the OpenSubtitles hash of the file (its size plus the first and last 64 KiB) and asks both services at the same time: OpenSubtitles by hash and TMDB id (series TMDB id, season and episode for an episode), SubDL by TMDB id (it has no hash search). A service that fails is reported in `errors` (`{provider, message}`); the other still answers.
2. `POST /api/v1/media/{id}/online-subtitles` with `{provider, downloadId, language, hearingImpaired}` downloads the file (SubDL sends a `.zip`, Caramel takes the subtitle out of it), writes it to a temporary file next to the video, links it under the first free name (never over an existing file; on a disk without hard links such as exFAT, it creates the file under a free name directly), and updates the video's subtitle tracks right away.
3. Download errors come back as `429 download_limit` when a service says its daily limit is reached, `424 provider_failed` when a service fails or is not set up, `400` for a bad request. (Not 503: the web app reads 503 as "Caramel is down".)
4. Downloads follow only HTTPS addresses of the service itself (`opensubtitles.com`, `opensubtitles.org`, `subdl.com` and their subdomains, default port), redirects included; any other address, such as one on the local network, is refused. Errors never show the address, which holds the key for SubDL.
5. Each service needs an application key. Caramel uses its own, built into release builds like its TMDB key (`CARAMEL_OPENSUBTITLES_DEFAULT_KEY`, `CARAMEL_SUBDL_DEFAULT_KEY` at build time); `CARAMEL_OPENSUBTITLES_API_KEY` / `CARAMEL_SUBDL_API_KEY` in the environment replace them.

6. `GET`, `PUT` (`{username, password}`) and `DELETE /api/v1/settings/opensubtitles-account` (admins only) read, set and forget the owner's account. `PUT` signs in first: a refused account answers `400 account_refused` and nothing is saved. The username and password are kept in `<data_dir>/.opensubtitles_account`, readable by Caramel's system account only (0600), because the service's token expires and cannot be renewed without them; the API never gives the password back. The token stays in memory, is reused for 12 hours, and is renewed once when the service refuses it (a refused file link, after the download was counted, does not spend a second one). When OpenSubtitles refuses the saved account (its password changed), Caramel does not ask again until the account is set again or Caramel restarts, reports `refused: true`, and downloads without it.

Only the file hash, the TMDB id (plus season and episode), the wanted languages and the owner's OpenSubtitles account when there is one leave the server, and only when an admin searches, downloads or sets the account (or turned on [automatic subtitles](automatic-subtitles.md), which use the same searches and downloads). The account goes to OpenSubtitles' own HTTPS addresses alone.

## Where in the code

- `crates/caramel-metadata/src/subtitle_search.rs`: hash, OpenSubtitles and SubDL clients, `.zip` reader.
- `crates/caramel-server/src/routes/online_subtitles.rs`: the two routes, keys, file naming and track update.
- `crates/caramel-server/src/routes/opensubtitles_account.rs`: the owner's account, its file and its sign-in.
- `web/src/components/OnlineSubtitlesCard.tsx`: the account in Settings.
- `web/src/components/OnlineSubtitlesDialog.tsx`: the window; `web/src/lib/onlineSubtitles.ts`: languages and error helpers; entry in `web/src/routes/PlayerPage.tsx`.

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- Web player only: the Jellyfin apps have no such screen (their own subtitle search is not answered).
- The OpenSubtitles account's password is stored as is, not encrypted: whoever can read Caramel's data folder as its system account can read it.
- A build made without Caramel's keys (a fork, or one made at home) asks no service, unless the server has its own (`CARAMEL_OPENSUBTITLES_API_KEY`, `CARAMEL_SUBDL_API_KEY`).
- SubDL allows 2,000 requests a day for Caramel's key, shared by every Caramel server, and 300 downloads a day per address.
- OpenSubtitles allows 5 downloads a day per address, 10 with a free account.
- SubDL needs the title's TMDB id: without it only OpenSubtitles is asked, by hash.
- Only `.srt`, `.vtt`, `.ass` and `.ssa` are saved. A subtitle split over several CDs and SubDL season packs are left out. From a `.zip`, the first `.srt` (else `.vtt`, `.ass`, `.ssa`) is taken.
- A language that the scanner does not know (for example `pt-br`) is not shown as a language: the player shows the file's name.
- Each download rebuilds the video's list of subtitle files, so their track ids change.
- The film's folder must be writable by Caramel. This is checked before the service is asked, so a read-only share spends no download.

## Verified

Automated tests only: unit tests in `crates/caramel-metadata/src/subtitle_search.rs` (hash, both clients against fake services, allowed addresses, redirect to the local network refused, `.zip` reading, season packs, refused download ids) and `crates/caramel-server/src/routes/online_subtitles.rs` (an existing file is never replaced); `crates/caramel-server/tests/online_subtitles.rs` (search, download, file saved, track listed, members refused, daily limit gives 429, a folder Caramel cannot write in spends no download, failed service gives 424, account saved with mode 0600, reused, renewed once even for two downloads at a time, refused and removed, `.ass` file saved and listed); `web/src/lib/onlineSubtitles.test.ts`. The window was checked with worst-case data (50 results, long release names, 5-letter language codes, every state) at 1280, 390 and 320 px wide, and on a 1280×800 screen zoomed to 200 %. Not tried against the real services or on a device.

## Links

- Depends on: [Subtitle extraction and cache](../engine/subtitle-engine.md)
- Related: [Automatic subtitles](../subtitles/automatic-subtitles.md), [Subtitles inside the MKV, fast](../subtitles/embedded-text-subtitles.md), [Subtitle files next to the film](../subtitles/external-subtitles.md), [Blu-ray PGS and styled ASS subtitles](../subtitles/pgs-ass-styled.md), [Subtitle timing offset](../subtitles/subtitle-sync-offset.md)
