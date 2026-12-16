---
name: MKV and MP4 reader (probe)
category: engine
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

# MKV and MP4 reader (probe)

## In one line

Reads tracks, codecs, HDR, Dolby Vision, Atmos and chapters from MKV and MP4 headers in pure Rust, without ffprobe.

## What it does

Runs for every file at scan time and whenever a file's details are needed. Its results feed the badges, the playback decisions and the Jellyfin media streams.

## How it works

Entry points `probe_file` and `probe_reader` return a `ProbeResult` with `ProbedTrack` and `ProbedChapter` (`crates/caramel-probe/src/lib.rs`); EBML in `mkv.rs`, ISO BMFF in `mp4.rs`, HEVC / Dolby Vision RPU / E-AC-3 JOC bitstream reading in `bitstream.rs`. Checked against ffprobe by `crates/caramel-probe/tests/differential_ffprobe.rs`; fuzz targets in `crates/caramel-probe/fuzz/fuzz_targets/mkv.rs` and `bitstream.rs`.

## Where in the code

- `crates/caramel-probe/src/lib.rs`
- `crates/caramel-probe/fuzz/fuzz_targets/mkv.rs`
- `crates/caramel-probe/fuzz/fuzz_targets/mp4.rs`
- `crates/caramel-probe/fuzz/fuzz_targets/bitstream.rs`
- Entry points: `probe_file`, `probe_reader`, `ProbeResult`, `ProbedTrack`, `ProbedChapter`
- Tests: `crates/caramel-probe/tests/differential_ffprobe.rs`

## Limits

Containers other than MKV, MP4 and WebM (AVI, TS) are not read.

## Verified

Automated tests only: `crates/caramel-probe/tests/differential_ffprobe.rs`; unit tests: `crates/caramel-probe/src/lib.rs`. Not tried on a real device as part of this catalog.
