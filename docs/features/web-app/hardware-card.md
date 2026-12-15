---
name: Hardware found, in Settings
category: web-app
audience: user
status: beta
verified: tests
since: 0.5.0-beta.5
tickets: [CAR-320, CAR-354, CAR-365]
docs: https://caramel.video/docs/install/docker#video-chip
depends_on: [rest-api]
related: [mac-video-chip-encoding, linux-video-chip-encoding, synology-video-chip-encoding, windows-video-chip-encoding, gpu-conversion]
platforms: [web app, Mac, Windows, Linux, Docker, Synology]
---

# Hardware found, in Settings

## In one line

Admins see the video chip, processor and memory Caramel found, whether it uses each, why a chip is not used and how to fix it, and can turn the chip on or off.

## What it does

A *This server* card at the top of Settings › Playback, for admins only, with three rows:

- **Video chip**: what Caramel found (`Apple M2 Pro`, or the maker of a PC chip: Intel, AMD, NVIDIA) and the way it reaches it (VideoToolbox, VA-API, NVENC, Media Foundation). A green *Used for conversions*, an amber *Found, turned off*, or a grey *Not used* with the reason in one sentence: a container that was not given `/dev/dri` (with the Docker flags to add and a link to the guide), a build that cannot use the chip, or the driver's own error. A **Convert video with the chip** switch under it; on a Synology it applies when the package starts again, and while `CARAMEL_TRANSCODE_HW` is set it is shown locked.
- **Processor**: model and threads Caramel may use, and what it does with them.
- **Memory**: total, free, what Caramel itself holds, and whether background work waits when memory runs low (the memory guard).

## How it works

`GET /api/v1/settings/hardware` (admin) runs the same chip detection as `caramel --video-chip` on a blocking thread (once per start, the result is kept), then reads the rest: `/proc/cpuinfo`, `/proc/meminfo`, the container's `memory.max` on Linux, `sysctl` on a Mac; the total memory through `GlobalMemoryStatusEx` on Windows (`caramel-hwcodec`, `memory.rs`, `CAR-354`); the memory Caramel uses comes from `hardware::caramel_memory_bytes`, the same figure as Settings › Server (`VmRSS` on Linux, right on 16K and 64K pages; physical footprint on a Mac; working set on Windows; `CAR-365`, before: 4 KiB per page on Linux, `ps` on a Mac, nothing on Windows); `/sys/class/drm/renderD*/device/vendor` names the chip's maker. The reason a chip is missing comes from the files (`/dev/dri`, `/.dockerenv`, `/run/.containerenv`, a `chip/caramel` build beside the running one) and the encoders' own errors.

`PUT /api/v1/settings/hardware` with `videoChipEnabled` writes `.video_chip_on` or `.video_chip_off` in the data folder and applies from the next conversion (read again at start-up). `CARAMEL_TRANSCODE_HW`, when set to a value Caramel understands, wins and the PUT is refused. The Synology start script reads `.video_chip_on` to start the build that loads the chip drivers.

## Where in the code

- `crates/caramel-server/src/hardware.rs` (`hardware_info`, `video_chip_info`, `chip_problem`, `save_video_chip_preference`)
- `crates/caramel-server/src/routes/settings.rs` (`get_hardware_settings`, `update_hardware_settings`)
- `crates/caramel-streamer/src/remux/video_transcode.rs` (`set_video_chip_preference`, `hardware_setting_now`, `video_chip_set_by_environment`)
- `crates/caramel-core/src/load_guard.rs` (`guard_enabled`)
- `web/src/components/HardwareCard.tsx`, `web/src/lib/hardware.ts`
- `packaging/synology/build-spk.sh` (start script)
- Tests: `hardware.rs` unit tests, `video_transcode.rs` (`the_environment_wins_over_settings`), `web/src/lib/hardware.test.ts`
- Mockup: Kite, page "Refonte — App Web", frames 5.3h to 5.3j

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

The chip's exact model is only named on a Mac (from the processor); on a PC it is the maker. Windows shows the total memory, but no processor model, free memory or what Caramel holds yet. The chip is looked for once per start: after adding a chip or changing the container, restart Caramel. The PC chips behind the switch have never run on a real chip (see their pages).

## Verified

Automated tests only (server and web). To reach `device`: open the card on the Mac app, on ZouNAS and in Docker without `/dev/dri`.

## Links

- Depends on: [REST API](../apis/rest-api.md)
- Related: [Conversion on the Mac's video chip](../playback/mac-video-chip-encoding.md), [Conversion on NVIDIA, Intel and AMD video chips (Linux, Docker)](../playback/linux-video-chip-encoding.md), [Intel video chip in the Synology package](../playback/synology-video-chip-encoding.md), [Conversion on NVIDIA, Intel and AMD video chips (Windows)](../playback/windows-video-chip-encoding.md), [Conversion on PC and NAS video chips](../playback/gpu-conversion.md)
