---
name: MKV/MP4 → HLS remux without re-encoding
category: playback
audience: user
status: stable
verified: tests
since: 0.1.0-beta.2
tickets: [CAR-102, CAR-387, CAR-388]
docs: https://caramel.video/docs/formats
depends_on: [fmp4-hls-writer, mkv-reader, playback-decision]
related: []
platforms: [web app, Jellyfin apps]
---

# MKV/MP4 → HLS remux without re-encoding

## In one line

Films a browser or TV cannot open as they are play over HLS, with the video copied, never re-encoded, and no FFmpeg.

## What it does

A film in MKV (or a TV recording in TS / M2TS, `CAR-104`) plays in Chrome, Safari or a TV app: Caramel repackages it on the fly into small HLS pieces (fMP4) that the device understands. The picture is the original one, bit for bit, except for an MPEG-2 TV recording, whose picture is converted to H.264 (no browser plays MPEG-2).

AAC and Dolby Digital sound is copied. When a film has none of these, its FLAC, ALAC, Opus, Vorbis, MP3 or PCM track is converted to Opus, like DTS and TrueHD; before 0.6.0-beta.2 such an MKV played without sound (`CAR-387`). A video filmed with a phone held upright stays upright.

An MP4, M4V or MOV plays directly, but Chrome plays its ALAC sound silent, and PCM sound in 64-bit floats, big-endian 32 bits or signed 8 bits not at all: there the file goes through HLS and that sound is converted to Opus (`CAR-388`), also when the file holds sound only. Safari keeps playing ALAC from the file.

## How it works

Pure Rust remuxer (HEVC, H.264), zero FFmpeg (`crates/caramel-streamer/src/remux/hls.rs`, `fmp4.rs`). `MkvCodec::needs_opus_conversion` lists the sounds converted, `playback::browsers_need_conversion` those Chrome and Edge do not play from an MP4 (`needsConversion` on the audio track). What a QuickTime file says of its PCM sound (`sowt`, `twos`, `in24`, `lpcm`…: bits, byte order, channel order) is read in one place, `crates/caramel-probe/src/pcm.rs`, for the name shown and for the conversion. The MP4 reader puts PCM samples together in blocks of 4,096. The turn of a phone video is read from the MP4 track header (`quarter_turns`, `mp4_reader.rs`) and written in the init piece.

## Where in the code

- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-streamer/src/remux/fmp4.rs`
- `crates/caramel-streamer/src/remux/mp4_reader.rs`
- `crates/caramel-probe/src/pcm.rs`
- `crates/caramel-streamer/src/remux/ts_reader.rs`: frames of TS / M2TS recordings ([TS and M2TS files](../library/ts-m2ts-files.md))

## Compared to Plex / Jellyfin

Plex/Jellyfin call FFmpeg for every remux, use CPU/RAM and write temporary files to disk

## Limits

Only the container changes: if the device cannot decode the codec itself (HEVC in Firefox, MPEG-2), the fallback conversion takes over. A copied track (AAC, Dolby Digital) is picked before one to convert, even when the file marks the other as its default. Opus from an MKV is encoded again, not copied. Not tried with files from a real phone. PCM sound in a MOV was tried in Chromium only: Firefox and Safari may not play every kind Chrome does. An `lpcm` track with padded or separate channels is not converted. The 7.1 of ALAC (a front pair where films have a back pair) comes out as 5.1.

## Verified

Automated tests only: `crates/caramel-streamer/tests/aac_flac_hls.rs` (FLAC, Opus, Vorbis, MP2, MP3 and PCM come out as Opus, without a gap between pieces; FLAC and PCM kept lossless are the same samples as the source to the end), `crates/caramel-streamer/tests/quicktime_sound_hls.rs` (ALAC and every PCM kind of a MOV: the same samples as FFmpeg, at 5.1, at other sample rates and after a jump), `crates/caramel-streamer/tests/phone_video_hls.rs` (an upright `.mov` with AAC sound); unit tests: `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-streamer/src/remux/fmp4.rs`. ALAC in an `.m4v` and 64-bit float PCM in a `.mov` were also played in Chromium 159 against a local server, and the decoded sound measured (2026-12-24). Not tried on a real device as part of this catalog.

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md), [MKV block reader with its index](../engine/mkv-reader.md), [Playback decision](../engine/playback-decision.md)
