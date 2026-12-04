# REVIEW.md — Checklist de relecture Caramel

Utilisé par **CodeRabbit** (`.coderabbit.yaml`) et par l'agent de relecture indépendant avant toute fusion vers `alpha`.

## 1. Performance & Budget Ressources
- Pas de régression RAM au repos (objectif **< 30 Mo**) ni d'allocations inutiles dans les boucles chaudes de streaming (`crates/streamer`) ou de parsing (`crates/probe`).
- Aucun appel `ffprobe` introduit dans les chemins de scan (`crates/probe` / `crates/scanner`).
- Zéro `unsafe` (`unsafe_code = "forbid"` dans tout le workspace).

## 2. Sécurité & Vie Privée
- Zéro télémétrie, zéro appel réseau non sollicité dans le serveur.
- Chemins de fichiers validés contre les traversées de répertoires (*path traversal*) avant tout `Direct Play` ou extraction de sous-titres.
- Authentification locale propre (`Argon2`), aucun secret loggué ni exposé.

## 3. Qualité & Process
- Le diff répond exactement à la tâche (pas de modifications hors périmètre).
- Tests pertinents ajoutés/exécutés (et tests différentiels contre `ffprobe` si `crates/probe` est touché).
- Titre de PR Conventional Commit cohérent (`feat`/`fix`/`perf` réservés au visible utilisateur).
