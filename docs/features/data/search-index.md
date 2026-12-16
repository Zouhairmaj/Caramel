---
name: Full-text search index
category: data
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: [CAR-348, CAR-349]
docs: 
depends_on: []
related: []
platforms: [server]
---

# Full-text search index

## In one line

An FTS5 index over titles, original titles, summaries, taglines, cast and crew names, genres and other titles, kept in step by triggers and by the code that replaces credits and genres.

## What it does

Feeds search in the web app and the Jellyfin apps. Since 0.5.0-beta.8 (CAR-348), `media_items_fts_vocab` (an `fts5vocab` view, migration 0022) lists the words of the index by column without storing anything; search reads it to correct typos from title words. Migration 0023 (CAR-349) rebuilt the index with three more columns: `people` (names from `media_credits`), `genres` (`media_genres`) and `alt_titles` (`media_items.alt_titles`, other titles from TMDB); `replace_media_credits` and `replace_media_genres` rebuild the title's row in their transaction.

## How it works

`media_items_fts` in `crates/caramel-db/migrations/0001_init.sql`, reworked in `0005_fts5_indexed_updates.sql`.

## Where in the code

- `crates/caramel-db/migrations/0001_init.sql`
- `crates/caramel-db/migrations/0005_fts5_indexed_updates.sql`
- `crates/caramel-db/migrations/0022_search_vocabulary.sql`
- `crates/caramel-db/migrations/0023_search_names_and_other_titles.sql`
- `crates/caramel-db/src/search.rs`
- Entry points: `media_items_fts`, `media_items_fts_vocab`
- Tests: `crates/caramel-db/tests/database_integration.rs`, `crates/caramel-db/tests/search_quality.rs`

## Limits

Character names are not indexed. The first start after the update to 0.5.0-beta.8 rebuilds the whole index once.

## Verified

Automated tests only: `crates/caramel-db/tests/database_integration.rs`. Not tried on a real device as part of this catalog.
