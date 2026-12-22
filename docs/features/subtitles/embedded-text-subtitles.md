---
name: Subtitles inside the MKV, fast
category: subtitles
audience: user
status: stable
verified: tests
since: 0.2.0-beta.1
tickets: [CAR-188, CAR-189, CAR-386, CAR-103]
docs: 
depends_on: [subtitle-engine, mkv-reader]
related: [external-subtitles, pgs-ass-styled, subtitle-download, subtitle-sync-offset]
platforms: [web app, Jellyfin apps]
---

# Subtitles inside the MKV, fast

## In one line

Text subtitles stored in the film (SRT, ASS/SSA, WebVTT) appear in about 2 seconds, without reading the whole film.

## What it does

Caramel jumps straight to the subtitle blocks using the file's index, with no extraction step and nothing written to disk. The WebVTT subtitles of a WebM file show too, since 0.6.0-beta.2.

## How it works

Reads through the file's cue points: the `Cues` list of an MKV made by mkvmerge or FFmpeg has one entry per subtitle block, with its place in the cluster (`CueRelativePosition`); the server goes straight to each line instead of walking through the picture and sound of the window (`MkvIndex::open_for_subtitle_track`, `read_sparse_blocks`, `crates/caramel-streamer/src/remux/mkv_reader.rs`); same path for a whole ASS track and for PGS. Cue points are only used if the file comes from mkvmerge (libmatroska) or FFmpeg (`MuxingApp`), if the list was read in full and if each entry of the track gives its place; each entry followed must lead to a block of the track carrying the same time, further in the file than anything already read, and a block of the track right behind must have its own entry. Otherwise the old block-by-block walk is used, as before; 8-entry LRU cache in memory (`crates/caramel-streamer/src/subtitles.rs`, `crates/caramel-server/src/routes/subtitles.rs`). Measured on a test server, 10 min film at 12 Mbit/s made with mkvmerge 82 and FFmpeg 6.1: a whole track read in 5 windows of 2 min, 859 to 917 MB read → 2.2 to 3.1 MB, same blocks as a walk through the whole file (`examples/subtitle_bench.rs`). On a DS223j, before: 16 to 20 s at the first start of a 4K episode; after: not measured yet. Known limits: through the cue points, a file made by FFmpeg with `-avoid_negative_ts disabled` does not return the lines placed before 0 s (FFmpeg does not index them), and an entry with a wrong time is only caught if it falls in the requested window. The fallback walk also reads the first cluster past the window, because a line can start just before the cluster holding it (`CAR-189`). The web player loads the lines two minutes at a time; the server gives a line in the window where it starts, so during the first minute of a window the player also loads the one before it: a line already on screen shows after a seek (`textWindowsAt`, `web/src/lib/subtitleRender.ts`)

## Where in the code

- `crates/caramel-streamer/src/remux/mkv_reader.rs`
- `crates/caramel-streamer/src/subtitles.rs`
- `crates/caramel-server/src/routes/subtitles.rs`
- `crates/caramel-streamer/examples/subtitle_bench.rs`
- `web/src/lib/subtitleRender.ts`, `web/src/routes/PlayerPage.tsx`
- Entry points: `CueRelativePosition`, `MkvIndex::open_for_subtitle_track`, `read_sparse_blocks`, `MuxingApp`

## Compared to Plex / Jellyfin

No `ffmpeg` started to extract subtitles, zero temporary disk writes; subtitles arrive without reading the film again

## Limits

On a DS223j the new timing is not measured yet. A few unusual files fall back to a slower read. A WebM already in the library before its subtitles were read shows them once the file changes and is scanned again.

## Verified

Automated tests only: `crates/caramel-streamer/tests/text_subtitles.rs`, `crates/caramel-probe/tests/differential_ffprobe.rs` (WebM subtitles named as `ffprobe` does); unit tests: `crates/caramel-streamer/src/remux/mkv_reader.rs`, `crates/caramel-streamer/src/subtitles.rs`, `crates/caramel-server/src/routes/subtitles.rs`, `web/src/lib/subtitleRender.test.ts`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Subtitle extraction and cache](../engine/subtitle-engine.md), [MKV block reader with its index](../engine/mkv-reader.md)
- Related: [Subtitle files next to the film](../subtitles/external-subtitles.md), [Blu-ray PGS and styled ASS subtitles](../subtitles/pgs-ass-styled.md), [Subtitle download](../subtitles/subtitle-download.md), [Subtitle timing offset](../subtitles/subtitle-sync-offset.md)
