---
name: Watched status and progress
category: library
audience: user
status: stable
verified: tests
since: 0.1.0-beta.8
tickets: []
docs: 
depends_on: [database-schema]
related: []
platforms: [web app, Jellyfin apps]
---

# Watched status and progress

## In one line

Each account has its own "Watched" badges and resume positions, shared between the web app and Jellyfin apps.

## What it does

Mark a film, an episode or a whole series as watched or unwatched from its page. Positions are saved every 15 seconds in the web player.

## How it works

`WatchedBadge.tsx`, `MediaDetailPage.tsx` (`markWatched`), Jellyfin `/Sessions/Playing*` (`crates/caramel-server/src/jellyfin/play_sessions.rs`).

## Where in the code

- `web/src/components/WatchedBadge.tsx`
- `web/src/routes/MediaDetailPage.tsx`
- `crates/caramel-server/src/jellyfin/play_sessions.rs`
- Entry points: `markWatched`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Jellyfin apps' position reports are saved at most every 5 seconds per title (start and stop always).

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/jellyfin/play_sessions.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [SQLite database and migrations](../data/database-schema.md)
