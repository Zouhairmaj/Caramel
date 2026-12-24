---
name: MKV, MP4, TS and AVI reader (probe)
category: engine
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: [CAR-104, CAR-379, CAR-378, CAR-105]
docs: 
depends_on: []
related: [ts-m2ts-files, avi-files]
platforms: [server]
---

# MKV, MP4, TS and AVI reader (probe)

## In one line

Reads tracks, codecs, HDR, Dolby Vision and Atmos from MKV, MP4, MPEG-TS / M2TS and AVI files, and chapters from MKV and MP4, in pure Rust, without ffprobe.

## What it does

Runs for every file at scan time and whenever a file's details are needed. Its results feed the badges, the playback decisions and the Jellyfin media streams.

## How it works

Entry points `probe_file` and `probe_reader` return a `ProbeResult` with `ProbedTrack` and `ProbedChapter` (`crates/caramel-probe/src/lib.rs`); EBML in `mkv.rs`, ISO BMFF in `mp4.rs`, with the kind, bit depth and byte order of uncompressed QuickTime sound in `pcm.rs` (`sowt` becomes `pcm_s16le`, as in ffprobe) and ProRes under one name, `prores`, MPEG-TS / M2TS packets and program tables in `ts.rs` with the sequence and frame headers of the streams in `es.rs` and the settings of AAC in LATM, the sound of HD channels in DVB-T2, in `latm.rs` (a transport stream has no track header: at most 16 MiB read from the start, 4 MiB from the end, and up to three reads of 1 MiB in between when the two ends do not give the length, as for a recording of more than 13 hours), AVI headers and the names of its first chunks in `avi.rs` (never the index), HEVC / Dolby Vision RPU / E-AC-3 JOC bitstream reading in `bitstream.rs`. Checked against ffprobe by `crates/caramel-probe/tests/differential_ffprobe.rs`; fuzz targets in `crates/caramel-probe/fuzz/fuzz_targets/` (`probe_bytes.rs` reaches the TS and AVI readers too).

## Where in the code

- `crates/caramel-probe/src/lib.rs`
- `crates/caramel-probe/src/ts.rs`, `crates/caramel-probe/src/es.rs`, `crates/caramel-probe/src/latm.rs`
- `crates/caramel-probe/src/avi.rs`
- `crates/caramel-probe/fuzz/fuzz_targets/mkv.rs`
- `crates/caramel-probe/fuzz/fuzz_targets/mp4.rs`
- `crates/caramel-probe/fuzz/fuzz_targets/bitstream.rs`
- Entry points: `probe_file`, `probe_reader`, `ProbeResult`, `ProbedTrack`, `ProbedChapter`
- Tests: `crates/caramel-probe/tests/differential_ffprobe.rs`

## Limits

Containers other than MKV, MP4, WebM, MPEG-TS / M2TS and AVI (MPG, VOB, WMV…) are not read. The limits of TS and AVI are listed in [TS and M2TS files](../library/ts-m2ts-files.md) and [AVI files](../library/avi-files.md).

## Verified

Automated tests only: `crates/caramel-probe/tests/differential_ffprobe.rs`; unit tests: `crates/caramel-probe/src/lib.rs`, `ts.rs`, `es.rs`, `latm.rs`. Not tried on a real device as part of this catalog.
