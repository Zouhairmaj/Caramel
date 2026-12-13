---
name: Intro and credits detection
category: background-jobs
audience: internal
status: stable
verified: tests
since: 0.2.0-beta.8
tickets: [CAR-26]
docs: 
depends_on: []
related: []
platforms: [server]
---

# Intro and credits detection

## In one line

Finds intro, recap, credits and preview times from chapter names, and from TheIntroDB when an admin allows it.

## What it does

Results are kept per file, so a title is looked at once.

## How it works

`segments_from_chapters` in `crates/caramel-core/src/segments.rs`, `SkipSegmentsCoordinator` in `crates/caramel-server/src/skip_segments.rs`, TheIntroDB client `crates/caramel-metadata/src/introdb.rs`, cache table `0011_media_segments.sql`.

## Where in the code

- `crates/caramel-core/src/segments.rs`
- `crates/caramel-server/src/skip_segments.rs`
- `crates/caramel-metadata/src/introdb.rs`
- `crates/caramel-db/migrations/0011_media_segments.sql`
- Entry points: `segments_from_chapters`, `SkipSegmentsCoordinator`

## Limits

Needs titled chapters or TheIntroDB.

## Verified

Automated tests only: unit tests: `crates/caramel-core/src/segments.rs`, `crates/caramel-server/src/skip_segments.rs`, `crates/caramel-metadata/src/introdb.rs`. Not tried on a real device as part of this catalog.
