---
name: Dolby Digital and Dolby Digital Plus in the browser
category: sound
audience: user
status: stable
verified: tests
since: 0.1.0-beta.7
tickets: []
docs: https://caramel.video/docs/formats
depends_on: [audio-conversion-pipeline]
related: [dts-truehd-in-browser, aac-output, night-mode]
platforms: [web app]
---

# Dolby Digital and Dolby Digital Plus in the browser

## In one line

AC-3 and E-AC-3 sound, silent in browsers, is converted to Opus 5.1 on the fly while the video stays untouched.

## What it does

Any film with Dolby sound plays with sound in Chrome, Firefox and Safari.

## How it works

Pure Rust `filmcraft-ac3` + `opus-pure` pipeline, zero `unsafe` (`crates/caramel-streamer/src/remux/audio_transcode.rs`), video untouched

## Where in the code

- `crates/caramel-streamer/src/remux/audio_transcode.rs`

## Compared to Plex / Jellyfin

Chrome/Firefox/Safari are silent with AC-3/E-AC-3; Plex/Jellyfin start a full FFmpeg process

## Limits

Converting costs CPU on a small NAS (the slow part of a remux there).

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/audio_transcode.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Audio conversion pipeline](../engine/audio-conversion-pipeline.md)
- Related: [DTS and TrueHD in the browser](../sound/dts-truehd-in-browser.md), [AAC sound for Apple and smart TVs](../sound/aac-output.md), [Night mode (clear voices)](../sound/night-mode.md)
