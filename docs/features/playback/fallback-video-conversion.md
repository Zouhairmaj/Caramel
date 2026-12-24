---
name: Fallback video conversion to H.264, without FFmpeg
category: playback
audience: user
status: stable
verified: tests
since: 0.3.0-beta.2
tickets: [CAR-18, CAR-102, CAR-388]
docs: https://caramel.video/docs/formats
depends_on: [video-conversion-pipeline, playback-decision]
related: [mac-video-chip-encoding, conversion-for-jellyfin-apps, hdr-to-sdr, gpu-conversion, unplayable-reason]
platforms: [web app]
---

# Fallback video conversion to H.264, without FFmpeg

## In one line

When a device cannot decode a film's video (DVD MPEG-2, ProRes, 10-bit H.264, HEVC in Firefox…), Caramel converts it to H.264 on the fly.

## What it does

The web player converts at once if the browser cannot play the format, or switches automatically after a decoding error, or when the browser plays the sound of a file without its picture (an iPhone `.mov` in HEVC, a camera `.mov` in ProRes), at the same position. A VP8 WebM plays as it is, and is converted only when the viewer picks another audio track than its first. A video filmed upright stays upright. One conversion runs at a time; a waiting request leaves the queue when the player closes.

## How it works

Decoding with `craft-video` (storytold/craft-libs, pinned commit; ProRes from `.mov` and MKV, VP8 from WebM and MKV, `CAR-388`) and `rust_h264` for 10-bit H.264, light deinterlacing, square pixels, SIMD scaling with `fast_image_resize`, `craft-video` H.264 High encoder (speed preset, CRF 23, one IDR per segment) frame by frame (one conversion at a time; a waiting request opens no file and leaves the queue as soon as the player moves elsewhere or closes, and a running conversion stops at the next frame) (`crates/caramel-streamer/src/remux/video_transcode.rs`, `hls.rs`); `?video=h264` + `transcodeUrl` (`crates/caramel-server/src/routes/hls.rs`, `dto.rs`, also on the Jellyfin routes); size capped at 720p (PC/Mac) or 480p (ARM NAS), set with `CARAMEL_TRANSCODE_MAX_HEIGHT`; conversion refused by the server itself (400) for Dolby Vision Profile 5 and, on an ARM NAS, above 1080p (the memory of a 1 GB NAS is not enough), even if the `?video=h264` address is typed by hand (`playback::video_transcode_refusal`); web player: converts right away if the browser cannot play the format, otherwise switches automatically after a decoding error, at the same position (`web/src/lib/viewModel.ts`, `PlayerPage.tsx`); tests `tests/video_transcode_hls.rs` (each frame comes out once, decoded by `ffmpeg`) and `video_transcode_e2e.rs`; measured on a 4 vCPU Xeon: DVD → 480p 4.6x real time, 10-bit HEVC 1080p → 720p 1.8x

## Where in the code

- `crates/caramel-streamer/src/remux/video_transcode.rs`
- `crates/caramel-server/src/routes/hls.rs`
- `crates/caramel-server/src/dto.rs`
- `web/src/lib/viewModel.ts`
- `web/src/routes/PlayerPage.tsx`
- Entry points: `transcodeUrl`, `playback::video_transcode_refusal`
- Tests: `crates/caramel-streamer/tests/video_transcode_hls.rs`, `crates/caramel-server/tests/video_transcode_e2e.rs`
- Environment: `CARAMEL_TRANSCODE_MAX_HEIGHT`

## Compared to Plex / Jellyfin

Plex/Jellyfin start FFmpeg (an external ~80 MB binary); Caramel stays a single binary

## Limits

The speed of ProRes has not been measured on a NAS, where its large files may stutter; a ProRes stream is cut in pieces of 2 seconds at most, since each frame weighs megabytes. MPEG-2 and VP8 are not read from an MP4. Capped at 720p on a computer and 480p on an ARM NAS (`CARAMEL_TRANSCODE_MAX_HEIGHT`). Refused for Dolby Vision Profile 5 and above 1080p on an ARM NAS. Slow on a DS223j (about 0.7× real time at 480p, so it can stutter there). No NVIDIA, Intel or AMD video chip yet.

## Verified

Automated tests only: `crates/caramel-streamer/tests/video_transcode_hls.rs`, `crates/caramel-server/tests/video_transcode_e2e.rs`, `crates/caramel-streamer/tests/phone_video_hls.rs`; unit tests: `crates/caramel-streamer/src/remux/video_transcode.rs`, `crates/caramel-server/src/dto.rs`, `web/src/lib/viewModel.test.ts`. The rule for a file that plays its sound over a black picture (`pictureIsMissing`) has a unit test; the switch itself was tried by hand in Chromium with an HEVC `.mov`. A ProRes `.mov` was also played in Chromium 159 against a local server (2026-12-24). Not tried on a real device as part of this catalog.

## Links

- Depends on: [Video conversion pipeline](../engine/video-conversion-pipeline.md), [Playback decision](../engine/playback-decision.md)
- Related: [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [Video conversion for Jellyfin apps](../playback/conversion-for-jellyfin-apps.md), [HDR → SDR with true colours](../picture-hdr/hdr-to-sdr.md), [Conversion on PC and NAS video chips](../playback/gpu-conversion.md), [A clear reason when a film cannot play](../playback/unplayable-reason.md)
