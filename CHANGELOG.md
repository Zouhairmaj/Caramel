# Changelog

Toutes les versions publiques de Caramel (bêta et stables), rédigées pour les utilisateurs.
Les notes bilingues complètes (EN + FR) sont dans `release-notes/`.

## 0.1.0 bêta 7 — 2026-12-06 — Caramel 0.1.0 bêta 7

Version 0.1.0 bêta 7 de Caramel.

### Nouveautés

- Show each episode's own image instead of the series backdrop (#42)
- Centred movie page title, scrolling cast row with actor photos (#40)
- Bigger title logos in the home carousel (#41)

### Corrections

- Play Dolby audio in Chrome and keep 5.1 in HLS (#39)

## 0.1.0 bêta 6 — 2026-12-06 — Infuse et Swiftfin, nouveau carrousel d'accueil

Vous pouvez maintenant parcourir et lire votre bibliothèque Caramel depuis des applications Jellyfin comme Infuse et Swiftfin. L'accueil affiche un carrousel de cinq titres, et les fiches de films s'ouvrent de nouveau.

### Nouveautés

- Les applications Jellyfin comme Infuse et Swiftfin peuvent se connecter à Caramel, parcourir votre bibliothèque et lire vos fichiers directement. (#32)
- Le haut de l'accueil fait défiler cinq titres : d'abord ceux que vous êtes en train de regarder, puis vos derniers ajouts. (#33)

### Corrections

- Ouvrir la fiche d'un film qui a des informations sur les acteurs n'affiche plus d'erreur. (#34)

## 0.1.0 bêta 5 — 2026-12-06 — Écran de connexion et lecture HEVC plus fluide

Cette bêta ajoute un écran de connexion à l'application web, lit les flux HEVC sans défauts d'image et choisit la version d'un film que vous pouvez vraiment entendre. Caramel apparaît aussi désormais dans le Centre de paquets Synology.

### Nouveautés

- L'application web a maintenant un écran de connexion et un bouton de déconnexion, et l'enregistrement de votre clé TMDB n'échoue plus. (#28)

### Corrections

- Les films HEVC lus en HLS n'ont plus de défauts d'image entre les segments. (#27)
- Quand un film existe en plusieurs versions, Caramel lit celle dont l'image et le son peuvent être lus en streaming, par exemple un MP4 avec un son AAC plutôt qu'un MKV en DTS qui se lirait sans son. (#27, #31)
- Après l'expiration de votre session ou une connexion avec un autre compte, les données du compte précédent ne s'affichent plus. (#31)
- L'écran Collections n'affiche que les collections de votre serveur, et un lien vers une collection inconnue le signale. (#30)
- Caramel apparaît désormais dans le Centre de paquets de Synology DSM. (#26)

## 0.1.0 bêta 4 — 2026-12-05 — Logos de titres TMDB et interface Web peaufinée

Films et séries peuvent désormais afficher leur logo officiel, récupéré sur TMDB, et l'interface Web a été peaufinée. L'installation sur Synology depuis le Centre de paquets est aussi plus fiable.

### Nouveautés

- Les films et séries affichent désormais leur logo officiel issu de TMDB dans l'interface Web.

### Améliorations

- L'interface Web a été peaufinée visuellement.

### Corrections

- Caramel s'affiche et s'installe désormais correctement depuis le Centre de paquets de Synology DSM 7.

## 0.1.0 bêta 3 — 2026-12-05 — Paquet Synology, métadonnées TMDB et app web repensée

Caramel s'installe désormais nativement sur Synology DSM 7 via le Centre de paquets, remplit votre bibliothèque avec les affiches et fiches TMDB, et lit les fichiers MKV directement dans le navigateur. L'app web a aussi été entièrement repensée.

### Nouveautés

- Installez Caramel comme paquet natif Synology DSM 7, et recevez les mises à jour dans le Centre de paquets en ajoutant caramel.video/synology comme source de paquets.
- La bibliothèque récupère maintenant titres, résumés, affiches et visuels depuis TMDB, et TMDB se configure dans les réglages.
- Les fichiers MKV se lisent désormais dans le navigateur en HLS, sans transcodage complet.

### Améliorations

- L'app web a été entièrement repensée, avec une interface plus claire et cohérente sur tous les écrans.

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

