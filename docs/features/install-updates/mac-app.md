---
name: Mac app in the menu bar
category: install-updates
audience: user
status: stable
verified: device
since: 0.3.0-beta.3
tickets: []
docs: https://caramel.video/docs/install/macos
depends_on: [mac-menu-bridge, launch-at-login]
related: [windows-app, app-updates, linux-docker, synology-package]
platforms: [Mac]
---

# Mac app in the menu bar

## In one line

Caramel.app shows the server status, local addresses, what is playing, scans and Launch at Login in a native menu.

## What it does

macOS 12 or later, Apple Silicon and Intel. Quit and Restart never freeze, even during playback. "Show Logs" opens the log file.

## How it works

macOS: `NSMenu` + SwiftUI views (`crates/caramel-macos-menu`), server status, addresses, now playing, scan, "Launch at Login", restart; Windows: Windows 11-style WebView2 panel (`crates/caramel-server/src/tray_native.rs`, `assets/tray/panel.html`), captured in CI on a Windows machine (`.github/workflows/windows-panel.yml`); Quit / Restart never freeze the menu (server shutdown capped at 3 s even during playback); Linux/NAS binaries unchanged (none of this is compiled into them)

## Where in the code

- `crates/caramel-macos-menu`
- `crates/caramel-server/src/tray_native.rs`
- `crates/caramel-server/assets/tray/panel.html`
- `.github/workflows/windows-panel.yml`

## Compared to Plex / Jellyfin

Plex and Jellyfin only have an icon that opens the browser

## Limits

Not signed by Apple yet: a copy downloaded with a browser is blocked the first time (the install line avoids this).

## Verified

The owner's Mac: Caramel.app 0.4.0 installed and running on 2026-12-12.

## Links

- Depends on: [Mac menu bridge](../app-shell/mac-menu-bridge.md), [Start at login](../app-shell/launch-at-login.md)
- Related: [Windows app](../install-updates/windows-app.md), [Updates in one click on the Mac](../install-updates/app-updates.md), [Linux in one line, and Docker](../install-updates/linux-docker.md), [Synology package](../install-updates/synology-package.md)
