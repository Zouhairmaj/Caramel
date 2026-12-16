---
name: Sort and filter Movies and Series
category: library
audience: user
status: stable
verified: tests
since: 0.1.0-beta.3
tickets: []
docs: 
depends_on: [rest-api]
related: [search, fast-grids]
platforms: [web app]
---

# Sort and filter Movies and Series

## In one line

Sort by recently added, title, release date or rating, and filter by unwatched, in progress, 4K Dolby Vision or your top genres.

## What it does

The Movies and Series pages have a sort menu (Recently Added, Title A–Z, Release Date, Top Rated) and a row of filter chips: All, Unwatched, In Progress, 4K Dolby Vision, and the four genres with the most titles in that library. A count shows how many titles are unwatched.

## How it works

`web/src/routes/CatalogPage.tsx` sorts and filters the list it already has in memory, so changing them makes no new request; `compareByReleaseDateDesc` and `isItemWatched` come from `web/src/lib/viewModel.ts`.

## Where in the code

- `web/src/routes/CatalogPage.tsx`
- `web/src/lib/viewModel.ts`
- Entry points: `compareByReleaseDateDesc`, `isItemWatched`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Sort and filter are not remembered: they reset when you leave the page. Filters cannot be combined. Release Date uses the real release day since 0.1.0-beta.9.

## Verified

Automated tests only: unit tests: `web/src/lib/viewModel.test.ts`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Caramel REST API](../apis/rest-api.md)
- Related: [Search the whole library](../library/search.md), [Fast pages with thousands of titles](../web-app/fast-grids.md)
