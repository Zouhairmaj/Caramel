---
name: Zero telemetry
category: accounts-security
audience: user
status: stable
verified: none
since: 0.1.0-beta.1
tickets: [CAR-282, CAR-288, CAR-371]
docs: 
depends_on: []
related: []
platforms: [all]
---

# Zero telemetry

## In one line

The server sends no telemetry about you or your library.

## What it does

The only outgoing calls are TMDB (can be turned off), TheIntroDB (off by default), OpenSubtitles.com and SubDL (only when an admin searches for or downloads a subtitle, or sets an OpenSubtitles account, or for new titles when an admin turned on automatic subtitles, off by default; and only in a build that has their keys) and, in the Mac and Windows apps, the release check.

Settings › About shows "Telemetry: None" and, for an admin, the services this server contacts with its current settings (for example "Contacts only TMDB (posters, details), caramel.video (update check), GitHub (app updates)."). It used to say "0 outbound requests", which was false (CAR-371).

The `zero_telemetry` field of `/api/v1/health` and `/api/v1/status` is always `true` and means exactly this: no telemetry from the server. It does not mean "no outgoing request". Its name is kept so that scripts and apps that read it keep working (CAR-288).

## How it works

No crash report and no telemetry about you or your library (TMDB does receive what Caramel looks up: the TMDB ID when it is known, otherwise a search with the film or series title, plus its year when known), no mandatory cloud account, no ads or third-party content pushed. The only outgoing calls: TMDB for posters and details (built-in Caramel key, on by default, including the poster wall of the first launch), which can be turned off entirely with the "Get posters and details from TMDB" switch in Settings or with `CARAMEL_TMDB_DISABLED=1` from the first launch (`crates/caramel-server/src/metadata.rs`: only local `.nfo` files and images are then used), TheIntroDB, off by default, OpenSubtitles.com and SubDL, only when an admin asks or turned on automatic subtitles (next paragraph), and in the Mac/Windows app only, reading the public list of GitHub releases to offer updates (at start-up then every 4 hours, through `caramel.video/api/updates/v1/<os>/<arch>/<version>` (plus `?daily=1` on the first check of each day, the same for every app), which returns GitHub's list unchanged. **That request is counted anonymously**: the site keeps the system, processor, version, channel and the daily flag, with no identifier, no IP address and no crash report, so the project knows about how many apps run each day; GitHub directly if the site is down; skipped when offline or with `CARAMEL_UPDATE_CHECK_DISABLED=1`, `crates/caramel-server/src/updates.rs`, `site/src/updates.ts`)

Subtitles found online (`crates/caramel-server/src/routes/online_subtitles.rs`): a search sends OpenSubtitles the file's hash, its TMDB ID (plus season and episode numbers) and the wanted languages, and SubDL the same without the hash; a download sends the ID of the chosen file. Automatic subtitles (`crates/caramel-server/src/auto_subtitles.rs`, off by default) send the same for each new title that lacks a chosen language. The owner's OpenSubtitles.com username and password, when an admin adds that optional account, go to OpenSubtitles alone: once when the account is set, then when a download needs a new sign-in (after a restart, after 12 hours, or when the service no longer accepts the token). Without a service key in the build, nothing is sent.

## Where in the code

- `crates/caramel-server/src/metadata.rs`
- `crates/caramel-server/src/updates.rs`
- `crates/caramel-server/src/routes/online_subtitles.rs`, `crates/caramel-server/src/routes/opensubtitles_account.rs`
- `web/src/lib/outbound.ts` (the line in Settings › About)
- Environment: `CARAMEL_TMDB_DISABLED`, `CARAMEL_UPDATE_CHECK_DISABLED`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

The release check is counted anonymously by caramel.video (system, processor, version, channel, daily flag; no identifier, no IP kept).

## Verified

No test checks that the server sends nothing else. To check: watch the server's outgoing connections on a device.
