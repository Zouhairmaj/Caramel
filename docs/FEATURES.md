# Caramel — Matrice des capacités Audio, Vidéo & Performance

> **Source de vérité unique** pour le site [caramel.video](https://caramel.video), le `README.md`, les notes de version et les communications produit.
>
> **Règle absolue :** tout ce qui figure dans la partie **1. Capacités livrées** existe réellement dans le code et est couvert par des tests. Les fonctionnalités à venir restent strictement dans la partie **2. En cours & Roadmap** jusqu'à leur fusion sur `alpha` (pour ne jamais reproduire de promesse fantôme).

---

## 1. Capacités livrées & vérifiées (jusqu'à `v0.2.0-beta.6`)

### Image & HDR *(zéro transcodage vidéo)*

| Fonctionnalité (promesse produit) | Preuve technique (code) | Vs Plex / Jellyfin / Emby | Livré depuis |
| :--- | :--- | :--- | :--- |
| **Remux MKV/MP4 → HLS fMP4 à la volée, 0 % transcodage vidéo** | Remuxeur pur Rust (HEVC, H.264, AV1), zéro FFmpeg (`crates/caramel-streamer/src/remux/hls.rs`, `fmp4.rs`) | Plex/Jellyfin invoquent FFmpeg à chaque remux, consomment CPU/RAM et créent des fichiers temporaires sur disque | `v0.1.0` |
| **Conversion Dolby Vision Profil 7 (Blu-ray UHD) → Profil 8.1 à la volée** | Réécriture des NALUs RPU en pur Rust via `dolby_vision` (`crates/caramel-streamer/src/remux/dolby_vision.rs`), zéro ré-encodage vidéo | Sur la majorité des TV/box Android TV, un remux DV P7 affiche un écran vert/violet ou force un fallback SDR ; Plex/Jellyfin ne convertissent pas P7 → 8.1 à la volée | `v0.1.0` / auto `v0.2.0-beta.5` |
| **Détection automatique du profil Dolby Vision du lecteur TV** | Inspection de `DeviceProfile.CodecProfiles` (`DOVIWithEL`) dans `PlaybackInfo` (`crates/caramel-server/src/jellyfin/playback.rs`) : bascule auto sur HLS DV 8.1 si le lecteur ne gère pas P7, Direct Play intact sur Infuse/box compatibles | Les autres serveurs laissent l'utilisateur diagnostiquer et changer manuellement de piste ou de lecteur | `v0.2.0-beta.5` |
| **Conversion HDR10+ → Dolby Vision 8.1 en direct** | Lecture des métadonnées dynamiques ST 2094-40 et synthèse de RPU DV 8.1 image par image en pur Rust (`crates/caramel-streamer/src/remux/hdr10plus_dv.rs`) | Fonction quasi inexistante chez Plex/Jellyfin/Emby : sur les TV Dolby Vision sans HDR10+ (LG OLED, Sony, Apple TV), les films HDR10+ retombent en HDR10 statique | `v0.2.0-beta.6` |
| **Nettoyeur Dolby Vision à la volée (crop L5, CMv4.0 → CMv2.9 & fallback HDR10 propre)** | Sanitizer RPU pur Rust (`crates/caramel-streamer/src/remux/dolby_vision.rs`, `hls.rs`) et détection auto des TV HDR10-only dans `PlaybackInfo` (`crates/caramel-server/src/jellyfin/playback.rs`, `routes/hls.rs`) : remise à zéro des offsets L5, downgrade CMv4.0 → CMv2.9 (`?dv=cm29`) et suppression propre des NALUs RPU/EL + `dvcC`/`dvvC` (`?dv=hdr10`) | Élimine les bandes noires grises (L5), les bugs CMv4.0 sur anciennes TV DV et les écrans vert/violet sur TV HDR10 sans jamais transcoder la vidéo | `v0.2.0` |
| **Détection native HDR10, HDR10+, Dolby Vision (P5/P7/P8) & HLG au scan** | Parser binaire MKV/MP4 + bitstream HEVC/RPU pur Rust (`crates/caramel-probe/src/bitstream.rs`, `mkv.rs`, `mp4.rs`), validé par tests différentiels contre `ffprobe` | Zéro appel à `ffprobe` : scan instantané même sur NAS ARM 1 Go RAM, badges HDR10+ et DV exacts dès le premier scan | `v0.1.0` / HDR10+ `v0.2.0-beta.6` |

### Audio *(pur Rust, zéro FFmpeg)*

| Fonctionnalité (promesse produit) | Preuve technique (code) | Vs Plex / Jellyfin / Emby | Livré depuis |
| :--- | :--- | :--- | :--- |
| **Décodage AC-3 / E-AC-3 → Opus 5.1 à la volée dans le navigateur** | Pipeline pur Rust `filmcraft-ac3` + `opus-pure` zéro `unsafe` (`crates/caramel-streamer/src/remux/audio_transcode.rs`), vidéo intacte | Chrome/Firefox/Safari sont muets en AC-3/E-AC-3 ; Plex/Jellyfin lancent un processus FFmpeg complet | `v0.1.0` |
| **Préservation Dolby Digital Plus + Atmos (E-AC-3 JOC) en HLS** | Détection du drapeau `complexity_index_type_a` / JOC au scan (`crates/caramel-probe/src/bitstream.rs`) et passthrough E-AC-3/Atmos en fMP4 HLS (`crates/caramel-streamer/src/remux/ac3.rs`, `fmp4.rs`) | Conserve l'Atmos en HLS sans lancer de transcodage audio, avec badge Dolby Atmos affiché sur la fiche | `v0.2.0-beta.6` |
| **Son DTS et TrueHD dans le navigateur (converti en Opus 5.1 à la volée)** | Décodage pur Rust du Core DTS 5.1 (aussi celui des DTS-HD MA / DTS:X) via `oxideav-dts` et de la présentation 5.1 de TrueHD / TrueHD Atmos via `truehd`, puis `opus-pure` (`crates/caramel-streamer/src/remux/audio_transcode.rs`, `hls.rs`) ; raccords de segments calés sur la grille exacte des trames (horodatages Matroska arrondis à la ms) ; tests `dts_51_converts_to_seamless_opus_51` et `truehd_51_converts_to_seamless_opus_51` | Aucun navigateur ne lit DTS ni TrueHD : Plex/Jellyfin lancent FFmpeg pour transcoder l'audio | `v0.2.0` |
| **Direct Play intégral des pistes lossless (TrueHD Atmos, DTS-HD MA, DTS:X)** | Streaming HTTP Range pur zéro-copie avec tickets signés HMAC-SHA256 (`crates/caramel-server/src/routes/stream.rs`, `crates/caramel-streamer/src/stream.rs`) | Bitstream brut sans altération sur Infuse, Kodi, Android TV / Shield et Wholphin | `v0.1.0` |
| **Extraction Core DTS 5.1 à la volée depuis DTS-HD MA / DTS:X (0 % CPU)** | Parser DTS Coherent Acoustics + découpage `EXSS` (`0x64582025`) et boîte ISO BMFF `ddts` / `dtsc` en pur Rust (`crates/caramel-streamer/src/remux/dts.rs`, `fmp4.rs`, `hls.rs`), détection auto `DeviceProfile` (`dts` sans `dtshd`) dans `PlaybackInfo` (`crates/caramel-server/src/jellyfin/playback.rs`, `routes/hls.rs`) | Permet aux TV / barres de son HDMI ARC & optique de jouer un DTS 5.1 pur à 0 % CPU et zéro transcodage audio, là où Plex/Jellyfin lancent FFmpeg | `v0.2.0` |
| **Mode Nuit / Voix claires par session (AC-3, E-AC-3, DTS, TrueHD, AAC 2.0, FLAC, MP3, Vorbis, PCM, Opus — Web + Jellyfin)** | Pipeline multi-codec pur Rust zéro `unsafe` (`filmcraft-ac3` + `symphonia` + `opus-pure` + rééchantillonnage cubique 44,1/96 → 48 kHz + `NightModeDsp` : downmix 2.0 avec boost canal central +4,5 dB, atténuation surrounds/LFE, compression dynamique DRC 4:1 + limiteur doux) dans `crates/caramel-streamer/src/remux/audio_transcode.rs` & `hls.rs`, piste virtuelle unifiée Web (`routes/media.rs`, `routes/hls.rs`) & Jellyfin (`jellyfin/dto.rs`, `jellyfin/playback.rs`), préférence par compte (`0009_user_night_mode.sql`, `PATCH /api/v1/users/me`) | Apparaît nativement dans le sélecteur de piste audio d'Infuse, Android TV, Wholphin et du lecteur web pour tous les codecs courants (0 UI custom, 0 transcodage vidéo, 0 octet disque) | `v0.2.0` |

### Sous-titres

| Fonctionnalité (promesse produit) | Preuve technique (code) | Vs Plex / Jellyfin / Emby | Livré depuis |
| :--- | :--- | :--- | :--- |
| **Extraction instantanée des sous-titres texte embarqués MKV (SRT, ASS/SSA, WebVTT)** | Lecture directe MKV avec buffer 256 Ko + cache LRU 8 entrées en mémoire (`crates/caramel-streamer/src/subtitles.rs`, `crates/caramel-server/src/routes/subtitles.rs`) | Aucun `ffmpeg` lancé pour extraire les sous-titres, zéro écriture disque temporaire | `v0.2.0-beta.1` / opt. `beta.3` |
| **Sous-titres externes `.srt` / `.vtt` posés à côté du film** | Détection au scan (`Film.fr.srt`, `Film.eng.forced.srt`, dossier `Subs/`, `Subs/<épisode>/`), langue et « forcé » lus dans le nom, ajout/suppression d'un `.srt` repéré sans re-sonder la vidéo (`crates/caramel-scanner/src/sidecar.rs`, `0011_external_subtitles.sql`), lecture UTF-8/UTF-16/Windows-1252 (`read_external_subtitle_cues`, `crates/caramel-streamer/src/subtitles.rs`) | Affichage immédiat dans le lecteur web sans re-muxer la vidéo (pas encore exposé aux clients Jellyfin, CAR-37 ; `.ass` externe à venir) | `v0.2.0-beta.8` |
| **API serveur sous-titres Blu-ray PGS (`.sup` + cues RGBA PNG) & extraction polices MKV + ASS brut (0 % transcodage vidéo)** — *le lecteur web ne les affiche pas encore* | Extraction PGS `S_HDMV/PGS` (`.sup` + décodage RLE/YCbCr→RGBA PNG pur Rust via `libpgs`), extraction `Attachments` MKV sans scanner les Clusters validée par `ttf-parser`, et service ASS brut (`crates/caramel-streamer/src/subtitles.rs`, `remux/mkv_reader.rs`, `crates/caramel-server/src/routes/subtitles.rs` : `/api/v1/media/{id}/fonts`, `/subtitles/{track_id}.sup`, `/pgs`, `.ass`) | Plex/Jellyfin incrustent souvent les PGS/ASS par transcodage vidéo ; Caramel sert les bitmaps PGS et polices embarquées directement en pur Rust à 0 % transcodage vidéo | `v0.3.0` |

### Performance, Empreinte & NAS *(taillé pour Synology ARM64 1 Go RAM)*

| Fonctionnalité (promesse produit) | Preuve technique (code) | Vs Plex / Jellyfin / Emby | Livré depuis |
| :--- | :--- | :--- | :--- |
| **< 30 Mo RAM au repos, démarrage < 1 s, 1 seul binaire autonome** | 100 % Rust (`#![forbid(unsafe_code)]`), UI web React embarquée via `rust-embed`, zéro OpenSSL, zéro Node.js, zéro .NET, zéro FFmpeg au runtime | Jellyfin (.NET) consomme 250–600 Mo RAM ; Plex 200–500 Mo + processus annexes | `v0.1.0` |
| **Zéro `ffprobe` au scan** | Parsers binaires MKV (EBML) et MP4 (ISOBMFF) natifs en Rust (`crates/caramel-probe`) | Un scan Jellyfin/Plex lance un processus `ffprobe` par fichier, saturant le CPU et les disques d'un petit NAS | `v0.1.0` |
| **SQLite + FTS5 indexé O(log N) & requêtes SQL groupées (zéro N+1)** | Migration `0005_fts5_indexed_updates.sql`, hydratation par lots de 500 IDs sur REST et Jellyfin (`crates/caramel-db/src/repo.rs`), compression gzip (`tower-http`) | Catalogue fluide même avec plusieurs milliers de films/épisodes sur un Cortex-A55 | `v0.2.0-beta.3` |
| **Traitement d'images & NFO non-bloquant** | Redimensionnement WebP SIMD ARMv8 NEON / x86 AVX (`fast_image_resize`, filtre `CatmullRom`) hors thread async (`spawn_blocking`), cache négatif TMDB 24 h, vignettes d'épisodes O(E) (`crates/caramel-metadata`) | L'interface et le streaming restent fluides pendant un scan ou un enrichissement complet | `v0.2.0-beta.3` |
| **Interface web ultra-légère (-63 % JS initial)** | Code-splitting par route + chargement dynamique de `hls.js` (~123 Ko gzip au démarrage) | Chargement quasi instantané sur mobile et LAN lent | `v0.2.0-beta.3` |
| **Paquet natif Synology DSM 7 (`.spk` ARMv8 & x86_64) + source de paquets officielle** | Zéro Docker requis sur les NAS modestes (`DS223j`, etc.), mises à jour directes depuis le Centre de paquets DSM | Jellyfin et Plex poussent de plus en plus vers Docker, trop lourd sur les NAS 1 Go RAM | `v0.1.0` |
| **Zéro télémétrie serveur** | Aucun appel sortant non sollicité, pas de compte cloud obligatoire, pas de pubs ni de contenus tiers imposés | Plex impose un compte cloud, de la télémétrie et pousse ses propres contenus financés par la pub | `v0.1.0` |
| **Mode Zéro-Spinup NAS (pré-réveil HDD prédictif, cache MKV `Cues` SQLite & ring buffer 4K)** | Pré-réveil HDD 4 Ko dédupliqué sur fiche film/épisode uniquement (`crates/caramel-server/src/prewake.rs`, `routes/media.rs`, `jellyfin/items.rs`), index binaire MKV `Cues` en SQLite (`0008_mkv_cues.sql`, `crates/caramel-probe/src/mkv.rs`, `crates/caramel-streamer/src/remux/mkv_reader.rs`), ring buffer borné 4 Mo (`CARAMEL_STREAM_READAHEAD_BYTES`, `crates/caramel-streamer/src/stream.rs`) | Les HDD du NAS restent en veille pendant la navigation, se réveillent dès l'ouverture d'une fiche, et le démarrage/seek HLS 4K évite tout seek en fin de fichier 80 Go | `v0.2.0` |

### Clients TV & Compatibilité

| Fonctionnalité (promesse produit) | Preuve technique (code) | Vs Plex / Jellyfin / Emby | Livré depuis |
| :--- | :--- | :--- | :--- |
| **API compatible Jellyfin 10.11.11 vérifiée en CI** | Suite de compatibilité automatisée (`tools/jellyfin-compat/`, `crates/caramel-server/src/jellyfin/`) | Compatible d'emblée avec **Infuse, Jellyfin Android TV, Wholphin, Swiftfin, Streamyfin, Fladder, Kodi** sans appli propriétaire payante | `v0.1.0` / durcie `v0.2.0-beta.4–beta.5` |
| **Multi-utilisateurs simple (historique, favoris, langues séparés)** | Comptes locaux sécurisés (Argon2, rate-limiting login, tickets de stream HMAC-SHA256) | Gratuit et sans compte cloud (contrairement au Plex Pass / Plex Home) | `v0.2.0-beta.1` |
| **« Skip Intro / Recap / Credits / Preview » sans analyse audio (`CAR-26`)** | Chapitres MKV titrés lus dans les en-têtes (`crates/caramel-probe/src/mkv.rs`, test différentiel `ffprobe -show_chapters`), reconnaissance FR/EN des titres (`crates/caramel-core/src/segments.rs`), complément TheIntroDB gratuit et désactivable (`crates/caramel-metadata/src/introdb.rs`), cache SQLite par fichier (`0011_media_segments.sql`, `crates/caramel-server/src/skip_segments.rs`), `GET /api/v1/media/{id}/segments` + `/MediaSegments/{id}` Jellyfin | Jellyfin exige le plugin Intro Skipper qui décode l'audio de toute la série (des heures sur un NAS ARM) ; ici 0 % CPU, bouton aussi dans les applis Jellyfin 10.10+ qui lisent `MediaSegments` (Swiftfin, web Jellyfin) | `v0.2.0` |

---

## 2. En cours & Roadmap *(NE PAS annoncer comme livré sur le site)*

### Planifié `0.3.0`
- **`CAR-16` (suite) — Affichage PGS (`<canvas>`) et ASS (`jassub`) dans le lecteur web + téléchargement de sous-titres par hash (OpenSubtitles / SubDL)** : remplace Bazarr (l'API serveur PGS/ASS + polices MKV est livrée en Section 1).
- **`CAR-69` — Pont audio lossless pur Rust (suite)** : DTS / TrueHD → Opus 5.1 est livré (navigateur) ; reste FLAC/LPCM pour TV/Hi-Fi et Opus 7.1.
- **`CAR-71` — Vignettes de scrub WebCodecs zéro-CPU / zéro-disque** : extraction d'I-frames brutes via Cues + décodage client par le navigateur.
- **`CAR-91` — Conversion Dolby Vision (L1) → HDR10+ (ST 2094-40) en direct** : miroir de `CAR-86` pour les TV Samsung.
