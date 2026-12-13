---
name: Title and episode menus: My List, collections, playlists, edit, share, delete
category: web-app
audience: user
status: planned
verified: none
since: 
tickets: [CAR-311, CAR-115, CAR-113, CAR-324, CAR-325, CAR-326, CAR-327, CAR-328, CAR-329]
docs: 
depends_on: [rest-api]
related: [trailer-button, title-pages]
platforms: [web app]
---

# Title and episode menus: My List, collections, playlists, edit, share, delete

## In one line

Planned. Add a title to My List, a collection or a playlist, edit or fix its details, refresh them, share it or delete it, from the ••• menus of a title page and of an episode.

## What it does

Nothing yet. These entries used to be drawn in the ••• menus without doing anything when clicked, so they were removed until each one works (`CAR-311`). One ticket per entry:

| Entry | Menu | Ticket |
| --- | --- | --- |
| Add to My List | title | `CAR-115` |
| Add to Collection | title | `CAR-327` |
| Add to Playlist | title, episode | `CAR-328` |
| Edit Info | title | `CAR-113` |
| Fix Match | title | `CAR-324` |
| Refresh Metadata | title, episode | `CAR-325` |
| Share | title | `CAR-329` |
| Delete from Server… / Delete Episode… | title, episode | `CAR-326` |

Today the title menu shows "Mark as Watched", "Mark as Unwatched" and "File Info"; the episode menu shows "Play from Beginning", "Mark as Watched" and "File Info". Those work and are part of [Film and series pages](../web-app/title-pages.md).

## How it works

Not built yet. Each ticket adds its entry back to the menus in `web/src/routes/MediaDetailPage.tsx` together with the server side it needs.

## Where in the code

- Not in the code yet (the menus live in `web/src/routes/MediaDetailPage.tsx`).

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Not in the code yet. The "+" button of the home banner also looks like a My List toggle but saves nothing; it is tracked with My List in `CAR-115`.

## Verified

Not checked by a test or on a device. Not built yet.

## Links

- Depends on: [Caramel REST API](../apis/rest-api.md)
- Related: [Trailer button](../web-app/trailer-button.md), [Film and series pages](../web-app/title-pages.md)
