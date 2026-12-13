---
name: Lossless LPCM bridge
category: sound
audience: user
status: beta
verified: tests
since: 0.5.0-beta.2
tickets: [CAR-249]
docs: 
depends_on: [audio-conversion-pipeline]
related: [flac-bridge, seven-one, lossless-passthrough]
platforms: [Jellyfin apps]
---

# Lossless LPCM bridge

## In one line

Players that read PCM but not FLAC get the sound uncompressed and untouched.

## What it does

A 24-bit 7.1 film comes back bit for bit.

## How it works

`AudioOutputCodec::Lpcm`, `?audio_codec=lpcm`: uncompressed little-endian 16/24-bit PCM at 48 kHz in 960-frame samples (`ipcm` sample entry + `pcmC` box) in `crates/caramel-streamer/src/remux/audio_transcode.rs`, `fmp4.rs` & `hls.rs`; FLAC and PCM sources are snapped to their own sample grid so segments line up to the sample. A 24-bit PCM 7.1 film decodes back bit for bit through `ffmpeg` (`tests/lpcm_71_hls.rs`, LPCM and FLAC)

## Where in the code

- `crates/caramel-streamer/src/remux/audio_transcode.rs`
- `crates/caramel-streamer/src/remux/fmp4.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- Entry points: `AudioOutputCodec::Lpcm`
- Tests: `crates/caramel-streamer/tests/lpcm_71_hls.rs`

## Compared to Plex / Jellyfin

For clients that play PCM but not FLAC in fMP4: the sound arrives untouched, at the cost of bandwidth (about 9.2 Mbit/s for 7.1 in 24 bits)

## Limits

Costs bandwidth: about 9.2 Mbit/s for 7.1 in 24 bits.

## Verified

Automated tests only: `crates/caramel-streamer/tests/lpcm_71_hls.rs`; unit tests: `crates/caramel-streamer/src/remux/audio_transcode.rs`, `crates/caramel-streamer/src/remux/fmp4.rs`, `crates/caramel-streamer/src/remux/hls.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Audio conversion pipeline](../engine/audio-conversion-pipeline.md)
- Related: [Lossless FLAC bridge](../sound/flac-bridge.md), [7.1 kept as 7.1](../sound/seven-one.md), [Lossless tracks untouched in Direct Play](../sound/lossless-passthrough.md)
