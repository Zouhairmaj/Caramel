---
name: Phone layout
category: web-app
audience: user
status: stable
verified: none
since: 0.4.0-beta.7
tickets: []
docs: 
depends_on: []
related: []
platforms: [web app]
---

# Phone layout

## In one line

On a phone, a bottom tab bar (Home, Movies, Series, Collections, Search), 3-column grids and Play first on title pages.

## What it does

The tab bar hides while you scroll.

## How it works

`web/src/components/MobileTabBar.tsx` and responsive classes across `web/src/routes/`.

## Where in the code

- `web/src/components/MobileTabBar.tsx`
- `web/src/routes`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

A web layout, not an installed app.

## Verified

Not checked by a test or on a device. To check: try it on a real device, or add a test.
