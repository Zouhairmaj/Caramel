---
name: caramel.local address on the home network
category: web-app
audience: user
status: beta
verified: tests
since: 0.5.0-beta.8
tickets: [CAR-110]
docs: https://caramel.video/docs/install#after-installing
depends_on: []
related: [local-discovery]
platforms: [web app, Mac, Windows, Linux, Synology]
---

# caramel.local address on the home network

## In one line

On the home network, open Caramel at `http://caramel.local:<port>` instead of the server's IP address.

## What it does

- Caramel answers multicast DNS (mDNS) for the name `caramel.local`, with the addresses of each network interface as they come and go. A server bound to one address announces only that one.
- It also announces itself as an `_http._tcp` service named `Caramel`, so Bonjour and Avahi service browsers list it.
- When another device on the network already uses `caramel.local`, the mDNS probe picks `caramel-2.local` and Caramel writes the new name in its log. Two Caramel servers on the same machine answer with the same address, which mDNS does not count as a conflict: they share `caramel.local` and only their service names differ (`Caramel`, `Caramel (2)`).
- On shutdown it sends goodbye packets, so other devices forget the name at once.
- `CARAMEL_DISABLE_MDNS=1` turns it off. A server listening only on `127.0.0.1` announces nothing.

## How it works

`mdns_sd::ServiceDaemon` (crate `mdns-sd` 0.23.0, pure Rust) runs its own thread and shares UDP port 5353 with any other responder on the machine (`SO_REUSEADDR`/`SO_REUSEPORT`). `mdns::spawn` registers the service right after the HTTP listener is bound, and `mdns::stop` shuts the daemon down when the server is asked to stop.

## Where in the code

- `crates/caramel-server/src/mdns.rs`
- `crates/caramel-server/src/main.rs` (start after the listener, stop on shutdown)

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- `.local` names only work on the local network: not through Tailscale, and not from a Docker container on the default bridge network (`--network host` is needed).
- Phones: Android resolves `.local` from about version 13, not through a VPN. TVs: no reliable source, assume not; the Jellyfin apps find Caramel through [local discovery](../tv-and-phone-apps/local-discovery.md) instead.
- The port is still needed (`:8096`, `:8098` on Synology).
- Not tried on ZouNAS yet. DSM runs its own responder (Avahi) on the same port: check at the 0.5.0-beta.8 release that both answer.
- Not shown in the web app or the Mac menu yet. That display needs a Kite mockup first (CAR-110).
- The host-name rename (`caramel-2.local`) comes from `mdns-sd`. It was read in its source, not tried with two machines.

## Verified

- Unit tests in `crates/caramel-server/src/mdns.rs` cover the announced name, port and addresses, and the loopback case.
- Tried by hand on Linux (cloud x86, 2026-12-14):
  - A multicast query for `caramel.local` got the server's address. Nothing answered after the server stopped.
  - A second Caramel on the same machine took the service name `Caramel (2)` and kept `caramel.local`.

## Links

- Related: [Apps find Caramel by themselves](../tv-and-phone-apps/local-discovery.md)
- Docs: [Install › After installing](https://caramel.video/docs/install#after-installing)
