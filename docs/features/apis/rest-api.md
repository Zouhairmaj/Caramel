---
name: Caramel REST API
category: apis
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

# Caramel REST API

## In one line

The `/api/v1` API the web app and the desktop apps use: library, media, playback, subtitles, settings, users, system.

## What it does

Every route needs a session except the few listed in `SECURITY.md`.

## How it works

Routes in `crates/caramel-server/src/routes/` (`media.rs`, `hls.rs`, `stream.rs`, `subtitles.rs`, `settings.rs`, `users.rs`, `libraries.rs`, `system.rs`), shared types in `crates/caramel-server/src/dto.rs`, router in `crates/caramel-server/src/lib.rs`. End-to-end test `crates/caramel-server/tests/e2e_server.rs`.

## Where in the code

- `crates/caramel-server/src/routes`
- `crates/caramel-server/src/routes/media.rs`
- `crates/caramel-server/src/routes/hls.rs`
- `crates/caramel-server/src/routes/stream.rs`
- `crates/caramel-server/src/routes/subtitles.rs`
- `crates/caramel-server/src/routes/settings.rs`
- `crates/caramel-server/src/routes/users.rs`
- `crates/caramel-server/src/routes/libraries.rs`
- `crates/caramel-server/src/routes/system.rs`
- `crates/caramel-server/src/dto.rs`
- `crates/caramel-server/src/lib.rs`
- Tests: `crates/caramel-server/tests/e2e_server.rs`

## Limits

Not a stable public API: it changes with the web app.

## Verified

Automated tests only: `crates/caramel-server/tests/e2e_server.rs`; unit tests: `crates/caramel-server/src/routes/media.rs`, `crates/caramel-server/src/routes/stream.rs`, `crates/caramel-server/src/routes/subtitles.rs`, `crates/caramel-server/src/routes/users.rs`. Not tried on a real device as part of this catalog.
