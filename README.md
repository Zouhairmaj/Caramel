<p align="center">
  <img src="assets/readme/banner.png" alt="Caramel — Your private cinema. Engineered in Rust." width="100%">
</p>

# Caramel

**Your private cinema. Engineered in Rust.**

Caramel is an ultra-lightweight, open-source media server written in pure Rust — designed to stream 4K HDR / Dolby Vision bit-perfect while idling at **~18 MB of RAM**, with zero cloud account, zero ads, and zero bloat.

> Website & 1-line installer: **https://caramel.video**

---

## Highlights

- **~18 MB RAM idle** — single static binary (`Axum` + `Tokio` + `SQLite WAL/FTS5` + embedded web UI).
- **Native MKV/MP4 header parser** — scans 10,000 files in seconds with zero `ffprobe` process spawning.
- **Home-Cinema Signal Fidelity** — Direct Play bit-perfect, pure-Rust MKV→HLS remux, on-the-fly **Dolby Vision Profile 7 → 8.1** RPU rewrite, TrueHD Atmos / DTS:X passthrough, and auto-detected GPU transcoding (VideoToolbox, NVENC, Intel QSV, VAAPI) with HDR→SDR tone-mapping.
- **Zero-Transcode Subtitles** — PGS/ASS client-side rendering + built-in OpenSubtitles hash matching (replaces Bazarr).
- **Keep Your Favorite TV Apps** — drop-in Jellyfin API compatibility for **Infuse**, **Kodi**, **Swiftfin**, **Findroid**, and **Jellyseerr**, plus 1-click Plex/Jellyfin migration and native 2-way **Trakt.tv** sync.
- **Native Everywhere** — macOS menu bar app (`/Applications/Caramel.app`), Synology NAS (`.spk` & 18 MB Docker), Windows, Linux & Raspberry Pi, with 1-click **Tailscale** remote access.

---

## Monorepo Layout

```text
caramel/
├── crates/             # Rust Cargo workspace (core, db, probe, scanner, metadata, subtitles, streamer, jellyfin-compat, server)
├── web/                # Embedded Cinema & Admin UI (React + Vite + TanStack Router/Query + Tailwind)
├── site/               # Companion site caramel.video (TanStack Start + Cloudflare Workers)
├── assets/             # Brand & 3D Amber Glass assets (.blend, .glb, .png)
├── tools/              # agent-build.sh (shared Rust cache + disk guard), ci/merge-guard.mjs
└── docs/               # Product & technical specification
```

---

## Quick Dev Start

```bash
# Check & test the Rust workspace (uses shared target cache + disk guard)
./tools/agent-build.sh check
./tools/agent-build.sh test

# Run the server locally
cargo run -p caramel-server
```

---

## License

MIT — see [LICENSE](./LICENSE).
