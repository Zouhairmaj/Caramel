---
name: No unsafe code in the server
category: security
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# No unsafe code in the server

## In one line

The whole server forbids `unsafe` Rust, except the two small bridges to the Mac's menu and video chip.

## What it does

Memory errors are ruled out by the compiler outside those two crates.

## How it works

`unsafe_code = "forbid"` in `[workspace.lints]` of `Cargo.toml`; `deny` with a SAFETY comment per block in `crates/caramel-macos-menu` and `crates/caramel-hwcodec`.

## Where in the code

- `crates/caramel-macos-menu`
- `crates/caramel-hwcodec`

## Limits

None known.

## Verified

Enforced by the compiler: `unsafe_code = "forbid"` fails the build, and the CI builds every pull request.
