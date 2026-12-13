---
name: Works with Jellyfin apps
category: tv-and-phone-apps
audience: user
status: stable
verified: tests
since: 0.1.0-beta.6
tickets: []
docs: https://caramel.video/docs/players
depends_on: [jellyfin-api-layer]
related: []
platforms: [Jellyfin apps]
---

# Works with Jellyfin apps

## In one line

Infuse, Swiftfin, Findroid, Streamyfin, Wholphin, Jellyfin for Android TV and Kodi connect to Caramel as to a Jellyfin 12.4 server.

## What it does

Sign in, browse, play, and share watched status with the web app. Older apps that speak Jellyfin 10.11 keep working. Checked in CI against the real Jellyfin API.

## How it works

Automated compatibility suite (`tools/jellyfin-compat/`, `crates/caramel-server/src/jellyfin/`)

## Where in the code

- `tools/jellyfin-compat`
- `crates/caramel-server/src/jellyfin`
- Tests: `crates/caramel-server/tests/jellyfin_compat.rs`

## Compared to Plex / Jellyfin

Works out of the box with **Infuse, Jellyfin Android TV, Wholphin, Swiftfin, Streamyfin, Fladder, Kodi** without a paid proprietary app

## Limits

Testing with each app is still in progress. The Jellyfin app for LG TVs does not work yet; Samsung's has not been tried. Not in the API: favorites, live TV, music, the WebSocket.

## Verified

Automated tests only: `crates/caramel-server/tests/jellyfin_compat.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Jellyfin-compatible API layer](../apis/jellyfin-api-layer.md)
