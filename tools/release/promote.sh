#!/usr/bin/env bash
# Ouvre ou met à jour la PR « Passer en prod » (beta -> main) avec un résumé des changements.
set -euo pipefail

git fetch origin beta main --tags

AHEAD="$(git rev-list --count origin/main..origin/beta)"
if [[ "$AHEAD" -eq 0 ]]; then
  echo "[promote] beta et main sont déjà alignées — rien à promouvoir."
  exit 0
fi

LOG_LINES="$(git log --no-merges --pretty=format:'- `%h` %s' origin/main..origin/beta --grep='\[skip release\]' --invert-grep || true)"
LATEST_BETA="$(git tag --list 'v*-beta.*' --sort=-creatordate | head -n 1 || true)"

BODY="$(cat <<EOF
## Promotion \`beta\` → \`main\`

- Commits en attente : **${AHEAD}**
- Dernière bêta taguée : \`${LATEST_BETA:-aucune}\`

### Changements inclus

${LOG_LINES:-_Aucun commit utilisateur détecté._}

---
> Fusionner cette PR déclenchera automatiquement la release stable sur \`main\` (si \`CARAMEL_RELEASES_ENABLED=true\`) puis la synchronisation \`main → beta\`.
EOF
)"

EXISTING="$(gh pr list --base main --head beta --state open --json number --jq '.[0].number // empty')"

if [[ -n "$EXISTING" ]]; then
  gh pr edit "$EXISTING" --title "chore(release): promote beta to main" --body "$BODY"
  echo "[promote] PR #${EXISTING} mise à jour."
else
  gh pr create \
    --base main \
    --head beta \
    --title "chore(release): promote beta to main" \
    --body "$BODY"
  echo "[promote] PR beta -> main créée."
fi
