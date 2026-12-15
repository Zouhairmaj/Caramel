---
name: Search the whole library
category: library
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: [CAR-348, CAR-349, CAR-370]
docs: 
depends_on: [search-index]
related: [sort-and-filter]
platforms: [web app, Jellyfin apps]
---

# Search the whole library

## In one line

Find a film or series by title, other title, actor, director or genre from anywhere in the app, even with a typo.

## What it does

Full-text search over titles, original titles, summaries and taglines of the whole library (not only the first 100 titles since 0.2.0); Jellyfin apps page correctly past 200 results.

Since 0.5.0-beta.8 (CAR-348), in the web app and the Jellyfin apps alike:

- A word in the title ranks before the same word in a summary.
- A typo is corrected from the words of the titles when the words as typed find nothing: "dnue" finds Dune, "interstelar" finds Interstellar.
- "rocky 2" finds Rocky II (and the other way round, 2 to 20), "fast and furious" finds Fast & Furious, "spiderman" finds Spider-Man.
- A year among other words picks the version: "dune 2021" finds the 2021 film only; "2001" alone still finds 2001: A Space Odyssey.
- One or two letters only look at titles: about 4 times faster on a large library.
- The web search lists films and series only (it used to list every season for "season").

Since 0.5.0-beta.8 (CAR-349), search also finds a title by the names of its actors, directors and creators ("tom hanks"), by genre ("science fiction") and by its other titles from TMDB, in other countries and languages ("spirited away" finds *Le Voyage de Chihiro* when the metadata language is French). A typo in a name is corrected like a typo in a title.

## How it works

SQLite FTS5 (`0005_fts5_indexed_updates.sql`, `crates/caramel-db`), `web/src/components/SearchModal.tsx`. The words typed are first searched as they are, each as a prefix, ranked with `bm25` weights (title 10, original title 8, other titles 6, names 4, tagline and genres 2, summary 1). Only when that finds nothing are they read again: the year as a release year, then each missing word corrected from the words of titles, other titles, names and genres in the index (`media_items_fts_vocab`, migration 0022, a view that stores nothing). Nothing stays in memory between searches.

Measured on 80 000 synthetic titles (20 000 films, 60 000 episodes), release build in the cloud: one letter 225 ms before, 54 ms after; a whole word under 1 ms; a corrected typo about 30 ms, only when the word as typed finds nothing.

## Where in the code

- `crates/caramel-db/migrations/0005_fts5_indexed_updates.sql`
- `crates/caramel-db/src/search.rs`
- `crates/caramel-db/migrations/0022_search_vocabulary.sql`, `0023_search_names_and_other_titles.sql`
- `crates/caramel-metadata/src/tmdb.rs` (`alternative_titles`), `crates/caramel-server/src/metadata.rs` (`backfill_alt_titles`)
- `crates/caramel-server/src/routes/media.rs` (`/api/v1/search`)
- `web/src/components/SearchModal.tsx`
- Tests: `crates/caramel-db/tests/search_quality.rs`, `crates/caramel-db/tests/database_integration.rs`, `crates/caramel-server/tests/jellyfin_compat.rs`, `crates/caramel-server/tests/e2e_server.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Character names are not searched. Genre names are the English ones ("Science Fiction"), whatever the metadata language. Other titles need TMDB: a title known only from a `.nfo` has none. A typo in the first two letters is not corrected, except two swapped letters ("dnue"); a corrected word is one letter away (two for words of 8 letters or more), has at least 4 letters, and is matched as a whole word in titles, other titles, names and genres only, never in summaries (CAR-370: "dnue" with no Dune in the library found "due" in the Italian title of Rush Hour, then "Duel" in Samurai II; it now finds nothing). Speed on ZouNAS not measured yet.

## Verified

Automated tests only: `crates/caramel-db/tests/search_quality.rs`, `crates/caramel-db/tests/database_integration.rs`, `crates/caramel-server/tests/jellyfin_compat.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Full-text search index](../data/search-index.md)
- Related: [Sort and filter Movies and Series](../library/sort-and-filter.md)
