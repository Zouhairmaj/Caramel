---
name: Windows notification area panel
category: app-shell
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.4
tickets: []
docs: 
depends_on: []
related: []
platforms: [Windows]
---

# Windows notification area panel

## In one line

A borderless WebView2 panel in the Windows 11 style, fed by the same state as the Mac menu.

## What it does

Quit and Restart cap the server's shutdown at 3 s.

## How it works

`crates/caramel-server/src/tray_native.rs`, `crates/caramel-server/src/windows_app.rs`, page `assets/tray/panel.html`, state in `crates/caramel-server/src/tray_panel.rs`.

## Where in the code

- `crates/caramel-server/src/tray_native.rs`
- `crates/caramel-server/src/windows_app.rs`
- `crates/caramel-server/assets/tray/panel.html`
- `crates/caramel-server/src/tray_panel.rs`

## Limits

Not tried on a real Windows 11 PC yet.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/windows_app.rs`, `crates/caramel-server/src/tray_panel.rs`. Not tried on a real device as part of this catalog.
