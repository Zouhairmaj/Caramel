---
name: Pick another audio track in the web player
category: sound
audience: user
status: beta
verified: none
since: 0.5.0-beta.1
tickets: [CAR-196]
docs: 
depends_on: [fmp4-hls-writer, per-account-preferences]
related: [languages-per-series]
platforms: [web app]
---

# Pick another audio track in the web player

## In one line

Choosing another language in the player's Audio menu switches the sound from the current position.

## What it does

The audio language remembered per series also applies in the browser.

## How it works

The player reloads the HLS stream with the chosen track at the current time (`web/src/routes/PlayerPage.tsx`); remembered language from `GET /api/v1/media/{id}/track-prefs` (`crates/caramel-server/src/routes/track_prefs.rs`).

## Where in the code

- `web/src/routes/PlayerPage.tsx`
- `crates/caramel-server/src/routes/track_prefs.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

None known.

## Verified

Not checked by a test or on a device. To check: try it on a real device, or add a test.

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md), [Per-account preferences](../data/per-account-preferences.md)
- Related: [Languages remembered per series](../subtitles/languages-per-series.md)
