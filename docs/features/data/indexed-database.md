---
name: Indexed database, no N+1 queries
category: data
audience: internal
status: stable
verified: tests
since: 0.2.0-beta.3
tickets: [CAR-225]
docs: 
depends_on: []
related: []
platforms: [server]
---

# Indexed database, no N+1 queries

## In one line

Lists and search stay fast with thousands of titles on a small ARM CPU.

## What it does

Lists and search stay fast with thousands of titles on a small ARM CPU.

## How it works

Migration `0005_fts5_indexed_updates.sql`, hydration in batches of 500 IDs on REST and Jellyfin (`crates/caramel-db/src/repo.rs`), gzip compression (`tower-http`); guarded by `crates/caramel-server/tests/sql_query_budget.rs` (20 web and Jellyfin routes: a fixed number of queries whatever the size of the library, a budget per route, `CAR-225`)

## Where in the code

- `crates/caramel-db/migrations/0005_fts5_indexed_updates.sql`
- `crates/caramel-db/src/repo.rs`
- Tests: `crates/caramel-server/tests/sql_query_budget.rs`

## Limits

None known.

## Verified

Automated tests only: `crates/caramel-server/tests/sql_query_budget.rs`. Not tried on a real device as part of this catalog.
