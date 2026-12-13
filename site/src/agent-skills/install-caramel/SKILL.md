---
name: install-caramel
description: Install the Caramel media server on a Mac, a Synology NAS, Windows, Linux, Docker or from source, open it for the first time, and connect Infuse or a Jellyfin app to it. Use when someone asks how to set up Caramel or watch their films with it.
---

# Install Caramel and connect a player

Caramel is a free, open-source media server for films and shows, written in Rust (MIT licence).
Source: https://github.com/Zouhairmaj/caramel · Site: https://caramel.video

## 1. Install

Pick the line for the user's system. Run commands only with the user's agreement: they install software.

- **macOS 12 or later** (Apple Silicon and Intel): in Terminal, `curl -fsSL https://caramel.video/install | sh`.
  It installs Caramel.app in /Applications and starts it in the menu bar.
  Betas: `curl -fsSL https://caramel.video/install | sh -s -- --beta`. Add `--no-launch` to not open it.
- **Synology NAS, DSM 7** (ARMv8, x86_64): in Package Center, open Settings, then Package Sources,
  and add `https://caramel.video/synology`. Caramel then appears under Community, and updates arrive
  in Package Center. No Docker needed.
- **Linux** (x86_64, arm64, beta): `curl -fsSL https://caramel.video/install | sudo sh`. It installs
  `/usr/local/bin/caramel` with a systemd service (data in `/var/lib/caramel`). Without `sudo` (`| sh`):
  `~/.local/bin` and a user service. Without systemd, no service is made: the script prints the line
  that starts Caramel. Until a stable release has Linux, it installs the newest beta.
- **Docker** (amd64, arm64, beta): image `ghcr.io/zouhairmaj/caramel:beta` (`latest` once a stable has it).
  `docker run -d --name caramel --restart unless-stopped -p 8096:8096 -v caramel-config:/config -v /path/to/movies:/media/movies:ro ghcr.io/zouhairmaj/caramel:beta`,
  then add `/media/movies` as a library. `--network host` lets Jellyfin apps find it (UDP 7359); Docker Desktop
  needs host networking turned on in its settings first. Otherwise type the server address in the app.
- **Windows 10 or 11** (64-bit, beta): in PowerShell, `irm https://caramel.video/install | iex`.
  It installs Caramel for the user's account only (no admin rights) in `%LOCALAPPDATA%\Programs\Caramel`,
  starts it in the notification area and starts it again at sign-in. Data in `%LOCALAPPDATA%\Caramel`.
  Until a stable release has Windows, it installs the newest beta. The notification-area panel needs WebView2
  (built into Windows 11).
- **From source** (macOS, Linux, Windows), with stable Rust 1.99 or later, Node.js 24 and pnpm:

  ```sh
  git clone https://github.com/Zouhairmaj/caramel && cd caramel
  (cd web && pnpm install && pnpm build)
  cargo run --release -p caramel-server
  ```

## 2. First launch

1. Open Caramel in a browser:
   - Mac app, Windows app or source build: `http://localhost:8096` (the Mac menu bar icon and the Windows
     notification-area icon also open it).
   - Linux or Docker: `http://<machine>:8096`.
   - Synology package: `http://<nas-address>:8098`.
2. Create the admin account.
3. Add the folders that hold films and shows (a "Browse…" button lists the server's folders).
4. Caramel scans them and fetches posters and summaries from TMDB. Every download (Mac, Windows,
   Linux, Docker, Synology) ships with a TMDB key, so there is nothing to set up. A build from
   source has none: set `CARAMEL_TMDB_API_KEY`, or paste a key in Settings.

Options of the server: `-p, --port`, `CARAMEL_LISTEN_ADDR`, `CARAMEL_DATA_DIR` (see the README).

## 3. Watch

- In a browser: the web app is built in, at the same address.
- In Infuse, Jellyfin for Android TV or Wholphin (tested), or Swiftfin, Findroid, Streamyfin or Kodi with JellyCon or Jellyfin for Kodi (should work): add a **Jellyfin** server with Caramel's address (with its port) and sign in with a Caramel account.
- Known not to work today: the Jellyfin app for LG TVs, Emby apps.
- Not tested yet: the Jellyfin app for Samsung TVs (Tizen).

## Limits to tell the user

- No built-in access from outside the home yet: use a reverse proxy or Tailscale Funnel.
- No music, photos or live TV. Video conversion is software only, up to 720p.
- Current list of what Caramel does, with a page per feature that says where it lives in the code: https://github.com/Zouhairmaj/caramel/blob/alpha/docs/FEATURES.md
