---
name: Poster wall of the first launch
category: background-jobs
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

# Poster wall of the first launch

## In one line

Prepares the wall of posters shown behind the first-launch steps.

## What it does

Served before any account exists, so it only uses images Caramel ships or fetches for that screen.

## How it works

`Showcase` in `crates/caramel-server/src/showcase.rs`, `poster_wall` in `crates/caramel-server/src/routes/onboarding.rs`. Test `crates/caramel-server/tests/onboarding_wall.rs`.

## Where in the code

- `crates/caramel-server/src/showcase.rs`
- `crates/caramel-server/src/routes/onboarding.rs`
- Entry points: `poster_wall`
- Tests: `crates/caramel-server/tests/onboarding_wall.rs`

## Limits

Uses TMDB unless it is turned off.

## Verified

Automated tests only: `crates/caramel-server/tests/onboarding_wall.rs`; unit tests: `crates/caramel-server/src/showcase.rs`. Not tried on a real device as part of this catalog.
