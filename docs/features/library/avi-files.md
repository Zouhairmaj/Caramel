---
name: AVI files
category: library
audience: user
status: beta
verified: tests
since: 0.6.0-beta.2
tickets: [CAR-105, CAR-264]
docs: https://caramel.video/docs/formats
depends_on: [media-probe]
related: [ts-m2ts-files, library-folders]
platforms: [web app, Jellyfin apps, server]
---

# AVI files

## In one line

Old DivX and Xvid films (`.avi`, `.divx`) are added to the library with their tracks and length, and sent as they are to the apps that play them; the web player says it cannot.

## What it does

A scan reads AVI files: the film or episode shows up with its picture size, its length, its video codec (MPEG-4 of DivX and Xvid, the older DivX 3, H.264, Motion JPEG…) and its audio tracks (MP3, Dolby Digital, Dolby Digital Plus, DTS, PCM, WMA…) with their channels and the names the file gives them. A subtitle file next to the film is found as for any other film.

An unfinished download or a file without its index stays in the library: a cut film has the length of the part that is there.

The Jellyfin apps get the file as it is, announced as `avi` with its real codecs. The film page says "Limited browser playback", and the web player shows a message instead of a black screen: browsers do not read AVI, and the server does not convert it yet. When a title also has a version in another format, that one is picked.

Before this, the scan saw these files but could not read them, and left them out. They are added by the next scan.

## How it works

`crates/caramel-probe/src/avi.rs` walks the RIFF chunks of the headers: `avih`, then `strh`, `strf` and `strn` for each stream, and `dmlh`, which holds the whole length of a film of more than 1 GiB (OpenDML). The four letters in the picture header and the format number in the sound header give the codecs. The first MP3, MP2, Dolby Digital or DTS frame, found among the first 512 chunks of the film, corrects the codec and the channels, which many files get wrong. The index is never read, and the reader goes from chunk to chunk without relying on the sizes the lists give themselves, so damage there does not hide a film. Track names are read as UTF-8, else as Windows-1252.

The length is that of the picture (pictures × time per picture). The sound counts only in a file without picture, because programs write the length of variable bit rate MP3 in different units. For a cut file, the length follows the share of the film that is there, from the size the `movi` list gives itself (the largest sizes, left by an unfinished capture, do not count). When the headers give no length (a capture that never finished), it is estimated from the first 4096 chunks.

`playback.rs` (`is_avi_container`) keeps AVI out of what the browser is offered: no `hlsUrl`, no `transcodeUrl`, no Night Mode sound.

## Where in the code

- `crates/caramel-probe/src/avi.rs`: the header reader (entry point: `parse_avi`).
- `crates/caramel-server/src/playback.rs` (`is_avi_container`, `playback_rank`), `dto.rs`: what the web app is told.
- `crates/caramel-server/src/jellyfin/video_profile.rs`: container name for the apps' profiles.
- `crates/caramel-streamer/src/headers.rs`: content type (`video/x-msvideo`).
- `web/src/lib/viewModel.ts` (`unplayableVideoReason`): the message of the web player.
- Tests: `crates/caramel-probe/tests/differential_ffprobe.rs`, `crates/caramel-probe/tests/probe_properties.rs`, `crates/caramel-server/tests/avi_playback_e2e.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- No playback in the web player, whatever the codecs. The pure Rust codecs Caramel uses have no MPEG-4 Part 2 (DivX, Xvid) decoder, and H.264 in AVI has no display times, which the server would have to work out from the pictures.
- An app whose profile refuses the video still gets the original file: there is no conversion to offer, and none is announced.
- No preview thumbnails on the progress bar.
- Subtitles stored inside the file (XSUB of DivX files, text streams) are not listed, nor are track languages or chapters.
- A cut film of more than 1 GiB in several parts keeps the length of the whole film.
- The sound of a camcorder capture saved as "type 1" DV, stored inside the picture stream, is not listed.
- An estimated length is only as good as the bit rate is steady.
- Dolby Digital Plus, DTS and MP3 channels come from the first frame; the channels of other sounds come from the header.
- Not tried in a real app or on a real collection.

## Verified

Automated tests only, on files written by FFmpeg. `differential_ffprobe.rs` compares nine films with ffprobe (Xvid with B-frames and variable bit rate MP3, DivX 5, DivX 3 with WMA, Dolby Digital and Dolby Digital Plus 5.1, DTS 5.1, Motion JPEG with PCM, H.264, MPEG-2), two named sound tracks, sound-only files and a film cut in half; it also checks a missing and a damaged index, a file cut inside its headers, a capture without lengths, placeholder sizes, a "type 1" DV capture and a film in several parts (hand-made headers), a track name in Windows-1252, and that a probe reads less than 16 KiB. `probe_properties.rs` feeds the reader random chunks with false sizes. `avi_playback_e2e.rs` scans a film and a cut one through the HTTP API, and reads the `PlaybackInfo` and a byte range as an app does. Not tried on ZouNAS or a real app.

## Links

- Related: [TS and M2TS files](ts-m2ts-files.md), [Library folders and automatic rescan](library-folders.md)
- Depends on: [MKV, MP4, TS and AVI reader (probe)](../engine/media-probe.md)
