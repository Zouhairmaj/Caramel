# Changelog

Toutes les versions publiques de Caramel (bêta et stables), rédigées pour les utilisateurs.
Les notes bilingues complètes (EN + FR) sont dans `release-notes/`.

## 0.4.0 bêta 2 — 2026-12-09 — Des alertes plus claires, les bêtas au choix, et les sous-titres à côté du film dans Infuse

La deuxième bêta 0.4 : toutes les alertes ont le même style sur le Mac, Windows et le web, tu choisis si l'app reçoit les bêtas, et les fichiers de sous-titres posés à côté des films apparaissent dans Infuse et les apps Jellyfin.

### Nouveautés

- Les fichiers de sous-titres posés à côté d'un film (.srt, .vtt) apparaissent maintenant dans Infuse et les autres apps Jellyfin, et sont choisis par défaut comme sur Jellyfin. Les langues retenues par série peuvent maintenant viser l'un de ces fichiers. (#199)
- Interrupteur « Receive Beta Updates » dans Settings > About (admins, app Mac et Windows) : allumé, l'app reçoit les bêtas ; éteint, elle reste sur les versions stables. Le changer lance tout de suite une recherche de mise à jour. (#198)

### Améliorations

- Un seul style pour toutes les alertes du menu Mac, du panneau Windows et de l'app web : une carte encadrée avec le nom de la bibliothèque, le chemin du dossier, une phrase et les bons boutons. Rouge pour les erreurs, ambre pour les avertissements, et les dossiers introuvables regroupés dans une seule carte. (#193)
- L'app cherche une nouvelle version toutes les 4 heures au lieu d'une fois par jour : une nouvelle version apparaît en 4 heures environ. (#198)
- Le menu Mac et le panneau Windows n'affichent plus « Friends & Family » : les comptes se gèrent dans Settings. (#197)

### Bon à savoir

- Interrupteur éteint sur une bêta : l'app attend la prochaine stable, elle ne revient jamais à une version plus ancienne.
- Les fichiers .ass posés à côté d'un film ne sont pas encore proposés à Infuse et aux apps Jellyfin.

## 0.4.0 bêta 1 — 2026-12-09 — Un nouveau bonbon partout, et une couleur par compte

La première bêta 0.4 : la nouvelle icône bonbon de Caramel sur le Mac, Windows, le Synology, la barre des menus et l'onglet du navigateur, et des avatars de compte qu'on distingue d'un coup d'œil.

### Nouveautés

- Nouvelle icône : le bonbon dessiné pour Caramel, sur l'app Mac (avec le style de macOS 26 quand le système le gère), l'app Windows, le paquet Synology, les icônes de la barre des menus et de la zone de notification, et l'onglet et l'écran d'accueil de l'app web. (#195)
- Une couleur par compte : l'avatar de chaque compte est une couleur pleine, toujours la même, avec son initiale en blanc gras. On le voit dans le menu du compte, la liste Utilisateurs et famille, et « En lecture » dans le menu Mac et le panneau Windows. (#194)

### Bon à savoir

- L'icône Windows n'a pas encore été essayée sur un vrai PC Windows.
- La nouvelle icône Mac a été vérifiée sur un macOS récent ; les versions plus anciennes (macOS 12 à 25) utilisent le fichier d'icône classique, avec le même bonbon.

## 0.3.1 — 2026-12-09 — Les titres restent quand un disque ou un partage se débranche

Une version de correction : l'analyse d'une bibliothèque n'efface plus vos titres, ni ce que vous avez vu, quand le disque ou le partage réseau de cette bibliothèque est débranché.

### Améliorations

- Le nombre de votes TMDB affiché à côté de la note (« 8,2 sur TMDB · 29,7 k votes ») est récupéré au démarrage du serveur : une bibliothèque analysée avant la 0.3 l'obtient sans nouvelle analyse. (#189)
- L'app Mac n'affiche plus qu'une barre de progression pendant sa mise à jour, et elle suit le téléchargement au lieu de sauter d'un coup à la fin. (#186)
- Le README décrit ce que fait Caramel 0.3 et comment installer l'app Mac, et sa ligne de version se met désormais à jour seule à chaque version stable. (#188, #190)

### Corrections

- Une analyse lancée pendant que le disque ou le partage réseau d'une bibliothèque est débranché, ou en train de se démonter, n'efface plus ses titres ni leur état « Vu ». Un dossier vide, absent ou démonté n'efface rien : l'analyse s'arrête avec l'erreur « library folder offline ». Quand plus de la moitié d'une bibliothèque (au moins 5 fichiers) disparaît d'un coup, Caramel attend une deuxième analyse qui trouve les mêmes fichiers absents avant de supprimer quoi que ce soit. (#187)

### Bon à savoir

- Si vous videz exprès le dossier d'une bibliothèque, ses titres restent désormais. Pour les oublier, supprimez la bibliothèque dans les Réglages.

## 0.3.1 bêta 1 — 2026-12-09 — Les titres restent quand un disque ou un partage se débranche

Une version de correction : l'analyse d'une bibliothèque n'efface plus vos titres, ni ce que vous avez vu, quand le disque ou le partage réseau de cette bibliothèque est débranché.

### Améliorations

- Le nombre de votes TMDB affiché à côté de la note (« 8,2 sur TMDB · 29,7 k votes ») est récupéré au démarrage du serveur : une bibliothèque analysée avant la 0.3 l'obtient sans nouvelle analyse. (#189)
- L'app Mac n'affiche plus qu'une barre de progression pendant sa mise à jour, et elle suit le téléchargement au lieu de sauter d'un coup à la fin. (#186)
- Le README décrit ce que fait Caramel 0.3 et comment installer l'app Mac, et sa ligne de version se met désormais à jour seule à chaque version stable. (#188, #190)

### Corrections

- Une analyse lancée pendant que le disque ou le partage réseau d'une bibliothèque est débranché, ou en train de se démonter, n'efface plus ses titres ni leur état « Vu ». Un dossier vide, absent ou démonté n'efface rien : l'analyse s'arrête avec l'erreur « library folder offline ». Quand plus de la moitié d'une bibliothèque disparaît d'un coup, Caramel attend une deuxième analyse qui trouve les mêmes fichiers absents avant de supprimer quoi que ce soit. (#187)

### Bon à savoir

- Si vous videz exprès le dossier d'une bibliothèque, ses titres restent désormais. Pour les oublier, supprimez la bibliothèque dans les Réglages.

## 0.3.0 — 2026-12-09 — Caramel 0.3 : une app Mac, tous les sous-titres dans le navigateur, et beaucoup plus léger sur un petit NAS

La troisième version stable de Caramel. Elle réunit tout ce qui a été testé pendant les six bêtas 0.3 : une app Mac dans la barre des menus qui se met à jour seule, les sous-titres Blu-ray et anime dans le lecteur web, les vidéos que le navigateur ne lit pas converties à la volée, un premier lancement sans rien à régler, et un serveur qui demande beaucoup moins à un petit NAS.

### Nouveautés

- Caramel.app pour Mac (macOS 12 ou plus, Apple Silicon et Intel) : un vrai menu dans la barre des menus avec l'état du serveur, les adresses locales, ce qui est en lecture, l'analyse des bibliothèques et le lancement à l'ouverture de session. Elle trouve les nouvelles versions seule et les installe en un clic, et n'installe qu'une mise à jour signée par Caramel. S'installe en une ligne depuis caramel.video/install.
- Panneau de la zone de notification Windows au style Windows 11, avec les mêmes infos que le menu Mac.
- Le lecteur web affiche les sous-titres Blu-ray PGS et les sous-titres ASS/SSA stylés avec les polices du fichier MKV.
- Conversion vidéo de secours, sans FFmpeg : quand le navigateur ne lit pas la vidéo d'un film (DVD MPEG-2, H.264 10 bits, HEVC dans Firefox…), Caramel la convertit en H.264 à la volée, jusqu'en 720p sur un ordinateur et 480p sur un NAS ARM. Les films AV1 et VP9 se lisent sans conversion.
- Premier lancement en 3 étapes sur un mur d'affiches : compte admin, puis vos dossiers, avec un bouton « Parcourir… » au lieu de taper les chemins.
- Affiches et résumés sans rien à régler grâce à une clé TMDB intégrée, et un interrupteur dans les Réglages pour ne jamais contacter TMDB.
- Langues par série : la langue audio et les sous-titres choisis dans un épisode servent aux suivants, pour chaque compte, dans les apps Jellyfin. Le lecteur web retient les sous-titres.
- Les films et épisodes déplacés ou renommés sur le disque gardent « Vu », leur progression et leurs collections.
- Un nouveau look : nouveau logo, nouvelles icônes et couleur orange partout.

### Améliorations

- Beaucoup plus léger sur un petit NAS : listes servies depuis la mémoire, fichiers lus avec bien moins d'appels disque, analyses par lots qui laissent la place à qui regarde, lecture 4K avec environ deux fois moins de mémoire, et sous-titres des fichiers MKV qui démarrent en 2 secondes environ au lieu de 16 à 20 sur le DS223j.
- Films, Séries et l'accueil restent rapides avec des milliers de titres, et la recherche des apps Jellyfin pagine juste au-delà de 200 résultats.
- Des notes honnêtes : la note TMDB en étoiles avec son nombre de votes, au lieu de fausses pastilles Rotten Tomatoes, IMDb et Metacritic.
- Les fiches séries montrent la vraie qualité, le son, la taille et le nombre d'épisodes de leurs fichiers.
- « Récemment ajoutés » suit la date d'arrivée du fichier sur le disque. Les catégories sont sur l'accueil, les logos de titre sombres sont lisibles, et Retour ramène à la page d'où vous venez.

### Corrections

- L'analyse d'une bibliothèque va au bout même si vous fermez l'onglet, et une analyse lancée depuis le menu Mac cherche aussi les affiches.
- « Qui regarde » montre une lecture au bout de 3 secondes.
- Quitter et Redémarrer depuis le menu ne bloquent plus pendant la lecture d'un film.

### Sécurité

- Tant que le premier compte n'existe pas, créer le compte admin et parcourir les dossiers ne marchent que depuis l'ordinateur où tourne Caramel ou le réseau de la maison, et refusent une page arrivée par un nom de domaine public.
- Les mises à jour de l'app Mac doivent porter la signature de Caramel, venir de GitHub en HTTPS et avoir un nom de fichier sûr.

### Bon à savoir

- Vos bibliothèques et votre historique sont gardés. Le premier démarrage met à jour en arrière-plan le nombre de votes et les infos des fichiers.
- Le premier compte ne peut pas être créé via Tailscale : faites-le depuis le Wi-Fi de la maison.
- L'app Mac n'est pas encore signée par Apple : une copie téléchargée avec un navigateur est bloquée à la première ouverture. La ligne d'installation évite ce blocage.
- Le lecteur web lit encore la piste audio par défaut d'un film : en choisir une autre, ou celle retenue pour la série, ne marche pour l'instant que dans les apps Jellyfin.
- La conversion vidéo est lente sur un petit NAS ARM comme le DS223j : environ 0,7 fois le temps réel en 480p, donc elle peut saccader.
- Le panneau Windows n'a pas encore été essayé sur un PC Windows 11.

## 0.3.0 bêta 6 — 2026-12-09 — Les séries retiennent vos langues, les fichiers déplacés gardent leur historique

Un épisode démarre dans la langue audio et les sous-titres choisis en dernier dans sa série, un film déplacé ou renommé sur le disque garde « Vu » et sa reprise, et la lecture 4K demande beaucoup moins de mémoire.

### Nouveautés

- Langues par série : la langue audio et les sous-titres choisis dans un épisode servent aux épisodes suivants de la série, pour chaque compte, dans les apps Jellyfin (Infuse, Swiftfin, Android TV…). Le lecteur web retient les sous-titres, et le fait de les couper ; il lit encore la piste audio par défaut du fichier. Une piste choisie à la main, ou nommée dans l'adresse, l'emporte toujours. (#178)
- Les fichiers déplacés ou renommés gardent leur historique : quand un film ou un épisode change de dossier, de bibliothèque ou de nom, les scans suivants lui rendent « Vu », l'endroit où vous vous étiez arrêté et ses collections. Seul un fichier de même taille et de même durée compte. (#173)

### Améliorations

- Des notes honnêtes : l'accueil et la fiche d'un film affichent la note de TMDB en étoiles, avec son nombre de votes (« 8.2 on TMDB · 29.7K votes »). Les pastilles Rotten Tomatoes, IMDb et Metacritic, qui n'étaient pas de vraies notes, disparaissent. Les bibliothèques existantes reçoivent le nombre de votes au scan suivant. (#183)
- La lecture 4K demande beaucoup moins de mémoire : chaque morceau de vidéo est fabriqué une seule fois, à sa taille exacte, et les fichiers lus directement partent sans copies en trop. Sur un serveur de test, le pic de mémoire d'un film à 70 Mbit/s est passé de 81 Mo à 44 Mo. (#175)
- Les sous-titres d'un MKV démarrent beaucoup plus vite la première fois : Caramel va droit aux lignes grâce à l'index du fichier au lieu de lire tout le film (sur 5 fichiers de test, 859 Mo lus sont devenus 2,3 Mo). Un fichier dont l'index semble incomplet est encore lu à l'ancienne. (#179)
- Le menu Audio et sous-titres du lecteur web reste dans l'écran : une longue liste de pistes défile à l'intérieur. (#180)
- Quand un film existe en MP4 et en MKV avec la même image, le MP4 compte désormais le son que les navigateurs lisent eux-mêmes (MP3, Opus, FLAC) : il n'est plus écarté au profit d'une version dont le son ne se lit pas. (#176)
- Les vignettes d'aperçu des films retirés de vos bibliothèques sont supprimées, au démarrage et quand on survole la barre d'un autre film. (#177)

### Corrections

- Un scan lancé depuis la page web va au bout même si vous fermez ou rechargez l'onglet : avant, les titres suivants gardaient leur nom de fichier et aucune affiche. Un scan lancé depuis le menu Mac récupère aussi les affiches et les détails. (#181)
- « Qui regarde » affiche une lecture au bout de 3 secondes au lieu de 15 à 20, et le menu Mac ouvert met sa ligne à jour aussitôt. (#181)
- Infuse et les autres apps Jellyfin gardent la langue audio retenue pour la série quand elles reçoivent le flux converti. (#182)
- Un fichier déplacé ne retrouve un historique que si sa taille (jamais 0) et sa durée correspondent : deux fichiers sans rapport de même taille ne se le partagent plus. (#182)

### Sécurité

- Les mises à jour de l'app Mac sont signées : l'app installe une mise à jour seulement si elle porte la signature de Caramel (faite avec une clé qui ne quitte jamais le Mac de publication), vient de GitHub en HTTPS et a un nom de fichier sûr. Un téléchargement interrompu est toujours supprimé. (#182)

### Bon à savoir

- Les chiffres de mémoire ont été mesurés sur un serveur de test, pas encore sur un NAS Synology.
- Les langues sont retenues à partir de cette version : le premier épisode regardé les fixe.
- L'historique est rendu par le scan qui suit le déplacement : il apparaît une fois les deux dossiers scannés.

## 0.3.0 bêta 5 — 2026-12-09 — Plus rapide sur un petit NAS, et l'app Mac se met à jour toute seule

Les pages et les apps TV répondent depuis la mémoire tant que rien ne change, les fichiers sont lus avec beaucoup moins d'appels au disque, et l'app Mac trouve et installe elle-même les nouvelles versions.

### Nouveautés

- Mises à jour de l'app : l'app Mac et Windows cherche une nouvelle version de Caramel au lancement, puis une fois par jour, et quand vous cliquez sur « Check for Updates… ». Sur Mac, « Update » la télécharge, la vérifie et redémarre Caramel en un clic. Sur Windows, le bouton ouvre la page de la version. Une bêta se voit proposer les bêtas et les stables, une stable seulement les stables. La vérification lit seulement la liste publique des versions sur GitHub, n'envoie rien sur vous, et se coupe avec `CARAMEL_UPDATE_CHECK_DISABLED=1`. (#166)
- Interrupteur TMDB : les Réglages ont un interrupteur « Get posters and details from TMDB ». Coupé, Caramel ne contacte jamais TMDB, même avec sa clé intégrée, et utilise seulement les fichiers `.nfo` et les images à côté de vos films. `CARAMEL_TMDB_DISABLED=1` le coupe dès le premier lancement. (#164)

### Améliorations

- Accueil, Movies et Series chargent une liste de titres beaucoup plus légère (environ 2,4 Mo au lieu de 11 Mo pour une grosse bibliothèque), gardée en mémoire et resservie tant que la bibliothèque ne change pas. Un navigateur qui l'a déjà reçoit une réponse vide. (#165)
- Infuse et les autres apps Jellyfin : séries, saisons, épisodes et genres sont partagés entre les nombreuses requêtes d'un écran de TV, au lieu d'être relus pour chacune. Sur un serveur de test, la liste des séries est passée de 283 ms à 6 ms. (#165)
- Les fichiers sont lus avec beaucoup moins d'appels au disque : analyser un film est passé d'environ 11 000 appels système à 8, et convertir le son d'un film ne lit plus son image. (#169)
- Les pages Movies, Series et catégories de milliers de titres s'ouvrent et se retrient plus vite : le navigateur ne met en page que les affiches proches de l'écran. Les rangées de l'accueil montrent 24 cartes, « See All » ouvre le reste. (#171)
- La recherche dans Infuse et les autres apps Jellyfin donne le nombre exact de résultats et des pages pleines au-delà des 200 premiers. (#172)
- Les scans analysent les fichiers dans l'ordre des dossiers, par lots, avec quelques threads, et enregistrent chaque lot avant le suivant : les nouveaux films apparaissent pendant le scan, et un scan laisse le processeur à qui regarde un film. (#169)
- Les pistes de sous-titres entières (ASS, PGS Blu-ray) sont gardées sur le disque après la première fois, jusqu'à 256 Mo, au lieu de relire le film à chaque fois. (#169)
- « Recently Added » est trié par date d'arrivée du fichier sur le disque, comme Jellyfin, et non par le scan qui l'a trouvé. Un nouvel épisode fait remonter sa série. Les bibliothèques existantes sont corrigées au prochain scan. (#170)
- Menu Mac : Launch at Login est le vrai interrupteur macOS, la pastille d'état reste sur une ligne, et quand le serveur s'est arrêté, la raison a sa propre ligne. (#168)
- Quit et Restart dans les menus Mac et Windows ne figent plus pendant la lecture d'un film : le serveur laisse 3 secondes aux connexions ouvertes, puis s'arrête. (#164)

### Corrections

- Le serveur refuse de convertir une vidéo qu'il ne peut pas traiter (Dolby Vision Profil 5, et au-delà de 1080p sur un NAS, dont la mémoire est trop petite), même quand l'adresse est tapée à la main. (#164)
- Une conversion abandonnée par le lecteur (saut dans le film, onglet fermé) s'arrête au lieu de faire attendre la suivante. (#164)
- La première installation refuse une page arrivée par un nom de domaine public dirigé vers votre NAS (DNS rebinding). (#164)
- « Retry » dans le menu relit les dossiers tout de suite, et « Settings… » est grisé quand le serveur ne tourne pas. (#164)
- Les sous-titres Blu-ray que le serveur refuse le disent tout de suite au lieu d'échouer sans rien dire. (#164)

### Bon à savoir

- Ces gains ont été mesurés sur un serveur de test, pas encore sur un NAS Synology.
- La première fois qu'une piste de sous-titres sert, le film entier est encore lu une fois pour l'extraire.
- Les mises à jour depuis l'app commencent avec cette version : un Mac en beta.4 ou avant se met à jour une dernière fois avec le script d'installation.
- L'app Mac n'est toujours pas signée par Apple. Le panneau Windows n'a pas encore été essayé sur un PC Windows 11.

## 0.3.0 bêta 4 — 2026-12-08 — Un vrai menu Mac et un panneau Windows 11

L'icône Caramel de la barre des menus ouvre maintenant un vrai menu macOS, et le panneau Windows prend le style de Windows 11.

### Nouveautés

- Menu Mac natif : un clic sur l'icône Caramel ouvre un vrai menu macOS, avec son effet verre, la navigation au clavier et le sous-menu Scan. Il affiche l'état du serveur avec une pastille « Live » (verte, orange ou rouge), les adresses locales avec un bouton copier, la lecture en cours avec sa progression, l'accueil de la première installation et les alertes (serveur hors ligne, dossier introuvable). Launch at Login devient un interrupteur. (#159)
- Panneau Windows 11 : le panneau de la zone de notification prend le fond translucide de Windows 11, ses coins arrondis et son ombre, la police Segoe UI Variable, des icônes devant chaque action, un interrupteur Windows 11 pour « Start with Windows » et des alertes en bandeaux Windows. Là où le fond translucide n'existe pas (Windows 10), le panneau est gris foncé uni. (#160)

### Améliorations

- « Running » devient « Live » partout : menu Mac, panneau Windows et infobulle de l'icône. (#159, #160)
- « On This Network » affiche l'adresse du réseau de la maison même quand un VPN comme Tailscale tient la route par défaut. (#159)
- Les catégories reviennent sur l'accueil, en une rangée qui défile de côté avant New Movies, et ne se répètent plus sur les pages Movies et Series. (#163)
- Le mur d'affiches du premier lancement se remplit tout seul quand TMDB est lent la première fois, sans recharger la page, et gagne une cinquième colonne pour ne plus laisser de coin vide sur grand écran.

### Corrections

- La version Windows du menu compile de nouveau. (#160)

### Bon à savoir

- L'app Mac demande maintenant macOS 12 (Monterey) ou plus récent. Le script d'installation s'arrête avec un message clair sur un Mac plus ancien.
- L'app Mac n'est toujours pas signée par Apple : une copie téléchargée avec un navigateur est bloquée à la première ouverture.
- Le panneau Windows a été vérifié sur une machine Windows Server 2025 de GitHub, pas encore sur un PC Windows 11.
- L'accès à distance et la recherche de mises à jour ne sont pas encore dans le menu. « Check for Updates » ouvre la page des versions.

## 0.3.0 bêta 3 — 2026-12-08 — Caramel sur Mac, un nouveau premier lancement, et des affiches sans rien configurer

Caramel tourne maintenant comme une app Mac dans la barre des menus. Le premier lancement vous guide devant un mur d'affiches, les affiches et résumés arrivent sans clé TMDB, et vous choisissez les dossiers de la bibliothèque au lieu de taper leur chemin.

### Nouveautés

- Caramel.app pour Mac (Apple Silicon et Intel) : elle vit dans la barre des menus, sans icône dans le Dock, et range ses données dans votre dossier Bibliothèque. Chaque release contient maintenant aussi un zip Mac à côté des paquets Synology. L'app n'est pas encore signée par Apple : une copie téléchargée avec un navigateur est bloquée à la première ouverture. (#143)
- Panneau de la barre des menus, sur Mac et Windows : état du serveur avec une pastille de couleur, adresse locale avec un bouton copier, lecture en cours, analyse des bibliothèques, Show Logs, Launch at Login, Restart et Quit. Si le serveur ne démarre pas (port déjà pris, pas d'accès au dossier de données), Caramel reste dans la barre des menus et dit pourquoi. (#147, #155)
- Nouveau premier lancement en 3 étapes : un mur d'affiches qui défile doucement, puis le compte admin, puis vos dossiers avec le nombre de vidéos de chacun, et l'avancement de l'analyse en direct avant l'ouverture de l'accueil. (#149)
- Affiches et résumés sans rien configurer : les versions de Caramel contiennent une clé TMDB intégrée, comme Jellyfin. Votre propre clé dans les Réglages reste prioritaire si vous en mettez une. (#146)
- Bouton « Browse… » pour choisir les dossiers de la bibliothèque. Sur l'ordinateur où tourne Caramel, il ouvre le Finder ou l'Explorateur ; ailleurs, il liste les dossiers du serveur, pour l'admin seulement. (#144, #145)

### Améliorations

- Les logos de titre sombres sont lisibles sur la bannière de l'accueil : un logo sombre d'une seule couleur est dessiné en blanc, les logos en couleur restent tels quels. (#141)
- Les catégories passent en bas de la page Collections, dans une grille qui revient à la ligne au lieu de défiler de côté. Movies, Series et Collections prennent toute la largeur de l'écran. (#142)
- La page d'une catégorie retrouve son dégradé et affiche cinq affiches sur grand écran. (#148)
- Le tri « Release Date » regroupe les titres par l'année affichée sur la carte, et les apps Jellyfin trient sur la même date que celle qu'elles affichent. (#151)
- Pendant une panne de TMDB, une analyse n'attend plus TMDB pour chaque titre sans date de sortie ; elle réessaie à l'analyse suivante. (#156)
- Le menu du haut est toujours centré, que le logo ou Retour soit affiché, et passe sur une deuxième ligne sur téléphone. (#157)
- Les champs remplis par le navigateur gardent le thème sombre au lieu de devenir bleu clair. (#140)

## 0.3.0 bêta 2 — 2026-12-08 — Les vidéos que le navigateur ne lit pas passent enfin, les films AV1 et VP9, et un nouveau look

Quand le navigateur ne sait pas lire la vidéo d'un film, Caramel la convertit maintenant à la volée, sans FFmpeg. Les films AV1 et VP9 se lisent sans conversion, le bouton Retour va là où on l'attend, et Caramel change de look.

### Nouveautés

- Conversion vidéo de secours : quand le navigateur ne sait pas lire la vidéo d'un film (MPEG-2 de DVD, H.264 10 bits, HEVC dans Firefox, AV1 ou VP9 sur les vieux appareils), le lecteur web demande à Caramel de la convertir en H.264 à la volée, toujours sans FFmpeg. Elle est limitée au 720p sur un ordinateur ou un NAS Intel, et au 480p sur un NAS ARM comme le DS223j, qui ne convertit pas les films 4K. Un seul morceau de vidéo est converti à la fois, et les films que votre navigateur sait lire ne sont jamais convertis. (#137)
- Les films AV1 et VP9 en MKV et MP4 se lisent dans le lecteur web sans conversion. Quand un appareil ne peut vraiment pas lire une vidéo, le lecteur le dit au lieu de rester noir. (#135)
- Un nouveau look : nouveau logo et nouvelles icônes dans l'app web, la barre des menus, le Centre de paquets Synology et l'onglet du navigateur, et une nouvelle bannière dans le README. (#138)

### Améliorations

- Retour remonte à la page d'où vous venez : fiche film → lecteur → Retour → fiche film → Retour ramène maintenant à la liste au lieu de relancer le film. Échap dans le lecteur revient à la fiche, et le bouton Retour a le même style partout. (#136)
- « TV Shows » s'appelle maintenant « Series » partout dans l'app web. (#136)

## 0.3.0 bêta 1 — 2026-12-08 — Sous-titres Blu-ray et animes stylés dans le navigateur, et fiches série justes

Le lecteur web affiche maintenant les sous-titres image des Blu-ray et les sous-titres ASS stylés avec leurs propres polices, et les fiches série décrivent les vrais fichiers de leurs épisodes.

### Nouveautés

- Le lecteur web affiche les sous-titres Blu-ray PGS et les sous-titres ASS/SSA stylés (couleurs, positions, panneaux), avec les polices rangées dans le MKV. La vidéo n'est pas réencodée, et le décalage de ±0,5 s marche aussi avec eux. Si le navigateur ne sait pas dessiner les sous-titres ASS, le lecteur repasse en texte simple. (#132)

### Améliorations

- Le README ne liste plus que ce que Caramel fait vraiment, avec une partie « Pas encore là », et ne promet plus de chiffre de mémoire fixe. (#131)

### Corrections

- La fiche d'une série affiche maintenant la qualité, le son et les sous-titres de son meilleur épisode, la plage de résolutions quand les épisodes diffèrent (par exemple 1080p–4K), la taille totale de ses fichiers et le vrai nombre de saisons et d'épisodes. Elle affichait avant des valeurs par défaut comme 1080p, AAC 2.0 et 0.0 GB. Chaque épisode affiche aussi sa résolution et sa durée. (#130, #133)

## 0.2.0 — 2026-12-08 — Caramel 0.2 : des comptes pour la famille, un accueil pour chacun, et un son qui passe partout

La deuxième version stable de Caramel. Elle réunit tout ce qui a été testé pendant les dix bêtas 0.2 : comptes pour les amis et la famille, navigation par genre, Passer l'intro, aperçus sur la barre de lecture, et son Dolby, DTS et TrueHD qui se lit dans le navigateur et sur plus de TV.

### Nouveautés

- Des comptes pour les amis et la famille : les admins les ajoutent dans Réglages › Users & Family. Chaque compte a ses propres « Continuer », positions et badges « déjà vu », dans l'app web et dans les apps Jellyfin, et chacun peut changer son mot de passe.
- Un bandeau d'accueil choisi pour chaque compte, qui change chaque jour : ce que vous regardez, le dernier ajout, des titres de vos genres préférés et un titre au hasard.
- Catégories : parcourez par genre et par thème (Samurai, Superheroes, True Story, Space…) depuis l'accueil, Films et Séries, chaque carte avec sa propre affiche.
- Passer l'intro, le résumé et le générique dans le lecteur web et dans les apps Jellyfin qui le gèrent, grâce aux chapitres du fichier, et à TheIntroDB si un admin l'active.
- Survolez la barre de lecture du lecteur web pour voir une image du film à cet endroit.
- Les fichiers de sous-titres (.srt, .vtt) rangés à côté d'un film apparaissent dans le lecteur web.
- Mode Nuit : une piste audio stéréo en plus, avec des voix plus claires et les scènes bruyantes adoucies, pour le Dolby, le DTS, le TrueHD, l'AAC et la plupart des autres formats.
- Les films DTS, DTS-HD MA, DTS:X, TrueHD et Atmos ont du son dans le lecteur web, et sur l'Apple TV et les TV connectées qui ne savent pas les lire directement.
- Badges Dolby Atmos et HDR10+ sur les fiches. Les films HDR10+ passent en Dolby Vision sur les écrans qui ne gèrent que le Dolby Vision, et les films Dolby Vision passent en HDR10 propre sur les écrans sans Dolby Vision.
- Les apps Jellyfin voient Caramel comme un serveur Jellyfin 12.4, et Infuse et les apps plus anciennes marchent comme avant.

### Améliorations

- Connexion plus sûre : la bibliothèque demande toujours un compte, et trop de mots de passe faux mettent la connexion en pause un moment.
- Plus rapide sur le NAS : requêtes groupées, pages web compressées, images redimensionnées plus vite, disque réveillé avant la lecture, et mémoire tampon pour la 4K.
- La recherche couvre toute la bibliothèque, plus seulement les 100 premiers titres.

### Corrections

- Les épisodes d'une série se lisent avec leurs propres pistes audio et sous-titres dans le lecteur web.
- Les films Dolby Vision profil 7 ne redémarrent plus en boucle dans Jellyfin pour Android TV, et n'ont plus de bandes teintées.

## 0.2.0 bêta 10 — 2026-12-08 — Caramel 0.2.0 bêta 10

Version 0.2.0 bêta 10 de Caramel.

### Nouveautés

- Pure-Rust AAC 5.1/7.1 decoder, AAC-LC encoder & lossless FLAC HLS bridge (#127)
- Caramel répond comme Jellyfin 12.4 (filtres par langue, collections d'un film) (#124)

### Corrections

- Strengthen glass backdrop blur on navbar pills (#126)
- Wire DTS/TrueHD HLS & Night Mode, opt-in TheIntroDB, harden trickplay & player UX (#125)

## 0.2.0 bêta 9 — 2026-12-07 — Un accueil choisi pour chaque compte, et une affiche différente par catégorie

Le grand bandeau en haut de l'accueil change chaque jour et suit ce que chacun regarde, et les cartes de catégories ne répètent plus la même affiche.

### Nouveautés

- Le bandeau en haut de l'accueil est maintenant choisi pour chaque compte et change chaque jour : ce que vous regardez en ce moment, le dernier ajout pas encore vu, des titres tirés des genres que vous regardez le plus, et un titre au hasard. Jamais deux titres du même genre principal, et le même choix toute la journée. Un compte sans historique voit les titres les mieux notés qu'il n'a pas vus. (#122)

### Améliorations

- Chaque carte de catégorie a maintenant sa propre affiche : le même film ne revient plus sur plusieurs cartes. (#121)
- Le logo du film dans le bandeau de l'accueil est plus grand, et la ligne « Film · année · durée » au-dessus a disparu. (#122)

## 0.2.0 bêta 8 — 2026-12-07 — Passer l'intro, DTS et TrueHD dans le navigateur, et aperçus sur la barre de lecture

Passez les génériques, écoutez les films DTS et TrueHD dans le lecteur web, voyez une image en survolant la barre de lecture, et profitez des sous-titres rangés à côté de vos films.

### Nouveautés

- Passer l'intro, le résumé, le générique de fin et la bande-annonce : un bouton apparaît au bon moment dans le lecteur web, et dans les apps Jellyfin qui lisent les segments. Caramel utilise les chapitres du fichier, puis TheIntroDB, un service gratuit qui ne reçoit que l'identifiant TMDB (plus les numéros de saison et d'épisode pour une série). Les admins peuvent couper TheIntroDB dans Réglages › Playback. « Passer automatiquement les intros » fonctionne enfin et reste mémorisé. (#117)
- Les films dont le seul son est DTS, DTS-HD MA, DTS:X, TrueHD ou TrueHD Atmos ne sont plus muets dans le lecteur web : le son est converti en 5.1 à la volée. (#115)
- Survolez la barre de lecture du lecteur web pour voir une image du film à cet endroit. (#118)
- Les sous-titres (.srt, .vtt) rangés à côté d'un film ou dans un dossier Subs s'affichent dans le lecteur web, avec la langue et l'option « forcé » lues dans le nom du fichier. (#116)
- Les catégories incluent maintenant des thèmes (affichés en anglais) : Samurai, Superheroes, True Story, Space, Dystopia, Anime. (#114)
- Le serveur Caramel sait maintenant lire les sous-titres Blu-ray PGS, les sous-titres ASS bruts et les polices intégrées aux MKV. Leur affichage dans le lecteur web et dans les apps viendra dans une prochaine version. (#113)

### Améliorations

- Les séries sont rangées dans les bons genres : une série classée « Sci-Fi & Fantasy » ou « Action & Adventure » par TMDB ne garde plus que la moitié qui lui correspond, et The Boys n'est plus dans Fantasy. (#114)
- Le Mode Nuit marche aussi avec les sons AAC (stéréo), FLAC, MP3, Vorbis, PCM et Opus, plus seulement le Dolby Digital. (#112)
- Les affiches et les fonds sont redimensionnés plus vite sur le NAS. (#111)

## 0.2.0 bêta 7 — 2026-12-07 — Mode Nuit pour le son, le DTS sur plus d'appareils et un Dolby Vision plus propre

Regardez tard le soir sans réveiller toute la maison, lisez les films DTS-HD et DTS:X sur les appareils qui ne connaissent que le DTS simple, et profitez d'une image propre sur les écrans HDR10.

### Nouveautés

- Mode Nuit : les films et séries avec un son Dolby Digital ou Dolby Digital Plus reçoivent une piste audio en plus, nommée d'après le code de sa langue, par exemple « FRE — Mode Nuit (2.0) ». Elle passe en stéréo, rend les voix plus claires et adoucit les scènes trop fortes. Elle se choisit comme une autre piste audio ; l'image n'est pas touchée. (#108)
- Les films DTS-HD MA et DTS:X se lisent maintenant sur les appareils qui acceptent le DTS simple mais pas le DTS-HD : Caramel leur envoie le cœur DTS 5.1 de la piste. Les appareils compatibles DTS-HD gardent la piste complète. (#107)
- Les films Dolby Vision avec une base HDR10 se lisent en HDR10 propre sur les écrans qui acceptent le HDR10 mais pas le Dolby Vision. (#105)

### Améliorations

- Ouvrir la fiche d'un film ou d'un épisode réveille le disque du NAS à l'avance : la lecture démarre plus vite quand le disque dormait. (#106)
- Les fichiers MKV ajoutés ou modifiés à partir de maintenant s'ouvrent et se parcourent plus vite, car Caramel retient où se trouve chaque partie du fichier. (#106)
- Lecture plus fluide des films 4K à fort débit grâce à une petite mémoire tampon de lecture. (#106)

### Corrections

- Le passage du Dolby Vision profil 7 au 8.1 ne laisse plus de bandes grises ou teintées au-dessus et en dessous de l'image. (#105)

## 0.2.0 bêta 6 — 2026-12-07 — Parcourir par genre, badges Dolby Atmos et HDR10+ sur les écrans Dolby Vision

Retrouvez films et séries par genre, voyez lesquels ont du Dolby Atmos ou du HDR10+, et lisez les films HDR10+ sur les écrans qui ne connaissent que le Dolby Vision.

### Nouveautés

- Catégories : parcourez films et séries par genre depuis l'accueil, en bas de Movies et TV Shows, et sur une page par genre avec les onglets All / Movies / TV Shows / Unwatched et un tri. Les genres apparaissent aussi dans Infuse et les autres apps Jellyfin. (#99)
- Les films en Dolby Atmos ou HDR10+ l'affichent sur leur fiche et dans les apps Jellyfin, et l'Atmos est gardé quand Caramel diffuse en HLS. (#101)
- Les films HDR10+ se lisent en Dolby Vision 8.1 sur les appareils qui acceptent le Dolby Vision mais pas le HDR10+. L'image n'est jamais réencodée ; tous les autres appareils restent en lecture directe. (#102)

### Améliorations

- Les affiches et les cartes de catégories ont des coins arrondis « squircle ». (#99)

### Corrections

- Les films Dolby Vision profil 7 ne relancent plus la lecture en boucle dans Jellyfin pour Android TV. (#98)
- Le lecteur web lit l'épisode choisi, avec ses propres pistes audio et sous-titres, et enregistre la position sur cet épisode et non sur la série. (#100)

## 0.2.0 bêta 5 — 2026-12-07 — Caramel 0.2.0 bêta 5

Version 0.2.0 bêta 5 de Caramel.

### Nouveautés

- Auto-remux Dolby Vision Profile 7 MKVs to 8.1 HLS when DeviceProfile excludes DOVIWithEL (#95)

### Corrections

- Multi-client compat (DirectStream, routes, A-Z/Years filters, HTTPS LocalAddress) (#94)

## 0.2.0 bêta 4 — 2026-12-07 — Caramel 0.2.0 bêta 4

Version 0.2.0 bêta 4 de Caramel.

### Corrections

- Sign per-item stream ticket in PlaybackInfo ETag for Android TV and Wholphin (#92)
- Portal episode actions menu to body so horizontal rail never clips it (#91)

## 0.2.0 bêta 3 — 2026-12-07 — Caramel 0.2.0 bêta 3

Version 0.2.0 bêta 3 de Caramel.

### Améliorations

- Batch SQL hydration for REST and Jellyfin endpoints (CAR-78) (#89)
- Code-split routes/hls.js/mockData and cache MKV text subtitles (CAR-80) (#88)
- Offload WebP to spawn_blocking, O(E) episode thumbs, skip idle catalog load (CAR-79) (#87)
- Indexed FTS5 triggers on text columns only and gzip compression (CAR-77) (#84)

### Corrections

- Keep player tracks on progress save, lazy FTS5 search, lift 100-item catalog cap (#85)

## 0.2.0 bêta 2 — 2026-12-07 — Une connexion plus sûre, prête pour ouvrir Caramel à vos amis

La connexion est renforcée pour que Caramel puisse être joignable hors de chez vous sans mettre le NAS en danger.

### Corrections

- Une rafale de tentatives de connexion avec des noms au hasard ne peut plus épuiser la mémoire du NAS : Caramel vérifie au plus 4 mots de passe à la fois et demande aux autres de réessayer un peu plus tard. (#82)
- Changer un mot de passe pendant que quelqu'un se connecte avec l'ancien ne lui laisse plus de session valide. (#82)
- Des identifiants très longs envoyés à la page de connexion n'occupent plus de mémoire. (#82)
- La protection de connexion reconnaît bien les adresses du réseau local quand Caramel écoute aussi en IPv6. (#82)
- Dans Réglages › Users & Family, les fenêtres d'ajout et de modification gardent le focus clavier, se ferment avec Échap et fonctionnent avec les lecteurs d'écran. (#82)

## 0.2.0 bêta 1 — 2026-12-07 — Des comptes pour les amis et la famille, et la connexion obligatoire partout

Chaque personne peut avoir son propre compte, avec son propre historique, et Caramel se prépare à être joignable hors de chez vous.

### Nouveautés

- Les admins peuvent créer des comptes pour les amis et la famille dans Réglages › Users & Family : nom, identifiant, mot de passe et rôle (Membre ou Admin), puis changer un mot de passe ou supprimer un compte. (#78)
- Chaque compte garde son propre « Continuer », ses positions de reprise et ses badges « déjà vu », dans l'app web comme dans Infuse et les autres apps Jellyfin. (#78)
- Chacun peut changer son mot de passe dans Réglages › Account. Les membres ne voient que les réglages qui les concernent. (#78)

### Améliorations

- La bibliothèque, les flux et les images demandent maintenant toujours un compte connecté, et seuls les admins peuvent modifier les bibliothèques et les réglages de métadonnées. (#78)
- Changer un mot de passe déconnecte les autres sessions de ce compte, et un compte supprimé est déconnecté aussitôt. (#78)
- Après 5 mauvais mots de passe en 15 minutes, la connexion est mise en pause avec un message clair, dans l'app web et dans les apps Jellyfin. Chez vous, sur le réseau local, le propriétaire n'est jamais bloqué. (#78)
- L'écran de connexion n'affiche plus le nom de l'admin. (#78)
- Sur l'accueil, chaque bloc de la rangée Collections fait exactement la largeur de deux affiches et la rangée défile comme les autres, au lieu de s'étirer sur tout l'écran. (#79)

## 0.1.0 — 2026-12-07 — Caramel 0.1 : vos films et séries, du NAS à tous vos écrans

La première version stable de Caramel : un serveur multimédia léger qui scanne votre bibliothèque, lit vos fichiers tels quels et fonctionne avec Infuse et les autres apps Jellyfin. Elle réunit tout ce qui a été testé pendant les treize bêtas.

### Nouveautés

- Ajoutez vos dossiers de films et de séries : Caramel les scanne vite, reconnaît titres, saisons et épisodes à partir des noms de fichiers, et repère les fichiers ajoutés, renommés ou supprimés. Il lit lui-même les détails des MKV et MP4 (résolution, codecs, pistes audio et sous-titres, HDR), sans logiciel en plus.
- Titres, résumés, affiches, logos, photos des acteurs et images d'épisodes viennent d'abord de vos fichiers .nfo, puis de TMDB, et sont gardés sur votre serveur.
- Une app web façon cinéma : un bandeau d'accueil qui ignore ce que vous avez déjà vu, « Continuer », une rangée « Discover » avec vos titres non vus les mieux notés, les collections, le tri par date de sortie, une recherche rapide et un badge « déjà vu » sur les affiches.
- La lecture directe envoie les fichiers tels quels. Les MKV se lisent dans le navigateur en HLS sans réencodage, le Dolby Vision profil 7 est converti à la volée en profil 8.1, et le son Dolby Digital (Plus) est converti pour être lu dans Chrome, en 5.1.
- Le lecteur web affiche les sous-titres texte nommés par langue, enregistre votre position toutes les 15 secondes et reprend là où vous vous êtes arrêté.
- Infuse, Swiftfin et les autres apps Jellyfin peuvent se connecter, parcourir la bibliothèque et lire vos fichiers en direct. Caramel leur répond comme un vrai serveur Jellyfin 10.11, et les titres vus et les positions sont partagés avec l'app web.
- Un paquet Synology DSM 7 natif, mis à jour dans le Centre de paquets depuis caramel.video/synology. Sur le NAS, Caramel tient son propre journal, lisible par les admins depuis Caramel.
- Des comptes avec mot de passe, et aucune donnée envoyée nulle part : Caramel n'a aucune télémétrie.

## 0.1.0 bêta 13 — 2026-12-07 — Un accueil qui propose ce que vous n'avez pas vu, et plus de films en double

La grande bannière et la nouvelle rangée « Discover » ignorent les titres déjà vus, et un film renommé par TMDB n'apparaît plus deux fois.

### Nouveautés

- La grande bannière en haut de l'accueil ne montre plus les films terminés ni les séries dont tous les épisodes sont vus. Les titres en cours restent en premier. (#71)
- « Recently Added » devient « Discover » : films et séries mélangés, choisis dans toute la bibliothèque, les mieux notés d'abord, sans ceux déjà vus. La rangée se met à jour dès qu'un titre est marqué vu ou non vu. « New Movies » et « New TV Shows » restent triés par date d'ajout. (#71, #72)

### Corrections

- Un film ou une série renommé par TMDB (par exemple « Avatar Fire And Ash » devenu « Avatar: Fire and Ash ») n'apparaît plus deux fois après un nouveau scan, et le doublon vide laissé par les versions précédentes est supprimé au scan suivant. (#73)

## 0.1.0 bêta 12 — 2026-12-06 — Un badge « déjà vu » sur les affiches, et « Continuer » garde votre position

Les affiches portent une coche une fois le titre vu, et un film arrêté dans Infuse apparaît maintenant dans « Continuer ».

### Nouveautés

- Un cercle noir avec une coche blanche s'affiche sur l'affiche de chaque film ou épisode vu, et sur une série quand tous ses épisodes sont vus. Les titres marqués comme vus depuis Infuse comptent aussi. (#67)

### Corrections

- Lancer un film n'efface plus la position où vous l'aviez arrêté : un titre arrêté dans Infuse apparaît maintenant dans « Continuer ». Comme sur Jellyfin, un titre arrêté dans ses premiers 5 % n'est pas gardé. (#68)

## 0.1.0 bêta 11 — 2026-12-06 — Infuse passe la connexion, et le journal se lit depuis Caramel

Infuse sur Apple TV ne s'arrête plus sur « An error occurred » juste après la connexion. Les administrateurs peuvent aussi lire le journal de Caramel sans ouvrir DSM.

### Nouveautés

- Les administrateurs peuvent lire la fin du journal de Caramel depuis Caramel, sans se connecter à DSM. (#64)

### Corrections

- Infuse n'affiche plus « An error occurred » après la connexion : Caramel répond maintenant à sa demande d'options de regroupement des bibliothèques, comme un vrai serveur Jellyfin. (#64)
- Les applications Jellyfin reçoivent une réponse vide au lieu d'un « introuvable » pour les pages que Caramel ne remplit pas encore, comme la TV en direct, les bandes-annonces ou les années, vérifié contre un vrai serveur Jellyfin 10.11. (#64)

## 0.1.0 bêta 10 — 2026-12-06 — Sous-titres dans le lecteur web, réponses plus proches de Jellyfin, journal sur le NAS

Les sous-titres texte s'affichent maintenant dans le lecteur web. Caramel répond aux applications Jellyfin comme un vrai serveur Jellyfin, et sur un Synology il tient un journal à consulter quand quelque chose ne va pas.

### Nouveautés

- Les sous-titres texte (SRT, ASS/SSA, WebVTT et sous-titres MP4) s'affichent dans le lecteur web, et les boutons de synchro les décalent. Les sous-titres image (PGS, VobSub) sont signalés comme non affichés dans le navigateur. (#56)
- Sur un NAS Synology, Caramel écrit son propre journal, limité à 10 Mo avec deux anciennes copies gardées. Il note chaque requête et chaque début de lecture, pour voir ce qu'une application a demandé. (#59)

### Améliorations

- Les applications Jellyfin reçoivent les mêmes réponses que d'un vrai serveur Jellyfin 10.11, vérifiées appel par appel : davantage de pages sont disponibles, et une demande inconnue reçoit un « introuvable » clair au lieu d'une page web. (#60)

## 0.1.0 bêta 9 — 2026-12-06 — Reprise au bon endroit, son des MP4 Dolby dans Chrome, connexion d'Infuse

« Reprendre » relance maintenant le film là où vous l'aviez laissé. Les fichiers MP4 au son Dolby se lisent avec le son dans Chrome, et Infuse peut de nouveau se connecter à Caramel.

### Nouveautés

- Les films et séries peuvent être triés par date de sortie, du plus récent au plus ancien, avec le vrai jour de sortie et pas seulement l'année. (#51)

### Améliorations

- Les pistes de sous-titres portent le nom de leur langue, comme « English » ou « Français », avec « Forced » quand c'est le cas, au lieu d'un nom technique de codec. (#52)
- Les collections automatiques n'apparaissent que lorsque votre bibliothèque contient au moins deux de leurs films. (#53)

### Corrections

- « Reprendre » démarre à la position enregistrée, et votre position est enregistrée toutes les 15 secondes, à la pause et en quittant le lecteur. (#52)
- Les fichiers MP4 au son Dolby Digital ou Dolby Digital Plus se lisent maintenant avec le son dans Chrome. (#52)
- Le bouton « Skip Intro » n'apparaît plus au mauvais moment. (#52)
- Infuse n'indique plus un nom d'utilisateur ou un mot de passe incorrect en se connectant à Caramel. (#54)

## 0.1.0 bêta 8 — 2026-12-06 — La timeline remarche, et « Marquer comme vu » est enregistré

Un clic sur la timeline va maintenant au bon moment au lieu de relancer le film. « Marquer comme vu » et « Marquer comme non vu » sont maintenant enregistrés sur votre serveur.

### Améliorations

- Quand le son Dolby est converti pour votre navigateur, le lecteur affiche « Audio → Opus » au lieu de « Direct Play ». (#48)

### Corrections

- Un clic sur la timeline ne relance plus le film depuis le début. (#48)
- Le slogan du film ne s'affiche plus sur la vidéo comme un sous-titre figé. (#48)
- « Marquer comme vu » et « Marquer comme non vu » sont maintenant enregistrés sur le serveur, pour un film, une série entière, une saison ou un épisode, et restent après un rechargement. (#47)

## 0.1.0 bêta 7 — 2026-12-06 — Son Dolby dans Chrome, photos des acteurs et images des épisodes

Les films au son Dolby Digital se lisent maintenant avec le son dans Chrome, et les pistes 5.1 restent en 5.1. Les fiches de films affichent les acteurs avec leur photo, et chaque épisode a sa propre image.

### Nouveautés

- Les fiches de films affichent les acteurs dans une rangée qui défile, avec la photo de chacun. (#40)
- Chaque épisode affiche sa propre image, prise d'une vignette locale à côté du fichier ou de TMDB, au lieu de l'image de la série. (#42)

### Améliorations

- Le titre de la fiche film est centré dans l'en-tête. (#40)
- Les logos des titres du carrousel de l'accueil sont plus grands. (#41)

### Corrections

- Les films au son Dolby Digital (AC-3) ou Dolby Digital Plus (E-AC-3) se lisent maintenant avec le son dans Chrome. (#39)
- Les pistes Dolby 5.1 ne sont plus présentées en stéréo pendant la lecture en streaming. (#39)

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

