---
name: Configuration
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

# Configuration

## In one line

Reads settings from an optional TOML file and `CARAMEL_*` environment variables, with command-line overrides.

## What it does

Listen address, data folder, database, logs and the feature switches named in each page.

## How it works

`crates/caramel-core/src/config.rs` (`CARAMEL_LISTEN_ADDR`, `CARAMEL_DATA_DIR`, `CARAMEL_DATABASE_URL`), `crates/caramel-server/src/cli.rs`.

## Where in the code

- `crates/caramel-core/src/config.rs`
- `crates/caramel-server/src/cli.rs`
- Environment: `CARAMEL_DATABASE_URL`, `CARAMEL_DATA_DIR`, `CARAMEL_LISTEN_ADDR`

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-core/src/config.rs`, `crates/caramel-server/src/cli.rs`. Not tried on a real device as part of this catalog.
