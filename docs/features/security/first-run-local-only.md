---
name: First run reachable from the home network only
category: security
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.3
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# First run reachable from the home network only

## In one line

Before the first account exists, folder browsing and account creation answer only the local computer or the home network.

## What it does

A server exposed on the Internet before setup cannot be claimed by a stranger.

## How it works

`crates/caramel-server/src/routes/onboarding.rs`, `crates/caramel-server/src/routes/filesystem.rs`. Test `crates/caramel-server/tests/folder_picker.rs`.

## Where in the code

- `crates/caramel-server/src/routes/onboarding.rs`
- `crates/caramel-server/src/routes/filesystem.rs`
- Tests: `crates/caramel-server/tests/folder_picker.rs`

## Limits

The first account cannot be created over Tailscale.

## Verified

Automated tests only: `crates/caramel-server/tests/folder_picker.rs`; unit tests: `crates/caramel-server/src/routes/filesystem.rs`. Not tried on a real device as part of this catalog.
