# Benchmarks

Caramel's speed claims should be checkable. The benchmarks below measure the hot paths of a scan and of playback with [criterion](https://github.com/bheisler/criterion.rs). They live next to the code and anyone can run them.

## Run them

```bash
cargo bench -p caramel-probe       # reading a file's headers during a scan
cargo bench -p caramel-streamer    # building an HLS segment, reading subtitles
```

They need `ffmpeg` in `PATH`: each run builds its own test files (10-minute H.264 + AAC videos made from ffmpeg's test patterns) in a temporary folder. Nothing is downloaded and nothing is committed.

## What they measure

| Benchmark | Code path | File |
| :--- | :--- | :--- |
| `probe_file / mkv` | `caramel_probe::probe_file`: everything a scan reads from an MKV (EBML header, tracks, duration, Cues) | 10 min, 320×240 H.264 + AAC, MKV |
| `probe_file / mp4` | The same for MP4 (`moov` box) | Same content, MP4 |
| `hls segment 30, cold session` | `caramel_streamer::serve_hls_segment`: opens the file, finds segment 30 (about 2 minutes in; segments target 4 seconds) through the Cues, remuxes it to fragmented MP4. The video is copied, never re-encoded | 10 min, 1280×720 H.264 + AAC + SRT, MKV |
| `srt cues, 5-minute window` | `caramel_streamer::subtitles::read_text_subtitle_cues` for minutes 2 to 7 of the SRT track | Same file |

The files sit in the operating system's cache after the first iteration: these numbers measure Caramel's own work (parsing, remuxing), not the disk. On a NAS with spinning disks, reading from the disk usually dominates.

## Results

Measured on 2026-12-10 on that day's `alpha` (before this page was added), Rust 1.99.1, release profile (`cargo bench`).
Machine: cloud VM, 4 vCPU Intel Xeon @ 2.30 GHz, Linux.

| Benchmark | Median time |
| :--- | ---: |
| `probe_file / mkv` | 39 µs |
| `probe_file / mp4` | 8.7 µs |
| `hls segment 30, cold session` | 0.98 ms |
| `srt cues, 5-minute window` | 0.38 ms |

In plain words: reading the headers of a film takes well under a millisecond of processor time, and a 4-second piece of a 720p film is ready to stream in about a millisecond.

## Adding a benchmark

Put it in `crates/<crate>/benches/`, declare it in that crate's `Cargo.toml` with `harness = false`, build its input files at run time (never commit media), and add a line to the tables above with the machine you measured on.
