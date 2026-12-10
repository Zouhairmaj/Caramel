#!/usr/bin/env bash
# Opens or updates the "Ship to prod" PR (beta -> main) with a summary of the changes.
set -euo pipefail

git fetch origin beta main --tags

AHEAD="$(git rev-list --count origin/main..origin/beta)"
if [[ "$AHEAD" -eq 0 ]]; then
  echo "[promote] beta and main are already aligned: nothing to promote."
  exit 0
fi

LOG_LINES="$(git log --no-merges --pretty=format:'- `%h` %s' origin/main..origin/beta --grep='\[skip release\]' --invert-grep || true)"
LATEST_BETA="$(git tag --list 'v*-beta.*' --sort=-creatordate | head -n 1 || true)"

BODY="$(cat <<EOF
## Promotion \`beta\` → \`main\`

- Pending commits: **${AHEAD}**
- Latest tagged beta: \`${LATEST_BETA:-none}\`

### Included changes

${LOG_LINES:-_No user-facing commit found._}

---
> Merging this PR automatically triggers the stable release on \`main\` (if \`CARAMEL_RELEASES_ENABLED=true\`) and then the \`main → beta\` sync.
EOF
)"

EXISTING="$(gh pr list --base main --head beta --state open --json number --jq '.[0].number // empty')"

if [[ -n "$EXISTING" ]]; then
  gh pr edit "$EXISTING" --title "chore(release): promote beta to main" --body "$BODY"
  echo "[promote] PR #${EXISTING} updated."
else
  gh pr create \
    --base main \
    --head beta \
    --title "chore(release): promote beta to main" \
    --body "$BODY"
  echo "[promote] PR beta -> main created."
fi
