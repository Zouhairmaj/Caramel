---
name: Blu-ray disc folders
category: library
audience: user
status: beta
verified: tests
since: 0.6.0-beta.1
tickets: [CAR-179]
docs: https://caramel.video/docs/libraries#name-your-files
depends_on: [ts-m2ts-files, media-probe]
related: [library-folders]
platforms: [web app, Jellyfin apps, server]
---

# Blu-ray disc folders

## In one line

A Blu-ray copied as a folder (`BDMV`) shows up as one film, named by its folder, with the languages of its tracks, and plays like a `.m2ts` file.

## What it does

A disc copy holds dozens of stream files: the film, menus, trailers, bonuses. The scan used to skip the whole `BDMV` folder. It now reads the disc's playlists, takes the longest one as the film, and adds the stream file that plays longest in it. The film is named by the folder that holds `BDMV` (`Films/Dune (2021)/BDMV/…` is "Dune", 2021). A `.m2ts` file has no track languages; the playlist does, so the audio and subtitle tracks get them.

The film then plays as any `.m2ts` file: in the web player through the HLS remux, and as the file itself in the Jellyfin apps.

## How it works

`crates/caramel-probe/src/bluray.rs` reads `BDMV/PLAYLIST/*.mpls` (the layout `libbluray` reads: play items with their clip, start and end on a 45 kHz clock, and the stream table with a language per PID). The longest playlist wins (fewer items, then the first name, on a tie); its clip with the most playing time is the film. At most 2,000 playlists of at most 1 MiB each are read, and every field read is bounded by the file and by the lengths it declares.

The scanner's folder walk yields a `BDMV` folder without walking into it, and adds the film's stream file (`crates/caramel-scanner/src/scanner.rs`). When no playlist can be read, what was found under the folder before is kept, as for an unplugged disk. The file name parser names a `BDMV/STREAM/<clip>.m2ts` file by the folder above `BDMV` (`parser.rs`). The probe gives the tracks of a stream file inside a disc folder the languages of the longest playlist that plays it (`crates/caramel-probe/src/lib.rs`).

## Where in the code

- `crates/caramel-probe/src/bluray.rs`: playlists, main title, languages by PID.
- `crates/caramel-probe/src/lib.rs` (`probe_file`): languages of a disc's stream file.
- `crates/caramel-scanner/src/scanner.rs` (`library_walker`, `walk_library_files`, `count_video_files`): one film per `BDMV` folder.
- `crates/caramel-scanner/src/parser.rs` (`parse_media_path`): the film's name from the disc folder.

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- Only one stream file plays: a film cut over several clips (seamless branching, some discs that hide the film among many playlists) plays its longest clip only.
- No disc menus, no chapters from the playlist, no choice of edition or angle.
- A disc copied straight into the library folder (no folder above `BDMV`) has no name to read and is left out.
- Disc images (`.iso`) and DVD folders (`VIDEO_TS`) are still not read (`CAR-106`).
- Everything the [TS and M2TS files](ts-m2ts-files.md) page lists for `.m2ts` files applies.

## Verified

Automated tests only: unit tests in `bluray.rs` (a playlist's items and stream languages; cut and foreign files give no playlist and never panic; the longest clip of a playlist; the longest playlist of a disc; missing clip; lower-case folders), `crates/caramel-probe/tests/bluray_disc.rs` (an FFmpeg-written `.m2ts` in a disc folder gets the languages of its playlist, matched by the PIDs ffprobe reads; the same file outside a disc has none), `crates/caramel-scanner/tests/bluray_scan.rs` (a disc copy next to a film: one film named by its folder, its menu clip left out, its languages stored; a rescan changes nothing; playlists gone, the film is kept), parser tests in `parser.rs`. The playlist reader is not compared with `ffprobe`, which reads discs only through `libbluray` and a complete disc structure. Not tried on ZouNAS or a real disc.

## Links

- Depends on: [TS and M2TS files](ts-m2ts-files.md), [MKV, MP4 and TS reader (probe)](../engine/media-probe.md)
- Related: [Library folders and automatic rescan](library-folders.md)
