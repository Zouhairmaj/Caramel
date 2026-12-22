---
name: Languages remembered per series
category: subtitles
audience: user
status: stable
verified: tests
since: 0.3.0-beta.6
tickets: [CAR-111, CAR-335]
docs: 
depends_on: [per-account-preferences]
related: [web-audio-track-switch]
platforms: [web app, Jellyfin apps]
---

# Languages remembered per series

## In one line

The audio and subtitle languages picked in one episode are used for the next ones, per account.

## What it does

Works in the web player and in Jellyfin apps, with no per-device setting.

## How it works

`series_track_prefs` table (migration `0015`), languages stored rather than track numbers (`fre`/`fra`/`fr` recognized as the same language), choice read in `/Sessions/Playing` and `/Sessions/Playing/Stopped` from Jellyfin apps and applied by `PlaybackInfo` (`DefaultAudioStreamIndex`, `DefaultSubtitleStreamIndex`); web player through `GET/PUT /api/v1/media/{id}/track-prefs` (`crates/caramel-server/src/track_prefs.rs`, `routes/track_prefs.rs`, `PlayerPage.tsx`); the web player waits for that answer (2 s at most) before it starts an episode, so the stream starts once, in the remembered language (`web/src/lib/answerWithin.ts`); subtitles off: only a forced track in the spoken language stays; external `.srt` files also count for Jellyfin apps since `CAR-210`; limit: a file the server remuxes to HLS for a Jellyfin app (Dolby Vision, DTS) keeps its default audio track; tests `tests/series_track_prefs.rs`

## Where in the code

- `crates/caramel-server/src/track_prefs.rs`
- `crates/caramel-server/src/routes/track_prefs.rs`
- `web/src/routes/PlayerPage.tsx`
- Entry points: `series_track_prefs`, `PlaybackInfo`, `DefaultAudioStreamIndex`, `DefaultSubtitleStreamIndex`
- Tests: `crates/caramel-server/tests/series_track_prefs.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

A file the server remuxes to HLS for a Jellyfin app (Dolby Vision, DTS) keeps its default audio track.

In Jellyfin apps, a remembered subtitle language is not applied when an episode has it only as a second language inside one stream of a TV recording ([Subtitles inside TV recordings](../subtitles/tv-recording-subtitles.md)): the apps are not told about it.

## Verified

Automated tests only: `crates/caramel-server/tests/series_track_prefs.rs`; unit tests: `crates/caramel-server/src/track_prefs.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Per-account preferences](../data/per-account-preferences.md)
- Related: [Pick another audio track in the web player](../sound/web-audio-track-switch.md)
