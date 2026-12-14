---
name: Full-text search index
category: data
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: [CAR-348]
docs: 
depends_on: []
related: []
platforms: [server]
---

# Full-text search index

## In one line

An FTS5 index over titles, original titles, summaries and taglines, kept in step by triggers.

## What it does

Feeds search in the web app and the Jellyfin apps. Since 0.5.0-beta.8 (CAR-348), `media_items_fts_vocab` (an `fts5vocab` view, migration 0022) lists the words of the index by column without storing anything; search reads it to correct typos from title words.

## How it works

`media_items_fts` in `crates/caramel-db/migrations/0001_init.sql`, reworked in `0005_fts5_indexed_updates.sql`.

## Where in the code

- `crates/caramel-db/migrations/0001_init.sql`
- `crates/caramel-db/migrations/0005_fts5_indexed_updates.sql`
- `crates/caramel-db/migrations/0022_search_vocabulary.sql`
- `crates/caramel-db/src/search.rs`
- Entry points: `media_items_fts`, `media_items_fts_vocab`
- Tests: `crates/caramel-db/tests/database_integration.rs`, `crates/caramel-db/tests/search_quality.rs`

## Limits

Cast names are not indexed.

## Verified

Automated tests only: `crates/caramel-db/tests/database_integration.rs`. Not tried on a real device as part of this catalog.
