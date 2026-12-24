---
name: Night mode (clear voices)
category: sound
audience: user
status: stable
verified: tests
since: 0.2.0-beta.7
tickets: []
docs: 
depends_on: [audio-conversion-pipeline, per-account-preferences]
related: [dolby-in-browser, dts-truehd-in-browser, aac-output]
platforms: [web app, Jellyfin apps]
---

# Night mode (clear voices)

## In one line

An extra stereo track with louder dialogue and evened-out loud scenes, for every sound format, set per account.

## What it does

Shows up as a normal audio track in the web player, Infuse, Android TV apps, Wholphin and Apple TV. Works for Dolby, DTS, TrueHD, AAC, FLAC, ALAC, MP3, Vorbis, PCM and Opus.

## How it works

Pure Rust multi-codec pipeline, zero `unsafe` (`filmcraft-ac3` + `oxideav-dts` + `truehd` + `rusty_aac` 1..8 ch + `symphonia` + `opus-pure` / `rusty_aac` / `rusty_flac` + cubic resampling 44.1/96 → 48 kHz + `NightModeDsp`: 2.0 downmix with a +4.5 dB centre channel boost, lowered surrounds/LFE, 4:1 DRC dynamic compression + soft limiter) in `crates/caramel-streamer/src/remux/audio_transcode.rs` & `hls.rs`, one unified virtual track on the Web (`routes/media.rs`, `routes/hls.rs`) & Jellyfin (`jellyfin/dto.rs`, `jellyfin/playback.rs`), per-account preference (`0009_user_night_mode.sql`, `PATCH /api/v1/users/me`)

## Where in the code

- `crates/caramel-streamer/src/remux/audio_transcode.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-server/src/routes/media.rs`
- `crates/caramel-server/src/routes/hls.rs`
- `crates/caramel-server/src/jellyfin/dto.rs`
- `crates/caramel-server/src/jellyfin/playback.rs`
- `crates/caramel-db/migrations/0009_user_night_mode.sql`
- Entry points: `NightModeDsp`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Applies only when that track is picked (it is a conversion, so not in lossless passthrough). Goes through HLS.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/audio_transcode.rs`, `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-server/src/routes/media.rs`, `crates/caramel-server/src/jellyfin/dto.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Audio conversion pipeline](../engine/audio-conversion-pipeline.md), [Per-account preferences](../data/per-account-preferences.md)
- Related: [Dolby Digital and Dolby Digital Plus in the browser](../sound/dolby-in-browser.md), [DTS and TrueHD in the browser](../sound/dts-truehd-in-browser.md), [AAC sound for Apple and smart TVs](../sound/aac-output.md)
