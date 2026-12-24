# CLAUDE.md — Caramel repository rules

> Living document that is authoritative for every AI agent (Claude Code, Antigravity/Gemini, Codex…) working on **Caramel**.

## 0. Language: English for everything outside people can see

The repository is public. **Everything an outside person can see is written in English**: code, comments, log and error messages, UI text, docs and every `.md` file (`README.md`, `docs/`, this file…), scripts and workflows, release notes, `CHANGELOG.md`, GitHub releases, commit messages, PR titles and bodies, and GitHub comments.

- **Release notes and changelogs are English only** (`release-notes/<version>.md`, `CHANGELOG.md`, GitHub release, caramel.video/changelog). No French block any more: `tools/release/release_notes.py` and `tools/release/notes-prompt.md` only write English.
- Internal tracking stays in French: Linear tickets and conversations with Zouhair. The git history is not rewritten.
- Test data may hold other languages on purpose (French file names, language names such as "Français", `Générique de fin` chapter titles): that is data, not text to translate.
- Command-line flags that already exist (`merge-guard.mjs --verifie suite|ciblés|aucun`) stay as they are, so that existing scripts keep working.

## 1. Main rule: latest versions first

Before adding a dependency or a tool, or starting a piece of work, **always check the latest stable version at the official source** (crates.io, npm, official docs), never from memory.

### Table of checked versions (December 4, 2026)

| Tool / Crate | Checked version | Reason / Note | Review |
| :--- | :--- | :--- | :--- |
| Rust (`rustc` / `cargo`) | `1.100.1` (edition `2024`) | Latest stable (checked December 10, 2026), used by CI and release builds (`stable` toolchain); MSRV `1.99` (`rust-version` in `Cargo.toml`: 1.98 cannot read the manifests) | 2027-03 |
| `axum` | `0.8.9` | Latest stable on crates.io | 2027-03 |
| `tokio` | `1.54.1` | Latest stable on crates.io (MSRV 1.85) | 2027-03 |
| `sqlx` | `0.9.1` | Latest stable on crates.io (MSRV 1.94) | 2027-03 |
| `tower-http` | `0.7.1` | Latest stable on crates.io | 2027-03 |
| `rust-embed` | `8.14.0` | Latest stable on crates.io | 2027-03 |
| `tray-icon` | `0.28.0` | Latest stable on crates.io (checked 2026-12-08) | 2027-03 |
| `window-vibrancy` | `0.8.1` | Windows 11 Acrylic background of the notification area panel (DWM system backdrop), Windows only, checked 2026-12-08 (MSRV 1.77) | 2027-03 |
| `tao` | `0.38.0` | Event loop of the menu (macOS/Windows) and borderless window of the Windows panel, checked 2026-12-08 | 2027-03 |
| `wry` | `0.58.2` | System webview (WebView2) of the notification area panel, embedded HTML, Windows only (the macOS menu is a native `NSMenu` in Swift, crate `caramel-macos-menu`), checked 2026-12-08 | 2027-03 |
| `winresource` | `0.1.34` | App icon (packaging/windows/caramel.ico) built into caramel.exe, Windows-only build dependency (`CAR-207`), checked 2026-12-09 | 2027-03 |
| `semver` | `1.0.28` | Compare the installed version with GitHub releases (app updates, beta/stable channel), checked 2026-12-08 | 2027-03 |
| `aws-lc-rs` | `1.19.0` | Ed25519 check of Mac updates (`CAR-19`); already compiled into the binary (TLS of `reqwest`/`rustls`), no new code, checked 2026-12-09 | 2027-03 |
| `if-addrs` | `0.16.0` | Network interfaces: local network address in the menu when a VPN (Tailscale) holds the default route, checked 2026-12-08 | 2027-03 |
| `mdns-sd` | `0.23.0` | Answers `caramel.local` and announces the `_http._tcp` service on the home network (`CAR-110`, `crates/caramel-server/src/mdns.rs`); pure Rust, one thread, shares UDP 5353 with the system responder; brings a second `if-addrs` (0.15) that it pins; MIT/Apache-2.0, checked 2026-12-14 (MSRV 1.71) | 2027-03 |
| `dolby_vision` | `3.4.0` (patched copy in `vendor/dolby_vision`) | Latest stable on crates.io (MSRV 1.88), used through `[patch.crates-io]` with bounds on the counts read from a file; see `vendor/dolby_vision/README.md` before updating | 2027-03 |
| `blurhash` | `0.2.3` | BlurHash of posters, backdrops and episode images for the Jellyfin apps' blurred previews (`CAR-343`); pure Rust, no `unsafe`, MIT/Apache-2.0, checked 2026-12-14 | 2027-03 |
| `fast_image_resize` | `6.2.0` | Pure Rust SIMD image resizing (ARMv8 NEON / x86 AVX), zero `unsafe` on the caller's side, `image` feature | 2027-03 |
| `filmcraft-ac3` | `0.9.0` | Pure Rust AC-3/E-AC-3 decoder, zero `unsafe`, checked 2026-12-06 (MSRV 1.95) | 2027-03 |
| `opus-pure` | `0.2.6` | Pure Rust Opus encoder & decoder (5.1 multistream), zero dependencies, checked 2026-12-06 (MSRV 1.88) | 2027-03 |
| `symphonia` | `0.6.1` | Pure Rust audio decoders (AAC, FLAC, ALAC, MP1, MP2, MP3, Vorbis, PCM; MP1 and MP2 for TV recordings, `CAR-104`, `CAR-379`; ALAC of MP4 and MKV files, `CAR-388`), zero `unsafe`, checked 2026-12-07, MP2 feature checked 2026-12-19, MP1 2026-12-22, ALAC 2026-12-24 (its decoder is MPL-2.0 like the rest) (MSRV 1.85) | 2027-03 |
| `rust_h264` | `0.6.1` | Pure Rust H.264/AVC decoder (8/10-bit), 0 dependencies by default, checked 2026-12-07 (MSRV 1.89) | 2027-03 |
| `rust_h265` | `0.4.1` | Pure Rust H.265/HEVC decoder (Main & Main 10 10-bit), 0 dependencies, checked 2026-12-07 (MSRV 1.88) | 2027-03 |
| `rusty_aac` | `2.3.0` | Pure Rust AAC 1..8ch decoder (LC/Main/HE-AAC v1/v2/PCE) & AAC-LC encoder, 0 dependencies, Apache-2.0, checked 2026-12-08 (MSRV 1.85) | 2027-03 |
| `rusty_flac` | `0.5.2` | Pure Rust lossless FLAC encoder & decoder, 0 dependencies by default, Apache-2.0, checked 2026-12-08 (MSRV 1.85) | 2027-03 |
| `ttf-parser` | `0.25.1` | Pure Rust TrueType/OpenType parser, zero dependencies, checked 2026-12-07 (MSRV 1.63) | 2027-03 |
| `libpgs` | `0.6.0` | Pure Rust extraction & RLE decoding of Blu-ray PGS subtitles (`.sup`), checked 2026-12-07 | 2027-03 |
| `futures-core` | `0.3.34` | `Stream` trait only, to hand direct play blocks to the HTTP layer without a copy; already compiled into the binary (dependency of `axum`, `hyper`, `tokio-util`), checked 2026-12-09 | 2027-03 |
| `dhat` | `0.3.3` | Dev-dependency only: allocation budgets of the hot paths in `crates/caramel-streamer/tests/alloc_*.rs` (`CAR-346`: one Direct Play range, one HLS piece) and `crates/caramel-server/tests/alloc_card_list.rs` (`CAR-361`: one list answered from the catalog cache), one test per file since it allows one profiler per process; MIT/Apache-2.0, checked 2026-12-14 | 2027-03 |
| `tokio-rustls` | `0.26.6` | Dev-dependency only: the fake GitHub served over HTTPS in `crates/caramel-server/tests/updates_flow.rs` (`CAR-277`); already compiled into the binary (TLS of `reqwest`), checked 2026-12-11 | 2027-03 |
| `flate2` | `1.1.11` | zlib decompression (pure Rust `miniz_oxide`) for compressed MKV tracks, checked 2026-12-07 (MSRV 1.67) | 2027-03 |
| `oxideav-dts` | `0.0.3` | Pure Rust DTS Core decoder (without `oxideav-core`), checked 2026-12-07 against FFmpeg (MSRV 1.95) | 2027-03 |
| `truehd` | `0.8.1` | Pure Rust Dolby TrueHD decoder, checked 2026-12-07 against FFmpeg (MSRV 1.88) | 2027-03 |
| `craft-video` / `craft-media` | git `storytold/craft-libs` @ `0f07a23b` | Pure Rust video codecs (8-bit H.264, HEVC, VP9, AV1, MPEG-2, VP8, ProRes decoders; H.264 encoder) for the fallback transcoding of `CAR-18`; VP8 and ProRes features turned on 2026-12-24 (`CAR-388`), not on crates.io (the `filmcraft-*` 0.9.0 crates are frozen copies of them), MIT/Apache, checked 2026-12-08 (MSRV 1.95) | 2027-03 |
| `objc2-video-toolbox` / `objc2-core-media` / `objc2-core-video` / `objc2-core-foundation` | `0.3.2` | macOS only, in `crates/caramel-hwcodec`: VideoToolbox H.264 encoding on the Mac's video chip for the fallback transcode (`CAR-171`); `objc2` 0.6 and `objc2-core-foundation` were already compiled into the Mac binary (`tray-icon`, `tao`), checked 2026-12-13 | 2027-03 |
| `kodecs-vaapi` / `kodecs-nvenc` | `0.4.2` / `0.4.1` | x86-64 Linux with glibc only, in `crates/caramel-hwcodec`: H.264 encoding on Intel/AMD (VA-API) and NVIDIA (NVENC) chips for the fallback transcode (`CAR-295`); they load the vendor libraries at run time, nothing is linked; BSD-3-Clause / MIT, from `moq-dev/kodecs`; `kodecs-vaapi`'s README says it was written by an AI agent and tested by its authors on Intel and AMD chips; **never run on a real chip by Caramel**, hence off by default (`Backend::proven()`), checked 2026-12-13 (MSRV 1.91) | 2027-03 |
| `cudarc` | `0.19.10` | CUDA context for NVENC, same version and features as `kodecs-nvenc` asks for (`driver`, `fallback-dynamic-loading`, `cuda-12020`: no CUDA toolkit at build time), checked 2026-12-13 | 2027-03 |
| `libloading` | `0.9.1` | Looks for `libcuda` before `cudarc` does (it panics when the library is missing); already a dependency of both `kodecs` crates. On Windows, finds the six `mfplat.dll` functions of the Media Foundation encoder at run time (`CAR-318`), checked 2026-12-13 | 2027-03 |
| `windows` | `0.62.2` (latest: `0.101.0`) | Windows only, in `crates/caramel-hwcodec`: COM interfaces and constants of Media Foundation for H.264 encoding on NVIDIA, Intel and AMD chips (`CAR-318`), `GlobalMemoryStatusEx` for the machine's RAM (`CAR-354`, runs at every start-up), and `GetProcessMemoryInfo` for the memory Caramel uses (`CAR-365`, Settings › Server). Kept at the version `wry` 0.58 and `tao` 0.38 already compile, so the binary holds one copy; move it when they move. **Never run on a real chip by Caramel**, hence off by default, checked 2026-12-13 | 2027-03 |
| Intel VA-API libraries in the x86_64 Synology package | Debian 12: `libva` `2.17.0`, `intel-media-va-driver` `23.1.1`, `i965-va-driver` `2.4.1` | Shipped as files, not linked (`packaging/synology/fetch-video-drivers.sh`, `CAR-317`): Debian 12 has the glibc of DSM 7.2 (2.36), so newer Debian builds would not load there; the image tag is not pinned, the versions built are listed in the package's `chip/licenses/VERSIONS`; MIT/BSD, checked 2026-12-13 | 2027-03 |
| `tikv-jemallocator` | `0.8.0` | Global allocator of the static musl builds (Synology `.spk`, Linux arm64, Docker arm64, `CAR-342`): HLS pieces about 3x faster than musl's allocator, mimalloc left out (twice the memory); and of the Mac app (`CAR-363`): 40 MB instead of about 200 MB one minute after 4 HLS players; MIT/Apache-2.0, jemalloc itself BSD-2-Clause, checked 2026-12-14 | 2027-03 |
| `tikv-jemalloc-ctl` | `0.8.0` | Static musl builds and the Mac app, in `crates/caramel-hwcodec` (`memory.rs`): starts jemalloc's background purge thread (not on macOS, where jemalloc has none) and sets how fast freed memory goes back to the system (`CAR-355`); same `tikv-jemalloc-sys` as `tikv-jemallocator`, MIT/Apache-2.0, checked 2026-12-14 | 2027-03 |
| `tikv-jemalloc-sys` | `0.8.0+5.4.0` | Mac app only, in `crates/caramel-hwcodec` (`memory.rs`): Caramel's own purge thread calls `arena.<all>.decay`, a key with no value that `tikv-jemalloc-ctl` cannot call (`CAR-372`); already compiled in (dependency of `tikv-jemallocator` and `tikv-jemalloc-ctl`), MIT/Apache-2.0, checked 2026-12-15 | 2027-03 |
| `mbx` (mr-boxington) | `2.0.1` | Shared Rust build cache used by `tools/agent-build.sh` when installed (`CAR-252`); measured on the Mac: a second worktree builds in 5 s instead of 102 s and adds 37 MB, MIT, checked 2026-12-10 | 2027-03 |
| `cargo-nextest` | `0.9.152` | Test runner of the CI (`ci.yml`, `CAR-345`): each test in its own process, all test binaries in parallel (92 s instead of 121 s for the suite on 4 cores); doctests still run with `cargo test --doc`. Installed by `taiki-e/install-action`, checked 2026-12-14 | 2027-03 |
| `cargo-auditable` | `0.7.8` | Release builds (`build-spk.yml` with `cargo auditable zigbuild`, `build-windows.yml`, `build-macos.yml`, `CAR-345`): writes the dependency list into the binary (`.dep-v0` section) for `cargo audit bin`, Trivy, Grype or Syft. Installed by `taiki-e/install-action`, checked 2026-12-14 | 2027-03 |
| Inno Setup | `7.1.1` | Builds the Windows installer (`packaging/windows/caramel.iss`, `CAR-175`); the script also compiles with 6.3+, the CI uses the runner's copy or installs it from Chocolatey; latest stable on jrsoftware.org, checked 2026-12-11 | 2027-03 |
| Node.js / pnpm | `24.22.1` / `10.30.1` | Latest local stables | 2027-03 |
| FFmpeg / ffprobe | `7.1` | Reference for differential tests & GPU fallback | 2027-03 |

## 2. Branches: `alpha`, `beta`, `main`

```text
task PR ──squash──▶ alpha ──(1 PR per wave, merge commit)──▶ beta ──("Ship to prod")──▶ main
```

- **`alpha`**: daily integration. **GitHub merges task PRs on its own** (auto-merge, squash) once the two checks the `alpha` ruleset requires are green: `CI OK` (`ci.yml`) and `Relu` (`relu.yml`, set by `tools/ci/relu-gate.mjs`: a `Relu: <head sha>` from the owner or a collaborator, or a docs-only diff; red for a `feat`/`fix`/`perf` title on a tooling-only PR). Agreed by Zouhair on 2026-12-11, so alpha merges no longer need the Mac or a fresh sentence from him. Whoever opens a PR into `alpha` turns auto-merge on right away (`gh api -X PUT repos/Zouhairmaj/caramel/pulls/<n>/ccr/auto_merge -f merge_method=squash` from a cloud session, or `gh pr merge <n> --auto --squash`, the only allowed use of `gh pr merge`); the reviewer posts the `Relu:` as a PR review so `relu.yml` sees it. "Owner or collaborator" includes the agents, which post with the owner's token: as with merge-guard, the gate trusts the review process, it does not prove a second person looked. A `chore/sync-beta-to-alpha-conflict-*` PR (opened by hand from the branch the sync pushes on a conflict) keeps a merge commit: turn auto-merge on with `merge_method=merge`, or use merge-guard. `node tools/ci/merge-guard.mjs merge <PR> --verifie <suite|ciblés|aucun>` stays available for a manual merge. After each release, the `Sync beta to alpha` workflow (agreed by Zouhair, 2026-12-07) pushes the merge commit to a `chore/sync-beta-to-alpha-*` branch and sets `Relu` on it (beta is already reviewed); **whoever ran the release then opens a PR from that branch into `alpha` and turns auto-merge on with `merge_method=merge`** (commands in the job summary). The job cannot finish alone: a push or PR made with `GITHUB_TOKEN` starts no CI, and a `workflow_dispatch` CI run does not count for a required check. Publishes nothing.
- **`beta`**: pre-releases. **The person's explicit agreement is required**, 1 PR per wave as a *merge commit*. After each release, the `Sync beta to alpha` workflow prepares a `chore/sync-beta-to-alpha-*` branch that brings `beta` back into `alpha` (merge commit), and whoever ran the release opens its PR; see the `alpha` bullet for the PR it needs; on a conflict it pushes a `chore/sync-beta-to-alpha-conflict-*` branch (beta only) and reports it as an error annotation, while staying green so Deploy site still runs: open a PR from it, resolve, and merge it as a merge commit (auto-merge with `merge_method=merge`, or merge-guard).
- **`main`**: stable production. **The person's explicit agreement is required**.
- **Strictly forbidden**: a direct `gh pr merge` (only `--auto` into `alpha` is allowed), or merging through the GitHub UI.
- `feat:`, `fix:` and `perf:` commits are **strictly reserved for what the end user sees**. Tooling, CI, build and scripts use `ci:`, `build:`, `chore:`, `test:` or `docs:`.

## 3. Strict rules for agents

1. **Isolated worktree**: each batch works in its own `git worktree` created from `origin/alpha`. Never directly in the person's main folder.
2. **Never `git stash`** (nor `push`, `pop`, `apply`, `drop`): the stack is shared by all worktrees. Use a temporary commit on your branch.
3. **No stacked PRs by default**: 1 branch and 1 PR per task (or 1 PR for a batch touching the same files). Rebase + `git push --force-with-lease` on your own branch only.
4. **Builds through `./tools/agent-build.sh`**: it uses the `mbx` build cache when installed (compiled crates reused across worktrees, each checkout's `target/` kept in the mbx store within a 20 GiB budget, evicted below 15 GiB free; `MBX_GC_MAX_TOTAL_SIZE` / `MBX_GC_MIN_FREE_SIZE`, applied to the script's own mbx runs only), else a shared `CARGO_TARGET_DIR` (with `sccache` if installed); `CARAMEL_BUILD_CACHE=mbx|sccache|none` forces one. It also takes a lock (1 full build at a time) and checks that at least **12 GB of free disk space** remain (`CARAMEL_BUILD_MIN_FREE_GB`). The release runner does not use it.
5. **Differential tests**: any change to the native binary parser (`crates/probe`) must be validated by differential tests against `ffprobe`.
6. **Circuit breaker**: at most **2 review round trips** on the same PR or **3 consecutive build/test failures** on the same problem → stop and hand back to the orchestrator.
7. **Zero telemetry in the Caramel server**: no user data or crash report is sent outside from the server binary.
8. **Kite before code**: every new UI screen is validated in Kite (`DRAFT` page) before it is implemented.
9. **In Review ≠ rework**: if an agent picks a PR up again after review, the task goes back to `In Progress` in Linear until the new push.
10. **Feature catalog (`docs/FEATURES.md` + `docs/features/`)**: it lists every feature of the app, user-facing and internal (engine, APIs, data, security, the desktop app shell), not the tooling or CI. A PR that adds, changes or removes one updates its row and its page in the same PR (status, verified level, *Where in the code*, limits, links), following the `feature-catalog` skill. Caramel's project fields: `platforms` in the front matter of every page (where it runs or where you see it: web app, Jellyfin apps, Mac, Windows, Linux, Docker, Synology, server, all), and a *Compared to Plex / Jellyfin* section on user-facing pages (only verified facts, otherwise "Not compared yet."). `verified: device` means tried on ZouNAS, the owner's Mac, or a real TV or phone app.
11. **Mandatory skills (`.claude/skills/`)**: each skill below is required at the moment shown, and only then. Load it (read its `SKILL.md`) before doing that step, and list the skills you used in the PR body (`Skills:` line). This table is the full list: a new skill joins `.claude/skills/` together with its row here.

    | Moment | Skill |
    | :--- | :--- |
    | Looking for the cause of a bug or a failing test, before proposing a fix | `systematic-debugging` |
    | Fixing a bug: write a test that fails first, then the fix | `test-driven-development` |
    | Any visible change (web app `web/`, site `site/`, Mac menu, Windows panel) | `break-ui` |
    | A PR that adds or changes an animation or transition | `review-animations` |
    | Anything touching accounts, sign-in, passwords, sessions or tokens, file paths, or access from the Internet | `security-audit` (focused review of the change, not a full audit) |
    | Editing `CLAUDE.md`, `AGENTS.md`, `REVIEW.md` or a skill | `writing-for-agents` |
    | Before opening a PR or saying the work is done | `verification-before-completion` |
    | Before opening a PR that changes Rust code (`.rs` files): review its Rust diff | `rust-review` |
    | Writing a PR body | `pr` |
    | Handling CodeRabbit or review comments | `receiving-code-review` |
    | A PR that adds, changes or removes a feature of the app (rule 10), or reviewing one | `feature-catalog` |
    | Before every merge into `alpha` (the local `Relu: <sha>` review) | `spec-standards-review` |

## 4. Non-negotiable architecture & principles

- **Resource budget:** < 50 MB of RAM at rest, start-up < 1 s, a single self-contained binary. Checked on every Rust PR by the `Performance budget` CI job (`tools/ci/perf-budget.py`, §6).
- **Use all the hardware, in every install mode** (`CAR-316`): Synology `.spk`, Docker, Linux, Mac app and Windows app each use everything the machine offers. Video chip first: decode and encode on it where the platform allows (Apple VideoToolbox, Intel Quick Sync, NVIDIA NVENC, AMD, VAAPI) and fall back to software only when the chip is missing or fails. Then every CPU core for parallel work (scans, conversions, thumbnails) and the free RAM for caches, while staying inside the resource budget at rest. A PR that adds or changes heavy work (decoding, encoding, scanning, image work) says in its body which hardware it uses in each install mode, and names the follow-up ticket for any install mode left on software.
- **Zero `ffprobe` in scans:** `crates/probe` reads MKV/MP4 headers directly in Rust.
- **Embedded UI (`web/`):** React + Vite + TanStack Router/Query + Tailwind, compiled to static files and embedded through `rust-embed` (zero Node.js at runtime).
- **Companion site (`site/`):** `caramel.video` in TanStack Start on Cloudflare Workers.
- **Design & mockups (Kite):** https://kite.new/p/8jxb3pd62kxkr7qc
- **Agent skills:** copied and pinned in `.claude/skills/` (with their licenses), each required at a set moment (§3, rule 11); `CLAUDE.md` always wins.
- **Review:** follow `REVIEW.md`; automatic **CodeRabbit** review (`.coderabbit.yaml`, free for open source) + independent local review (`Relu: <sha>`).

## 5. Rust rules (lints)

Taken from [BeautifulRust](https://github.com/morganlinton/BeautifulRust) (`lints/lints.toml`, `lints/clippy.toml`, skills `rust-best-practices` and `rust-review`), without the rules made for published libraries (`CAR-222`, 2026-12-10).

- **Blocking** (CI: `cargo clippy --workspace --all-targets -- -D warnings`, locally `./tools/agent-build.sh clippy`): everything in `[workspace.lints]` of `Cargo.toml`, that is `clippy::all`, `unsafe_code = "forbid"` (except `crates/caramel-macos-menu`, the Swift FFI bridge, and `crates/caramel-hwcodec`, the video chip bridge, which copy the same rules with `unsafe_code = "deny"`) and 8 BeautifulRust rules: `allow_attributes_without_reason`, `dbg_macro`, `todo`, `redundant_clone`, `clone_on_ref_ptr`, `rc_buffer`, `string_add`, `unchecked_time_subtraction`.
- **Non-blocking**: the rest (pedantic, `as` conversions, `unwrap_used`, `unreachable_pub`…) is counted by `./tools/ci/clippy-report.sh` ("Clippy report" step of the CI, job summary). Fix them crate by crate; when a rule drops to 0, move it into `Cargo.toml` to make it blocking.
- **Left out**: `missing_docs`, `missing_errors_doc`, `missing_panics_doc`, `exhaustive_enums`, `print_stdout`, `print_stderr`.
- **Silencing a warning**: `#[expect(clippy::rule, reason = "why")]`, never an `#[allow]` without `reason`. `#[expect]` itself reports when it is no longer needed. Keep `#[allow(..., reason = "...")]` only for a non-blocking rule (it is not active in the CI, where `#[expect]` would fail).
- **Panics**: no `unwrap()` in production code; `expect("why this cannot fail")` or `?`. In tests, `unwrap`/`expect` are allowed (`clippy.toml`).
- **Clones**: `Arc::clone(&x)` rather than `x.clone()` on an `Arc`/`Rc`, so the cheap copy is visible.

## 6. Invariants and gotchas

### Invariants: keep them

Each line is a guard that already exists and protects users. Keep it working in every change; loosening or removing one needs Zouhair's agreement, written in the PR body.

- **Resource budget in CI**: the `Performance budget` job (`ci.yml`, `tools/ci/perf-budget.py`, `CAR-286`) fails a PR whose server takes 1 s or more to start, holds 50 MiB or more at rest, or gets slower or heavier than its base (+10 % time or CPU, +15 % RAM, in most rounds). The `perf-ok` label accepts a measured regression and is set only with Zouhair's agreement; the absolute budget has no label. The job reads its script from the base, so a PR changing the script is measured by the old rules; the job itself lives in the PR's `ci.yml`, so a change to the job is for the reviewer to catch. To measure a branch without a PR (a workflow-only change skips the job), run `CI` by hand from the Actions tab; its `perf_base` input names the branch to compare with (`alpha` by default).
- **A missing library folder deletes nothing**: an unplugged disk or unmounted share looks like an empty folder; the scanner keeps the titles and their watch history (`crates/caramel-scanner/src/scanner.rs`, test in `tests/scanner_integration.rs`, `CAR-199`).
- **Signed Mac updates only**: the app installs an update only when the release's `.sha256` carries a valid Ed25519 signature (`crates/caramel-server/src/updates.rs`).
- **Sign-in protection**: Argon2 passwords, the login limit (`login_limit.rs`) and the CSRF check (`csrf.rs`).
- **Bounded parsing of untrusted files**: `vendor/dolby_vision` is a patched copy with bounds on counts read from files (read its `README.md` before updating); the probe reads headers in Rust with differential tests (§3, rule 5).
- **Hardened workflows**: actions pinned by full SHA, `permissions: contents: read` by default, `persist-credentials: false` on checkouts that do not push.
- **PR policy in CI**: the `PR policy` job (`ci.yml`, `tools/ci/pr-policy.py`, `CAR-287`) fails a PR into `alpha` that adds an unpinned action, a `pull_request_target`/`workflow_run` trigger, a write permission (any scope, per job), a secret (`secrets: inherit` included), untrusted event text inside a command, a compiled binary, a file over 5 MiB, a git submodule or a symlink in a CI folder; it reads workflows as YAML (PyYAML). `cargo-deny` reads `deny.toml` from the base. The `policy-ok` label accepts a flagged change, set only with Zouhair's agreement; then re-run the job, which reads the PR's labels as they are at that moment (as does `perf-ok`). Both rules files come from the base.

### Gotchas

- **Auto-merge before "clean"**: turn auto-merge on right after opening the PR. GitHub refuses it (422 "is in clean status") once the PR is already mergeable; merge `origin/alpha` into the branch, then turn it on.
- **Required checks and bots**: a `workflow_dispatch` run never satisfies a required check, and a push or PR made with `GITHUB_TOKEN` starts no CI. Automation that needs `CI OK` must go through a PR opened by a person or an agent.
- **macOS job without a machine**: GitHub is short of hosted macOS machines and cancels a macOS job after ~15 min when none takes it. On a PR into `alpha`, `CI OK` lets such a job through with a warning (cancelled, no runner, no step); a macOS job that started and failed still blocks, and pushes to `alpha`, `beta` and `main` stay strict. Re-run it before a release if it never ran (`CAR-374`).
- **CI filter**: a PR touching only `tools/ci/`, `.github/`, `docs/` or `.md` files skips the Rust jobs, so a workflow change is not exercised by its own PR. Run the job by hand from the Actions tab, or check it on the next Rust PR.
- **Measure in release mode**: debug builds are several times slower and heavier; compare start-up and RAM on `--release` builds only, as the `Performance budget` job does.
