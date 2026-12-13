---
name: Windows app
category: install-updates
audience: user
status: stable
verified: tests
since: 0.4.0-beta.4
tickets: [CAR-175]
docs: https://caramel.video/docs/install/windows
depends_on: [windows-panel, launch-at-login]
related: [mac-app, app-updates, linux-docker, synology-package, windows-video-chip-encoding]
platforms: [Windows]
---

# Windows app

## In one line

A per-user installer without administrator rights, and a Windows 11-style panel in the notification area.

## What it does

Windows 10 1809 or later, 64-bit. `irm https://caramel.video/install | iex` downloads and checks the installer.

## How it works

`crates/caramel-server/src/windows_app.rs`, `tray_native.rs`, `assets/tray/panel.html`, `packaging/windows/caramel.iss`.

## Where in the code

- `crates/caramel-server/src/windows_app.rs`
- `crates/caramel-server/src/tray_native.rs`
- `crates/caramel-server/assets/tray/panel.html`
- `packaging/windows/caramel.iss`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Not tried on a real Windows 11 PC yet. Not signed with a Microsoft certificate. "Update" opens the release page instead of installing.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/windows_app.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Windows notification area panel](../app-shell/windows-panel.md), [Start at login](../app-shell/launch-at-login.md)
- Related: [Mac app in the menu bar](../install-updates/mac-app.md), [Updates in one click on the Mac](../install-updates/app-updates.md), [Linux in one line, and Docker](../install-updates/linux-docker.md), [Synology package](../install-updates/synology-package.md)
