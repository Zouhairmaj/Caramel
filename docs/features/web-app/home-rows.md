---
name: Home rows
category: web-app
audience: user
status: stable
verified: tests
since: 0.1.0-beta.12
tickets: []
docs: 
depends_on: [rest-api, catalog-in-memory]
related: []
platforms: [web app]
---

# Home rows

## In one line

Home shows Continue Watching, Discover (best rated unwatched), New Movies, New Series, Collections and Genres.

## What it does

"Recently added" rows follow when the file arrived on the disk. Each row shows up to 24 cards with "See All".

## How it works

`web/src/routes/HomePage.tsx`, `MediaRail.tsx`.

## Where in the code

- `web/src/routes/HomePage.tsx`
- `web/src/components/MediaRail.tsx`
- Tests: `web/src/lib/discover.test.ts`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Discover since 0.1.0-beta.13.

## Verified

Automated tests only: `web/src/lib/discover.test.ts`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Caramel REST API](../apis/rest-api.md), [Catalogue served from memory](../engine/catalog-in-memory.md)
