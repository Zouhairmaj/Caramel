---
name: Video conversion pipeline
category: engine
audience: internal
status: stable
verified: tests
since: 0.3.0-beta.2
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Video conversion pipeline

## In one line

Decodes, deinterlaces, scales, tone-maps and encodes video to H.264 frame by frame, one conversion at a time.

## What it does

Behind the fallback conversion of the web player and of Jellyfin apps. Picks the Mac's hardware encoder when it is there, the pure Rust encoder elsewhere.

## How it works

`crates/caramel-streamer/src/remux/video_transcode.rs`, tone mapping in `tone_map.rs`, hardware encoding in `crates/caramel-hwcodec/src/videotoolbox.rs`; the decision to convert or refuse in `crates/caramel-server/src/playback.rs` (`video_transcode_refusal`, `transcode_video_track`). Tests `crates/caramel-streamer/tests/video_transcode_hls.rs` and `crates/caramel-server/tests/video_transcode_e2e.rs`.

## Where in the code

- `crates/caramel-streamer/src/remux/video_transcode.rs`
- `crates/caramel-streamer/src/remux/tone_map.rs`
- `crates/caramel-hwcodec/src/videotoolbox.rs`
- `crates/caramel-server/src/playback.rs`
- Entry points: `video_transcode_refusal`, `transcode_video_track`
- Tests: `crates/caramel-streamer/tests/video_transcode_hls.rs`, `crates/caramel-server/tests/video_transcode_e2e.rs`

## Limits

Software decoding limits 4K; see the user pages for sizes and refusals.

## Verified

Automated tests only: `crates/caramel-streamer/tests/video_transcode_hls.rs`, `crates/caramel-server/tests/video_transcode_e2e.rs`; unit tests: `crates/caramel-streamer/src/remux/video_transcode.rs`, `crates/caramel-streamer/src/remux/tone_map.rs`, `crates/caramel-hwcodec/src/videotoolbox.rs`, `crates/caramel-server/src/playback.rs`. Not tried on a real device as part of this catalog.
