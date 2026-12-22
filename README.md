<p align="center">
  <img src="assets/readme/banner.png" alt="Caramel — Your private cinema. Engineered in Rust." width="100%">
</p>

<p align="center">
  <a href="https://github.com/Zouhairmaj/caramel/actions/workflows/ci.yml?query=branch%3Aalpha"><img src="https://github.com/Zouhairmaj/caramel/actions/workflows/ci.yml/badge.svg?branch=alpha" alt="CI"></a>
  <a href="https://github.com/Zouhairmaj/caramel/releases/latest"><img src="https://img.shields.io/github/v/release/Zouhairmaj/caramel?label=stable&color=E25B13" alt="Latest stable release"></a>
  <a href="https://github.com/Zouhairmaj/caramel/releases"><img src="https://img.shields.io/github/v/release/Zouhairmaj/caramel?include_prereleases&label=beta&color=F0A04B" alt="Latest beta"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT License"></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/rust-1.99%2B-orange?logo=rust" alt="Rust 1.99 or later"></a>
  <a href="https://caramel.video"><img src="https://img.shields.io/badge/website-caramel.video-E25B13" alt="Website: caramel.video"></a>
  <a href="https://rustyard.store/apps/caramel/"><img src="https://rustyard.store/badge.svg" alt="Listed on Rustyard"></a>
</p>

<p align="center">
  <img src="assets/readme/home.webp" alt="Caramel home screen with a library of open movies from the Blender Studio" width="100%">
</p>

<p align="center">Demo library: open movies by the Blender Studio (CC BY).</p>

# Caramel

**Your private cinema. Engineered in Rust.**

Caramel is a lightweight, open-source media server written in Rust. It plays your 4K HDR and Dolby Vision films without transcoding the video, uses very little memory, and needs no cloud account, no ads and no telemetry.

Current stable release: **v0.5.0** — [releases](https://github.com/Zouhairmaj/caramel/releases) · website: **https://caramel.video**

---

## ✨ What Caramel does today

Everything in this section exists in the code of the current release. The full list of features is in [`docs/FEATURES.md`](docs/FEATURES.md), and each one has its own page in [`docs/features/`](docs/features/) that says where it lives in the code.

### 🎬 Picture & HDR

- **Direct Play** of the original file over HTTP range requests, with signed stream links.
- **MKV/MP4 → HLS remux in pure Rust** (HEVC, H.264, AV1) for browsers and TVs that can't open the file as is. The video is never re-encoded and no FFmpeg process is started.
- **Fallback video conversion in pure Rust**: when a browser or a Jellyfin app can't play a film's video (DVD MPEG-2, 10-bit H.264, HEVC in Firefox or on a TV without HEVC, AV1/VP9 on older devices), Caramel converts it to H.264 on the fly (for the Jellyfin apps, not tried on a real app yet), capped at 720p (480p on ARM boards and NAS), still without FFmpeg. On a Mac the video chip does the encoding (VideoToolbox), so films up to 1080p stay in 1080p. On a Linux PC an NVIDIA, Intel or AMD chip can do it too (NVENC, VA-API), in the x86-64 Docker image an NVIDIA or Intel one, in the Synology package the Intel chip of the NAS, and on Windows the NVIDIA, Intel or AMD chip (Media Foundation): experimental, off until you set `CARAMEL_TRANSCODE_HW=1`, not tried on a real chip yet. HDR films (HDR10, HDR10+, HLG, Dolby Vision 7 and 8) come out in SDR with their colours kept (BT.2390 tone mapping).
- **Dolby Vision Profile 7 → 8.1** converted on the fly, so UHD Blu-ray rips play in Dolby Vision on Android TV boxes instead of showing green/purple images. Caramel switches to it automatically when the player says it can't do Profile 7.
- **HDR10+ → Dolby Vision 8.1** on the fly, for Dolby Vision TVs that don't support HDR10+.
- **Dolby Vision clean-up** for older or HDR10-only TVs (L5 crop reset, CM v4.0 → v2.9, clean HDR10 fallback).
- **HDR10, HDR10+, Dolby Vision (P5/P7/P8) and HLG detected at scan time**, shown as badges on each title.
- **Preview thumbnails** when hovering the seek bar, decoded in pure Rust, with HDR10 tone-mapped to SDR.

### 🔊 Sound

- **Dolby Digital / Dolby Digital Plus (AC-3, E-AC-3), DTS and TrueHD play in the browser**: converted to Opus 5.1 on the fly, video untouched.
- **AAC-LC and lossless FLAC audio for HLS** when the player asks for them (Safari, Apple TV, smart TVs, Hi-Fi clients).
- **Dolby Atmos (E-AC-3 JOC) kept in HLS**, with a Dolby Atmos badge.
- **DTS core extracted from DTS-HD MA / DTS:X** for TVs and sound bars that only decode plain DTS.
- **Lossless tracks (TrueHD Atmos, DTS-HD MA, DTS:X) passed through untouched** in Direct Play.
- **Night mode / clear voices**: a 2.0 track with boosted dialogue and compressed dynamics, offered as an extra audio track, set per account.

### 💬 Subtitles

- **Embedded text subtitles** (SRT, ASS/SSA, WebVTT) read straight from the MKV, no extraction step.
- **External `.srt` / `.vtt` files** next to the film or in a `Subs/` folder, with language and "forced" read from the file name.
- **Blu-ray PGS and styled ASS/SSA subtitles in the web player**, using the fonts stored in the MKV, without re-encoding the video.
- **Fast start of MKV subtitles**: Caramel jumps straight to the subtitle blocks using the file's index, so they appear in about 2 seconds on a small NAS instead of reading the whole film.
- **Subtitles found online** (beta): an admin adds one from OpenSubtitles or SubDL in the web player, or lets Caramel add the missing ones to new titles. The automatic part is off by default.
- **Languages remembered per series**: the audio and subtitle languages picked in one episode are used for the next ones, per account, in Jellyfin apps. The web player remembers your subtitle choice.

### 📚 Library & metadata

- **Native MKV/MP4 header parser**: no `ffprobe` process per file, so scans stay fast on a small NAS.
- **Automatic rescan** when files are added or removed (file watcher).
- **Metadata from local `.nfo` files and artwork**, and from **TMDB** out of the box (Caramel ships with its own TMDB key, nothing to set up). You can use your own TMDB key in Settings instead, or turn TMDB off completely.
- Films, series (seasons and episodes), **collections** and **categories (genres)**, search, "continue watching" and watched status.
- **TMDB rating in stars with its number of votes**, on the home hero and each film page.
- **Files moved or renamed on the disk keep** their watched status, progress and collections.
- **First launch in 3 steps**: admin account, then your folders, picked with a "Browse…" button instead of typed paths.
- **Skip intro / recap / credits / preview** buttons, from the MKV chapter names (no audio analysis), plus the free TheIntroDB service if you turn it on.

### 👥 Accounts & access

- **Several accounts** (admin and members) with their own progress and preferences; the admin creates members and resets their passwords.
- Passwords hashed with Argon2, login rate limiting.
- **Every library page, API call and stream requires a signed-in user**, so the server can safely be exposed through a reverse proxy or Tailscale Funnel.

### 📱 Apps

- **Web app** embedded in the server (React), nothing else to install.
- **Caramel.app for Mac** (macOS 12 or later, Apple Silicon and Intel): a native menu bar menu with the server status, local addresses, what is playing, library scans and Launch at Login. It finds new versions by itself and installs them in one click, and only installs updates signed by Caramel.
- **Caramel for Windows** (Windows 10 1809 or later, 64-bit, in beta): a per-user installer, no administrator rights, and a notification area panel in the Windows 11 style with the same information. Checked by installing it on a Windows Server machine on GitHub, not yet on a Windows 11 PC.
- **Jellyfin-compatible API** (Caramel presents itself as Jellyfin 12.4, older 10.11 routes kept), checked in CI against the real Jellyfin API. It is built for Jellyfin clients such as Infuse, Swiftfin, Findroid, Jellyfin for Android TV and Wholphin. Testing with each app is still in progress.

### 🪶 Footprint

- One self-contained binary with a **small memory footprint**, web UI embedded, no FFmpeg, Node.js or .NET at runtime. It runs comfortably on a 1 GB Synology DS223j.
- SQLite with full-text search, batched queries, gzip responses.
- **NAS-friendly**: the hard drives can stay asleep while you browse, and are woken up as soon as a film page is opened.
- **Zero telemetry**: the server sends nothing about you anywhere.

---

## 🚧 Not there yet

These are planned but **not** in Caramel today:

- **Video chips used without a setting** on Windows, Linux, Docker and Intel Synology models: the code is there as an experiment you turn on (see above), and stays off by default until it has run on real NVIDIA, Intel and AMD chips. The Mac's chip is used today. Decoding is done by the processor everywhere.
- **Trakt sync**, import from Plex or Jellyfin.
- **Stable Linux, Docker and Windows builds**: they are in the betas, not in a stable release yet. Linux has not been tried on a Raspberry Pi. The Windows installer is not signed with a Microsoft certificate, and the Windows app does not install its updates by itself yet (it opens the release page).
- **Choosing another audio track in the web player**: it plays the film's default track for now (Jellyfin apps can switch).
- In the Jellyfin API: favorites, live TV, music, the WebSocket, Quick Connect.

---

## 📦 Install

### 🗄️ Synology NAS (DSM 7)

1. In **Package Center → Settings → Package Sources**, add `https://caramel.video/synology`.
2. Install **Caramel** from Package Center. Updates then arrive there too.

The `.spk` files (ARMv8 and x86_64) are also attached to each [GitHub release](https://github.com/Zouhairmaj/caramel/releases).

### 🍎 Mac

1. Download `Caramel-<version>-macos-universal.zip` from the latest [GitHub release](https://github.com/Zouhairmaj/caramel/releases) and move **Caramel.app** to Applications.
2. The app is not signed by Apple yet: the first time, macOS blocks it. Open **System Settings → Privacy & Security** and click **Open Anyway**.

After that, updates install from the Caramel menu in one click.

### 🐧 Linux (beta)

For 64-bit Intel/AMD (`x86_64`) and ARM (`arm64`) machines. Linux builds are in the betas since `v0.4.0-beta.5`, not in a stable release yet, so the installer takes the newest beta.

```bash
curl -fsSL https://caramel.video/install | sudo sh
```

With `sudo`, Caramel goes to `/usr/local/bin/caramel`, keeps its data in `/var/lib/caramel` and gets a systemd service that starts with the machine and runs as your user. Without `sudo` (`… | sh`), it goes to `~/.local/bin`, data in `~/.local/share/caramel`, with a systemd user service. The installer checks the SHA-256 of the download. Run the same line again to update.

The `caramel-<version>-linux-<arch>.tar.gz` files are also attached to each [GitHub release](https://github.com/Zouhairmaj/caramel/releases).

### 🪟 Windows (beta)

For 64-bit Windows 11, or Windows 10 version 1809 or later. The Windows installer is in the betas, not in a stable release yet, so the install line takes the newest beta. In PowerShell:

```powershell
irm https://caramel.video/install | iex
```

It downloads `Caramel-<version>-windows-x64-setup.exe` from the GitHub release, checks its SHA-256 and installs it for your account, without administrator rights: the program goes to `%LOCALAPPDATA%\Programs\Caramel`, the library to `%LOCALAPPDATA%\Caramel`, and Caramel starts in the notification area and again when you sign in. Run the same line again to update; uninstall from **Settings → Apps**.

The installer is also attached to each [GitHub release](https://github.com/Zouhairmaj/caramel/releases). It is not signed with a Microsoft certificate yet: opened from a browser download, SmartScreen asks first (**More info → Run anyway**).

### 🐳 Docker (beta)

`ghcr.io/zouhairmaj/caramel`, for `linux/amd64` and `linux/arm64`. On arm64 the image holds only the static `caramel` binary, a CA bundle and an empty `/tmp` (no base distribution); on x86-64 it adds a small Debian with the Intel video chip drivers (53 MB to download). Use the `beta` tag until a stable release includes Docker; `latest` will follow the first one.

```bash
docker run -d --name caramel --restart unless-stopped \
  -p 8096:8096 \
  -v caramel-config:/config \
  -v /path/to/movies:/media/movies:ro \
  -v /path/to/shows:/media/shows:ro \
  ghcr.io/zouhairmaj/caramel:beta
```

Then add `/media/movies` and `/media/shows` as libraries. `/config` holds the database, artwork and settings. Jellyfin apps find the server by itself only with `--network host` (UDP port 7359); otherwise type its address. More in [`packaging/docker/README.md`](packaging/docker/README.md).

### 🛠️ From source (macOS, Linux, Windows)

Requires a recent stable Rust (1.99 or later) and Node.js 24 with pnpm (for the web UI).

```bash
git clone https://github.com/Zouhairmaj/caramel && cd caramel
(cd web && pnpm install && pnpm build)
cargo run --release -p caramel-server
```

Then open http://localhost:8096 and follow the first-run setup. On macOS and Windows, a build with the `tray` feature can run with `--tray` to get a menu bar / system tray icon. On Windows, `CARAMEL_WINDOWS_APP=1` at build time gives the installed app's build: no console window, notification area by default, data in `%LOCALAPPDATA%\Caramel`.

### ⚙️ Options

| Option | Meaning |
| :--- | :--- |
| `-p, --port <PORT>` | HTTP port (default `8096`) |
| `-c, --config <PATH>` | TOML config file (or `CARAMEL_CONFIG`) |
| `CARAMEL_LISTEN_ADDR` | Address to listen on (default `0.0.0.0:8096`) |
| `CARAMEL_DATA_DIR` | Where the database and caches live |
| `CARAMEL_LOG_LEVEL`, `CARAMEL_LOG_FILE` | Logging |
| `CARAMEL_DISABLE_WATCHER=1` | Turn off automatic rescans |

---

## 🗂️ Monorepo layout

```text
caramel/
├── crates/      # Rust workspace: core, db, probe, scanner, metadata, streamer, server (incl. Jellyfin API)
├── web/         # Embedded web app (React + Vite + TanStack Router/Query + Tailwind)
├── site/        # caramel.video (TanStack Start on Cloudflare Workers) and the Synology package feed
├── packaging/   # Synology .spk build
├── assets/      # Brand assets
├── tools/       # agent-build.sh, CI helpers, Jellyfin compatibility suite
└── docs/        # FEATURES.md (what ships) and SPEC.md (product spec)
```

## 🧑‍💻 Development

```bash
# Check & test the Rust workspace (shared target cache + disk guard)
./tools/agent-build.sh check
./tools/agent-build.sh test

# Lint: blocking rules (same as CI), then the non-blocking BeautifulRust report
./tools/agent-build.sh clippy
./tools/ci/clippy-report.sh

# Run the server locally
cargo run -p caramel-server
```

See [`CLAUDE.md`](CLAUDE.md) for the branch rules (`alpha` → `beta` → `main`) and the Rust lint rules, and [`REVIEW.md`](REVIEW.md) for reviews.

## 📄 License

MIT — see [LICENSE](./LICENSE).
