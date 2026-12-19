---
name: TS and M2TS files
category: library
audience: user
status: beta
verified: tests
since: 0.6.0-beta.1
tickets: [CAR-104]
docs: https://caramel.video/docs/formats
depends_on: [media-probe]
related: [library-folders]
platforms: [Jellyfin apps, server]
---

# TS and M2TS files

## In one line

TV recordings and camcorder clips (`.ts`, `.mts`) and Blu-ray streams (`.m2ts`) are added to the library with their tracks, languages and length.

## What it does

A scan now reads MPEG transport streams like MKV and MP4 files: the film or episode shows up with its video size and HDR, its audio tracks (AAC, MP2/MP3, Dolby Digital, Dolby Digital Plus, DTS, TrueHD, Blu-ray PCM) with their channels and languages, and its subtitle tracks (Blu-ray PGS, DVB). Apps that play TS files themselves, as Infuse and Kodi do, get the file as is.

Before this, the scan saw these files but could not read them, and left them out.

## How it works

The probe reads the program tables at the start of the file, the first bytes of each stream for the picture size and the channels, and the last timestamps from the end of the file for the length: at most 16 MiB from the start and 4 MiB from the end, whatever the file size (`crates/caramel-probe/src/ts.rs`, `es.rs`). The Jellyfin apps see the container as `ts`.

## Where in the code

- `crates/caramel-probe/src/ts.rs`: packets, program tables, timestamps, stream types.
- `crates/caramel-probe/src/es.rs`: H.264, HEVC, MPEG-2 and VC-1 sequence headers; AAC, AC-3, MPEG audio, DTS, TrueHD and Blu-ray PCM frame headers.
- `crates/caramel-server/src/jellyfin/dto.rs`, `jellyfin/video_profile.rs`: container name for the apps.

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- The web player cannot play them yet (browsers do not read TS): it says so instead of trying, and a later change repackages them like MKV files.
- Blu-ray stream types (DTS-HD, TrueHD, PGS…) count only in 192-byte `.m2ts` packets or under an `HDMV` registration, as in FFmpeg: elsewhere the same numbers mean other things, such as the SCTE-35 cues of cable recordings.
- Files inside a Blu-ray `BDMV` folder are still skipped; reading the disc's playlists is `CAR-179`.
- Only the first program of a multi-program recording is read.
- Blu-ray `.m2ts` files rarely carry track languages (they are in the disc's playlists).
- The channels of a DTS-HD track are those of its DTS core; a 3D Blu-ray's second view is left out.
- No chapters. The length comes from the first and last timestamps: a clock restart in the middle of a recording, or a recording longer than about 13 hours, gives a wrong or missing length.
- A PES header split over two packets is skipped, which can lose a timestamp at the very start or end.

## Verified

Automated tests only: `crates/caramel-probe/tests/differential_ffprobe.rs` (FFmpeg-written `.ts` and `.m2ts` compared with ffprobe: H.264, HEVC HDR10, MPEG-2, interlaced 1080 lines, AAC, AC-3 5.1, E-AC-3, MP2, MP3, DTS, TrueHD, languages, length; a file over 30 MB read in under 6 MiB); unit tests in `ts.rs` and `es.rs`. Not tried on ZouNAS or a real app.

## Links

- Related: [Library folders and automatic rescan](../library/library-folders.md)
- Depends on: [MKV, MP4 and TS reader (probe)](../engine/media-probe.md)
