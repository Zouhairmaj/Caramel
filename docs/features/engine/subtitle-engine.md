---
name: Subtitle extraction and cache
category: engine
audience: internal
status: stable
verified: tests
since: 0.2.0-beta.1
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Subtitle extraction and cache

## In one line

Extracts text, ASS and PGS subtitles and the MKV's fonts, reads external .srt/.vtt files, and keeps whole tracks on disk.

## What it does

Behind every subtitle shown in the web player and the Jellyfin apps.

## How it works

`crates/caramel-streamer/src/subtitles.rs` (8-entry LRU in memory, `read_external_subtitle_cues`), routes in `crates/caramel-server/src/routes/subtitles.rs`; disk cache `<data_dir>/cache/subtitles` (256 MB max). Tests `crates/caramel-server/tests/embedded_subtitles.rs`, `external_subtitles.rs`, `subtitles_pgs_fonts.rs`.

## Where in the code

- `crates/caramel-streamer/src/subtitles.rs`
- `crates/caramel-server/src/routes/subtitles.rs`
- Entry points: `read_external_subtitle_cues`
- Tests: `crates/caramel-server/tests/embedded_subtitles.rs`, `crates/caramel-server/tests/external_subtitles.rs`, `crates/caramel-server/tests/subtitles_pgs_fonts.rs`

## Limits

See the user pages in Subtitles.

## Verified

Automated tests only: `crates/caramel-server/tests/embedded_subtitles.rs`, `crates/caramel-server/tests/external_subtitles.rs`, `crates/caramel-server/tests/subtitles_pgs_fonts.rs`; unit tests: `crates/caramel-streamer/src/subtitles.rs`, `crates/caramel-server/src/routes/subtitles.rs`. Not tried on a real device as part of this catalog.
