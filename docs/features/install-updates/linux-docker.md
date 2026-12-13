---
name: Linux in one line, and Docker
category: install-updates
audience: user
status: stable
verified: tests
since: 0.4.0-beta.5
tickets: [CAR-174, CAR-176]
docs: https://caramel.video/docs/install/linux
depends_on: []
related: [mac-app, windows-app, app-updates, synology-package]
platforms: [Linux, Docker]
---

# Linux in one line, and Docker

## In one line

`curl -fsSL https://caramel.video/install | sh` installs Caramel as a service; a Docker image runs on amd64 and arm64.

## What it does

The download is checked against its SHA-256. On arm64 the Docker image holds only the static binary and a CA bundle; on x86-64 it adds a small Debian with the Intel video chip drivers (53 MB to download).

## How it works

Linux: `curl -fsSL https://caramel.video/install | sudo sh` downloads `caramel-<version>-linux-<x86_64|arm64>.tar.gz` from the GitHub release, checks its SHA-256, installs the binary (static on arm64, glibc 2.28+ on x86_64 since `CAR-295`) in `/usr/local/bin` with data in `/var/lib/caramel` and a systemd service run by the calling user (else a `caramel` system user); without `sudo`, `~/.local/bin` + a systemd user service (`site/src/install.sh`; the user install on x86_64 is tested end to end in CI by `packaging/linux/test-install.sh`, the `sudo` path and arm64 are not). Docker: `ghcr.io/zouhairmaj/caramel` (`FROM scratch`: the same static binary + a CA bundle, `/config` volume, ports 8096/tcp and 7359/udp), built for both architectures and started (amd64) in CI for every release (`packaging/docker/Dockerfile`, `.github/workflows/build-spk.yml`); tags `beta`, `<version>`, and `latest` once a stable release has it

## Where in the code

- `site/src/install.sh`
- `packaging/linux/test-install.sh`
- `packaging/docker/Dockerfile`

## Compared to Plex / Jellyfin

Jellyfin and Plex ship Linux packages and images built on a full distribution; Caramel's image holds one program, a CA bundle and an empty `/tmp`

## Limits

Not tried on a Raspberry Pi. The `sudo` path and arm64 are not tested in CI.

## Verified

Automated tests only: see *How it works*. Not tried on a real device as part of this catalog.

## Links

- Related: [Mac app in the menu bar](../install-updates/mac-app.md), [Windows app](../install-updates/windows-app.md), [Updates in one click on the Mac](../install-updates/app-updates.md), [Synology package](../install-updates/synology-package.md)
