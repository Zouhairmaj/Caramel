---
name: Pick another audio track in the web player
category: sound
audience: user
status: beta
verified: tests
since: 0.5.0-beta.1
tickets: [CAR-196, CAR-103, CAR-388]
docs: 
depends_on: [fmp4-hls-writer, per-account-preferences]
related: [languages-per-series]
platforms: [web app]
---

# Pick another audio track in the web player

## In one line

Choosing another language in the player's Audio menu switches the sound from the current position.

## What it does

The audio language remembered per series also applies in the browser. It works for MKV, MP4, TV recordings and, since 0.6.0-beta.2, WebM: a WebM plays directly with its first track, and through HLS with another one.

## How it works

The player reloads the HLS stream with the chosen track at the current time (`web/src/routes/PlayerPage.tsx`); remembered language from `GET /api/v1/media/{id}/track-prefs` (`crates/caramel-server/src/routes/track_prefs.rs`).

## Where in the code

- `web/src/routes/PlayerPage.tsx`
- `crates/caramel-server/src/routes/track_prefs.rs`
- `web/src/lib/viewModel.ts` (`getPlaybackSource`, `servedAudioTrackId`), `crates/caramel-server/src/dto.rs` (`hlsUrl`)

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

HLS does not carry VP8 or ProRes: picking another audio track of such a file also converts its video to H.264, with the size and speed limits of the [fallback conversion](../playback/fallback-video-conversion.md). On an ARM NAS, a VP8 video above 1080p keeps its first track.

## Verified

Automated tests only: `web/src/lib/viewModel.test.ts` (the address asked for each track of an MKV, MP4, TS and WebM), unit tests in `crates/caramel-server/src/dto.rs`. The second track of a VP8 WebM was also played in Chromium 159 against a local server, and its sound told from the first one (2026-12-24). Not tried on a real device as part of this catalog.

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md), [Per-account preferences](../data/per-account-preferences.md)
- Related: [Languages remembered per series](../subtitles/languages-per-series.md)
