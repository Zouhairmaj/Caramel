---
name: Subtitle timing offset
category: subtitles
audience: user
status: stable
verified: tests
since: 0.1.0-beta.10
tickets: []
docs: 
depends_on: []
related: [embedded-text-subtitles, external-subtitles, pgs-ass-styled, subtitle-download]
platforms: [web app]
---

# Subtitle timing offset

## In one line

Subtitles can be moved earlier or later by half a second at a time from the player.

## What it does

In the Audio & Subtitles panel, -0.5 s and +0.5 s buttons shift text and styled subtitles.

## How it works

`subOffset` state applied to text cues and passed as `offsetSeconds` to graphic subtitles (`web/src/routes/PlayerPage.tsx`, `web/src/lib/subtitleRender.ts`).

## Where in the code

- `web/src/routes/PlayerPage.tsx`
- `web/src/lib/subtitleRender.ts`
- Entry points: `subOffset`, `offsetSeconds`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Not remembered: the offset resets when the player closes.

## Verified

Automated tests only: unit tests: `web/src/lib/subtitleRender.test.ts`. Not tried on a real device as part of this catalog.

## Links

- Related: [Subtitles inside the MKV, fast](../subtitles/embedded-text-subtitles.md), [Subtitle files next to the film](../subtitles/external-subtitles.md), [Blu-ray PGS and styled ASS subtitles](../subtitles/pgs-ass-styled.md), [Subtitle download](../subtitles/subtitle-download.md)
