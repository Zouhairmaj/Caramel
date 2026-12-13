---
name: Disk pre-wake
category: background-jobs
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

# Disk pre-wake

## In one line

Wakes a sleeping NAS disk with a 4 KB read as soon as a title page opens, not while browsing.

## What it does

By the time Play is pressed, the disk is spinning.

## How it works

`HddPreWaker` in `crates/caramel-server/src/prewake.rs`, triggered from `crates/caramel-server/src/routes/media.rs` and `crates/caramel-server/src/jellyfin/items.rs`.

## Where in the code

- `crates/caramel-server/src/prewake.rs`
- `crates/caramel-server/src/routes/media.rs`
- `crates/caramel-server/src/jellyfin/items.rs`
- Entry points: `HddPreWaker`

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/prewake.rs`, `crates/caramel-server/src/routes/media.rs`. Not tried on a real device as part of this catalog.
