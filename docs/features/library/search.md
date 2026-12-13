---
name: Search the whole library
category: library
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
docs: 
depends_on: [search-index]
related: [sort-and-filter]
platforms: [web app, Jellyfin apps]
---

# Search the whole library

## In one line

Find a film or series by title from anywhere in the app.

## What it does

Full-text search over titles, original titles, summaries and taglines of the whole library (not only the first 100 titles since 0.2.0); Jellyfin apps page correctly past 200 results.

## How it works

SQLite FTS5 (`0005_fts5_indexed_updates.sql`, `crates/caramel-db`), `web/src/components/SearchModal.tsx`.

## Where in the code

- `crates/caramel-db/migrations/0005_fts5_indexed_updates.sql`
- `crates/caramel-db`
- `web/src/components/SearchModal.tsx`
- Tests: `crates/caramel-db/tests/database_integration.rs`, `crates/caramel-server/tests/jellyfin_compat.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Searches titles, original titles, summaries and taglines, not cast names.

## Verified

Automated tests only: `crates/caramel-db/tests/database_integration.rs`, `crates/caramel-server/tests/jellyfin_compat.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Full-text search index](../data/search-index.md)
- Related: [Sort and filter Movies and Series](../library/sort-and-filter.md)
