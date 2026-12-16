---
name: Apps find Caramel by themselves
category: tv-and-phone-apps
audience: user
status: stable
verified: tests
since: 0.4.0-beta.3
tickets: [CAR-223]
docs: 
depends_on: [udp-discovery]
related: [caramel-local]
platforms: [Jellyfin apps]
---

# Apps find Caramel by themselves

## In one line

Jellyfin apps on the home network find Caramel without typing its address.

## What it does

Only devices on the local network get an answer.

## How it works

UDP 7359 answer in `crates/caramel-server/src/discovery.rs`.

## Where in the code

- `crates/caramel-server/src/discovery.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Not tried on ZouNAS yet.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/discovery.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Local discovery responder](../apis/udp-discovery.md)
