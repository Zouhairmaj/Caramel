---
name: Intel video chip in the Synology package
category: playback
audience: user
status: beta
verified: tests
since: 0.5.0-beta.5
tickets: [CAR-317, CAR-295, CAR-323]
docs: https://caramel.video/docs/install/synology
depends_on: [video-conversion-pipeline, linux-video-chip-encoding, synology-package]
related: [mac-video-chip-encoding, windows-video-chip-encoding, gpu-conversion, fallback-video-conversion]
platforms: [Synology]
---

# Intel video chip in the Synology package

## In one line

Experimental: on a Synology NAS with an Intel video chip and DSM 7.2 or newer, the chip can encode converted video, once you turn it on.

## What it does

Off by default. On an Intel model (DS224+, DS423+, DS920+, DS918+…), the switch in Settings › Playback (the *This server* card, see [Hardware found, in Settings](../web-app/hardware-card.md)) or a line `CARAMEL_TRANSCODE_HW=1` in `/var/packages/Caramel/var/caramel.env`, then a restart of the package, make conversions use the chip's H.264 encoder; films up to 1080p then stay in 1080p. When the chip does not open, Caramel converts with the processor as before, and its log says why. Nothing else to install: the package brings the Intel drivers. ARM models (DS223j…) and x86 models without a video chip are unchanged.

## How it works

A static binary cannot load a driver, so the x86_64 package holds two builds: the static one (`bin/caramel`), as before, and a glibc 2.28 build (`chip/caramel`) with the same VA-API backend as the Linux download. Beside it, `chip/lib` holds libva, the two Intel drivers (`iHD`, `i965`) and what they load, taken from Debian 12 because its glibc (2.36) is the one of DSM 7.2; their licenses and versions are in `chip/licenses`.

The start script reads `CARAMEL_TRANSCODE_HW` from `caramel.env`, else the `.video_chip_on` file the Settings switch writes in the same folder. It starts the chip build only when that says on, the NAS has a render device (`/dev/dri/renderD*`) and the build runs there (`chip/caramel --version`, which fails on the older glibc of DSM 7.0 and 7.1); in every other case, the default one included, it starts the static build, and it comes back to the static build if the chip build stops at start. The chip build gets its library paths (`LD_LIBRARY_PATH`, `LIBVA_DRIVERS_PATH`). The package's `conf/resource` asks DSM for the `video-driver` resource, which puts the package's user in the `videodriver` group that may open the chip.

## Where in the code

- `packaging/synology/build-spk.sh` (`chip/`, `use_chip_build`, `caramel.env`, `conf/resource`)
- `packaging/synology/fetch-video-drivers.sh` (libraries and licenses from Debian 12)
- `.github/workflows/build-spk.yml` (second build, "Test the package's video chip build")
- `crates/caramel-hwcodec/src/vaapi.rs` (the encoder itself, shared with Linux)
- Environment: `CARAMEL_TRANSCODE_HW`, read from `caramel.env`

## Compared to Plex / Jellyfin

Plex's Synology package uses the Intel chip with Plex Pass; Jellyfin does through Docker or the SynoCommunity package, free. Both are tried on real NAS units; Caramel's is not yet.

## Limits

Never run on an Intel Synology: none was available (the test NAS is an ARM DS223j), which is why it is off by default. Not checked on a real NAS: that DSM grants the `video-driver` resource to this package, that the Intel drivers from Debian 12 work with DSM's kernel, and which Intel generations the free `iHD` build encodes on. DSM 7.0 and 7.1 keep the static build, so no chip there. Turning it on needs SSH until the settings page has a switch (`CAR-320`). Decoding stays in software, and no one has measured whether a Celeron decodes a 1080p film fast enough to keep it in 1080p. A chip that opens and then fails mid-film has that segment written again by the software encoder at the same size (its SPS and PPS sent in-band), so playback goes on, more slowly (`CAR-323`). If the chip build crashes after its first second, the package stays stopped: remove the line from `caramel.env`, then start Caramel again in Package Center. A film whose colour tags VA-API cannot write (PAL DVD primaries, BT.2020) is left to the software encoder. The x86_64 package grows from 16 MB to 38 MB because of the second build and the drivers.

## Verified

Automated tests only. In CI, in a bare Debian 12 container (the glibc of DSM 7.2): every shipped library finds what it needs, libva loads from the package, and the start script picks the chip build only when it is turned on and a render device exists. To reach `device`: one conversion on an Intel Synology with DSM 7.2.

## Links

- Depends on: [Video conversion pipeline](../engine/video-conversion-pipeline.md), [Conversion on NVIDIA, Intel and AMD video chips (Linux, Docker)](../playback/linux-video-chip-encoding.md), [Synology package](../install-updates/synology-package.md)
- Related: [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [Conversion on NVIDIA, Intel and AMD video chips (Windows)](../playback/windows-video-chip-encoding.md), [Conversion on PC and NAS video chips](../playback/gpu-conversion.md), [Fallback video conversion to H.264, without FFmpeg](../playback/fallback-video-conversion.md)
