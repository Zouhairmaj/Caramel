---
name: Categories by genre and theme
category: library
audience: user
status: stable
verified: tests
since: 0.2.0-beta.6
tickets: [CAR-98]
docs: 
depends_on: [metadata-enrichment]
related: []
platforms: [web app]
---

# Categories by genre and theme

## In one line

Browse by genre and by theme (Samurai, Superheroes, True Story, Space…) from Home, Movies and TV Shows, each card with its own poster.

## What it does

A "Genres from your library" row on Home and a page per category.

## How it works

`crates/caramel-metadata/src/genres.rs`, `web/src/routes/CategoriesPage.tsx`, `CategoryPage.tsx`.

## Where in the code

- `crates/caramel-metadata/src/genres.rs`
- `web/src/routes/CategoriesPage.tsx`
- `web/src/routes/CategoryPage.tsx`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Themes depend on TMDB data.

## Verified

Automated tests only: unit tests: `crates/caramel-metadata/src/genres.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Details and artwork fetching](../background-jobs/metadata-enrichment.md)
