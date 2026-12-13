---
name: Per-account preferences
category: data
audience: internal
status: stable
verified: tests
since: 0.2.0-beta.7
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Per-account preferences

## In one line

Stores each account's night mode, languages per series and metadata language.

## What it does

Read by the web app and the Jellyfin layer alike.

## How it works

Migrations `0009_user_night_mode.sql`, `0015_series_track_prefs.sql`, `0018_metadata_language.sql`; `crates/caramel-server/src/track_prefs.rs`.

## Where in the code

- `crates/caramel-db/migrations/0009_user_night_mode.sql`
- `crates/caramel-db/migrations/0015_series_track_prefs.sql`
- `crates/caramel-db/migrations/0018_metadata_language.sql`
- `crates/caramel-server/src/track_prefs.rs`

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/track_prefs.rs`. Not tried on a real device as part of this catalog.
