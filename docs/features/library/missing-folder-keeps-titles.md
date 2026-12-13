---
name: An unplugged disk deletes nothing
category: library
audience: user
status: stable
verified: tests
since: 0.3.1-beta.1
tickets: [CAR-199]
docs: 
depends_on: [library-scanner]
related: [library-folders, moved-files-keep-history]
platforms: [all]
---

# An unplugged disk deletes nothing

## In one line

A scan while a disk or share is unplugged keeps its titles and their watch history.

## What it does

An empty, missing or unmounted folder deletes nothing: the scan stops with a warning.

## How it works

Guard in `crates/caramel-scanner/src/scanner.rs`, test in `tests/scanner_integration.rs`.

## Where in the code

- `crates/caramel-scanner/src/scanner.rs`
- Tests: `crates/caramel-scanner/tests/scanner_integration.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Emptying a folder on purpose no longer removes its titles: remove the library in Settings instead.

## Verified

Automated tests only: `crates/caramel-scanner/tests/scanner_integration.rs`; unit tests: `crates/caramel-scanner/src/scanner.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Library scanner and file watcher](../background-jobs/library-scanner.md)
- Related: [Library folders and automatic rescan](../library/library-folders.md), [Moved or renamed files keep their history](../library/moved-files-keep-history.md)
