---
name: Playback decision
category: engine
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.2
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Playback decision

## In one line

Chooses for each playback between Direct Play, remux, sound conversion and video conversion, from the file and what the player can do.

## What it does

The same rules serve the web app and the Jellyfin apps, so both behave alike.

## How it works

`crates/caramel-server/src/playback.rs` (`is_hls_video_codec`, `is_transcodable_video_codec`, `video_transcode_refusal`); for Jellyfin apps, `PlaybackInfo` in `crates/caramel-server/src/jellyfin/playback.rs` with the device profile reader `crates/caramel-server/src/jellyfin/video_profile.rs`.

## Where in the code

- `crates/caramel-server/src/playback.rs`
- `crates/caramel-server/src/jellyfin/playback.rs`
- `crates/caramel-server/src/jellyfin/video_profile.rs`
- Entry points: `is_hls_video_codec`, `is_transcodable_video_codec`, `video_transcode_refusal`, `PlaybackInfo`

## Limits

An app that sends no device profile keeps the original file.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/playback.rs`, `crates/caramel-server/src/jellyfin/playback.rs`, `crates/caramel-server/src/jellyfin/video_profile.rs`. Not tried on a real device as part of this catalog.
