---
name: Moved or renamed files keep their history
category: library
audience: user
status: stable
verified: tests
since: 0.3.0-beta.6
tickets: []
docs: 
depends_on: [moved-file-history, library-scanner]
related: [library-folders, missing-folder-keeps-titles]
platforms: [all]
---

# Moved or renamed files keep their history

## In one line

Films and episodes moved or renamed on the disk keep "Watched", their progress and their collections.

## What it does

The scanner recognises the same file at its new path instead of creating a new title.

## How it works

`crates/caramel-scanner/src/scanner.rs` (match of a vanished file with a new one).

## Where in the code

- `crates/caramel-scanner/src/scanner.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

A file whose length Caramel cannot read (some very long TV recordings) loses its history when it is renamed: size and length together tell that a file is the same one.

## Verified

Automated tests only: unit tests: `crates/caramel-scanner/src/scanner.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [History kept across moves](../data/moved-file-history.md), [Library scanner and file watcher](../background-jobs/library-scanner.md)
- Related: [Library folders and automatic rescan](../library/library-folders.md), [An unplugged disk deletes nothing](../library/missing-folder-keeps-titles.md)
