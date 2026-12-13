---
name: Fast pages with thousands of titles
category: web-app
audience: user
status: stable
verified: tests
since: 0.3.0-beta.5
tickets: []
docs: 
depends_on: [catalog-in-memory]
related: [sort-and-filter]
platforms: [web app]
---

# Fast pages with thousands of titles

## In one line

Home, Movies, Series and category pages stay fast with thousands of titles, in one scroll, with no "next page".

## What it does

Measured in Chromium with 1,500 films: Home in 0.9 s instead of 2.3 s.

## How it works

New Movies, New Series and Collections rows on the home page limited to 24 cards ("See All" opens the whole list); Films, Series and category grids split into blocks of 210 cards that the browser only lays out and paints near the screen (`content-visibility: auto`, reserved height computed from the grid width: `web/src/components/PosterGrid.tsx`, `.poster-block` in `app.css`), every loaded title stays in the page (a list loads 2,000 at most, a limit that already existed). Measured in Chromium only (CPU slowed down 4×, 1,500 films + 200 series, not on a NAS): home page shown in 0.9 s instead of 2.3 s (13,200 → 2,550 elements in the page), Films grid shown in 1.0 s instead of 2.2 s, sort change 0.56 s instead of 0.9 s, 30 late frames instead of 240 out of 1,222 during fast scrolling; same page height, same position when going back, browser search and Tab key checked

## Where in the code

- `web/src/components/PosterGrid.tsx`

## Compared to Plex / Jellyfin

The whole list scrolls in one piece, with no pages to load and no "next" button

## Limits

A list loads 2,000 titles at most.

## Verified

Automated tests only: unit tests: `web/src/components/PosterGrid.test.ts`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Catalogue served from memory](../engine/catalog-in-memory.md)
- Related: [Sort and filter Movies and Series](../library/sort-and-filter.md)
