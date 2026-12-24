---
name: TS and M2TS files
category: library
audience: user
status: beta
verified: tests
since: 0.6.0-beta.1
tickets: [CAR-104, CAR-379, CAR-378]
docs: https://caramel.video/docs/formats
depends_on: [media-probe, hls-remux]
related: [library-folders, tv-recording-subtitles]
platforms: [web app, Jellyfin apps, server]
---

# TS and M2TS files

## In one line

TV recordings and camcorder clips (`.ts`, `.mts`) and Blu-ray streams (`.m2ts`) are added to the library with their tracks, languages and length, and play in the web player.

## What it does

A scan now reads MPEG transport streams like MKV and MP4 files: the film or episode shows up with its video size and HDR, its audio tracks (AAC, MP2/MP3, Dolby Digital, Dolby Digital Plus, DTS, TrueHD, Blu-ray PCM) with their channels and languages, and its subtitle tracks (Blu-ray PGS, DVB, teletext). Apps that play TS files themselves, as Infuse and Kodi do, get the file as is.

Browsers do not read TS, so the web player gets the recording repackaged over HLS, like an MKV: the picture is copied, and the sound is copied too or converted to Opus when the browser cannot play it (Dolby Digital in Chrome, DTS, the MP2 sound of most DVB channels, MP3, and the uncompressed LPCM sound of some Blu-rays). The AAC sound of HD channels in DVB-T2 (LATM) is copied like any AAC. A Blu-ray TrueHD track plays as its Dolby Digital core, so it comes after the tracks played as is when Caramel picks the default sound. An MPEG-2 recording (most DVB TV channels) is converted to H.264 like a DVD rip. The audio menu switches between the recording's languages, and the subtitles stored in the recording are shown too: see [Subtitles inside TV recordings and Blu-ray streams](../subtitles/tv-recording-subtitles.md).

Before this, the scan saw these files but could not read them, and left them out.

## How it works

The probe reads the program tables at the start of the file, the first bytes of each stream for the picture size and the channels, and the last timestamps from the end of the file for the length: at most 16 MiB from the start and 4 MiB from the end, whatever the file size (`crates/caramel-probe/src/ts.rs`, `es.rs`). The clock of a recording comes back to 0 after 26.5 hours, so the last time of a recording of more than 13 hours looks like that of one whose clock went back: up to 1 MiB at a quarter, half and three quarters of the file then tell them apart. When a title also has an MKV or MP4 that plays as well, that one is picked before the recording. The Jellyfin apps see the container as `ts`.

For the web player, `crates/caramel-streamer/src/remux/ts_reader.rs` turns the recording into the frames the HLS remuxer already writes for MKV and MP4. A TS file has no index, so the player's timeline is a grid of one-second steps, and the reader finds the place of a step by guessing from the file size and the timestamps it reads, closing in on it (at most 24 guesses, each place it learns kept for the next piece). Each piece holds the pictures from the last key frame at or before its start to the last key frame at or before its end, so pieces read in any order join without a missing or doubled picture. H.264 and HEVC are rewritten from start codes to the length-prefixed form of MP4; AAC loses its ADTS headers; Dolby Digital Plus keeps its 7.1 extension; a Blu-ray TrueHD track gives its Dolby Digital core frames.

AAC in LATM is packed with its settings sent only now and then, and its frames do not start on a whole byte: `crates/caramel-probe/src/latm.rs` reads the settings and moves the frames back to whole bytes, giving the same bytes AAC in ADTS or MP4 has. A Blu-ray LPCM frame has its channels in Blu-ray order and an extra silent channel when their number is odd: the reader puts them in the usual order (a single surround goes to both sides at half its power each, 7.0 plays as 7.1 with a silent LFE); every other sample is kept as it is.

## Where in the code

- `crates/caramel-probe/src/ts.rs`: packets, program tables, timestamps, stream types.
- `crates/caramel-probe/src/es.rs`: H.264, HEVC, MPEG-2 and VC-1 sequence headers; AAC, AC-3, MPEG audio, DTS, TrueHD and Blu-ray PCM frame headers.
- `crates/caramel-probe/src/latm.rs`: AAC in LATM / LOAS (settings and access units).
- `crates/caramel-streamer/src/remux/ts_reader.rs`: frames for the HLS remux (placing a time in the file, PES reassembly, audio frame splitting).
- `crates/caramel-streamer/src/remux/hls.rs`: `SourceIndex::Ts`, the TS source of the HLS sessions.
- `crates/caramel-server/src/playback.rs` (`is_transport_stream`, `is_ts_remux_audio_codec`, `ts_default_audio_track`, `playback_rank`: which version of a title plays), `dto.rs`: `hlsUrl` and `transcodeUrl` for TS files, the subtitle and sound formats the server does not read left out.
- `crates/caramel-streamer/src/remux/audio_transcode.rs`: MPEG audio and LPCM decoded by Symphonia, then converted to Opus.
- `web/src/lib/viewModel.ts` (`isRemuxedContainer`): the web player picks HLS for TS like for MKV.
- `crates/caramel-server/src/jellyfin/dto.rs`, `jellyfin/video_profile.rs`: container name for the apps.

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- Web player: LATM sound with several programs or layers, 960-sample frames or a channel layout outside the standard list is not played: that track is left out of the audio menu, and a recording with no other sound plays without sound. A channel that changes its AAC layout in the middle of a recording keeps the first one's settings.
- A piece fails, rather than showing pictures of another time, when the recording has no key frame from a few seconds before it to 10 s after it, or when the reading would pass 1 GiB before reaching it.
- Web player: a clock restart in the middle of a recording (a cut between two programs) breaks seeking past it, and a recording whose key frames are further apart than a piece (about 4 s) gives pieces without pictures.
- The Jellyfin apps get the file as is, or the H.264 conversion over HLS when their device profile refuses the video (an MPEG-2 recording on most TV apps), with any sound the web player plays; never the remux with the original picture.
- A TrueHD track plays as its Dolby Digital core in the web player: the lossless TrueHD sound is not served.
- A recording of more than about 25 hours has no length up to 26.5 hours, and a wrong one past that (a 28-hour file shows about 1 h 30, as in ffprobe): the clock has come back to 0. A recording of more than 13 hours also has no length when a quarter of the file holds more than half of its time (a very uneven bit rate).
- A file already in the library is read again only when it changes: a recording of more than 13 hours added by an older version keeps its missing length until then.
- A recording whose length cannot be read (as above, or one timestamp only) does not play in the web player, so another version of the title is picked when there is one. If such a file is renamed, its title loses its watch history: size and length together tell that a file is the same one.
- Blu-ray stream types (DTS-HD, TrueHD, PGS…) count only in 192-byte `.m2ts` packets or under an `HDMV` registration, as in FFmpeg: elsewhere the same numbers mean other things, such as the SCTE-35 cues of cable recordings.
- A Blu-ray `BDMV` folder is one film, read from its playlists: see [Blu-ray disc folders](blu-ray-folders.md).
- Only the first program of a multi-program recording is read.
- Blu-ray `.m2ts` files rarely carry track languages: inside a disc folder, they come from its playlists; a loose `.m2ts` has none.
- The channels of a DTS-HD track are those of its DTS core; a 3D Blu-ray's second view is left out.
- No chapters. The length comes from the first and last timestamps: a clock restart in the middle of a recording gives a wrong or missing length, as in ffprobe.
- A PES header split over two packets is read by the scan at the start of the file only: elsewhere the picture or sound it starts is skipped.

## Verified

Automated tests only. Web playback: `crates/caramel-streamer/tests/ts_hls.rs` (an FFmpeg-written recording with B-frames, AAC and Dolby Digital 5.1 comes out with all 300 pictures and its sound; the track picked in the audio menu is served; pieces read out of order are the same bytes as in order; an HEVC `.m2ts` with Dolby Digital Plus; an MPEG-2 recording converted to H.264 with all 150 pictures; an MP2-only and an MP3-only recording, at 48 and 24 kHz, come out with Opus sound over their whole length; 5.1 AAC in LATM decodes to the same samples as the same AAC in ADTS; Blu-ray LPCM in mono, stereo, 5.1, 7.0 and 7.1, 16 and 24 bits, comes out of the lossless output with every sample FFmpeg reads, in the same channel), unit tests in `ts_reader.rs` (a piece placed by guessing holds exactly the frames of a full read; TrueHD gives its AC-3 core only; a recording without key frames fails a piece after reading less than three quarters of the file; a piece past the read limit fails instead of giving earlier frames; pieces that end after the last picture, when the sound runs longer, repeat none of it; the sound read alone runs to the end of a 24 MB recording; the H.264 track is played before an MPEG-2 one; the AC-3 core of a TrueHD track comes after an AAC track; a window past 13 hours gives the right pictures), `crates/caramel-server/tests/ts_playback_e2e.rs` (a scanned `.ts` through the HTTP API), unit test in `playback.rs` (the recording is picked only when it plays better than the other version, never without a length). Scan: `crates/caramel-probe/tests/differential_ffprobe.rs` (FFmpeg-written `.ts` and `.m2ts` compared with ffprobe: H.264, HEVC HDR10, MPEG-2, interlaced 1080 lines, AAC, AAC in LATM, AC-3 5.1, E-AC-3, MP2, MP3, DTS, TrueHD, languages, length; a file over 30 MB read in under 6 MiB; a 14-hour recording has its length, and one whose clock went back has none; chroma format and bit depths of H.264 4:2:0 8-bit and 4:2:2 10-bit, HEVC 4:2:0 10-bit and 4:4:4 8-bit against ffprobe's `pix_fmt`; an HEVC header cut after its size keeps the size); unit tests in `ts.rs` (a PES header split over two packets; a sequence header counts once whole), `es.rs` and `latm.rs`, and in `ts_reader.rs` and `audio_transcode.rs` for MPEG audio Layer I (Layer I and HE-AAC settings are tested on hand-made data only). Not tried on ZouNAS or a real app.

## Links

- Related: [Library folders and automatic rescan](../library/library-folders.md), [Subtitles inside TV recordings and Blu-ray streams](../subtitles/tv-recording-subtitles.md)
- Depends on: [MKV, MP4, TS and AVI reader (probe)](../engine/media-probe.md), [MKV/MP4 → HLS remux without re-encoding](../playback/hls-remux.md)
