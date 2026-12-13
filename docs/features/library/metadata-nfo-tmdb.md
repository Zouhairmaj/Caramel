---
name: Posters and details from .nfo files and TMDB
category: library
audience: user
status: stable
verified: tests
since: 0.1.0-beta.2
tickets: [CAR-148]
docs: https://caramel.video/docs/libraries
depends_on: [metadata-enrichment]
related: [tmdb-switch-and-key, metadata-language, tmdb-rating]
platforms: [web app, Jellyfin apps]
---

# Posters and details from .nfo files and TMDB

## In one line

Titles, summaries, posters, title logos, cast photos and episode images come from local .nfo files first, then TMDB, with nothing to set up.

## What it does

Caramel ships with its own TMDB key (since 0.3.0); images are cached on the server and resized there.

## How it works

`crates/caramel-metadata` (`nfo.rs`, `local.rs`, `tmdb.rs`), orchestration in `crates/caramel-server/src/metadata.rs`.

## Where in the code

- `crates/caramel-metadata`
- `crates/caramel-metadata/src/nfo.rs`
- `crates/caramel-metadata/src/local.rs`
- `crates/caramel-metadata/src/tmdb.rs`
- `crates/caramel-server/src/metadata.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Without Internet or with TMDB turned off, only local .nfo files and images are used.

## Verified

Automated tests only: unit tests: `crates/caramel-metadata/src/nfo.rs`, `crates/caramel-metadata/src/tmdb.rs`, `crates/caramel-server/src/metadata.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Details and artwork fetching](../background-jobs/metadata-enrichment.md)
- Related: [TMDB switch and own TMDB key](../library/tmdb-switch-and-key.md), [Details in your language](../library/metadata-language.md), [TMDB rating in stars](../library/tmdb-rating.md)
