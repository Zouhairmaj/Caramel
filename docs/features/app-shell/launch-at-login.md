---
name: Start at login
category: app-shell
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.3
tickets: []
docs: 
depends_on: []
related: []
platforms: [Mac, Windows]
---

# Start at login

## In one line

Starts Caramel when the user signs in to the Mac or the PC, when the switch is on.

## What it does

A LaunchAgent on macOS, a Run key on Windows.

## How it works

`crates/caramel-server/src/autostart.rs` (`render_launch_agent_plist`, `render_windows_run_command`).

## Where in the code

- `crates/caramel-server/src/autostart.rs`
- Entry points: `render_launch_agent_plist`, `render_windows_run_command`

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/autostart.rs`. Not tried on a real device as part of this catalog.
