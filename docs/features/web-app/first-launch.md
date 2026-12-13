---
name: First launch in 3 steps
category: web-app
audience: user
status: stable
verified: tests
since: 0.3.0-beta.3
tickets: [CAR-146]
docs: https://caramel.video/docs/first-launch
depends_on: [first-run-local-only, poster-wall-showcase]
related: []
platforms: [web app]
---

# First launch in 3 steps

## In one line

On a wall of posters: create the admin account, pick your folders with "Browse…", and the library fills in.

## What it does

Folder browsing and account creation only work from the computer running Caramel or the home network before the first account exists.

## How it works

`web/src/routes/OnboardingPage.tsx`, `PosterWall.tsx`, `crates/caramel-server/src/routes/onboarding.rs`, `showcase.rs`.

## Where in the code

- `web/src/routes/OnboardingPage.tsx`
- `web/src/components/PosterWall.tsx`
- `crates/caramel-server/src/routes/onboarding.rs`
- `crates/caramel-server/src/showcase.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

The first account cannot be created over Tailscale.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/showcase.rs`, `web/src/components/PosterWall.test.ts`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [First run reachable from the home network only](../security/first-run-local-only.md), [Poster wall of the first launch](../background-jobs/poster-wall-showcase.md)
