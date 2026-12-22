---
name: History kept across moves
category: data
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.6
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# History kept across moves

## In one line

Remembers a vanished file long enough to match it with the same file at a new path.

## What it does

Behind the user page "Moved or renamed files keep their history".

## How it works

`crates/caramel-db/migrations/0014_moved_file_history.sql`, `0016_moved_file_duration.sql`, matched in `crates/caramel-scanner/src/scanner.rs`.

## Where in the code

- `crates/caramel-db/migrations/0014_moved_file_history.sql`
- `crates/caramel-db/migrations/0016_moved_file_duration.sql`
- `crates/caramel-scanner/src/scanner.rs`

## Limits

A file whose length Caramel cannot read (some very long TV recordings) loses its history when it is renamed: size and length together tell that a file is the same one.

## Verified

Automated tests only: unit tests: `crates/caramel-scanner/src/scanner.rs`. Not tried on a real device as part of this catalog.
