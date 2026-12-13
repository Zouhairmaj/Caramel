---
name: Kodi with JellyCon
category: tv-and-phone-apps
audience: user
status: stable
verified: tests
since: 0.4.0-beta.3
tickets: []
docs: https://caramel.video/docs/players/kodi
depends_on: [jellyfin-api-layer]
related: []
platforms: [Jellyfin apps]
---

# Kodi with JellyCon

## In one line

Films and episodes start in Kodi's JellyCon add-on.

## What it does

See the Kodi page of the players guide.

## How it works

Jellyfin routes used by JellyCon in `crates/caramel-server/src/jellyfin/`.

## Where in the code

- `crates/caramel-server/src/jellyfin`
- Tests: `crates/caramel-server/tests/kodi_jellycon.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Only JellyCon was checked.

## Verified

Automated tests only: `crates/caramel-server/tests/kodi_jellycon.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Jellyfin-compatible API layer](../apis/jellyfin-api-layer.md)
