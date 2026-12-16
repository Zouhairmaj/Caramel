---
name: Conversion on NVIDIA, Intel and AMD video chips (Windows)
category: playback
audience: user
status: beta
verified: tests
since: 0.5.0-beta.5
tickets: [CAR-318, CAR-295, CAR-323]
docs: https://caramel.video/docs/install/windows
depends_on: [video-conversion-pipeline, windows-app]
related: [mac-video-chip-encoding, linux-video-chip-encoding, synology-video-chip-encoding, gpu-conversion, fallback-video-conversion, conversion-for-jellyfin-apps, hdr-to-sdr]
platforms: [Windows]
---

# Conversion on NVIDIA, Intel and AMD video chips (Windows)

## In one line

Experimental: on a Windows PC, converted video can be encoded by the NVIDIA, Intel or AMD video chip, once you turn it on.

## What it does

Off by default. Once turned on in Settings › Playback (the *This server* card, see [Hardware found, in Settings](../web-app/hardware-card.md)), or with the user environment variable `CARAMEL_TRANSCODE_HW=1` (`setx CARAMEL_TRANSCODE_HW 1`, then Quit and reopen Caramel), the first conversion looks for the hardware H.264 encoder the graphics driver installed in Windows and uses it; films up to 1080p then stay in 1080p, as on the Mac. When no encoder opens, Caramel converts with the processor as before, and its log (Show Logs in the panel) says why. Nothing to install besides the graphics driver.

## How it works

One backend in `caramel-hwcodec`, built for Windows only: Media Foundation, the Windows API every vendor's driver registers its encoder with, so one code path covers NVIDIA, Intel and AMD. Looking for a chip, once per run, opens an encoder and encodes one test picture, so an encoder that opens but refuses Caramel's pictures is reported as not usable. Caramel lists the hardware H.264 encoders (`MFTEnumEx`, hardware only, best first), opens the first that accepts the size, feeds it NV12 pictures from memory and takes Annex B access units back (asynchronous transform: it asks for each picture and announces each output). Decoding, scaling and HDR → SDR stay in pure Rust.

- **Loaded at run time.** `mfplat.dll` is looked up in the system folder when the first encoder opens (`libloading`). Windows "N" editions without the Media Feature Pack do not have it: Caramel still starts there, and reports it like a missing chip.
- **One thread per encoder.** The COM objects stay on the thread that made them. A driver that does not answer within 15 s fails that call instead of hanging the conversion, and the encoder is shut down when its segment ends.
- **Colour tags written by Caramel.** Media Foundation takes the colour description as a request a driver may ignore, so Caramel writes the tags into the SPS that goes in the `avcC` record (`sps.rs`), copying every other bit. PAL DVD and BT.2020 SDR films therefore keep the chip.
- **Rate control.** asked, not required: 0.1 bit per pixel on average with twice that as the peak where the encoder has peak-constrained VBR, a constant bitrate otherwise; a quantizer floor of 24 where the encoder takes one. No B pictures are asked for, and a stream that has one is refused.

`CARAMEL_TRANSCODE_HW`, which wins over the Settings switch: `0` software only; `1` any chip that opens; unset, only backends seen working on real hardware (`Backend::proven`, VideoToolbox today), so Media Foundation stays off and is not even loaded.

## Where in the code

- `crates/caramel-hwcodec/src/mediafoundation.rs` (`MfEncoder`, `Session`, `MfPlat`, `hardware_encoders`, `configure`, `probe`)
- `crates/caramel-hwcodec/src/sps.rs` (`with_color`, `is_b_slice`), `annexb.rs`, `lib.rs` (`Backend::MediaFoundation`)
- `crates/caramel-streamer/src/remux/video_transcode.rs` (`hardware_setting`, `hardware_encoder_available`, `hardware_notice`)
- Tests: `sps.rs` (a rewritten SPS compared byte for byte with what x264 writes for the same tags), `mediafoundation.rs` (`opens_on_a_real_chip_or_says_why_not` encodes for real where a chip exists)
- `.github/workflows/ci.yml` ("caramel.exe does not import Media Foundation")
- Environment: `CARAMEL_TRANSCODE_HW`

## Compared to Plex / Jellyfin

Plex (with Plex Pass) and Jellyfin (free) call FFmpeg for NVENC, Quick Sync and AMF on Windows; Caramel talks to Media Foundation from its own binary, without FFmpeg. Theirs are tried on real hardware; Caramel's is not yet.

## Limits

Never run on a real NVIDIA, Intel or AMD chip: no Windows PC with one was available, which is why it is off by default. Not checked on real hardware: that each vendor's encoder takes pictures from memory without a Direct3D device, and the rate control modes each one accepts. Decoding stays in software. The setting is an environment variable until the settings page has a switch (`CAR-320`), and the panel's Restart does not pick it up (Quit and reopen). `caramel.exe --video-chip` prints nothing in a terminal, because the installed app has no console: the log line after the first conversion is the way to see what was found. A chip that opens and then fails mid-film has that segment written again by the software encoder at the same size (its SPS and PPS sent in-band), so playback goes on, more slowly (`CAR-323`); a driver that stops answering makes that call wait 15 s first and leaves its thread behind, and Caramel then stops using the chip until it restarts. Films with HDR or unspecified colour tags are never sent here (the converter resolves them first); tags Media Foundation has no word for are left to the software encoder.

## Verified

Automated tests only. On Linux and in CI: the SPS rewriting against x264's own output, the colour mapping. On the Windows CI runner, which has no video chip: Media Foundation loads at run time, the encoder list is read, opening fails with a reason, and `caramel.exe` does not import `mfplat.dll`. To reach `device`: one conversion on each of an NVIDIA, an Intel and an AMD chip under Windows.

## Links

- Depends on: [Video conversion pipeline](../engine/video-conversion-pipeline.md), [Windows app](../install-updates/windows-app.md)
- Related: [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [Conversion on NVIDIA, Intel and AMD video chips (Linux, Docker)](../playback/linux-video-chip-encoding.md), [Intel video chip in the Synology package](../playback/synology-video-chip-encoding.md), [Conversion on PC and NAS video chips](../playback/gpu-conversion.md), [Fallback video conversion to H.264, without FFmpeg](../playback/fallback-video-conversion.md), [Video conversion for Jellyfin apps](../playback/conversion-for-jellyfin-apps.md), [HDR → SDR with true colours](../picture-hdr/hdr-to-sdr.md)
