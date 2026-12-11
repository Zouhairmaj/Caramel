# Caramel — Product & Technical Specification

> [!NOTE]
> Living reference document for **Caramel** (open-source media server in Rust): vision, architecture, supported formats and roadmap, written before the first line of code.

---

## 1. Vision & non-negotiable principles (DNA)

**Promise:** build the lightest, fastest and most faithful open-source media server on the market, **with no equivalent** next to Plex and Jellyfin.

> **"The media server that runs in ~20 MB of RAM. Zero bloat, zero mandatory cloud, zero .NET: just your films and series, bit-perfect and instant."**

### Golden rules (for every feature)
- **A single self-contained binary**: HTTP server, SQLite database, scanner, remuxer and embedded web interface. Zero dependency on Docker, Postgres, Redis or .NET.
- **Strict resource budget**: **< 30 MB of RAM at rest**, start-up in **< 1 second**, 0 % CPU when idle.
- **100 % open source & privacy**: no mandatory cloud account, zero ads, zero tracking, zero paywall.
- **Respect the signal**: bit-perfect Direct Play by default → remux without re-encoding → GPU transcoding as a last resort.

---

## 2. Market study & competitive analysis

### Comparison of the current market

| Solution | Stack | Strengths | Major flaws (what people hate) |
| :--- | :--- | :--- | :--- |
| **Plex** | C++ / Legacy / Cloud | Well-known historical UI, easy remote access, clients everywhere | "Enshittification" (ads, forced VOD, paywalls on remote access), **mandatory cloud auth** (if Plex goes down, local breaks), recent slow and hated UI redesign, heavy on RAM |
| **Jellyfin** | C# / .NET | 100 % open source, free, large client ecosystem | Heavy (.NET / GC), dated default UI, **"kit of parts"** feel (you have to stack Bazarr + the Intro Skipper plugin + CSS themes), painful GPU setup, poor HEVC Direct Play in browsers |
| **Ferrofin** | Rust | Drop-in rewrite of Jellyfin, light, client-compatible | Strict copy of the Jellyfin architecture: no major innovation on UX, Dolby Vision or subtitles; no DLNA |
| **Rustyfin** | Rust (`Axum`/SQLite) | ~11 MB of RAM at rest, compatible with Jellyfin clients | Very young/minimal: few advanced features (subtitles, intro skipper, profiles, advanced scraping) |
| **Kroma** | Rust (`Axum`/SQLite) + React Native / Wasm | Clean HEVC Direct Play, Wasm modules (`kroma.whisper`), Docker/Synology `.spk`, dedicated TV apps | **"Video is never re-encoded"**: no transcoding engine, no HDR→SDR tone mapping, no DV P7→8.1 conversion, closed ecosystem (no Infuse / Jellyfin client compatibility) |

### Head to head: why we beat our number 1 competitor (**Kroma**)

| Criterion | **Kroma** | **Our server** |
| :--- | :--- | :--- |
| **Transcoding / 4G / bitrate** | None ("never re-encoded"): stuck with a 4K REMUX on 4G or an old PC | **Direct Play → Rust remux → automatic GPU transcode** as a safety net |
| **HDR → SDR tone mapping** | None (washed-out colours on SDR screens) | Automatic **native GPU tone mapping** |
| **Dolby Vision Profile 7 (Blu-ray)** | Not handled (100 % up to the client) | **On-the-fly P7 → P8.1 conversion** in Rust (`dolby_vision`) |
| **TV / mobile clients** | Locked into their React Native apps | **Jellyfin API compatibility** (Infuse, Apple TV, Kodi, Swiftfin, Findroid) |
| **PGS / ASS subtitles** | Limited to client support | **ASS (`libass` Wasm) & PGS without video transcoding** + auto-hash (replaces Bazarr) |
| **Migration** | Manual | **1-click import** of *Watched/Progress* history from Plex & Jellyfin |

> [!TIP]
> **Winning position:** Plex/Jellyfin are heavy and transcode too much; Kroma is light but too dogmatic (zero transcoding). We combine **pure Direct Play by default + Rust remux & DV P7→8.1 + clean GPU transcoding as a safety net** in ~20 MB of RAM.

### The 3 blind spots of the market we will exploit fully
Across feedback from `r/PleX`, `r/jellyfin` and `r/selfhosted`, three needs come up **again and again** and nobody solves them:
1. **1-click migration from Plex & Jellyfin**: today, leaving Plex is scary because you lose your whole *Watched / Unwatched / Progress* history. Reading `com.plexapp.plugins.library.db` (Plex) and `library.db` (Jellyfin) directly removes the biggest obstacle to adoption.
2. **Family-ready "all-in-one" (*WAF, Wife Acceptance Factor*)**: an Apple TV+ / Netflix-level UI from launch, with *Resume*, *Next episode*, *Skip Intro* and *Auto subtitles* **built in natively**, without ever installing plugins or external scripts.
3. **Zero-config GPU auto-detection**: detect and test Apple VideoToolbox, NVENC, Intel QSV and VAAPI automatically at start-up, without the user having to debug 15 FFmpeg flags.

---

## 3. Full media & codec matrix

| Category | Target formats & standards |
| :--- | :--- |
| **Containers** | `MKV`, `MP4` / `M4V`, `MOV`, `WebM`, `TS` / `M2TS`, `AVI`, Blu-ray folders (`BDMV`) |
| **Video codecs** | `H.264 / AVC` (8-bit & **10-bit Hi10P**), `H.265 / HEVC` (8/10/12-bit), **`AV1`** (8/10-bit), `VP9`, `MPEG-2`, `VC-1` |
| **HDR & colour** | `SDR`, `HDR10`, **`HDR10+`**, `HLG`, **`Dolby Vision` (Profiles 4, 5, 7 MEL/FEL, 8.1, 8.4)** |
| **Lossless / home cinema audio** | **`Dolby TrueHD + Atmos`**, **`DTS-HD Master Audio + DTS:X`**, `FLAC` (2.0 / 5.1 / 7.1), `ALAC`, `LPCM` |
| **Standard audio** | **`Dolby Digital Plus (E-AC-3) + Atmos`**, `AC-3`, `DTS`, `AAC`, `Opus`, `MP3`, `Vorbis` |
| **Text subtitles** | `SRT`, `WebVTT`, **`ASS / SSA`** (with extraction of embedded fonts), `TTML` |
| **Image subtitles** | **`PGS (.sup)`** (Blu-ray), **`VobSub (.idx/.sub)`** (DVD), `DVB-SUB` |

---

## 4. The 7 points where we beat Plex & Jellyfin

1. **On-the-fly Dolby Vision Profile 7 → 8.1 conversion**
   - Through the Rust crate `dolby_vision` (`dovi_tool`): real-time rewrite of the RPU metadata during the remux without re-encoding the video → 4K Blu-ray REMUX files play in real Dolby Vision on Apple TV / smart TVs without a purple screen.
2. **`PGS` (Blu-ray) and `ASS` (anime) subtitles without ever transcoding the video**
   - `ASS/SSA`: instant extraction of the fonts embedded in the MKV + client-side rendering (`libass` Wasm) while keeping 4K HDR Direct Play.
   - `PGS / VobSub`: client-side bitmap overlay **or** fast on-the-fly OCR conversion to WebVTT/SRT.
3. **Bit-perfect TrueHD Atmos & DTS:X + smart audio transcoding**
   - Raw passthrough at 0 % CPU to compatible clients (Nvidia Shield, Kodi, `mpv`).
   - On an incompatible client (browser, TV without eARC): **we never touch the 4K HDR video**, we only transcode the audio (E-AC-3 5.1 / Opus / AAC) with a **"Night Mode / Clear Voice"** toggle (real-time dynamic compression).
4. **Pure Rust MKV → fMP4/HLS remuxing (< 300 ms)**
   - Near-instant start and seek on 80 GB 4K REMUX files, without spawning an FFmpeg process as long as the video codec is compatible.
5. **Native binary inspection (zero `ffprobe`)**
   - Direct parsing of MKV/MP4 headers in pure Rust + parallelism (`jwalk` / `rayon`): scan of 10,000 files in a few seconds and fine detection of DV / Atmos / DTS:X profiles.
6. **Free hardware transcoding & HDR → SDR tone mapping**
   - Native hardware acceleration (Apple VideoToolbox, NVENC, Intel QSV, VAAPI) with clean GPU tone mapping for SDR screens.
7. **Automatic multi-version**
   - Smart pick of the best version available (`4K DV REMUX` on the TV vs `1080p` on a phone on 4G) without needless transcoding.

---

## 5. Technical architecture

```mermaid
flowchart TD
    subgraph Client["Clients"]
        Web["Cinema web UI (browser)"]
        TV["TV / mobile clients (Infuse, Swiftfin, Kodi through the Jellyfin API)"]
        Tray["Menu bar icon (macOS / Windows)"]
    end

    subgraph Binary["Single Rust binary (~15-20 MB)"]
        HTTP["HTTP / WebSocket server (Axum + Rustls)"]
        JCompat["Jellyfin API compatibility layer"]
        Stream["Streaming engine (Direct Play · Rust remux · DV P7→8.1 · FFmpeg GPU)"]
        Scan["Native scanner (MKV/MP4 headers · notify · name parser)"]
        Meta["Metadata & subtitles (TMDB · .nfo · OpenSubtitles hash · Whisper)"]
        DB[("SQLite WAL + FTS5 + WebP cache")]
    end

    Tray -->|"Opens the local UI"| Web
    Web --> HTTP
    TV --> JCompat --> HTTP
    HTTP --> Stream
    HTTP --> DB
    Scan --> DB
    Scan --> Meta --> DB
    Stream -->|"Zero-copy / Remux"| Disk[("Disks / NAS / SMB")]
    Scan --> Disk
```

### Planned Cargo workspace layout
```text
project-root/
├── crates/
│   ├── core/            # Shared types, config, errors
│   ├── db/              # SQLite (sqlx, WAL mode), migrations, FTS5 search
│   ├── probe/           # Native MKV / MP4 binary parser (zero ffprobe)
│   ├── scanner/         # Disk walk (jwalk), watcher (notify), Films/Series parsing
│   ├── metadata/        # TMDB, AniList, OMDb, Fanart.tv, .nfo reading, WebP cache
│   ├── subtitles/       # MKV extraction, OpenSubtitles/SubDL by hash, WebVTT conversion
│   ├── streamer/        # Direct Play (HTTP Range), MKV→fMP4/HLS remux, DV P7→8.1, GPU FFmpeg
│   ├── jellyfin-compat/ # Jellyfin API-compatible endpoints (Infuse / Apple TV / Android TV)
│   └── server/          # Axum API, WebSockets, auto TLS, embedded UI (rust-embed), --tray
└── web/                 # Cinema front end (Vite + React or Svelte + Tailwind + hls.js)
```

---

## 6. Metadata, cache & subtitles strategy

### Metadata sources
- **Priority 1 (offline):** existing local files (`.nfo`, `poster.jpg`, `fanart.jpg`).
- **Priority 2 (online):** **TMDB** (films, series, posters, backdrops, cast, collections), completed in v0.2/v0.3 by **AniList** (anime), **Fanart.tv** (transparent logos) and **OMDb** (IMDb/Rotten Tomatoes ratings).
- **Local optimization:** images downloaded **only once** and converted locally to light **WebP**.

### Shared community cache *(optional & anonymous)*
- A small open-source proxy service (JSON only, **never images**, to keep costs near zero):
  - Gives a **zero-config** experience (no need to create a TMDB key at install time).
  - Shares **"Skip intro / credits"** timestamps (*SponsorBlock*-style).
  - **Zero logs, zero accounts**, and can be turned off at any time in favour of a personal TMDB key or the 100 % offline mode.

### Built-in subtitles *(replaces Bazarr)*
- Direct extraction of the tracks embedded in MKV files.
- Automatic download by **file hash** (first 64 KB + last 64 KB, computed in < 1 ms) through **OpenSubtitles.com** / **SubDL** to guarantee exact sync.
- Offset setting (`-0.5s` / `+0.5s`) in the player.
- *(v0.3)* Local AI generation (`whisper-rs`) when no subtitle exists.

---

## 7. Distribution, installation & auto-update

A single Rust core built automatically through GitHub Actions (`cargo-dist`):

- **Universal 1-line install:** `curl -fsSL https://caramel.video/install.sh | sh` (and `irm https://caramel.video/install.ps1 | iex` on Windows):
  - Automatically detects the OS, CPU architecture and platform (macOS, Linux, Raspberry Pi, Synology).
  - **On macOS:** downloads without Gatekeeper quarantine, creates `/Applications/Caramel.app` (with the **Amber Glass** 3D icon), applies the free *ad-hoc* signature (`codesign -s -`) and starts the app in the menu bar.
- **Native automatic updates:** silent check against GitHub Releases + cryptographic verification (`ed25519`/`minisign`) + atomic replacement (`self-replace`) in 1 click from the menu bar or through `caramel update`.
- **1-click remote access (Tailscale):** automatic detection of Tailscale on macOS, Windows, Linux and native Synology (`tailscale serve` privately or `tailscale funnel` publicly + QR code), and a sidecar `docker-compose.yml` template for Docker.

| Platform | Distribution format | Specifics |
| :--- | :--- | :--- |
| **macOS** *(Apple Silicon & Intel)* | `install.sh` → `/Applications/Caramel.app` + Homebrew | **Menu bar** icon (`tray-icon`) + native **VideoToolbox** |
| **Windows** | `install.ps1` / `.msi` + `winget` | **System tray** icon + Windows Service option + **NVENC / Intel QSV / AMD AMF** |
| **Synology NAS** | **Docker image (~18 MB)** + **DSM 7 `.spk`** package | Multi-arch `x86_64` & `arm64`, automatic `/dev/dri` detection for **Intel QuickSync** |
| **Linux / Raspberry Pi / Unraid** | Static `musl` binary + `systemd` service + Docker | Minimal footprint for small SBCs / homelabs |

---

## 8. Feature catalogue (by category)

### A. Library, scan & metadata
- Ultra-fast parallel scan (`jwalk` + `rayon`) and real-time folder watching (`notify`).
- **Native binary inspection in Rust** of MKV/MP4 headers (codecs, HDR/DV, audio/subtitle tracks, **zero `ffprobe`**).
- **Forgiving scanner** for imperfect file names + an **"Unmatched files"** tab to match in 1 click (zero phantom films).
- Smart file name parsing (films, series `S01E02`, anime, editions, automatic multi-version).
- **TMDB**, **AniList** (anime), **Fanart.tv** (logos), **OMDb** (ratings) enrichment + local files read first (`.nfo`, `poster.jpg`).
- Local image cache automatically converted to light **WebP** + an **anonymous shared metadata cache** option.
- Embedded **SQLite** database (WAL mode) + instant **FTS5 search (< 5 ms)** + **smart collections & playlists** (dynamic rules, chronological order across films/series).

### B. Video, audio & HDR engine
- Bit-perfect **Direct Play** (zero-copy HTTP `Range`): 4K, HDR10+, Dolby Vision, TrueHD Atmos, DTS:X untouched.
- **Pure Rust MKV → fMP4/HLS remuxing** (< 300 ms start and seek, without FFmpeg as long as the video codec is compatible).
- **On-the-fly Dolby Vision Profile 7 → 8.1 conversion** (Rust `dolby_vision`) without re-encoding the video.
- **Zero-config GPU auto-detection**: Apple VideoToolbox, NVIDIA NVENC, Intel QSV, VAAPI.
- Clean hardware **HDR → SDR tone mapping** on the GPU + audio-only transcoding (without touching the 4K HDR video) + **Night Mode** (dialogue normalization).
- Blu-ray folder (`BDMV`) support and automatic pick of the best available version (4K vs 1080p depending on screen/network).

### C. Subtitles *(replaces Bazarr)*
- Instant extraction of embedded tracks (`SRT`, `WebVTT`, `ASS/SSA` + fonts, `PGS`, `VobSub`).
- **Smart audio & subtitle memory per series** (e.g. original Japanese audio + French subtitles remembered for a whole series/anime + clean handling of *Forced / Signs & Songs* tracks).
- Client-side **`ASS` (`libass` Wasm) and `PGS`** rendering **without ever forcing video transcoding**.
- Automatic download by **file hash** (< 1 ms) through OpenSubtitles / SubDL + preferred language profiles.
- Manual offset (`-0.5s` / `+0.5s`) in the player + automatic audio sync.
- **Local AI (`whisper-rs`)** subtitle generation when no subtitle exists.

### D. Cinema & social experience (embedded web UI)
- Clean cinema interface with customizable **native smart home rows (*Smart Hubs*)** (hero banner, *Resume*, *Next episode*, *Under 1h40 for tonight*, *Best-rated unwatched*, *Collections*, `⌘K` search).
- **Native Watch Party** (WebSocket: watch a film in sync remotely through a simple link).
- Automatic **Skip Recap, Skip Intro & Skip Credits** (Rust audio fingerprint + optional community sharing).
- **Native requests & calendar** *(Overseerr-lite style)*: family/friends request list, TMDB release calendar, missing episode detection.
- Offline download mode (light pre-transcoding for mobile/travel).

### E. Accounts, family & local security
- **100 % local admin account** created in 30 s at first launch (username + `Argon2`-hashed password in SQLite; zero cloud account, zero mandatory email).
- **Multi-user & family profiles**: created directly or through an **invitation link** for relatives.
- History (*Watched / Unwatched / Progress*), audio/subtitle languages and **per-profile permissions** (allowed folders, parental control).
- **Living room comfort vs remote**: quick Netflix-style picker (+ optional **4-digit PIN**) on the local network, full password required remotely.

### F. Client ecosystem, migration & \*Arr
- **Native Jellyfin API compatibility**: plug in **Infuse** (Apple TV/iOS/Mac), **Kodi** (Nvidia Shield), **Swiftfin**, **Findroid**, smart TV apps and **Jellyseerr** from day one.
- **Native Trakt.tv integration (free, per profile)**: real-time scrobbling and two-way sync of the *Watched / In progress / Watchlist* history (OAuth sign-in in 10 s, no subscription or external plugin).
- **1-click migration from Plex & Jellyfin**: reads their SQLite databases directly to import *Watched/Progress* history.
- **\*Arr webhooks** (Radarr / Sonarr): surgical scan of a single folder in < 50 ms as soon as a file arrives.
- **Optional WebDAV / DLNA** for VLC and universal third-party players.

### G. Server, activity *(replaces Tautulli)*, backup & remote access
- **Native activity & stats dashboard**: live streams, Direct Play vs transcode, bitrate, RAM/CPU (`~18 MB`), history, Discord/Telegram notifications.
- **1-file hot backup (`.tar.zst`)**: SQLite snapshot without downtime (`VACUUM INTO`), automatic schedule with rotation to a local/NAS folder, **iCloud Drive** or **S3 / R2 / Backblaze B2** (optionally encrypted), and 1-click restore on a new server.
- **Open exports (zero lock-in)**: **JSON / CSV** export of the catalogue and history, plus optional export of **`.nfo` + posters** next to the video files.
- **macOS menu bar / Windows system tray** (`--tray`): live status, open the UI, start a scan, launch at login.
- **1-click remote access through Tailscale**: auto-detection + *Private* (`tailscale serve`) / *Public* (`tailscale funnel`) button + QR code (+ automatic Let's Encrypt TLS / reverse proxy).
- **1-line install** (`install.sh` → `/Applications/Caramel.app`) and **native auto-update** verified by cryptographic signature (`ed25519` + `self-replace`).

---

## 9. What we do NOT do (anti-bloat)
- ❌ **No home-made native TV/mobile players at first**: we put 100 % of our energy into building the **best server**, compatible with the best players that already exist (**Infuse, Kodi, Swiftfin, Findroid, Jellyfin TV apps**).
- ❌ Ad-funded TV channels, sponsored VOD catalogue or external recommendations.
- ❌ Mandatory cloud account, telemetry or paywalled features.
- ❌ Built-in torrent client, indexers or automated downloading (we stay 100 % clean, light, and compatible with Radarr/Sonarr through webhooks).
- ❌ Photos, ebooks or games in the core (absolute focus on **films, series & anime**).

---

## 10. Development process & workflow *(day 1, inherited from Kinomo)*

Full process active **from the first commit**:

### Branches & releases
- **`alpha` (integration)**: every task PR lands there as a **squash** (merged by the orchestrator through `merge-guard`). Publishes nothing.
- **`beta` (pre-releases)**: **1 PR per wave** `alpha → beta` as a *merge commit* (with the person's explicit agreement) → publishes a GitHub Releases beta (`cargo-dist`). Then `beta` is brought back into `alpha` automatically (`Sync beta to alpha` workflow, merge commit).
- **`main` (production)**: only the "Ship to prod" PR or `hotfix/*` (with the person's agreement).
- Automatic branch deletion after merge **turned off** on GitHub (protects `alpha`).

### Guard rails, quality & agents
- **"Latest versions first" rule**: official check before any crate/tool choice + **table of versions** in `CLAUDE.md` / `AGENTS.md`.
- **Merge guard (`tools/ci/merge-guard.mjs`)**: blocks any direct merge (`gh pr merge` forbidden), checks `baseRefName`, green CI on the last commit, a review (Bugbot or independent review `Relu: <sha>`), the Conventional Commit type (`feat`/`fix`/`perf` reserved for what the user sees) and the `Vérifié:` line.
- **Agent hygiene**: isolated worktrees per batch, **never `git stash`**, no stacked PRs by default, **circuit breaker** (max 2 review round trips / 3 build failures).
- **Shared Rust cache (`tools/agent-build.sh`)**: `mbx` when installed (compiled crates reused across worktrees, self-pruning target directories within a disk budget), else `sccache` / `CARGO_TARGET_DIR` shared between worktrees; a lock (1 full build at a time) and a free disk space threshold.
- **Differential tests**: automatic validation of the native MKV/MP4 binary parser against `ffprobe`.
- **Skills pinned in the repository**: 10 skills, each required at a set moment (`CLAUDE.md` §3, rule 11): `spec-standards-review`, `verification-before-completion`, `systematic-debugging`, `test-driven-development`, `break-ui`, `review-animations`, `security-audit`, `receiving-code-review`, `pr`, `writing-for-agents`.
- **Kite before code**: every new screen goes through a `DRAFT` page in Kite before the code ticket is opened.
- **Linear**: statuses `Backlog → Todo → In Progress → Blocked / In Review → Done`, 1 project per version, 1 milestone per beta wave, a wave status file kept by the orchestrator.
- **Zero telemetry in Caramel** (no Sentry/PostHog in the media server; possibly Sentry only on the `caramel.video` website).
- **English everywhere outside people can see** (code, docs, release notes, commits, PRs): see `CLAUDE.md` §0.

---

## 11. Decisions made & open

- ✅ **Name & identity:** **Caramel** (*Caramel Media Server*), domain **`caramel.video`**, **Amber Glass** 3D icon, pure neutrals (`#FFFFFF` / `#000000` / `#1C1C1E`), amber accent `#D97706`, `SF Pro / Inter` + `JetBrains Mono` typography.
- ✅ **Server stack:** Rust (`Axum` + `Tokio` + `SQLite WAL/FTS5` + `rust-embed` + `tray-icon`).
- ✅ **Embedded UI stack (`web/`):** React + Vite + **TanStack Router & Query** + Tailwind (static SPA export embedded in the Rust binary through `rust-embed`; zero Node.js at runtime).
- ✅ **Companion site stack (`caramel.video`):** full Cloudflare (Workers + R2/KV + **TanStack Start**) for the landing page, the docs, `install.sh` and the future anonymous metadata/Skip-Intro cache.
- ✅ **Day 1 process:** `alpha` → `beta` → `main` + `merge-guard` + `agent-build.sh` + Linear + Kite.
- ✅ **Language:** everything public is in English (decided 2026-12-10).
- ⏳ **Open-source license:** **MIT / Apache-2.0** (permissive) vs **AGPL-3.0** (protects against proprietary cloud forks).
