---
name: Blu-ray disc folders
category: library
audience: user
status: beta
verified: tests
since: 0.6.0-beta.1
tickets: [CAR-179, CAR-380, CAR-389]
docs: https://caramel.video/docs/libraries#name-your-files
depends_on: [ts-m2ts-files, media-probe]
related: [library-folders, disc-images]
platforms: [web app, Jellyfin apps, server]
---

# Blu-ray disc folders

## In one line

A Blu-ray copied as a folder (`BDMV`) shows up as one film, named by its folder, with the languages of its tracks, and plays like a `.m2ts` file.

## What it does

A disc copy holds dozens of stream files: the film, menus, trailers, bonuses. The scan used to skip the whole `BDMV` folder. It now reads the disc's playlists, takes the longest one as the film, and adds the stream file that plays longest in it. The film is named by the folder that holds `BDMV` (`Films/Dune (2021)/BDMV/…` is "Dune", 2021). A `.m2ts` file has no track languages; the playlist does, so the audio and subtitle tracks get them.

Some discs cut the film over several stream files, often because the theatrical and extended versions share most of them. Since 0.6.0-beta.2, such a film is one title too, and its parts play one after the other as a single file.

The film then plays as any `.m2ts` file: in the web player through the HLS remux, and as the file itself in the Jellyfin apps.

## How it works

`crates/caramel-probe/src/bluray.rs` reads `BDMV/PLAYLIST/*.mpls` (the layout `libbluray` reads: play items with their clip, start and end on a 45 kHz clock, and the stream table with a language per PID). The longest playlist wins, as `libbluray` and FFmpeg pick it: playlists that play one clip three times or more (looping menus, and the decoys some discs add to hide the film) are left out, and on a tie the one with fewer items, then the first name, wins. Its clip with the most playing time is the film. When more than a minute of the playlist is in other clips, the film is cut over several stream files (`CAR-380`, `CAR-389`): the title's file is then the playlist itself, and `crates/caramel-probe/src/disc_film.rs` reads it as one `.m2ts`, the bytes of the clips end to end. Every clip has its own clock, so the reader moves the times written in its packets (PCR, PTS, DTS) to where the playlist plays it; packets keep their size and place, so the probe, the HLS remux, the subtitles and Direct Play by byte ranges work as on one file, and nothing is written to disk. Clips at both ends with other streams than the film (a studio logo) are left out when they last a minute at most; longer ones could be a part of the film, so the disc is refused. The subtitle tracks are those of all the clips: the ones that start in a later clip are not in the table of the first, so they are taken from the playlist (`DiscFilm::add_later_subtitles`). When the clips cannot be joined, the longest plays alone if it holds 90 % of the playlist or more, with a line in the server log; otherwise the disc is left out of the library and the scan says why in the log, rather than playing a part of the film. The first 2,000 playlists by name are read, at most 1 MiB each, keeping only the best one so far in memory; every field read is bounded by the file and by the lengths it declares. Symbolic links inside the disc folder are not followed.

The scanner's folder walk yields a `BDMV` folder without walking into it, and adds the film's stream file, or its playlist when the film is cut over several (`crates/caramel-scanner/src/scanner.rs`); that film is probed again when one of its stream files or its playlist changes. When no playlist can be read, or the film cannot be probed, what was found under the folder before is kept, with its watch history, as for an unplugged disk. The file name parser names a `BDMV/STREAM/<clip>.m2ts` or `BDMV/PLAYLIST/<name>.mpls` file by the folder above `BDMV` (`parser.rs`). The probe gives the film's stream file the languages of the film's playlist, by the same rule (`crates/caramel-probe/src/lib.rs`). A library folder that is itself a `BDMV` folder is refused with a scan error asking for the folder above it.

## Where in the code

- `crates/caramel-probe/src/bluray.rs`: playlists, main title, languages by PID; the same code serves disc images (`Disc`).
- `crates/caramel-probe/src/disc_film.rs` (`DiscFilm`, `DiscReader`, `MediaReader`, `media_stat`): a film cut over several clips, read as one file.
- `crates/caramel-streamer/src/stream.rs` (`BodySource::Disc`): its Direct Play.
- `crates/caramel-probe/src/lib.rs` (`probe_file`): languages of a disc's stream file.
- `crates/caramel-scanner/src/scanner.rs` (`library_walker`, `walk_library_files`, `count_video_files`): one film per `BDMV` folder.
- `crates/caramel-scanner/src/parser.rs` (`parse_media_path`): the film's name from the disc folder.

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- A film cut over several stream files is not added (or only its longest clip plays, when it holds 90 % of the film or more), and the scan reports it in the server log, when its playlist plays only a part of a clip (more than 10 s left out at the start or end of the film, or a quarter of a second between two clips), when its clips do not hold the same picture and sound tracks (a clip of more than a minute with other tracks at the start or end counts too), when a clip's clock restarts inside, or when a clip or its information file (`CLIPINF`) is missing. In Direct Play, how smoothly an app goes from one part to the next depends on the app. Short clips around the film (a studio logo, a minute at most at each end) are skipped and the film plays.
- Two clips of a cut film that overlap by up to a quarter of a second are both sent whole: the extra pictures are not trimmed. Tried with clips that follow each other exactly only.
- In Direct Play, an app reads the tracks in the table of the first clip, so it may show a subtitle track that starts in a later clip only once it gets there, or not at all.
- A cut film has no file hash to search online subtitles with; the search by title works.
- The length shown is read from the stream files, not from the playlist.
- A TV series disc (several episodes in one `BDMV` folder) is taken for one film: only its longest playlist is added.
- Discs that hide the film in other ways than looping playlists can still give the wrong playlist, as they can in FFmpeg.
- No disc menus, no chapters from the playlist, no choice of edition or angle.
- A disc copied straight into the library folder (no folder above `BDMV`) has no name to read and is left out; a library folder that is the `BDMV` folder itself is refused.
- DVD folders (`VIDEO_TS`) are not read. Disc images have their page: [Blu-ray disc images](disc-images.md).
- Everything the [TS and M2TS files](ts-m2ts-files.md) page lists for `.m2ts` files applies.

## Verified

Automated tests only: unit tests in `bluray.rs` (a playlist's items and stream languages; cut and foreign files give no playlist and never panic; the longest clip of a playlist; the longest playlist of a disc; missing clip; lower-case folders), `crates/caramel-probe/tests/bluray_disc.rs` (an FFmpeg-written `.m2ts` in a disc folder gets the languages of its playlist, matched by the PIDs ffprobe reads; the same file outside a disc has none), `crates/caramel-scanner/tests/bluray_scan.rs` (a disc copy next to a film: one film named by its folder, its menu clip left out, its languages stored; a rescan changes nothing; playlists gone, the film is kept), parser tests in `parser.rs`. Split films: `crates/caramel-probe/tests/bluray_split.rs` (three FFmpeg-written clips with unrelated clocks: `ffprobe` finds every picture 1/24 s apart in the joined bytes, across both joins; the bytes at an offset do not depend on where the reading starts; what cannot be joined is refused, linked files are not followed; a subtitle track that starts in a later clip is listed; a changed playlist changes the date of the film; the last 10 minutes of a 120-minute film in a second clip are kept), `crates/caramel-streamer/tests/ts_subtitles.rs` (the subtitles of the second clip, at their time in the film), `bluray_scan.rs` (one film, probed again when one of its clips changes), `crates/caramel-server/tests/ts_playback_e2e.rs` (its HLS stream holds all the pictures and the whole sound; byte ranges in Direct Play). Differential test against FFmpeg (`caramel_takes_the_playlist_ffmpeg_selects` in `bluray_disc.rs`): fake complete discs (`index.bdmv`, `MovieObject.bdmv`, playlists with marks, clip information, written by `crates/caramel-probe/tests/support/bluray_disc.rs`) read by `ffprobe bluray:` (libbluray 1.3.4, FFmpeg 6.1): five discs (menu and trailer, a looping decoy, the film played twice, a logo before the film, the film on a high playlist number), the playlist Caramel takes is the one FFmpeg selects, with the same length, and every playlist FFmpeg lists has the length Caramel reads. Skipped where FFmpeg has no `bluray` input (Homebrew). More unit and scan tests: decoys, split films reported, symbolic links not followed, a library folder that is a `BDMV` folder. Not tried on ZouNAS or a real disc.

## Links

- Depends on: [TS and M2TS files](ts-m2ts-files.md), [MKV, MP4, TS and AVI reader (probe)](../engine/media-probe.md)
- Related: [Library folders and automatic rescan](library-folders.md), [Blu-ray disc images](disc-images.md)
