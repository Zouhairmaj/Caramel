---
name: caramel.local address on the home network
category: web-app
audience: user
status: beta
verified: tests
since: 0.5.0-beta.8
tickets: [CAR-110, CAR-360]
docs: https://caramel.video/docs/install#after-installing
depends_on: []
related: [local-discovery]
platforms: [web app, Mac, Windows, Linux, Synology]
---

# caramel.local address on the home network

## In one line

On the home network, open Caramel at `http://caramel.local` (no port on the Mac and Windows apps, or once port 80 is turned on) instead of the server's IP address.

## What it does

- Caramel answers multicast DNS (mDNS) for the name `caramel.local`, with the addresses of each network interface as they come and go. A server bound to one address announces only that one.
- It also announces itself as an `_http._tcp` service named `Caramel`, so Bonjour and Avahi service browsers list it.
- When another device on the network already uses `caramel.local`, the mDNS probe picks `caramel-2.local` and Caramel writes the new name in its log. Two Caramel servers on the same machine answer with the same address, which mDNS does not count as a conflict: they share `caramel.local` and only their service names differ (`Caramel`, `Caramel (2)`).
- On shutdown it sends goodbye packets, so other devices forget the name at once.
- `CARAMEL_DISABLE_MDNS=1` turns it off. A server listening only on `127.0.0.1` announces nothing.
- The Mac and Windows apps also answer on port 80 when it is free, so the address needs no port: `http://caramel.local`. `CARAMEL_DISABLE_PORT_80=1` turns that off. On Linux and in Docker it is off until `CARAMEL_PORT_80=1` is set: on a server, port 80 is often open to the Internet while 8096 is not. If port 80 is taken or refused, Caramel keeps only its own port and says so in the log.
- The Mac menu and the Windows panel open `http://caramel.local` (or the renamed name) when it is announced, else the IP address.
- Settings › About shows admins the two addresses (home network name and IP address) with a Copy button. When the port is still needed, a line links to the docs that explain how to drop it.
- Synology: DSM keeps port 80 for itself. The docs explain the reverse proxy rule (Control Panel › Login Portal › Advanced › Reverse Proxy) that sends `caramel.local:80` to port 8098.

## How it works

`mdns_sd::ServiceDaemon` (crate `mdns-sd` 0.23.0, pure Rust) runs its own thread and shares UDP port 5353 with any other responder on the machine (`SO_REUSEADDR`/`SO_REUSEPORT`). `mdns::spawn` registers the service right after the HTTP listener is bound, and `mdns::stop` shuts the daemon down when the server is asked to stop. `mdns::local_name()` keeps the name in use, updated when the probe renames it.

`port80::bind` tries port 80 on the same IP as the main listener, right after it. A second `axum::serve` shares the same router and stops with the main server. `GET /api/v1/settings/network` (admins only) returns `nameUrl`, `ipUrl` and `port80` for the Settings card.

## Where in the code

- `crates/caramel-server/src/mdns.rs`
- `crates/caramel-server/src/port80.rs`
- `crates/caramel-server/src/main.rs` (start after the listener, port 80, stop on shutdown)
- `crates/caramel-server/src/routes/settings.rs` (`get_network_addresses`)
- `crates/caramel-server/src/tray_panel.rs` (`home_url`, used by the Mac menu and the Windows panel)
- `web/src/components/NetworkAddressesCard.tsx`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- `.local` names only work on the local network: not through Tailscale, and not from a Docker container on the default bridge network (`--network host` is needed).
- Phones: Android resolves `.local` from about version 13, not through a VPN. TVs: no reliable source, assume not; the Jellyfin apps find Caramel through [local discovery](../tv-and-phone-apps/local-discovery.md) instead.
- The port is still needed when port 80 is taken (another web server), not turned on (Linux and Docker without `CARAMEL_PORT_80=1`), or not allowed (Linux user service, Docker with `--user` or on the bridge network, Synology without the reverse proxy rule).
- The Synology reverse proxy rule in the docs is not tried on DSM yet: to check on ZouNAS.
- The Synology package does not create the reverse proxy rule by itself yet. DSM 7.2 packages can add an nginx server block, but a bad block can stop the package install: to try on ZouNAS first.
- Not tried on ZouNAS yet. DSM runs its own responder (Avahi) on the same port: check at the 0.5.0-beta.8 release that both answer.
- The Mac menu and Windows panel code was not built on a Mac or Windows PC for this change (CI only).
- The host-name rename (`caramel-2.local`) comes from `mdns-sd`. It was read in its source, not tried with two machines.

## Verified

- Unit tests in `crates/caramel-server/src/mdns.rs` cover the announced name, port and addresses, and the loopback case.
- Tried by hand on Linux (cloud x86, 2026-12-14):
  - A multicast query for `caramel.local` got the server's address. Nothing answered after the server stopped.
  - A second Caramel on the same machine took the service name `Caramel (2)` and kept `caramel.local`.
- Tried by hand on Linux as root with `CARAMEL_PORT_80=1` (2026-12-14): ports 80 and 8096 both answered; Settings › About showed `http://caramel.local`. With `CARAMEL_DISABLE_PORT_80=1` it showed `http://caramel.local:8096` and the docs line.

## Links

- Related: [Apps find Caramel by themselves](../tv-and-phone-apps/local-discovery.md)
- Docs: [Install › After installing](https://caramel.video/docs/install#after-installing), [Install › Without the port](https://caramel.video/docs/install#without-the-port)
