---
name: Embedded web app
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

# Embedded web app

## In one line

Serves the React web app from inside the binary, compressed, with no Node.js at runtime.

## What it does

The web app is built at compile time and shipped inside the single binary.

## How it works

`serve_spa` in `crates/caramel-server/src/routes/spa.rs` (`rust-embed`), source in `web/src/`. Test `crates/caramel-server/tests/gzip_compression.rs`.

## Where in the code

- `crates/caramel-server/src/routes/spa.rs`
- `web/src`
- Entry points: `serve_spa`
- Tests: `crates/caramel-server/tests/gzip_compression.rs`

## Limits

None known.

## Verified

Automated tests only: `crates/caramel-server/tests/gzip_compression.rs`. Not tried on a real device as part of this catalog.
