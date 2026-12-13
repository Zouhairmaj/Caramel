---
name: Collections (sagas)
category: library
audience: user
status: stable
verified: tests
since: 0.1.0-beta.5
tickets: []
docs: 
depends_on: [metadata-enrichment]
related: []
platforms: [web app, Jellyfin apps]
---

# Collections (sagas)

## In one line

Films of the same saga are grouped in collections, on the home page and in their own page.

## What it does

Collections come from TMDB; one with a single film is hidden until a second film joins it.

## How it works

TMDB `belongs_to_collection` (`crates/caramel-metadata/src/tmdb.rs`), `list_collections` in `crates/caramel-db/src/repo.rs`, `web/src/routes/CollectionsPage.tsx`.

## Where in the code

- `crates/caramel-metadata/src/tmdb.rs`
- `crates/caramel-db/src/repo.rs`
- `web/src/routes/CollectionsPage.tsx`
- Entry points: `belongs_to_collection`, `list_collections`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Adding a film to a collection by hand is not possible yet (the menu entry does nothing, see Planned).

## Verified

Automated tests only: unit tests: `crates/caramel-metadata/src/tmdb.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Details and artwork fetching](../background-jobs/metadata-enrichment.md)
