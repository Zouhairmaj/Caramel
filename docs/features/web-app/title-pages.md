---
name: Film and series pages
category: web-app
audience: user
status: stable
verified: none
since: 0.1.0-beta.1
tickets: [CAR-107]
docs: 
depends_on: [rest-api]
related: [title-menu-actions, trailer-button]
platforms: [web app]
---

# Film and series pages

## In one line

Each title has a page with its backdrop, logo, rating, cast, seasons and episodes, and the real quality, sound and size of its files.

## What it does

File Info shows the container, video and audio details. Series pages show real values from their episodes since 0.3.0.

## How it works

`web/src/routes/MediaDetailPage.tsx`, `CastRail.tsx`, `TechBadge.tsx`, `FormatLogos.tsx`.

## Where in the code

- `web/src/routes/MediaDetailPage.tsx`
- `web/src/components/CastRail.tsx`
- `web/src/components/TechBadge.tsx`
- `web/src/components/FormatLogos.tsx`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

The title ••• menu only has "Mark as Watched" ("Mark Series as Watched" on a series), "Mark as Unwatched" and "File Info" for now, and the episode menu "Play from Beginning", "Mark as Watched" and "File Info": the other entries are planned (see [Title and episode menus](../web-app/title-menu-actions.md)). "Shuffle" on a series starts the middle episode of the season, not a random one.

## Verified

Not checked by a test or on a device. To check: try it on a real device, or add a test.

## Links

- Depends on: [Caramel REST API](../apis/rest-api.md)
- Related: [Title and episode menus: My List, collections, playlists, edit, share, delete](../web-app/title-menu-actions.md), [Trailer button](../web-app/trailer-button.md)
