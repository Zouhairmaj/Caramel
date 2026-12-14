---
name: Details and artwork fetching
category: background-jobs
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.2
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Details and artwork fetching

## In one line

Reads .nfo files and local images, asks TMDB for the rest, and stores resized, compressed artwork on the server.

## What it does

Runs after a scan and at start-up for titles missing details; never blocks the interface or a film.

## How it works

`crates/caramel-server/src/metadata.rs` (`tmdb_enabled`, `metadata_language`), TMDB client `crates/caramel-metadata/src/tmdb.rs` with a 24 h negative cache, `nfo.rs`, `local.rs`, artwork cache `cache.rs` (`ArtworkCache`), genres and themes `genres.rs`, dark logos whitened by `logo_tone.rs`. Tests `crates/caramel-server/src/metadata_tmdb_tests.rs`.

## Where in the code

- `crates/caramel-server/src/metadata.rs`
- `crates/caramel-metadata/src/tmdb.rs`
- `crates/caramel-metadata/src/nfo.rs`
- `crates/caramel-metadata/src/local.rs`
- `crates/caramel-metadata/src/cache.rs`
- `crates/caramel-metadata/src/genres.rs`
- `crates/caramel-metadata/src/logo_tone.rs`
- Entry points: `tmdb_enabled`, `metadata_language`, `ArtworkCache`
- Tests: `crates/caramel-server/src/metadata_tmdb_tests.rs`

## Limits

`CARAMEL_TMDB_DISABLED=1` turns TMDB off.

## Verified

Automated tests only: `crates/caramel-server/src/metadata_tmdb_tests.rs`; unit tests: `crates/caramel-server/src/metadata.rs`, `crates/caramel-metadata/src/tmdb.rs`, `crates/caramel-metadata/src/nfo.rs`, `crates/caramel-metadata/src/cache.rs`. Not tried on a real device as part of this catalog.
