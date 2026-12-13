---
name: HDR, Dolby Vision and HLG detected at scan time
category: picture-hdr
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
docs: https://caramel.video/docs/formats
depends_on: [media-probe]
related: []
platforms: [web app, Jellyfin apps]
---

# HDR, Dolby Vision and HLG detected at scan time

## In one line

HDR10, HDR10+, Dolby Vision (Profiles 5, 7, 8) and HLG are read from the file at scan time and shown as badges.

## What it does

Every title page shows its exact picture format from the first scan, with no ffprobe process per file.

## How it works

Pure Rust MKV/MP4 binary parser + HEVC/RPU bitstream (`crates/caramel-probe/src/bitstream.rs`, `mkv.rs`, `mp4.rs`), validated by differential tests against `ffprobe`

## Where in the code

- `crates/caramel-probe/src/bitstream.rs`
- `crates/caramel-probe/src/mkv.rs`
- `crates/caramel-probe/src/mp4.rs`

## Compared to Plex / Jellyfin

Zero `ffprobe` call: instant scan even on a 1 GB RAM ARM NAS, exact HDR10+ and DV badges from the first scan

## Limits

HDR10+ detection since 0.2.0-beta.6.

## Verified

Automated tests only: unit tests: `crates/caramel-probe/src/bitstream.rs`, `crates/caramel-probe/src/mkv.rs`, `crates/caramel-probe/src/mp4.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [MKV and MP4 reader (probe)](../engine/media-probe.md)
