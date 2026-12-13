---
name: TMDB switch and own TMDB key
category: library
audience: user
status: stable
verified: tests
since: 0.3.0-beta.3
tickets: []
docs: 
depends_on: [metadata-enrichment]
related: [metadata-nfo-tmdb, metadata-language, tmdb-rating]
platforms: [web app]
---

# TMDB switch and own TMDB key

## In one line

An admin can use their own TMDB key, or turn TMDB off so the server never contacts it.

## What it does

Settings › Metadata: "Get posters and details from TMDB" switch and an optional personal key. `CARAMEL_TMDB_DISABLED=1` turns it off from the first launch.

## How it works

`crates/caramel-server/src/metadata.rs`, `routes/settings.rs`, `web/src/routes/SettingsPage.tsx`.

## Where in the code

- `crates/caramel-server/src/metadata.rs`
- `crates/caramel-server/src/routes/settings.rs`
- `web/src/routes/SettingsPage.tsx`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Turned off, new titles only get what local files provide.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/metadata.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Details and artwork fetching](../background-jobs/metadata-enrichment.md)
- Related: [Posters and details from .nfo files and TMDB](../library/metadata-nfo-tmdb.md), [Details in your language](../library/metadata-language.md), [TMDB rating in stars](../library/tmdb-rating.md)
