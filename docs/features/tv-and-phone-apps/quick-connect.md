---
name: Quick Connect
category: tv-and-phone-apps
audience: user
status: stable
verified: tests
since: 0.4.0-beta.3
tickets: [CAR-128]
docs: 
depends_on: [jellyfin-api-layer, sessions-passwords]
related: []
platforms: [web app, Jellyfin apps]
---

# Quick Connect

## In one line

Sign a TV in without a password: type the 6-digit code it shows in Settings › Account, or approve it from another Jellyfin app.

## What it does

A code lasts 10 minutes and works once.

## How it works

Jellyfin routes `/QuickConnect/Enabled`, `Initiate`, `Connect`, `Authorize` and `/Users/AuthenticateWithQuickConnect` (`crates/caramel-server/src/jellyfin/quick_connect.rs`): the TV asks for a code, an account already signed in to another Jellyfin app approves it, the TV gets a normal Caramel session. In memory only: 10 min per request, 32 requests at most, a 32-byte secret usable once, 5 unknown codes per account then a 10 min wait; an administrator can approve for another account. Compared with a real Jellyfin 12.4 (`tools/jellyfin-compat`)

## Where in the code

- `crates/caramel-server/src/jellyfin/quick_connect.rs`
- `tools/jellyfin-compat`

## Compared to Plex / Jellyfin

Jellyfin has the same Quick Connect; Caramel answers it the same way, so Jellyfin apps that offer it work unchanged.

## Limits

Requests live in memory: a server restart cancels them.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/jellyfin/quick_connect.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Jellyfin-compatible API layer](../apis/jellyfin-api-layer.md), [Sessions and passwords](../security/sessions-passwords.md)
