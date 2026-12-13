---
name: Synology package
category: install-updates
audience: user
status: stable
verified: device
since: 0.1.0-beta.3
tickets: []
docs: https://caramel.video/docs/install/synology
depends_on: []
related: [mac-app, windows-app, app-updates, linux-docker, synology-video-chip-encoding]
platforms: [Synology]
---

# Synology package

## In one line

A native DSM 7 package for ARM and x86, with updates in Package Center from caramel.video/synology.

## What it does

No Docker needed, even on a 1 GB DS223j.

## How it works

Zero Docker needed on modest NAS units (`DS223j`, etc.), updates straight from the DSM Package Center. Each package holds a static binary; the x86_64 one also holds a second build and the Intel video chip libraries (see [Intel video chip in the Synology package](../playback/synology-video-chip-encoding.md)).

## Where in the code

- `packaging/synology`
- `packaging/synology/build-spk.sh`, `packaging/synology/fetch-video-drivers.sh`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

None known.

## Verified

ZouNAS (DS223j, DSM 7.2.1): 0.4.0 installed from Package Center on 2026-12-12.

## Links

- Related: [Mac app in the menu bar](../install-updates/mac-app.md), [Windows app](../install-updates/windows-app.md), [Updates in one click on the Mac](../install-updates/app-updates.md), [Linux in one line, and Docker](../install-updates/linux-docker.md), [Intel video chip in the Synology package](../playback/synology-video-chip-encoding.md)
