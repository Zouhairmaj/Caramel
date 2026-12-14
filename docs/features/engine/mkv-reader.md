---
name: MKV block reader with its index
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

# MKV block reader with its index

## In one line

Finds any moment of an MKV through its Cues index, and reads only the blocks of the tracks it needs.

## What it does

Used by the HLS remux, subtitles, thumbnails and Direct Play conversions. The Cues index is read once and kept in the database, so a seek never reads the end of an 80 GB file again.

## How it works

`MkvIndex` and the readers in `crates/caramel-streamer/src/remux/mkv_reader.rs` (`open_for_subtitle_track`, `read_sparse_blocks`, `read_attachment_data`); Cues stored by migration `0008_mkv_cues.sql`. Files without Cues fall back to a scan that still starts segments on keyframes (fixed in 0.4.0). That scan reads only the start of each cluster, about 8 KB, instead of a whole 64 KiB buffer: 59 MB of a 641 MB film instead of 472 MB, 15 ms instead of 62 ms with the file in memory (`CAR-350`).

## Where in the code

- `crates/caramel-streamer/src/remux/mkv_reader.rs`
- `crates/caramel-db/migrations/0008_mkv_cues.sql`
- Entry points: `MkvIndex`, `open_for_subtitle_track`, `read_sparse_blocks`, `read_attachment_data`

## Limits

The Cues a file lacks are not kept in the database: each time a player opens such a file, the cluster scan runs again (once per playback, not per segment).

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/mkv_reader.rs`. Not tried on a real device as part of this catalog.
