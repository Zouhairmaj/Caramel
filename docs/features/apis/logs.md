---
name: Logs
category: apis
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.10
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Logs

## In one line

Writes one line per request and a rotating log file, readable by admins and from the Mac/Windows menu.

## What it does

The query string is never logged, since Jellyfin apps may put their token there.

## How it works

`crates/caramel-server/src/request_log.rs`, `RotatingFile` in `crates/caramel-server/src/logfile.rs`, admin route `logs` in `crates/caramel-server/src/routes/system.rs`. Set with `CARAMEL_LOG_LEVEL`, `CARAMEL_LOG_FILE`, `CARAMEL_LOG_MAX_SIZE_MB`.

## Where in the code

- `crates/caramel-server/src/request_log.rs`
- `crates/caramel-server/src/logfile.rs`
- `crates/caramel-server/src/routes/system.rs`
- Entry points: `RotatingFile`
- Environment: `CARAMEL_LOG_FILE`, `CARAMEL_LOG_LEVEL`, `CARAMEL_LOG_MAX_SIZE_MB`

## Limits

No log viewer in the web app; admins read it through the route or the menu.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/request_log.rs`, `crates/caramel-server/src/logfile.rs`. Not tried on a real device as part of this catalog.
