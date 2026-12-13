---
name: Full-text search index
category: data
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Full-text search index

## In one line

An FTS5 index over titles, original titles, summaries and taglines, kept in step by triggers.

## What it does

Feeds search in the web app and the Jellyfin apps.

## How it works

`media_items_fts` in `crates/caramel-db/migrations/0001_init.sql`, reworked in `0005_fts5_indexed_updates.sql`.

## Where in the code

- `crates/caramel-db/migrations/0001_init.sql`
- `crates/caramel-db/migrations/0005_fts5_indexed_updates.sql`
- Entry points: `media_items_fts`
- Tests: `crates/caramel-db/tests/database_integration.rs`

## Limits

Cast names are not indexed.

## Verified

Automated tests only: `crates/caramel-db/tests/database_integration.rs`. Not tried on a real device as part of this catalog.
