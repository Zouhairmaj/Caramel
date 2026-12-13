---
name: Forged request guard
category: security
audience: internal
status: stable
verified: tests
since: 0.4.0-beta.7
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Forged request guard

## In one line

Refuses writes that another website sends through the user's browser.

## What it does

Protects every state-changing route of the web app.

## How it works

`reject_forged_browser_writes` in `crates/caramel-server/src/csrf.rs`. Test `crates/caramel-server/tests/csrf.rs`.

## Where in the code

- `crates/caramel-server/src/csrf.rs`
- Entry points: `reject_forged_browser_writes`
- Tests: `crates/caramel-server/tests/csrf.rs`

## Limits

None known.

## Verified

Automated tests only: `crates/caramel-server/tests/csrf.rs`; unit tests: `crates/caramel-server/src/csrf.rs`. Not tried on a real device as part of this catalog.
