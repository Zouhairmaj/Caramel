---
name: Signed updates only
category: security
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.6
tickets: [CAR-19]
docs: 
depends_on: []
related: []
platforms: [Mac]
---

# Signed updates only

## In one line

The Mac app installs an update only if its checksum file carries Caramel's Ed25519 signature, comes from GitHub over HTTPS and has a safe file name.

## What it does

A tampered or redirected download is refused before anything is installed.

## How it works

`signature_is_valid`, `is_allowed_url`, `is_safe_file_name`, `update_public_key` in `crates/caramel-server/src/updates.rs`. Test `crates/caramel-server/tests/updates_flow.rs`.

## Where in the code

- `crates/caramel-server/src/updates.rs`
- Entry points: `signature_is_valid`, `is_allowed_url`, `is_safe_file_name`, `update_public_key`
- Tests: `crates/caramel-server/tests/updates_flow.rs`

## Limits

Windows does not install updates itself yet.

## Verified

Automated tests only: `crates/caramel-server/tests/updates_flow.rs`; unit tests: `crates/caramel-server/src/updates.rs`. Not tried on a real device as part of this catalog.
