---
name: Local discovery responder
category: apis
audience: internal
status: stable
verified: tests
since: 0.4.0-beta.3
tickets: [CAR-223]
docs: 
depends_on: []
related: []
platforms: [server]
---

# Local discovery responder

## In one line

Answers Jellyfin's discovery question on UDP 7359, only to devices on the local network.

## What it does

Lets apps list Caramel without typing its address.

## How it works

`crates/caramel-server/src/discovery.rs` (`spawn`, `is_question`, `is_local_peer`).

## Where in the code

- `crates/caramel-server/src/discovery.rs`
- Entry points: `is_question`, `is_local_peer`

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/discovery.rs`. Not tried on a real device as part of this catalog.
