---
name: SQLite database and migrations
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

# SQLite database and migrations

## In one line

One SQLite file holds the library, accounts, progress and caches, upgraded in place by numbered migrations.

## What it does

Upgrading Caramel never loses the watch history: every change to the schema is a new migration.

## How it works

`crates/caramel-db/src/repo.rs`, migrations `crates/caramel-db/migrations/0001_init.sql` to `0024_auto_subtitle_lookups.sql`.

## Where in the code

- `crates/caramel-db/src/repo.rs`
- `crates/caramel-db/migrations/0001_init.sql`
- `crates/caramel-db/migrations/0019_artwork_blurhashes.sql`
- Tests: `crates/caramel-db/tests/database_integration.rs`

## Limits

None known.

## Verified

Automated tests only: `crates/caramel-db/tests/database_integration.rs`. Not tried on a real device as part of this catalog.
