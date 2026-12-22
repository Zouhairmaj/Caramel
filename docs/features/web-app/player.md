---
name: Web player
category: web-app
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: [CAR-386]
docs: 
depends_on: [fmp4-hls-writer, range-streaming]
related: []
platforms: [web app]
---

# Web player

## In one line

A cinema-style player with resume, 10-second jumps, volume, the Audio & Subtitles panel and a Playback Stats overlay.

## What it does

Resumes where you stopped; Playback Stats shows whether the film is played directly, remuxed or converted, the video and audio formats, the seconds buffered ahead, the frames the browser dropped and the server's memory. A figure nobody measures is not shown, and a missing one shows a dash. In the Audio & Subtitles panel, subtitle tracks that would have the same name get a number ("English (2)").

## How it works

`web/src/routes/PlayerPage.tsx`; the names of the subtitle tracks come from `subtitleTrackLabels` (`web/src/lib/viewModel.ts`).

## Where in the code

- `web/src/routes/PlayerPage.tsx`
- `web/src/lib/viewModel.ts`: `subtitleTrackLabels`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Plays HLS in browsers through `hls.js`, loaded only when needed. Playback Stats shows no CPU, frame rate or video profile: nothing measures them yet. Dropped frames come from the browser (`getVideoPlaybackQuality`) and show a dash where it does not say.

## Verified

Automated tests only: see *How it works*. Not tried on a real device as part of this catalog. Tried on a real device before: Web player against ZouNAS on 2026-12-09 (episodes of a series played with their own tracks); the code changed since, so that check no longer counts.

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md), [Range streaming with read-ahead](../engine/range-streaming.md)
