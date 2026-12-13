---
name: Library folders and automatic rescan
category: library
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
docs: https://caramel.video/docs/libraries
depends_on: [library-scanner, path-containment]
related: [missing-folder-keeps-titles, moved-files-keep-history]
platforms: [web app]
---

# Library folders and automatic rescan

## In one line

Add film and series folders; Caramel scans them and notices files you add, rename or delete.

## What it does

Titles, seasons and episodes are recognised from file and folder names; a file watcher starts a rescan when the folder changes. Folders are picked with a "Browse…" button since 0.3.0-beta.3.

## How it works

`crates/caramel-scanner` (names in `parser`, watcher in `watcher.rs`), folder picker `web/src/components/FolderPicker.tsx` + `routes/filesystem.rs`.

## Where in the code

- `crates/caramel-scanner`
- `crates/caramel-scanner/src/watcher.rs`
- `web/src/components/FolderPicker.tsx`
- `crates/caramel-server/src/routes/filesystem.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-scanner/src/watcher.rs`, `crates/caramel-server/src/routes/filesystem.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Library scanner and file watcher](../background-jobs/library-scanner.md), [Safe file paths](../security/path-containment.md)
- Related: [An unplugged disk deletes nothing](../library/missing-folder-keeps-titles.md), [Moved or renamed files keep their history](../library/moved-files-keep-history.md)
