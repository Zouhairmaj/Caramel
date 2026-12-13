---
name: Sign-in limiter
category: security
audience: internal
status: stable
verified: tests
since: 0.2.0-beta.2
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Sign-in limiter

## In one line

Pauses sign-in after repeated wrong passwords, with a bounded memory and an honest wait time.

## What it does

Applies to the web app and the Jellyfin apps.

## How it works

`LoginLimiter` in `crates/caramel-server/src/login_limit.rs`.

## Where in the code

- `crates/caramel-server/src/login_limit.rs`
- Entry points: `LoginLimiter`

## Limits

Kept in memory: a restart clears it.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/login_limit.rs`. Not tried on a real device as part of this catalog.
