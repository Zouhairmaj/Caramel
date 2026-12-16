---
name: Change counters
category: data
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.5
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Change counters

## In one line

SQLite triggers count every change to the catalogue, so cached lists know when they are stale.

## What it does

Used by the in-memory catalogue to answer from memory as long as nothing changed.

## How it works

`crates/caramel-db/migrations/0013_list_indexes_and_versions.sql`, read by `crates/caramel-server/src/catalog_cache.rs`. Test `crates/caramel-server/tests/catalog_cache.rs`.

## Where in the code

- `crates/caramel-db/migrations/0013_list_indexes_and_versions.sql`
- `crates/caramel-server/src/catalog_cache.rs`
- Tests: `crates/caramel-server/tests/catalog_cache.rs`

## Limits

None known.

## Verified

Automated tests only: `crates/caramel-server/tests/catalog_cache.rs`; unit tests: `crates/caramel-server/src/catalog_cache.rs`. Not tried on a real device as part of this catalog.
