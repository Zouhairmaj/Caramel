# CLAUDE.md — Règles du dépôt Caramel

> Document vivant qui fait foi pour tous les agents IA (Claude Code, Antigravity/Gemini, Codex…) travaillant sur **Caramel**.

## 1. Règle principale : dernières versions d'abord

Avant d'ajouter une dépendance, un outil ou d'entamer un chantier, **toujours vérifier la dernière version stable à la source officielle** (crates.io, npm, docs officielles), jamais de mémoire.

### Tableau des versions vérifiées (4 décembre 2026)

| Outil / Crate | Version vérifiée | Raison / Note | Réexamen |
| :--- | :--- | :--- | :--- |
| Rust (`rustc` / `cargo`) | `1.99.1` (edition `2024`) | Dernière stable installée localement | 2027-03 |
| `axum` | `0.8.9` | Dernière stable crates.io | 2027-03 |
| `tokio` | `1.54.1` | Dernière stable crates.io (MSRV 1.85) | 2027-03 |
| `sqlx` | `0.9.1` | Dernière stable crates.io (MSRV 1.94) | 2027-03 |
| `tower-http` | `0.7.1` | Dernière stable crates.io | 2027-03 |
| `rust-embed` | `8.14.0` | Dernière stable crates.io | 2027-03 |
| `tray-icon` | `0.28.0` | Dernière stable crates.io (vérifié le 8/12/2026) | 2027-03 |
| `window-vibrancy` | `0.8.1` | Fond Acrylic Windows 11 du panneau de la zone de notification (DWM system backdrop), Windows seulement, vérifié le 8/12/2026 (MSRV 1.77) | 2027-03 |
| `tao` | `0.38.0` | Boucle d'événements du menu (macOS/Windows) et fenêtre sans bordure du panneau Windows, vérifié le 8/12/2026 | 2027-03 |
| `wry` | `0.58.2` | Webview système (WebView2) du panneau de la zone de notification, HTML embarqué, Windows seulement (le menu macOS est un `NSMenu` natif en Swift, crate `caramel-macos-menu`), vérifié le 8/12/2026 | 2027-03 |
| `winresource` | `0.1.34` | Icône de l'app (packaging/windows/caramel.ico) intégrée à caramel.exe, dépendance de build Windows seulement (`CAR-207`), vérifié le 9/12/2026 | 2027-03 |
| `semver` | `1.0.28` | Comparer la version installée aux releases GitHub (mises à jour de l'app, canal bêta/stable), vérifié le 8/12/2026 | 2027-03 |
| `aws-lc-rs` | `1.19.0` | Vérification Ed25519 des mises à jour Mac (`CAR-19`) ; déjà compilé dans le binaire (TLS de `reqwest`/`rustls`), aucun code nouveau, vérifié le 9/12/2026 | 2027-03 |
| `if-addrs` | `0.16.0` | Interfaces réseau : adresse du réseau local dans le menu quand un VPN (Tailscale) tient la route par défaut, vérifié le 8/12/2026 | 2027-03 |
| `dolby_vision` | `3.4.0` | Dernière stable crates.io (MSRV 1.88) | 2027-03 |
| `fast_image_resize` | `6.2.0` | Redimensionnement d'images SIMD pur Rust (ARMv8 NEON / x86 AVX), zéro `unsafe` côté appelant, feature `image` | 2027-03 |
| `filmcraft-ac3` | `0.9.0` | Décodeur AC-3/E-AC-3 Rust pur, zéro `unsafe`, vérifié le 6/12/2026 (MSRV 1.95) | 2027-03 |
| `opus-pure` | `0.2.6` | Encodeur & décodeur Opus Rust pur (multistream 5.1), zéro dépendance, vérifié le 6/12/2026 (MSRV 1.88) | 2027-03 |
| `symphonia` | `0.6.1` | Décodeurs audio Rust pur (AAC, FLAC, MP3, Vorbis, PCM), zéro `unsafe`, vérifié le 7/12/2026 (MSRV 1.85) | 2027-03 |
| `rust_h264` | `0.6.1` | Décodeur H.264/AVC Rust pur (8/10-bit), 0 dépendance par défaut, vérifié le 7/12/2026 (MSRV 1.89) | 2027-03 |
| `rust_h265` | `0.4.1` | Décodeur H.265/HEVC Rust pur (Main & Main 10 10-bit), 0 dépendance, vérifié le 7/12/2026 (MSRV 1.88) | 2027-03 |
| `rusty_aac` | `2.3.0` | Décodeur AAC 1..8ch (LC/Main/HE-AAC v1/v2/PCE) & encodeur AAC-LC Rust pur, 0 dépendance, Apache-2.0, vérifié le 8/12/2026 (MSRV 1.85) | 2027-03 |
| `rusty_flac` | `0.5.2` | Encodeur & décodeur FLAC lossless Rust pur, 0 dépendance par défaut, Apache-2.0, vérifié le 8/12/2026 (MSRV 1.85) | 2027-03 |
| `ttf-parser` | `0.25.1` | Parser TrueType/OpenType Rust pur, zéro dépendance, vérifié le 7/12/2026 (MSRV 1.63) | 2027-03 |
| `libpgs` | `0.6.0` | Extraction & décodage RLE sous-titres Blu-ray PGS (`.sup`) Rust pur, vérifié le 7/12/2026 | 2027-03 |
| `futures-core` | `0.3.34` | Trait `Stream` seul, pour remettre les blocs de la lecture directe à la couche HTTP sans copie ; déjà compilé dans le binaire (dépendance d'`axum`, `hyper`, `tokio-util`), vérifié le 9/12/2026 | 2027-03 |
| `flate2` | `1.1.11` | Décompression zlib (`miniz_oxide` Rust pur) pour pistes MKV compressées, vérifié le 7/12/2026 (MSRV 1.67) | 2027-03 |
| `oxideav-dts` | `0.0.3` | Décodeur DTS Core Rust pur (sans `oxideav-core`), vérifié le 7/12/2026 contre FFmpeg (MSRV 1.95) | 2027-03 |
| `truehd` | `0.8.1` | Décodeur Dolby TrueHD Rust pur, vérifié le 7/12/2026 contre FFmpeg (MSRV 1.88) | 2027-03 |
| `craft-video` / `craft-media` | git `storytold/craft-libs` @ `0f07a23b` | Codecs vidéo Rust pur (décodeurs H.264 8 bits, HEVC, VP9, AV1, MPEG-2 ; encodeur H.264) pour le transcodage de secours `CAR-18`, pas sur crates.io (les `filmcraft-*` 0.9.0 en sont des copies figées), MIT/Apache, vérifié le 8/12/2026 (MSRV 1.95) | 2027-03 |
| Node.js / pnpm | `24.22.1` / `10.30.1` | Dernières stables locales | 2027-03 |
| FFmpeg / ffprobe | `7.1` | Référence pour tests différentiels & fallback GPU | 2027-03 |

## 2. Branches : `alpha`, `beta`, `main`

```text
PR de tâche ──squash──▶ alpha ──(1 PR/vague, merge commit)──▶ beta ──(« Passer en prod »)──▶ main
```

- **`alpha`** : intégration quotidienne. Fusionnée **uniquement par l'orchestrateur** via `node tools/ci/merge-guard.mjs merge <PR> --verifie <suite|ciblés|aucun>`. Seule exception (accord de Zouhair, 7/12/2026) : le workflow `Sync beta to alpha` fusionne `beta` dans `alpha` après chaque publication. Ne publie rien.
- **`beta`** : pré-releases. **Accord explicite de la personne obligatoire**, 1 PR par vague en *merge commit*. Après chaque publication, le workflow `Sync beta to alpha` ramène `beta` dans `alpha` tout seul (merge commit) ; en cas de conflit il ouvre une PR `chore/sync-*`, que merge-guard fusionne en merge commit.
- **`main`** : production stable. **Accord explicite de la personne obligatoire**.
- **Interdiction absolue** de `gh pr merge` direct ou de fusionner via l'UI GitHub.
- Les commits `feat:`, `fix:`, `perf:` sont **strictement réservés à ce que l'utilisateur final voit**. L'outillage, CI, build et scripts prennent `ci:`, `build:`, `chore:`, `test:` ou `docs:`.

## 3. Règles strictes pour les agents

1. **Worktree isolé** : chaque lot travaille dans son propre `git worktree` créé depuis `origin/alpha`. Jamais directement dans le dossier principal de la personne.
2. **Jamais `git stash`** (ni `push`, `pop`, `apply`, `drop`) : la pile est partagée entre tous les worktrees. Utiliser un commit temporaire sur sa branche.
3. **Pas de PR empilées par défaut** : 1 branche et 1 PR par tâche (ou 1 PR pour un lot qui touche les mêmes fichiers). Rebase + `git push --force-with-lease` sur sa propre branche uniquement.
4. **Builds via `./tools/agent-build.sh`** : utilise un `CARGO_TARGET_DIR` partagé (et `sccache` si installé), un verrou (1 build complet à la fois) et vérifie qu'il reste au moins **12 Go d'espace disque libre** (`CARAMEL_BUILD_MIN_FREE_GB`).
5. **Tests différentiels** : toute évolution du parser binaire natif (`crates/probe`) doit être validée par tests différentiels contre `ffprobe`.
6. **Disjoncteur** : au plus **2 allers-retours de relecture** sur une même PR ou **3 échecs consécutifs** de build/test sur le même problème → arrêter et rendre la main à l'orchestrateur.
7. **Zéro télémétrie dans le serveur Caramel** : aucune donnée utilisateur ni crash report envoyé vers l'extérieur depuis le binaire serveur.
8. **Kite avant le code** : tout nouvel écran UI est validé dans Kite (page `DRAFT`) avant l'implémentation.
9. **In Review ≠ rework** : si un agent reprend une PR après relecture, la tâche repasse en `In Progress` dans Linear jusqu'au nouveau push.
10. **Matrice produit (`docs/FEATURES.md`)** : à chaque nouvelle fonctionnalité Audio, Vidéo, Sous-titres ou Performance livrée, mettre à jour `docs/FEATURES.md` dans la même PR (basculer de la section Roadmap vers la section Livrées avec la preuve technique).

## 4. Architecture & Principes Non-Négociables

- **Budget ressources :** < 30 Mo RAM au repos, démarrage < 1s, 1 seul binaire autonome.
- **Zéro `ffprobe` dans les scans :** `crates/probe` lit les en-têtes MKV/MP4 directement en Rust.
- **UI embarquée (`web/`) :** React + Vite + TanStack Router/Query + Tailwind compilé en statique et embarqué via `rust-embed` (zéro Node.js au runtime).
- **Site compagnon (`site/`) :** `caramel.video` en TanStack Start sur Cloudflare Workers.
- **Design & Maquettes (Kite) :** https://kite.new/p/8jxb3pd62kxkr7qc
- **Skills d'agents :** copiés et figés dans `.claude/skills/` (avec leurs licences) ; `CLAUDE.md` l'emporte toujours.
- **Relecture :** suivre `REVIEW.md` ; relecture automatique **CodeRabbit** (`.coderabbit.yaml`, gratuit en open-source) + relecture locale indépendante (`Relu: <sha>`).

## 5. Règles Rust (lints)

Reprises de [BeautifulRust](https://github.com/morganlinton/BeautifulRust) (`lints/lints.toml`, `lints/clippy.toml`, skills `rust-best-practices` et `rust-review`), sans les règles faites pour les bibliothèques publiées (`CAR-222`, 10/12/2026).

- **Bloquantes** (CI : `cargo clippy --workspace --all-targets -- -D warnings`, en local `./tools/agent-build.sh clippy`) : tout ce qui est dans `[workspace.lints]` de `Cargo.toml`, soit `clippy::all`, `unsafe_code = "forbid"` et 8 règles BeautifulRust : `allow_attributes_without_reason`, `dbg_macro`, `todo`, `redundant_clone`, `clone_on_ref_ptr`, `rc_buffer`, `string_add`, `unchecked_time_subtraction`.
- **Non bloquantes** : le reste (pedantic, conversions `as`, `unwrap_used`, `unreachable_pub`…) est compté par `./tools/ci/clippy-report.sh` (étape « Clippy report » de la CI, résumé du job). À corriger crate par crate ; quand une règle tombe à 0, la déplacer dans `Cargo.toml` pour la rendre bloquante.
- **Écartées** : `missing_docs`, `missing_errors_doc`, `missing_panics_doc`, `exhaustive_enums`, `print_stdout`, `print_stderr`.
- **Faire taire un avertissement** : `#[expect(clippy::regle, reason = "pourquoi")]`, jamais un `#[allow]` sans `reason`. `#[expect]` signale lui-même quand il ne sert plus. Garder `#[allow(..., reason = "...")]` seulement pour une règle non bloquante (elle n'est pas active dans la CI, `#[expect]` y échouerait).
- **Panique** : pas de `unwrap()` dans le code de prod ; `expect("pourquoi ça ne peut pas échouer")` ou `?`. Dans les tests, `unwrap`/`expect` sont permis (`clippy.toml`).
- **Clones** : `Arc::clone(&x)` plutôt que `x.clone()` sur un `Arc`/`Rc`, pour que la copie bon marché se voie.
