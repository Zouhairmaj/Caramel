---
name: Scans without ffprobe
category: performance
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
docs: 
depends_on: [media-probe]
related: []
platforms: [all]
---

# Scans without ffprobe

## In one line

Caramel reads the headers of video files itself, so scans stay fast on a small NAS.

## What it does

Scanning a library never starts ffprobe or FFmpeg: Caramel's own Rust reader opens each MKV or MP4 header, reads the resolution, codecs, HDR, audio and subtitle tracks, and stores them, so a scan stays fast and light on a small NAS.

## How it works

Native Rust MKV (EBML) and MP4 (ISOBMFF) binary parsers (`crates/caramel-probe`)

## Where in the code

- `crates/caramel-probe`
- Tests: `crates/caramel-probe/tests/differential_ffprobe.rs`, `crates/caramel-probe/tests/probe_properties.rs`

## Compared to Plex / Jellyfin

A Jellyfin/Plex scan starts one `ffprobe` process per file, saturating the CPU and disks of a small NAS

## Limits

Containers other than MKV, MP4, WebM, MPEG-TS / M2TS and AVI (MPG, VOB, WMV…) are not read.

## Verified

Automated tests only: `crates/caramel-probe/tests/differential_ffprobe.rs`, `crates/caramel-probe/tests/probe_properties.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [MKV, MP4, TS and AVI reader (probe)](../engine/media-probe.md)
