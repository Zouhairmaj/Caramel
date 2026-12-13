---
name: Jellyfin-compatible API layer
category: apis
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.6
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Jellyfin-compatible API layer

## In one line

Answers Jellyfin routes (users, items, playback info, sessions, chapters, trickplay, Quick Connect) as Jellyfin 12.4.

## What it does

Translates Caramel's catalogue and playback decisions into Jellyfin's shapes, so Jellyfin apps work unchanged.

## How it works

`crates/caramel-server/src/jellyfin/` (`items.rs`, `playback.rs`, `play_sessions.rs`, `system.rs`, `extras.rs`, `quick_connect.rs`, `dto.rs`). Tests `crates/caramel-server/tests/jellyfin_compat.rs`, `kodi_jellycon.rs`.

## Where in the code

- `crates/caramel-server/src/jellyfin`
- `crates/caramel-server/src/jellyfin/items.rs`
- `crates/caramel-server/src/jellyfin/playback.rs`
- `crates/caramel-server/src/jellyfin/play_sessions.rs`
- `crates/caramel-server/src/jellyfin/system.rs`
- `crates/caramel-server/src/jellyfin/extras.rs`
- `crates/caramel-server/src/jellyfin/quick_connect.rs`
- `crates/caramel-server/src/dto.rs`
- Tests: `crates/caramel-server/tests/jellyfin_compat.rs`, `crates/caramel-server/tests/kodi_jellycon.rs`

## Limits

Not in the API: favorites, live TV, music, the WebSocket.

## Verified

Automated tests only: `crates/caramel-server/tests/jellyfin_compat.rs`, `crates/caramel-server/tests/kodi_jellycon.rs`; unit tests: `crates/caramel-server/src/jellyfin/playback.rs`, `crates/caramel-server/src/jellyfin/play_sessions.rs`, `crates/caramel-server/src/jellyfin/quick_connect.rs`, `crates/caramel-server/src/dto.rs`. Not tried on a real device as part of this catalog.
