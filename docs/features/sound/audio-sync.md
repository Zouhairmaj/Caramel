---
name: Sound in step with the picture
category: sound
audience: user
status: beta
verified: tests
since: next pre-release
tickets: [CAR-285, CAR-293]
docs: 
depends_on: [audio-conversion-pipeline, fmp4-hls-writer]
related: []
platforms: [web app, Jellyfin apps]
---

# Sound in step with the picture

## In one line

Converted sound no longer plays a few milliseconds late, and joins between pieces no longer shift.

## What it does

The encoder's priming samples are dropped and every piece starts on the sound's own frame grid.

## How it works

Matroska `CodecDelay` (256 samples for AC-3 / E-AC-3, 1024 for AAC) dropped from converted audio (`AudioSourceConfig::codec_delay_ns`, `CAR-285`) and written as the init segment's edit list (`edts`/`elst`, `media_time` = priming) for AC-3, E-AC-3 and AAC sent as is (`Fmp4TrackConfig::priming_ticks`, `fmp4.rs`); converted AAC, DTS, TrueHD, FLAC and PCM segments snap to their frame grid instead of Matroska's millisecond-rounded timestamps (`timeline_origin_ns`, `CAR-293`). Tests `tests/dolby_audio_hls.rs`: AAC 5.1 → FLAC over 10 s against the source tones, every join included; `elst` of 256 / 1024 ticks read by `ffprobe` as a negative start time

## Where in the code

- `crates/caramel-streamer/src/remux/fmp4.rs`
- Entry points: `CodecDelay`, `AudioSourceConfig::codec_delay_ns`, `media_time`, `Fmp4TrackConfig::priming_ticks`, `timeline_origin_ns`
- Tests: `crates/caramel-streamer/tests/dolby_audio_hls.rs`

## Compared to Plex / Jellyfin

Converted sound no longer plays 5 to 21 ms late, and joins between segments no longer move by up to 24 samples. Not yet checked on a real player

## Limits

Not checked on a real player yet. In `alpha`, not in a pre-release yet.

## Verified

Automated tests only: `crates/caramel-streamer/tests/dolby_audio_hls.rs`; unit tests: `crates/caramel-streamer/src/remux/fmp4.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Audio conversion pipeline](../engine/audio-conversion-pipeline.md), [fMP4 and HLS writer](../engine/fmp4-hls-writer.md)
