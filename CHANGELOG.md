# Changelog

Toutes les versions publiques de Caramel (bêta et stables), rédigées pour les utilisateurs.
Les notes bilingues complètes (EN + FR) sont dans `release-notes/`.

## 0.1.0 bêta 2 — 2026-12-04 — Caramel 0.1.0 bêta 2

Version 0.1.0 bêta 2 de Caramel.

### Nouveautés

- Convert Dolby Vision Profile 7 to 8.1 on the fly during remux (CAR-12) (#16)
- Add caramel-metadata crate with local.nfo, TMDB enrichment, and WebP cache (CAR-13) (#14)
- Implement pure-Rust MKV to fMP4/HLS on-the-fly remuxer (CAR-11) (#15)
- Add macOS menu bar and system tray mode (--tray) (CAR-14) (#13)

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

