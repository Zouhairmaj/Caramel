---
name: Bounded parsing of untrusted files
category: security
audience: internal
status: stable
verified: tests
since: 0.4.0-beta.7
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Bounded parsing of untrusted files

## In one line

A damaged or crafted media, image, NFO or subtitle file cannot make the server reserve unbounded memory or work.

## What it does

Covers artwork, NFO and subtitle files, MKV and MP4 reading, audio and video decoding, thumbnails and Dolby Vision metadata.

## How it works

Caps throughout the readers (for example `read_file_capped` in `crates/caramel-metadata/src/cache.rs`), bounds in `vendor/dolby_vision`; parsers fuzzed in `crates/caramel-probe/fuzz/fuzz_targets/mkv.rs`.

## Where in the code

- `crates/caramel-metadata/src/cache.rs`
- `vendor/dolby_vision`
- `crates/caramel-probe/fuzz/fuzz_targets/mkv.rs`
- Entry points: `read_file_capped`

## Limits

Some readers had caps before; the full set (every reader and decoder) arrived in 0.4.0-beta.7. `SECURITY.md` lists the known limits.

## Verified

Automated tests only: unit tests: `crates/caramel-metadata/src/cache.rs`. Not tried on a real device as part of this catalog.
