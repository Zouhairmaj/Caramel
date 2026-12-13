---
name: Scans without ffprobe
category: performance
audience: user
status: stable
verified: none
since: 0.1.0-beta.1
tickets: []
docs: 
depends_on: [media-probe]
related: []
platforms: [all]
---

# Scans without ffprobe

## In one line

Caramel reads MKV and MP4 headers itself, so scans stay fast on a small NAS.

## What it does

Caramel reads MKV and MP4 headers itself, so scans stay fast on a small NAS.

## How it works

Native Rust MKV (EBML) and MP4 (ISOBMFF) binary parsers (`crates/caramel-probe`)

## Where in the code

- `crates/caramel-probe`

## Compared to Plex / Jellyfin

A Jellyfin/Plex scan starts one `ffprobe` process per file, saturating the CPU and disks of a small NAS

## Limits

Every change to the parser is checked against ffprobe.

## Verified

Not checked by a test or on a device. To check: try it on a real device, or add a test.

## Links

- Depends on: [MKV and MP4 reader (probe)](../engine/media-probe.md)
