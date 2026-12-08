# Caramel — Spécification Produit & Technique

> [!NOTE]
> Document de référence vivant pour **Caramel** (serveur multimédia open-source en Rust) — vision, architecture, formats supportés et roadmap avant d'écrire la première ligne de code.

---

## 1. Vision & Principes Non-Négociables (ADN)

**Promesse :** Construire le serveur multimédia open-source le plus léger, le plus rapide et le plus fidèle du marché — **sans équivalent** face à Plex et Jellyfin.

> **« Le serveur média qui tourne dans ~20 Mo de RAM. Zéro bloat, zéro cloud obligatoire, zéro .NET — juste tes films et séries, bit-perfect et instantanés. »**

### Règles d'or (à respecter sur chaque feature)
- **1 seul binaire autonome** : serveur HTTP, base SQLite, scanner, remuxer et interface web embarquée. Zéro dépendance à Docker, Postgres, Redis ou .NET.
- **Budget ressources strict** : **< 30 Mo de RAM au repos**, démarrage en **< 1 seconde**, 0 % CPU en veille.
- **100 % Open-Source & Vie Privée** : pas de compte cloud obligatoire, zéro pub, zéro tracking, zéro paywall.
- **Respect du signal** : Direct Play bit-perfect par défaut → Remux sans ré-encodage → Transcodage GPU en dernier recours.

---

## 2. Étude de Marché & Analyse Concurrentielle

### Tableau comparatif du marché actuel

| Solution | Stack | Forces | Failles majeures (ce que les gens détestent) |
| :--- | :--- | :--- | :--- |
| **Plex** | C++ / Legacy / Cloud | UI historique connue, accès distant facile, clients partout | « Enshittification » (pubs, VOD forcée, paywalls sur l'accès distant), **auth cloud obligatoire** (si Plex tombe, le local casse), refonte UI récente lente et détestée, lourd en RAM |
| **Jellyfin** | C# / .NET | 100 % open-source, gratuit, gros écosystème clients | Lourd (.NET / GC), UI par défaut datée, effet **« kit en pièces détachées »** (il faut empiler Bazarr + plugin Intro Skipper + thèmes CSS), config GPU pénible, mauvais Direct Play HEVC navigateur |
| **Ferrofin** | Rust | Réécriture drop-in de Jellyfin, léger, compatible clients | Copie stricte de l'architecture Jellyfin : pas d'innovation majeure sur l'UX, le Dolby Vision ou les sous-titres ; pas de DLNA |
| **Rustyfin** | Rust (`Axum`/SQLite) | ~11 Mo RAM au repos, compatible clients Jellyfin | Très jeune/minimaliste : peu de features avancées (sous-titres, intro-skipper, profils, scraping avancé) |
| **Kroma** | Rust (`Axum`/SQLite) + React Native / Wasm | Direct Play HEVC propre, modules Wasm (`kroma.whisper`), Docker/Synology `.spk`, apps TV dédiées | **« Video is never re-encoded »** : aucun moteur de transcodage, pas de tone-mapping HDR→SDR, pas de conversion DV P7→8.1, écosystème fermé (pas de compatibilité Infuse / clients Jellyfin) |

### Duel direct : Pourquoi on dépasse notre concurrent n°1 (**Kroma**)

| Critère | **Kroma** | **Notre serveur** |
| :--- | :--- | :--- |
| **Transcodage / 4G / Bitrate** | Absent (« jamais ré-encodé ») : bloqué sur un REMUX 4K en 4G ou vieux PC | **Direct Play → Remux Rust → Transcode GPU auto** en filet de sécurité |
| **Tone-mapping HDR → SDR** | Absent (couleurs délavées sur écrans SDR) | **Tone-mapping GPU natif** automatique |
| **Dolby Vision Profile 7 (Blu-ray)** | Non géré (dépend 100 % du client) | **Conversion P7 → P8.1 à la volée** en Rust (`dolby_vision`) |
| **Clients TV / Mobile** | Fermé sur leurs apps React Native | **Compatibilité API Jellyfin** (Infuse, Apple TV, Kodi, Swiftfin, Findroid) |
| **Sous-titres PGS / ASS** | Limité au support client | **ASS (`libass` Wasm) & PGS sans transcodage vidéo** + auto-hash (remplace Bazarr) |
| **Migration** | Manuelle | **Import 1-clic** de l'historique *Vu/Progression* depuis Plex & Jellyfin |

> [!TIP]
> **Positionnement gagnant :** Plex/Jellyfin sont lourds et transcodent trop ; Kroma est léger mais trop dogmatique (zéro transcodage). Nous combinons **Direct Play pur par défaut + Remux Rust & DV P7→8.1 + Transcodage GPU propre en filet de sécurité** dans ~20 Mo de RAM.

### Les 3 angles morts du marché qu'on va exploiter à fond
En croisant les retours `r/PleX`, `r/jellyfin` et `r/selfhosted`, trois besoins reviennent **en boucle** et ne sont réglés par personne :
1. **Migration en 1 clic depuis Plex & Jellyfin** : aujourd'hui, quitter Plex fait peur parce qu'on perd tout son historique *Vu / Non vu / Progression*. Lire directement `com.plexapp.plugins.library.db` (Plex) et `library.db` (Jellyfin) supprime le plus gros frein à l'adoption.
2. **« Tout-en-un » prêt pour la famille (*WAF — Wife Acceptance Factor*)** : une UI niveau Apple TV+ / Netflix dès le lancement, avec *Reprendre*, *Épisode suivant*, *Skip Intro* et *Sous-titres auto* **intégrés nativement**, sans jamais installer de plugins ni de scripts externes.
3. **Auto-détection GPU zéro-config** : détecter et tester automatiquement Apple VideoToolbox, NVENC, Intel QSV et VAAPI au démarrage sans que l'utilisateur n'ait à débugger 15 flags FFmpeg.

---

## 3. Matrice Complète des Médias & Codecs

| Catégorie | Formats & Standards cibles |
| :--- | :--- |
| **Conteneurs** | `MKV`, `MP4` / `M4V`, `MOV`, `WebM`, `TS` / `M2TS`, `AVI`, dossiers Blu-ray (`BDMV`) |
| **Codecs Vidéo** | `H.264 / AVC` (8-bit & **10-bit Hi10P**), `H.265 / HEVC` (8/10/12-bit), **`AV1`** (8/10-bit), `VP9`, `MPEG-2`, `VC-1` |
| **HDR & Couleur** | `SDR`, `HDR10`, **`HDR10+`**, `HLG`, **`Dolby Vision` (Profiles 4, 5, 7 MEL/FEL, 8.1, 8.4)** |
| **Audio Lossless / Home-Cinéma** | **`Dolby TrueHD + Atmos`**, **`DTS-HD Master Audio + DTS:X`**, `FLAC` (2.0 / 5.1 / 7.1), `ALAC`, `LPCM` |
| **Audio Standard** | **`Dolby Digital Plus (E-AC-3) + Atmos`**, `AC-3`, `DTS`, `AAC`, `Opus`, `MP3`, `Vorbis` |
| **Sous-titres Texte** | `SRT`, `WebVTT`, **`ASS / SSA`** (avec extraction des polices embarquées), `TTML` |
| **Sous-titres Image** | **`PGS (.sup)`** (Blu-ray), **`VobSub (.idx/.sub)`** (DVD), `DVB-SUB` |

---

## 4. Les 7 Points où on Dépasse Plex & Jellyfin

1. **Conversion Dolby Vision Profile 7 → 8.1 à la volée**
   - Via la crate Rust `dolby_vision` (`dovi_tool`) : réécriture temps réel des métadonnées RPU pendant le remux sans ré-encoder la vidéo → lecture des Blu-ray 4K REMUX en vrai Dolby Vision sur Apple TV / Smart TV sans écran violet.
2. **Sous-titres `PGS` (Blu-ray) et `ASS` (Animés) sans jamais transcoder la vidéo**
   - `ASS/SSA` : extraction instantanée des polices embarquées dans le MKV + rendu côté client (`libass` Wasm) en gardant le Direct Play 4K HDR.
   - `PGS / VobSub` : overlay bitmap côté client **ou** conversion OCR rapide à la volée vers WebVTT/SRT.
3. **TrueHD Atmos & DTS:X bit-perfect + Transcodage Audio Intelligent**
   - Passthrough brut 0 % CPU vers les clients compatibles (Nvidia Shield, Kodi, `mpv`).
   - Sur client incompatible (navigateur, TV sans eARC) : **on ne touche jamais à la vidéo 4K HDR**, on transcode uniquement l'audio (E-AC-3 5.1 / Opus / AAC) avec un toggle **« Mode Nuit / Clarté des voix »** (compression dynamique temps réel).
4. **Remuxing MKV → fMP4/HLS en Rust pur (< 300 ms)**
   - Démarrage et seek quasi instantanés sur des fichiers REMUX 4K de 80 Go, sans spawner de processus FFmpeg tant que le codec vidéo est compatible.
5. **Inspection binaire native (zéro `ffprobe`)**
   - Parsing direct des en-têtes MKV/MP4 en Rust pur + parallélisme (`jwalk` / `rayon`) : scan de 10 000 fichiers en quelques secondes et détection fine des profils DV / Atmos / DTS:X.
6. **Hardware Transcoding & Tone-Mapping HDR → SDR gratuits**
   - Accélération matérielle native (Apple VideoToolbox, NVENC, Intel QSV, VAAPI) avec tone-mapping GPU propre pour les écrans SDR.
7. **Multi-Versions automatique**
   - Sélection intelligente de la meilleure version disponible (`4K DV REMUX` sur la TV vs `1080p` sur mobile en 4G) sans transcodage inutile.

---

## 5. Architecture Technique

```mermaid
flowchart TD
    subgraph Client["Clients"]
        Web["UI Web Cinéma (Navigateur)"]
        TV["Clients TV / Mobile (Infuse, Swiftfin, Kodi via API Jellyfin)"]
        Tray["Icône Barre de Menu (macOS / Windows)"]
    end

    subgraph Binary["Binaire Unique Rust (~15-20 Mo)"]
        HTTP["Serveur HTTP / WebSocket (Axum + Rustls)"]
        JCompat["Couche Compatibilité API Jellyfin"]
        Stream["Moteur Streaming (Direct Play · Remux Rust · DV P7→8.1 · FFmpeg GPU)"]
        Scan["Scanner Natif (Headers MKV/MP4 · notify · Parser Noms)"]
        Meta["Métadonnées & Sous-titres (TMDB · .nfo · OpenSubtitles Hash · Whisper)"]
        DB[("SQLite WAL + FTS5 + Cache WebP")]
    end

    Tray -->|"Ouvre UI locale"| Web
    Web --> HTTP
    TV --> JCompat --> HTTP
    HTTP --> Stream
    HTTP --> DB
    Scan --> DB
    Scan --> Meta --> DB
    Stream -->|"Zero-copy / Remux"| Disk[("Disques / NAS / SMB")]
    Scan --> Disk
```

### Structure Cargo Workspace envisagée
```text
project-root/
├── crates/
│   ├── core/            # Types partagés, config, erreurs
│   ├── db/              # SQLite (sqlx, mode WAL), migrations, recherche FTS5
│   ├── probe/           # Parser binaire natif MKV / MP4 (zéro ffprobe)
│   ├── scanner/         # Parcours disque (jwalk), watcher (notify), parsing Films/Séries
│   ├── metadata/        # TMDB, AniList, OMDb, Fanart.tv, lecture .nfo, cache WebP
│   ├── subtitles/       # Extraction MKV, OpenSubtitles/SubDL par hash, conversion WebVTT
│   ├── streamer/        # Direct Play (HTTP Range), Remux MKV→fMP4/HLS, DV P7→8.1, GPU FFmpeg
│   ├── jellyfin-compat/ # Endpoints compatibles API Jellyfin (Infuse / Apple TV / Android TV)
│   └── server/          # API Axum, WebSockets, TLS auto, UI embarquée (rust-embed), --tray
└── web/                 # Front Cinéma (Vite + React ou Svelte + Tailwind + hls.js)
```

---

## 6. Stratégie Métadonnées, Cache & Sous-titres

### Sources de métadonnées
- **Priorité 1 (hors ligne) :** Fichiers locaux existants (`.nfo`, `poster.jpg`, `fanart.jpg`).
- **Priorité 2 (en ligne) :** **TMDB** (films, séries, posters, backdrops, casting, sagas), complété en v0.2/v0.3 par **AniList** (animés), **Fanart.tv** (logos transparents) et **OMDb** (notes IMDb/Rotten Tomatoes).
- **Optimisation locale :** Images téléchargées **une seule fois** et converties en **WebP** léger localement.

### Cache mutualisé communautaire *(optionnel & anonyme)*
- Petit service proxy open-source (JSON uniquement, **jamais les images** pour garder des coûts quasi nuls) :
  - Permet une expérience **zéro config** (pas besoin de créer de clé TMDB à l'installation).
  - Mutualise les timestamps **« Passer l'intro / générique »** (façon *SponsorBlock*).
  - **Zéro logs, zéro compte**, et désactivable à tout moment au profit d'une clé TMDB perso ou du mode 100 % hors ligne.

### Sous-titres intégrés *(remplace Bazarr)*
- Extraction directe des pistes embarquées dans les MKV.
- Téléchargement automatique par **File Hash** (64 Ko début + 64 Ko fin, calculé en < 1 ms) via **OpenSubtitles.com** / **SubDL** pour garantir la synchronisation exacte.
- Réglage décalage (`-0.5s` / `+0.5s`) dans le lecteur.
- *(v0.3)* Génération locale par IA (`whisper-rs`) quand aucun sous-titre n'existe.

---

## 7. Distribution, Installation & Auto-Update

Un seul cœur Rust compilé automatiquement via GitHub Actions (`cargo-dist`) :

- **Installation universelle en 1 ligne :** `curl -fsSL https://caramel.video/install.sh | sh` (et `irm https://caramel.video/install.ps1 | iex` sur Windows) :
  - Détecte automatiquement l'OS, l'architecture CPU et la plateforme (macOS, Linux, Raspberry Pi, Synology).
  - **Sur macOS :** télécharge sans quarantaine Gatekeeper, crée `/Applications/Caramel.app` (avec l'icône 3D **Amber Glass**), applique la signature *ad-hoc* gratuite (`codesign -s -`) et lance l'app dans la barre de menu.
- **Mises à jour natives automatiques :** vérification silencieuse sur GitHub Releases + vérification cryptographique (`ed25519`/`minisign`) + remplacement atomique (`self-replace`) en 1 clic depuis la barre de menu ou via `caramel update`.
- **Accès distant 1-clic (Tailscale) :** détection automatique de Tailscale sur macOS, Windows, Linux et Synology natif (`tailscale serve` en privé ou `tailscale funnel` en public + QR Code), et template `docker-compose.yml` sidecar pour Docker.

| Plateforme | Format de distribution | Spécificités |
| :--- | :--- | :--- |
| **macOS** *(Apple Silicon & Intel)* | `install.sh` → `/Applications/Caramel.app` + Homebrew | Icône **barre de menu** (`tray-icon`) + **VideoToolbox** natif |
| **Windows** | `install.ps1` / `.msi` + `winget` | Icône **System Tray** + option Service Windows + **NVENC / Intel QSV / AMD AMF** |
| **Synology NAS** | Image **Docker (~18 Mo)** + paquet **`.spk` DSM 7** | Multi-arch `x86_64` & `arm64`, détection auto `/dev/dri` pour **Intel QuickSync** |
| **Linux / Raspberry Pi / Unraid** | Binaire statique `musl` + service `systemd` + Docker | Empreinte minimale pour petits SBC / homelabs |

---

## 8. Catalogue des Features (par Catégorie)

### A. Bibliothèque, Scan & Métadonnées
- Scan parallèle ultra-rapide (`jwalk` + `rayon`) et surveillance temps réel des dossiers (`notify`).
- Inspection **binaire native en Rust** des en-têtes MKV/MP4 (codecs, HDR/DV, pistes audio/sous-titres — **zéro `ffprobe`**).
- **Scanner tolérant** aux noms de fichiers imparfaits + onglet **« Fichiers non reconnus »** à associer en 1 clic (zéro film fantôme).
- Parsing intelligent des noms de fichiers (Films, Séries `S01E02`, Animés, éditions, Multi-versions automatiques).
- Enrichissement **TMDB**, **AniList** (animés), **Fanart.tv** (logos), **OMDb** (notes) + lecture prioritaire des fichiers locaux (`.nfo`, `poster.jpg`).
- Cache local d'images converties automatiquement en **WebP** léger + option de **cache métadonnées mutualisé anonyme**.
- Base **SQLite** embarquée (mode WAL) + recherche instantanée **FTS5 (< 5 ms)** + **Collections & Playlists intelligentes** (règles dynamiques, ordre chronologique multi-films/séries).

### B. Moteur Vidéo, Audio & HDR
- **Direct Play** bit-perfect (HTTP `Range` zero-copy) : 4K, HDR10+, Dolby Vision, TrueHD Atmos, DTS:X intacts.
- **Remuxing MKV → fMP4/HLS en Rust pur** (< 300 ms de démarrage et seek, sans FFmpeg tant que le codec vidéo est compatible).
- **Conversion Dolby Vision Profile 7 → 8.1 à la volée** (`dolby_vision` Rust) sans ré-encoder la vidéo.
- **Auto-détection GPU zéro-config** : Apple VideoToolbox, NVIDIA NVENC, Intel QSV, VAAPI.
- **Tone-mapping HDR → SDR** matériel propre sur GPU + transcodage audio seul (sans toucher à la vidéo 4K HDR) + **Mode Nuit** (normalisation des dialogues).
- Support des dossiers Blu-ray (`BDMV`) et sélection automatique de la meilleure version disponible (4K vs 1080p selon l'écran/réseau).

### C. Sous-titres *(remplace Bazarr)*
- Extraction instantanée des pistes embarquées (`SRT`, `WebVTT`, `ASS/SSA` + polices, `PGS`, `VobSub`).
- **Mémoire intelligente Audio & Sous-titres par série** (ex: VO Japonaise + ST FR mémorisée sur toute une série/animé + gestion propre des pistes *Forced / Signs & Songs*).
- Rendu **`ASS` (`libass` Wasm) et `PGS`** côté client **sans jamais forcer le transcodage vidéo**.
- Téléchargement automatique par **File Hash** (< 1 ms) via OpenSubtitles / SubDL + profils de langues préférées.
- Décalage manuel (`-0.5s` / `+0.5s`) dans le lecteur + auto-synchro audio.
- Génération de sous-titres **IA locale (`whisper-rs`)** quand aucun sous-titre n'existe.

### D. Expérience Cinéma & Social (UI Web embarquée)
- Interface Cinéma épurée avec **rangées d'accueil intelligentes natives (*Smart Hubs*)** personnalisables (Hero banner, *Reprendre*, *Épisode suivant*, *Moins d'1h40 pour ce soir*, *Non vus mieux notés*, *Sagas*, recherche `⌘K`).
- **Watch Party natif** (WebSocket : regarder un film synchronisé à distance via un simple lien).
- **Skip Recap, Skip Intro & Skip Générique** automatiques (empreinte audio Rust + option partage communautaire).
- **Demandes & Calendrier natifs** *(façon Overseerr-lite)* : liste de demandes famille/amis, calendrier des sorties TMDB, détection des épisodes manquants.
- Mode téléchargement hors-ligne (pré-transcodage léger pour mobile/voyage).

### E. Comptes, Famille & Sécurité Locale
- **Compte Admin 100 % local** créé en 30s au premier lancement (pseudo + mot de passe haché `Argon2` dans SQLite — zéro compte cloud, zéro email obligatoire).
- **Multi-utilisateurs & profils famille** : création directe ou par **lien d'invitation** pour les proches.
- Historique (*Vu / Non vu / Progression*), langues audio/sous-titres et **permissions par profil** (dossiers autorisés, contrôle parental).
- **Confort salon vs distance** : sélection rapide façon Netflix (+ code **PIN à 4 chiffres** optionnel) sur le réseau local, mot de passe complet obligatoire à distance.

### F. Écosystème Clients, Migration & \*Arr
- **Compatibilité API Jellyfin native** : brancher **Infuse** (Apple TV/iOS/Mac), **Kodi** (Nvidia Shield), **Swiftfin**, **Findroid**, apps Smart TV et **Jellyseerr** dès le départ.
- **Intégration Trakt.tv native (gratuite, par profil)** : scrobbling en temps réel et synchronisation bidirectionnelle de l'historique *Vu / En cours / Watchlist* (connexion OAuth en 10s, sans abonnement ni plugin externe).
- **Migration en 1 clic depuis Plex & Jellyfin** : lecture directe de leurs bases SQLite pour importer l'historique *Vu/Progression*.
- **Webhooks \*Arr** (Radarr / Sonarr) : scan chirurgical d'un seul dossier en < 50 ms dès l'arrivée d'un fichier.
- **WebDAV / DLNA optionnel** pour VLC et lecteurs tiers universels.

### G. Serveur, Activité *(remplace Tautulli)*, Backup & Accès Distant
- **Dashboard Activité & Stats natif** : flux en direct, Direct Play vs Transcode, débit, RAM/CPU (`~18 Mo`), historique, notifications Discord/Telegram.
- **Backup à chaud en 1 fichier (`.tar.zst`)** : snapshot SQLite sans coupure (`VACUUM INTO`), programmation auto avec rotation vers dossier local/NAS, **iCloud Drive** ou **S3 / R2 / Backblaze B2** (chiffré en option), et restauration en 1 clic sur un nouveau serveur.
- **Exports ouverts (zéro lock-in)** : export **JSON / CSV** du catalogue et de l'historique, plus export optionnel des **`.nfo` + posters** à côté des fichiers vidéo.
- **Barre de menu macOS / System Tray Windows** (`--tray`) : statut live, ouvrir l'UI, lancer un scan, lancer au démarrage.
- **Accès distant 1-clic via Tailscale** : détection auto + bouton *Privé* (`tailscale serve`) / *Public* (`tailscale funnel`) + QR Code (+ TLS auto Let's Encrypt / reverse proxy).
- **Installation en 1 ligne** (`install.sh` → `/Applications/Caramel.app`) et **auto-update natif** vérifié par signature cryptographique (`ed25519` + `self-replace`).

---

## 9. Ce qu'on NE fait PAS (Anti-Bloat)
- ❌ **Pas de lecteurs natifs TV/Mobile maison au départ** : on concentre 100 % de notre énergie à faire le **meilleur serveur**, compatible avec les meilleurs lecteurs déjà existants (**Infuse, Kodi, Swiftfin, Findroid, apps TV Jellyfin**).
- ❌ Chaînes TV pubs, catalogue VOD sponsorisé ou recommandations externes.
- ❌ Compte cloud obligatoire, télémétrie ou fonctionnalités payantes bridées.
- ❌ Client torrent, indexeurs ou téléchargement automatisé intégré (on reste 100 % propre, léger et compatible par webhooks avec Radarr/Sonarr).
- ❌ Photos, ebooks ou jeux dans le noyau (focus absolu sur **Films, Séries & Animés**).

---

## 10. Process & Workflow de Développement *(Day 1 — hérité de Kinomo)*

Process complet activé **dès le premier commit** :

### Branches & Publications
- **`alpha` (intégration)** : toutes les PR de tâches y arrivent en **squash** (fusionnées par l'orchestrateur via `merge-guard`). Ne publie rien.
- **`beta` (pré-releases)** : **1 PR par vague** `alpha → beta` en *merge commit* (avec accord explicite de la personne) → publie une bêta GitHub Releases (`cargo-dist`). Ensuite `beta` est ramenée dans `alpha` automatiquement (workflow `Sync beta to alpha`, merge commit).
- **`main` (production)** : uniquement la PR « Passer en prod » ou `hotfix/*` (avec accord de la personne).
- Suppression automatique des branches après fusion **désactivée** sur GitHub (protège `alpha`).

### Garde-fou, Qualité & Agents
- **Règle « Dernières versions d'abord »** : vérification officielle avant tout choix de crate/outil + **tableau des versions** dans `CLAUDE.md` / `AGENTS.md`.
- **Garde-fou de fusion (`tools/ci/merge-guard.mjs`)** : bloque toute fusion directe (`gh pr merge` interdit), vérifie `baseRefName`, CI verte sur le dernier commit, relecture (Bugbot ou relecture indépendante `Relu: <sha>`), type Conventional Commit (`feat`/`fix`/`perf` réservés au visible utilisateur) et ligne `Vérifié:`.
- **Hygiène des agents** : worktrees isolés par lot, **jamais `git stash`**, pas de PR empilées par défaut, **disjoncteur** (max 2 allers-retours relecture / 3 échecs build).
- **Cache Rust partagé (`tools/agent-build.sh`)** : `sccache` / `CARGO_TARGET_DIR` partagé entre worktrees, verrou (1 build complet à la fois) et seuil d'espace disque libre.
- **Tests différentiels** : validation automatique du parser binaire natif MKV/MP4 contre `ffprobe`.
- **Skills figés dans le dépôt** : `systematic-debugging`, `test-driven-development`, `verification-before-completion`, `receiving-code-review`, `differential-review`, `sharp-edges`, `apple-design`, `break-ui`.
- **Kite avant le code** : tout nouvel écran passe par une page `DRAFT` dans Kite avant d'ouvrir le ticket de code.
- **Linear** : statuts `Backlog → Todo → In Progress → Blocked / In Review → Done`, 1 projet par version, 1 milestone par vague bêta, fichier d'état de vague tenu par l'orchestrateur.
- **Zéro télémétrie dans Caramel** (pas de Sentry/PostHog dans le serveur média ; éventuellement Sentry uniquement sur le site web `caramel.video`).

---

## 11. Décisions Actées & Ouvertes

- ✅ **Nom & Identité :** **Caramel** (*Caramel Media Server*) — domaine **`caramel.video`**, icône 3D **Amber Glass**, neutres purs (`#FFFFFF` / `#000000` / `#1C1C1E`), accent ambre `#D97706`, typographie `SF Pro / Inter` + `JetBrains Mono`.
- ✅ **Stack Serveur :** Rust (`Axum` + `Tokio` + `SQLite WAL/FTS5` + `rust-embed` + `tray-icon`).
- ✅ **Stack UI embarquée (`web/`) :** React + Vite + **TanStack Router & Query** + Tailwind (export SPA statique embarqué dans le binaire Rust via `rust-embed` — zéro Node.js à l'exécution).
- ✅ **Stack Site Compagnon (`caramel.video`) :** Full Cloudflare (Workers + R2/KV + **TanStack Start**) pour la landing page, la doc, `install.sh` et le futur cache métadonnées/Skip-Intro anonyme.
- ✅ **Process Day 1 :** `alpha` → `beta` → `main` + `merge-guard` + `agent-build.sh` + Linear + Kite.
- ⏳ **Licence Open-Source :** **MIT / Apache-2.0** (permissive) vs **AGPL-3.0** (protège contre les forks propriétaires cloud).
