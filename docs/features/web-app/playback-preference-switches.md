---
name: Playback preference switches
category: web-app
audience: user
status: broken
verified: none
since: 0.1.0-beta.3
tickets: [CAR-313]
docs: 
depends_on: []
related: [skip-intro]
platforms: [web app]
---

# Playback preference switches

## In one line

Broken: "Prefer Direct Play", "Prefer original audio" and "Enable subtitles automatically" in Settings can be switched but change nothing.

## What it does

The three switches change on screen, but their value is neither saved nor read by the player.

## How it works

Local `useState` only (`preferDirectPlay`, `preferOriginalAudio`, `autoSubtitles`) in `web/src/routes/SettingsPage.tsx`.

## Where in the code

- `web/src/routes/SettingsPage.tsx`
- Entry points: `preferDirectPlay`, `preferOriginalAudio`, `autoSubtitles`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Turning them on or off changes nothing. "Auto skip intros" and "Look up skip times online" in the same tab do work.

## Verified

Not checked by a test or on a device. Needs a fix first (see the ticket).

## Links

- Related: [Skip Intro, Recap, Credits and Preview](../web-app/skip-intro.md)
