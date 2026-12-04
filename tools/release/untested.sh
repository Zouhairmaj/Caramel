#!/usr/bin/env bash
# Vérifie si des commits sur la branche courante n'ont jamais été livrés dans une bêta.
# Usage :
#   tools/release/untested.sh list   — liste les commits non passés par une bêta
#   tools/release/untested.sh warn   — affiche un avertissement (non bloquant) si non vide
#   tools/release/untested.sh check  — échoue (code 1) s'il y a des commits non testés
set -euo pipefail

MODE="${1:-list}"

LATEST_BETA="$(git tag --list 'v*-beta.*' --sort=-creatordate | head -n 1 || true)"

if [[ -z "$LATEST_BETA" ]]; then
  echo "[untested] Aucun tag bêta existant — contrôle ignoré."
  exit 0
fi

UNSEEN="$(git log --no-merges --oneline "${LATEST_BETA}..HEAD" --grep='\[skip release\]' --invert-grep || true)"

if [[ -z "$UNSEEN" ]]; then
  echo "[untested] Tous les commits sont déjà couverts par ${LATEST_BETA}."
  exit 0
fi

case "$MODE" in
  list)
    echo "$UNSEEN"
    ;;
  warn)
    echo "::warning::Des commits sur HEAD ne sont pas présents dans la dernière bêta (${LATEST_BETA}) :"
    echo "$UNSEEN"
    ;;
  check)
    echo "ERREUR : des commits ne sont pas présents dans la dernière bêta (${LATEST_BETA}) :" >&2
    echo "$UNSEEN" >&2
    exit 1
    ;;
  *)
    echo "usage: $0 [list|warn|check]" >&2
    exit 2
    ;;
esac
