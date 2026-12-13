---
name: Title and episode menus: My List, collections, playlists, edit, share, delete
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

# Title and episode menus: My List, collections, playlists, edit, share, delete

## In one line

Broken: the ••• menus of a title page and of an episode show these entries, but clicking them only closes the menu.

## What it does

Title menu: "Add to My List", "Add to Collection", "Add to Playlist", "Edit Info", "Fix Match", "Refresh Metadata", "Share" and "Delete from Server…" are drawn but not wired. Episode menu: "Add to Playlist", "Refresh Metadata" and "Delete Episode…" are drawn but not wired. "Play from Beginning", "Mark as Watched", "Mark as Unwatched" and "File Info" work.

## How it works

In `web/src/routes/MediaDetailPage.tsx`, these handlers only close their menu: `() => setActionsMenuOpen(false)` for the title menu, `() => setEpisodeMenu(null)` for the episode menu.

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
