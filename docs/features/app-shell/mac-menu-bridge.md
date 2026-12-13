---
name: Mac menu bridge
category: app-shell
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.3
tickets: []
docs: 
depends_on: []
related: []
platforms: [Mac]
---

# Mac menu bridge

## In one line

Connects the server to the native Swift menu of Caramel.app: status, addresses, now playing, scans, alerts.

## What it does

Not compiled into the Linux, NAS or Docker binaries.

## How it works

`crates/caramel-macos-menu` (Swift in `crates/caramel-macos-menu/swift/CaramelMenu.swift`), state in `crates/caramel-server/src/tray_panel.rs` and `crates/caramel-server/src/macos_app.rs`.

## Where in the code

- `crates/caramel-macos-menu`
- `crates/caramel-macos-menu/swift/CaramelMenu.swift`
- `crates/caramel-server/src/tray_panel.rs`
- `crates/caramel-server/src/macos_app.rs`

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/tray_panel.rs`, `crates/caramel-server/src/macos_app.rs`. Not tried on a real device as part of this catalog.
