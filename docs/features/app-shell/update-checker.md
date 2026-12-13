---
name: Update checker
category: app-shell
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.5
tickets: [CAR-167, CAR-282]
docs: 
depends_on: []
related: []
platforms: [Mac, Windows]
---

# Update checker

## In one line

Checks for a new release every 4 hours on the chosen channel, through caramel.video with GitHub as a fallback.

## What it does

Never offers an older version; skipped offline or with `CARAMEL_UPDATE_CHECK_DISABLED=1`.

## How it works

`pick`, `beta_updates_enabled`, `automatic_checks_enabled` in `crates/caramel-server/src/updates.rs`. Test `crates/caramel-server/tests/updates_flow.rs`.

## Where in the code

- `crates/caramel-server/src/updates.rs`
- Entry points: `beta_updates_enabled`, `automatic_checks_enabled`
- Tests: `crates/caramel-server/tests/updates_flow.rs`

## Limits

The site counts these requests anonymously (see Zero telemetry).

## Verified

Automated tests only: `crates/caramel-server/tests/updates_flow.rs`; unit tests: `crates/caramel-server/src/updates.rs`. Not tried on a real device as part of this catalog.
