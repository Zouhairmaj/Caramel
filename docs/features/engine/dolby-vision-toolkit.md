---
name: Dolby Vision and HDR10+ metadata toolkit
category: engine
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.2
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Dolby Vision and HDR10+ metadata toolkit

## In one line

Rewrites Dolby Vision RPUs (7 → 8.1, CM v4.0 → v2.9, L5 reset), builds RPUs from HDR10+, and writes HDR10+ from Dolby Vision.

## What it does

Shared by the HLS remux and the Direct Play rewrite; the user pages in Picture & HDR describe what each conversion gives.

## How it works

`crates/caramel-streamer/src/remux/dolby_vision.rs`, `dv_direct.rs`, `hdr10plus_dv.rs`, `dv_hdr10plus.rs`; built on a patched copy of the `dolby_vision` crate in `vendor/dolby_vision` with bounds on counts read from files.

## Where in the code

- `crates/caramel-streamer/src/remux/dolby_vision.rs`
- `crates/caramel-streamer/src/remux/dv_direct.rs`
- `crates/caramel-streamer/src/remux/hdr10plus_dv.rs`
- `crates/caramel-streamer/src/remux/dv_hdr10plus.rs`
- `vendor/dolby_vision`

## Limits

Read `vendor/dolby_vision/README.md` before updating the crate.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/dolby_vision.rs`, `crates/caramel-streamer/src/remux/hdr10plus_dv.rs`, `crates/caramel-streamer/src/remux/dv_hdr10plus.rs`. Not tried on a real device as part of this catalog.
