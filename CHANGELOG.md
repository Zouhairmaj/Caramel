# Changelog

Toutes les versions publiques de Caramel (bêta et stables), rédigées pour les utilisateurs.
Les notes bilingues complètes (EN + FR) sont dans `release-notes/`.

## 0.1.0 bêta 6 — 2026-12-06 — Caramel 0.1.0 bêta 6

Version 0.1.0 bêta 6 de Caramel.

### Nouveautés

- Rotate five titles in the home hero (#33)
- Let Jellyfin clients (Infuse, Swiftfin) browse and play Caramel (#32)

### Corrections

- Open a movie page even when its credits come from the server (#34)

## 0.1.0 bêta 5 — 2026-12-06 — Caramel 0.1.0 bêta 5

Version 0.1.0 bêta 5 de Caramel.

### Nouveautés

- Add sign-in screen and sign out to the web UI (#28)

### Corrections

- Play the version with sound and keep accounts apart after sign-in changes (#31)
- Show only the server's collections on the Collections screen (#30)
- Play HEVC HLS without glitches and pick the version with playable audio (#27)
- Show Caramel in DSM Package Center by dropping the beta flag (#26)

## 0.1.0 bêta 4 — 2026-12-05 — Caramel 0.1.0 bêta 4

Version 0.1.0 bêta 4 de Caramel.

### Nouveautés

- Wire TMDB title logos end-to-end and polish Web UI (#24)

### Corrections

- Match Synology DSM 7 Package Center schema with real SPK md5 (#23)

## 0.1.0 bêta 3 — 2026-12-05 — Caramel 0.1.0 bêta 3

Version 0.1.0 bêta 3 de Caramel.

### Nouveautés

- Add Synology DSM 7 Package Center feed at /synology (#21)
- Wire metadata enrichment, artwork, TMDB settings and MKV HLS remux (#19)
- Rebuild UI pixel-perfect from Kite "Refonte — App Web" (#20)
- Add native Synology DSM 7.spk packager and cross-compile CI (CAR-19) (#18)

## 0.1.0 bêta 2 — 2026-12-04 — MKV en direct, Dolby Vision, métadonnées, barre de menus

Cette bêta permet de lire vos fichiers MKV directement dans le navigateur et sur les appareils Apple sans réencodage, rend lisibles les fichiers Dolby Vision Profil 7, enrichit votre bibliothèque d'affiches et de fiches détaillées, et ajoute un mode barre de menus sur macOS.

### Nouveautés

- Les fichiers MKV se lisent désormais directement en flux HLS dans le navigateur et sur Apple TV, convertis à la volée, sans réencodage ni perte de qualité.
- Les fichiers Dolby Vision Profil 7 (fréquents dans les rips de Blu-ray UHD) sont convertis à la volée en Profil 8.1 et deviennent lisibles sur les appareils qui ne gèrent pas le Profil 7.
- Votre bibliothèque affiche maintenant titres, résumés et visuels, lus d'abord dans vos fichiers .nfo locaux puis complétés par TMDB, avec des images gardées en cache pour une navigation plus rapide.
- Caramel peut tourner depuis la barre de menus de macOS ou la zone de notification, pour que le serveur reste discret pendant qu'il fonctionne.

## 0.1.0 bêta 1 — 2026-12-04 — Première bêta : scannez, parcourez et lisez vos films

La première bêta publique de Caramel réunit l'essentiel d'un serveur média auto-hébergé dans une seule application autonome : elle scanne vos dossiers de films et de séries, les organise et les lit dans votre navigateur sans conversion.

### Nouveautés

- Ajoutez vos dossiers de films et de séries : Caramel les scanne rapidement, ne relit que ce qui a changé aux scans suivants et repère tout seul les fichiers ajoutés, renommés ou supprimés.
- Titres, années, saisons et épisodes sont reconnus directement à partir du nom de vos fichiers.
- Caramel lit lui-même les caractéristiques de vos fichiers MKV et MP4 (définition, codecs, pistes audio et sous-titres, HDR), sans logiciel supplémentaire à installer.
- La lecture directe (Direct Play) diffuse vos fichiers tels quels, avec une navigation instantanée dans la vidéo et sans transcodage.
- Une nouvelle interface web façon salle de cinéma permet de parcourir votre bibliothèque et de regarder depuis n'importe quel navigateur.
- Une recherche rapide dans toute votre bibliothèque.
- Des comptes utilisateurs avec connexion par mot de passe protègent l'accès à votre serveur.
- Le site caramel.video est en ligne, avec une première présentation du projet.

