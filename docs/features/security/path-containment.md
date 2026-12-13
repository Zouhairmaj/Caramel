---
name: Safe file paths
category: security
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

# Safe file paths

## In one line

Every file served stays inside its library folder, and folder browsing cannot escape where it is allowed.

## What it does

Blocks `../` tricks and symlinks out of a library.

## How it works

`resolve_safe_media_path` in `crates/caramel-streamer/src/path.rs`; `list_directories` in `crates/caramel-server/src/routes/filesystem.rs`.

## Where in the code

- `crates/caramel-streamer/src/path.rs`
- `crates/caramel-server/src/routes/filesystem.rs`
- Entry points: `resolve_safe_media_path`, `list_directories`

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/path.rs`, `crates/caramel-server/src/routes/filesystem.rs`. Not tried on a real device as part of this catalog.
