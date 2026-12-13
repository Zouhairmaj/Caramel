---
name: Conversion on NVIDIA, Intel and AMD video chips (Linux, Docker)
category: playback
audience: user
status: beta
verified: tests
since: 0.5.0-beta.5
tickets: [CAR-295, CAR-323]
docs: https://caramel.video/docs/install/docker
depends_on: [video-conversion-pipeline]
related: [mac-video-chip-encoding, synology-video-chip-encoding, windows-video-chip-encoding, gpu-conversion, fallback-video-conversion, conversion-for-jellyfin-apps, hdr-to-sdr, linux-docker]
platforms: [Linux, Docker]
---

# Conversion on NVIDIA, Intel and AMD video chips (Linux, Docker)

## In one line

Experimental: on a Linux PC or in the x86-64 Docker image, converted video can be encoded by an NVIDIA, Intel or AMD video chip, once you turn it on.

## What it does

Off by default. Once turned on in Settings › Playback (the *This server* card, see [Hardware found, in Settings](../web-app/hardware-card.md)) or with `CARAMEL_TRANSCODE_HW=1`, the first conversion looks for a chip encoder and uses it; when none opens, Caramel converts with the processor as before. `caramel --video-chip` prints the chip found, or why each one was not usable. With a chip, films up to 1080p stay in 1080p, as on the Mac.

- Linux download (x86-64): NVIDIA, Intel and AMD, with the drivers the system already has.
- Docker image (x86-64): Intel (drivers in the image, `--device /dev/dri/renderD128`) and NVIDIA (`--gpus all`, NVIDIA Container Toolkit on the host). No AMD driver in the image.

## How it works

Two backends in `caramel-hwcodec`, built only for x86-64 Linux with glibc (`cfg(caramel_pc_gpu)`, set by the crate's `build.rs`): NVENC through `kodecs-nvenc` and a CUDA context from `cudarc`, VA-API through `kodecs-vaapi`. Both load the drivers at run time (`dlopen`), so nothing is needed to build or to start. Detection opens a small real encoder on each backend once, NVENC first. Pictures are copied as NV12; the Annex B output is turned into MP4 samples and an `avcC` (`annexb.rs`). Decoding, scaling and HDR → SDR stay in pure Rust.

`CARAMEL_TRANSCODE_HW`, which wins over the Settings switch (`.video_chip_on` / `.video_chip_off` in the data folder): `0` software only; `1` any chip that opens; unset, only backends seen working on real hardware (`Backend::proven`, VideoToolbox today), so NVENC and VA-API stay off and their drivers are not even loaded. With `1`, the log says once which chip conversions use, or why none opened.

A static binary cannot load a driver, so the x86-64 Linux download is a glibc 2.28+ build (`install.sh` refuses older systems and musl) and the amd64 Docker image is Debian 13 slim with `libva2`, `libva-drm2`, `intel-media-va-driver` and `i965-va-driver`: 53 MB to download, measured in CI on 2026-12-13 (123 MB with the AMD driver, which is why it is left out).

## Where in the code

- `crates/caramel-hwcodec/src/nvenc.rs`, `vaapi.rs`, `annexb.rs`, `lib.rs` (`Backend`, `backend`, `detection_failures`)
- `crates/caramel-streamer/src/remux/video_transcode.rs` (`hardware_setting`, `hardware_encoder_available`, `video_chip_report`)
- `crates/caramel-server/src/cli.rs` (`--video-chip`, `format_video_chip`)
- `packaging/docker/Dockerfile`, `.github/workflows/build-spk.yml`, `site/src/install.sh` (`require_glibc`)
- Tests: unit tests in `crates/caramel-hwcodec` (`opens_on_a_real_chip_or_says_why_not` encodes for real where a chip exists)
- Environment: `CARAMEL_TRANSCODE_HW`

## Compared to Plex / Jellyfin

Plex (with Plex Pass) and Jellyfin (free) call FFmpeg for NVENC, Quick Sync and VA-API; Caramel talks to the drivers from its own binary, without FFmpeg. Theirs are tried on real hardware; Caramel's is not yet.

## Limits

Never run on a real NVIDIA, Intel or AMD chip: no such machine was available, which is why it is off by default. Decoding stays in software. A film whose colour tags the chip cannot write is left to the software encoder: with VA-API anything but NTSC DVD and HD tags (so PAL DVDs and BT.2020), with NVENC only tags it has no value for, or that SDR Y'CbCr pictures cannot be in (HDR curves, RGB). A chip that opens and then fails mid-film has that segment written again by the software encoder at the same size (its SPS and PPS sent in-band), so playback goes on, more slowly (`CAR-323`). Not on arm64. Windows and the Synology package have their own pages ([Windows](windows-video-chip-encoding.md), [Intel video chip in the Synology package](synology-video-chip-encoding.md)). The Intel driver in the Docker image is the free build Debian ships, which may not encode on every Intel generation. An AMD chip in Docker needs a driver pack that does not exist yet (`CAR-315`).

## Verified

Automated tests only, on machines without a chip: both backends refuse to open with a reason; the glibc build's requirements and the presence of the libraries and drivers in the image are checked in CI. To reach `device`: one encode on each of an NVIDIA, an Intel and an AMD chip.

## Links

- Depends on: [Video conversion pipeline](../engine/video-conversion-pipeline.md)
- Related: [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [Intel video chip in the Synology package](../playback/synology-video-chip-encoding.md), [Conversion on NVIDIA, Intel and AMD video chips (Windows)](../playback/windows-video-chip-encoding.md), [Conversion on PC and NAS video chips](../playback/gpu-conversion.md), [Fallback video conversion to H.264, without FFmpeg](../playback/fallback-video-conversion.md), [Video conversion for Jellyfin apps](../playback/conversion-for-jellyfin-apps.md), [HDR → SDR with true colours](../picture-hdr/hdr-to-sdr.md), [Linux in one line, and Docker](../install-updates/linux-docker.md)
