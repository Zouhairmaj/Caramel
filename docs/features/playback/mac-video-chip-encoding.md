---
name: Conversion on the Mac's video chip
category: playback
audience: user
status: beta
verified: tests
since: 0.5.0-beta.3
tickets: [CAR-171, CAR-323]
docs: 
depends_on: [video-conversion-pipeline]
related: [fallback-video-conversion, conversion-for-jellyfin-apps, hdr-to-sdr, gpu-conversion, linux-video-chip-encoding, unplayable-reason]
platforms: [Mac]
---

# Conversion on the Mac's video chip

## In one line

On a Mac, converted video is encoded by the video chip: about twice as fast, far less CPU, and 1080p stays 1080p.

## What it does

Nothing to set up: the first conversion on a Mac checks for the hardware encoder (it encodes one test picture) and uses it. The playback log names the encoder used. If the chip stops answering, the conversion goes on in software instead of waiting forever.

## How it works

New `caramel-hwcodec` crate (the only crate besides the Swift menu bridge with `unsafe`, every block with a SAFETY comment): `VTCompressionSession` H.264 High, hardware encoder required, real time, no B-frames, first picture forced IDR, bitrate 0.1 bit per pixel, colour tags passed on; NV12 `CVPixelBuffer` per picture, NAL units and `avcC` copied from the `CMSampleBuffer` (`crates/caramel-hwcodec/src/videotoolbox.rs`). The pure Rust decode, scale, deinterlace and tone mapping stay as they are; `video_transcode.rs` picks the chip when an encoder opens (checked once, on the first conversion, not at start-up) and keeps `craft-video` otherwise; `CARAMEL_TRANSCODE_HW=0` turns it off; the choice holds for the whole film (the init segment fixes the `avcC`, and the size). The session runs on its own thread behind a watchdog (`crates/caramel-hwcodec/src/watchdog.rs`, `CAR-323`): VideoToolbox has no time limit, and on GitHub's macOS virtual machine it opened a session and then never finished a picture, so every call (open, picture, flush) now gives up after 15 s with `HwError::NoAnswer`; the encoder is lost, its thread left behind, and no new chip encoder opens until Caramel restarts. Detection encodes one 640×360 grey picture, so such a chip is reported as unusable before any film. A segment whose chip encoder fails (open, picture or flush) is written again by `craft-video` at the same size, with its SPS and PPS in-band (`VideoTranscoder::transcode_segment`). With the chip, sources up to 1080p keep 1080p (`HARDWARE_MAX_HEIGHT`); 4K stays at 720p. The playback log names the encoder (`video_encoder`). Tests: `caramel-hwcodec` (IDR then P pictures in order, the same `avcC` from two encoders, the test picture of detection; the watchdog with a fake session that never answers; a stuck chip is not used again), `video_transcode.rs` (a segment whose chip fails comes out in software), `tests/video_transcode_hls.rs` on the Mac. Measured on an M1 iMac (release, 60 s excerpts): HEVC 1080p → 720p 3.9x → 7.7x real time, → 1080p 2.5x → 7.6x with 3.6x less CPU; 4K HDR → 720p 1.3x → 1.5x (decoding is the limit)

## Where in the code

- `crates/caramel-hwcodec/src/videotoolbox.rs`
- `crates/caramel-hwcodec/src/watchdog.rs`
- `crates/caramel-streamer/src/remux/video_transcode.rs`
- Entry points: `VTCompressionSession`, `CVPixelBuffer`, `CMSampleBuffer`, `video_encoder`
- Tests: `crates/caramel-streamer/tests/video_transcode_hls.rs`
- Environment: `CARAMEL_TRANSCODE_HW`

## Compared to Plex / Jellyfin

Plex (Plex Pass) and Jellyfin call FFmpeg with VideoToolbox; Caramel talks to VideoToolbox directly from the same binary, no FFmpeg

## Limits

Decoding is still software, so 4K stays at 720p and is limited by HEVC decoding. A chip that stops answering costs 15 s to each segment already waiting on it, then the film goes on in software at the chip's size (slower: a 1080p segment in software may not keep up on a small Mac); Caramel uses the chip again only after a restart. The playback log still names the chip for that film. The switch in Settings › Playback ([Hardware found, in Settings](../web-app/hardware-card.md)) or `CARAMEL_TRANSCODE_HW=0` turns it off. Linux, Windows, Docker and Intel Synology models have their own experimental chip encoding (see the related pages and [Windows](windows-video-chip-encoding.md)).

## Verified

Automated tests only: `crates/caramel-streamer/tests/video_transcode_hls.rs`; unit tests: `crates/caramel-hwcodec/src/videotoolbox.rs`, `crates/caramel-hwcodec/src/watchdog.rs`, `crates/caramel-streamer/src/remux/video_transcode.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Video conversion pipeline](../engine/video-conversion-pipeline.md)
- Related: [Fallback video conversion to H.264, without FFmpeg](../playback/fallback-video-conversion.md), [Video conversion for Jellyfin apps](../playback/conversion-for-jellyfin-apps.md), [HDR → SDR with true colours](../picture-hdr/hdr-to-sdr.md), [Conversion on PC and NAS video chips](../playback/gpu-conversion.md), [Conversion on NVIDIA, Intel and AMD video chips (Linux, Docker)](../playback/linux-video-chip-encoding.md), [A clear reason when a film cannot play](../playback/unplayable-reason.md)
