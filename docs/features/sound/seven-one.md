---
name: 7.1 kept as 7.1
category: sound
audience: user
status: beta
verified: tests
since: 0.5.0-beta.2
tickets: [CAR-249, CAR-278]
docs: 
depends_on: [audio-conversion-pipeline]
related: [flac-bridge, lpcm-bridge, lossless-passthrough]
platforms: [web app, Jellyfin apps]
---

# 7.1 kept as 7.1

## In one line

When Caramel converts sound, 7.1 tracks (TrueHD, Atmos, PCM, FLAC…) keep their 8 channels instead of being folded to 5.1.

## What it does

Opus 7.1, FLAC 7.1 and LPCM 7.1; 6.1 sources keep their back centre.

## How it works

Opus mapping family 1 with 8 channels (5 streams, 3 coupled, RFC 7845 §5.1.1.2) in `OpusLayout::seven_one`; TrueHD 7.1 / Atmos decodes its 8-channel presentation, placed in WAV order from its channel labels (`truehd_wav_order`); 7.1 PCM, FLAC, AAC and Opus sources keep 8 planes instead of folding to 5.1; 6.1 sources (PCM, FLAC, AAC, Opus, TrueHD with a `Cb` channel) spread their back centre to both back channels at -3 dB (`upmix_6_1`), so a 7.1 output keeps it and 5.1 and stereo fold it in (`CAR-278`). AAC-LC output stays 5.1. Every channel checked to land on its own Opus channel, and a 6.1 source bit for bit in LPCM 7.1 (`audio_transcode_71_tests.rs`, `audio_transcode_layout_tests.rs`)

## Where in the code

- `crates/caramel-streamer/src/remux/audio_transcode.rs`
- Entry points: `OpusLayout::seven_one`, `truehd_wav_order`, `upmix_6_1`
- Tests: `crates/caramel-streamer/src/remux/audio_transcode_71_tests.rs`, `crates/caramel-streamer/src/remux/audio_transcode_layout_tests.rs`

## Compared to Plex / Jellyfin

TrueHD 7.1 and Atmos films keep their back surrounds in the browser and in the lossless bridges. Not yet checked on a real Blu-ray. DTS-HD MA 7.1 still gives its 5.1 core and E-AC-3 7.1 stays 5.1

## Limits

Not tried with a real TrueHD Atmos Blu-ray yet. Converting 8 channels costs more on a NAS. DTS-HD MA 7.1 still gives its 5.1 core, E-AC-3 7.1 stays 5.1, AAC output stays 5.1.

## Verified

Automated tests only: `crates/caramel-streamer/src/remux/audio_transcode_71_tests.rs`, `crates/caramel-streamer/src/remux/audio_transcode_layout_tests.rs`; unit tests: `crates/caramel-streamer/src/remux/audio_transcode.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Audio conversion pipeline](../engine/audio-conversion-pipeline.md)
- Related: [Lossless FLAC bridge](../sound/flac-bridge.md), [Lossless LPCM bridge](../sound/lpcm-bridge.md), [Lossless tracks untouched in Direct Play](../sound/lossless-passthrough.md)
