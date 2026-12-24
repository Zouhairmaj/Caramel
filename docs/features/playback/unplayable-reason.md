---
name: A clear reason when a film cannot play
category: playback
audience: user
status: stable
verified: tests
since: 0.4.0-beta.7
tickets: [CAR-102, CAR-388]
docs: 
depends_on: [playback-decision]
related: [fallback-video-conversion, mac-video-chip-encoding, conversion-for-jellyfin-apps, hdr-to-sdr, gpu-conversion]
platforms: [web app]
---

# A clear reason when a film cannot play

## In one line

When a device cannot play a video and the server cannot convert it, the player says why, with the codec and the resolution.

## What it does

Instead of a black screen or an endless spinner, the web player names what the device lacks (for example AV1 on an old browser, or 4K above what a NAS can convert). A browser that plays the sound of a file but shows no picture (HEVC or ProRes in a `.mov`) counts as unable to play it: the player switches to the conversion, or says why it cannot. Under that message the sound stops too.

## How it works

`unplayableVideoReason` checks `MediaSource.isTypeSupported` and the server's refusal reason (`web/src/lib/viewModel.ts`, `PlayerPage.tsx`; `checkPicture` there finds a file played directly without a picture; refusals in `playback::video_transcode_refusal`, `crates/caramel-server/src/playback.rs`).

## Where in the code

- `web/src/lib/viewModel.ts`
- `web/src/routes/PlayerPage.tsx`
- `crates/caramel-server/src/playback.rs`
- Entry points: `unplayableVideoReason`, `playback::video_transcode_refusal`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Only in the web player; Jellyfin apps show their own errors. No message for a sound the browser plays silent: the sounds Chrome is known to play silent (ALAC, a few PCM kinds) are converted instead ([remux](hls-remux.md)).

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/playback.rs`, `web/src/lib/viewModel.test.ts`. The rule for a file that plays its sound over a black picture (`pictureIsMissing`; a file without any video is left alone) has a unit test; the switch itself was tried by hand in Chromium with an HEVC `.mov`. The sound stopping under the message was tried in Chromium with a ProRes `.mov` and a refusal faked in the browser (2026-12-24). Not tried on a real device as part of this catalog.

## Links

- Depends on: [Playback decision](../engine/playback-decision.md)
- Related: [Fallback video conversion to H.264, without FFmpeg](../playback/fallback-video-conversion.md), [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [Video conversion for Jellyfin apps](../playback/conversion-for-jellyfin-apps.md), [HDR → SDR with true colours](../picture-hdr/hdr-to-sdr.md), [Conversion on PC and NAS video chips](../playback/gpu-conversion.md)
