---
name: AV1 and VP9 without conversion
category: playback
audience: user
status: stable
verified: tests
since: 0.3.0-beta.2
tickets: [CAR-18, CAR-103]
docs: 
depends_on: [fmp4-hls-writer]
related: []
platforms: [web app, Jellyfin apps]
---

# AV1 and VP9 without conversion

## In one line

AV1 and VP9 films play as they are when the device can decode them, with a clear message when it cannot.

## What it does

AV1 and VP9 in MKV or MP4 go through the same remux as HEVC and H.264; WebM plays directly, except when another audio track than the first is picked: it then goes through the remux too, with that sound converted. When the browser cannot decode them, the player says why instead of showing a black screen. If a film has both an H.264/HEVC version and an AV1 one, the H.264/HEVC one is preferred.

## How it works

`av01` + `av1C` and `vp09` + `vpcC` entries (`vpcC` rebuilt from the header of the first VP9 key frame: profile, bit depth, subsampling, colour space), exact RFC 6381 `CODECS` strings (`crates/caramel-streamer/src/remux/av1_vp9.rs`, `fmp4.rs`, `hls.rs`, `mp4_reader.rs`); tests `tests/av1_vp9_hls.rs` (AV1 8/10-bit, VP9 profile 0/2, each segment decoded by `ffmpeg`); web player: `unplayableVideoReason` tests `MediaSource.isTypeSupported` and shows the reason instead of a black screen (`web/src/lib/viewModel.ts`, `PlayerPage.tsx`); an H.264/HEVC version stays preferred when a film has both (`playback::hls_rank`)

## Where in the code

- `crates/caramel-streamer/src/remux/av1_vp9.rs`
- `crates/caramel-streamer/src/remux/fmp4.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-streamer/src/remux/mp4_reader.rs`
- `web/src/lib/viewModel.ts`
- `web/src/routes/PlayerPage.tsx`
- Entry points: `unplayableVideoReason`
- Tests: `crates/caramel-streamer/tests/av1_vp9_hls.rs`

## Compared to Plex / Jellyfin

Plex/Jellyfin often transcode AV1/VP9 through FFmpeg; Caramel copies them as they are when the device can play them

## Limits

Older devices without AV1/VP9 decoding need the fallback conversion.

## Verified

Automated tests only: `crates/caramel-streamer/tests/av1_vp9_hls.rs`; unit tests: `crates/caramel-streamer/src/remux/av1_vp9.rs`, `crates/caramel-streamer/src/remux/fmp4.rs`, `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-streamer/src/remux/mp4_reader.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [fMP4 and HLS writer](../engine/fmp4-hls-writer.md)
