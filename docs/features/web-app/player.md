---
name: Web player
category: web-app
audience: user
status: stable
verified: device
since: 0.1.0-beta.1
tickets: []
docs: 
depends_on: [fmp4-hls-writer, range-streaming]
related: []
platforms: [web app]
---

# Web player

## In one line

A cinema-style player with resume, 10-second jumps, volume, the Audio & Subtitles panel and a Playback Stats overlay.

## What it does

Resumes where you stopped; Playback Stats shows whether the film is played directly, remuxed or converted.

## How it works

`web/src/routes/PlayerPage.tsx`.

## Where in the code

- `web/src/routes/PlayerPage.tsx`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Plays HLS in browsers through `hls.js`, loaded only when needed.

## Verified

Web player against ZouNAS on 2026-12-09 (episodes of a series played with their own tracks).

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md), [Range streaming with read-ahead](../engine/range-streaming.md)
