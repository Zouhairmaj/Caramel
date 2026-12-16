---
name: A home banner for each account
category: web-app
audience: user
status: stable
verified: tests
since: 0.1.0-beta.6
tickets: [CAR-99]
docs: 
depends_on: [rest-api]
related: []
platforms: [web app]
---

# A home banner for each account

## In one line

The banner at the top of Home is chosen for each account and changes every day: what you are watching, the latest addition, your favourite genres, one random title.

## What it does

Never twice the same genre, and titles already seen are skipped.

## How it works

`pick_hero_items` and `daily_seed` in `crates/caramel-server/src/routes/hero.rs` (tested), `web/src/components/HeroCarousel.tsx`.

## Where in the code

- `crates/caramel-server/src/routes/hero.rs`
- `web/src/components/HeroCarousel.tsx`
- Entry points: `pick_hero_items`, `daily_seed`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

The "+" (My List) button next to "More Info" turns into a check mark but saves nothing yet: My List is planned (`CAR-115`).

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/routes/hero.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Caramel REST API](../apis/rest-api.md)
