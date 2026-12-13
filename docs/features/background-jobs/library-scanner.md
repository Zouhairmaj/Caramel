---
name: Library scanner and file watcher
category: background-jobs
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

# Library scanner and file watcher

## In one line

Walks library folders in batches, recognises films and episodes from names, and rescans when a folder changes.

## What it does

Runs at start-up, on demand from the app or the Mac/Windows menu, and when the watcher sees a change. A scan started from a closed tab keeps going.

## How it works

`scan_library_with_progress` in `crates/caramel-scanner/src/scanner.rs`, names in `parser.rs` (`parse_media_path`), sidecar subtitles in `sidecar.rs`, watcher `LibraryWatcher` in `watcher.rs`; jobs and status in `crates/caramel-server/src/scan_job.rs` (`start_scan_all`). Probe threads set by `CARAMEL_SCAN_PROBE_THREADS`. Test `crates/caramel-scanner/tests/scanner_integration.rs`.

## Where in the code

- `crates/caramel-scanner/src/scanner.rs`
- `crates/caramel-scanner/src/parser.rs`
- `crates/caramel-scanner/src/sidecar.rs`
- `crates/caramel-scanner/src/watcher.rs`
- `crates/caramel-server/src/scan_job.rs`
- Entry points: `scan_library_with_progress`, `parse_media_path`, `LibraryWatcher`, `start_scan_all`
- Tests: `crates/caramel-scanner/tests/scanner_integration.rs`
- Environment: `CARAMEL_SCAN_PROBE_THREADS`

## Limits

None known.

## Verified

Automated tests only: `crates/caramel-scanner/tests/scanner_integration.rs`; unit tests: `crates/caramel-scanner/src/scanner.rs`, `crates/caramel-scanner/src/parser.rs`, `crates/caramel-scanner/src/sidecar.rs`, `crates/caramel-scanner/src/watcher.rs`. Not tried on a real device as part of this catalog.
