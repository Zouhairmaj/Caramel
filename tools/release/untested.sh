#!/usr/bin/env bash
# Checks whether commits on the current branch were never shipped in a beta.
# Usage:
#   tools/release/untested.sh list   — lists the commits that did not go through a beta
#   tools/release/untested.sh warn   — prints a (non-blocking) warning if there are any
#   tools/release/untested.sh check  — fails (exit 1) if there are untested commits
set -euo pipefail

MODE="${1:-list}"

LATEST_BETA="$(git tag --list 'v*-beta.*' --sort=-creatordate | head -n 1 || true)"

if [[ -z "$LATEST_BETA" ]]; then
  echo "[untested] No beta tag yet: check skipped."
  exit 0
fi

UNSEEN="$(git log --no-merges --oneline "${LATEST_BETA}..HEAD" --grep='\[skip release\]' --invert-grep || true)"

if [[ -z "$UNSEEN" ]]; then
  echo "[untested] Every commit is already covered by ${LATEST_BETA}."
  exit 0
fi

case "$MODE" in
  list)
    echo "$UNSEEN"
    ;;
  warn)
    echo "::warning::Some commits on HEAD are not in the latest beta (${LATEST_BETA}):"
    echo "$UNSEEN"
    ;;
  check)
    echo "ERROR: some commits are not in the latest beta (${LATEST_BETA}):" >&2
    echo "$UNSEEN" >&2
    exit 1
    ;;
  *)
    echo "usage: $0 [list|warn|check]" >&2
    exit 2
    ;;
esac
