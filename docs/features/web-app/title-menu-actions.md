---
name: Title menu: My List, collections, playlists, edit, share, delete
category: web-app
audience: user
status: broken
verified: none
since: 0.1.0-beta.3
tickets: [CAR-311]
docs: 
depends_on: [rest-api]
related: [trailer-button, title-pages]
platforms: [web app]
---

# Title menu: My List, collections, playlists, edit, share, delete

## In one line

Broken: the ••• menu of a title page shows these entries, but clicking them only closes the menu.

## What it does

"Add to My List", "Add to Collection", "Add to Playlist", "Edit Info", "Fix Match", "Refresh Metadata", "Share" and "Delete from Server…" are drawn but not wired. "Mark as Watched", "Mark as Unwatched" and "File Info" work.

## How it works

Each handler is `() => setActionsMenuOpen(false)` in `web/src/routes/MediaDetailPage.tsx`.

## Where in the code

- `web/src/routes/MediaDetailPage.tsx`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Nothing happens when they are clicked. Either wire them or hide them until they work.

## Verified

Not checked by a test or on a device. Needs a fix first (see the ticket).

## Links

- Depends on: [Caramel REST API](../apis/rest-api.md)
- Related: [Trailer button](../web-app/trailer-button.md), [Film and series pages](../web-app/title-pages.md)
