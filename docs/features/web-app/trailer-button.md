---
name: Trailer button
category: web-app
audience: user
status: broken
verified: none
since: 0.1.0-beta.3
tickets: [CAR-312]
docs: 
depends_on: []
related: [title-menu-actions, title-pages]
platforms: [web app]
---

# Trailer button

## In one line

Broken: a trailer button is shown on title pages but plays nothing.

## What it does

The button has no click handler.

## How it works

`aria-label="Play trailer"` button without `onClick` in `web/src/routes/MediaDetailPage.tsx`.

## Where in the code

- `web/src/routes/MediaDetailPage.tsx`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Does nothing.

## Verified

Not checked by a test or on a device. Needs a fix first (see the ticket).

## Links

- Related: [Title and episode menus: My List, collections, playlists, edit, share, delete](../web-app/title-menu-actions.md), [Film and series pages](../web-app/title-pages.md)
