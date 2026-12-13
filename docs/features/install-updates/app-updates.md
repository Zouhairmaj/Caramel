---
name: Updates in one click on the Mac
category: install-updates
audience: user
status: stable
verified: tests
since: 0.3.0-beta.5
tickets: [CAR-167, CAR-19]
docs: 
depends_on: [update-checker, update-signature-check]
related: [mac-app, windows-app, linux-docker, synology-package]
platforms: [Mac, Windows]
---

# Updates in one click on the Mac

## In one line

The Mac app finds new versions every 4 hours and installs them in one click, only if signed by Caramel.

## What it does

A "Receive Beta Updates" switch in Settings › About (admins) picks the channel; with it off the app stays on stable releases and never goes back.

## How it works

`crates/caramel-server/src/updates.rs`: checks for a new version every 4 hours and installs it only if its Ed25519 signature is valid.

## Where in the code

- `crates/caramel-server/src/updates.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Windows only opens the release page for now.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/updates.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Update checker](../app-shell/update-checker.md), [Signed updates only](../security/update-signature-check.md)
- Related: [Mac app in the menu bar](../install-updates/mac-app.md), [Windows app](../install-updates/windows-app.md), [Linux in one line, and Docker](../install-updates/linux-docker.md), [Synology package](../install-updates/synology-package.md)
