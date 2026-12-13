---
name: TMDB rating in stars
category: library
audience: user
status: stable
verified: tests
since: 0.3.0-beta.6
tickets: [CAR-195]
docs: 
depends_on: [metadata-enrichment]
related: [metadata-nfo-tmdb, tmdb-switch-and-key, metadata-language]
platforms: [web app]
---

# TMDB rating in stars

## In one line

The home banner and each film page show TMDB's own score in stars with its number of votes.

## What it does

Replaces the made-up Rotten Tomatoes, IMDb and Metacritic badges of earlier versions.

## How it works

`web/src/components/TmdbRating.tsx` (tested), vote counts fetched at start-up for older libraries.

## Where in the code

- `web/src/components/TmdbRating.tsx`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Only TMDB's rating; no other source.

## Verified

Automated tests only: unit tests: `web/src/components/TmdbRating.test.ts`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Details and artwork fetching](../background-jobs/metadata-enrichment.md)
- Related: [Posters and details from .nfo files and TMDB](../library/metadata-nfo-tmdb.md), [TMDB switch and own TMDB key](../library/tmdb-switch-and-key.md), [Details in your language](../library/metadata-language.md)
