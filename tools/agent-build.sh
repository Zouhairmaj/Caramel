#!/usr/bin/env bash
set -euo pipefail

# Caramel agent-build.sh — shared Rust target cache, build lock, and free-disk guard.
# Usage: ./tools/agent-build.sh <check|test|clippy|build|clean> [extra cargo args...]

MIN_FREE_GB="${CARAMEL_BUILD_MIN_FREE_GB:-12}"
HARD_STOP_GB=3

REPO_ROOT="$(git rev-parse --show-toplevel)"
# Share target directory across all git worktrees of this repo to prevent disk saturation.
GIT_COMMON_DIR="$(git rev-parse --git-common-dir)"
SHARED_TARGET_DIR="$(cd "$GIT_COMMON_DIR/.." && pwd)/target"
LOCK_DIR="${SHARED_TARGET_DIR}/.agent-build.lock"

CMD="${1:-check}"
shift || true

check_disk_space() {
  local avail_kb
  avail_kb=$(df -k "$REPO_ROOT" | awk 'NR==2 {print $4}')
  local avail_gb=$((avail_kb / 1024 / 1024))
  if [ "$avail_gb" -lt "$HARD_STOP_GB" ]; then
    echo "ERROR: Only ${avail_gb} GB free (< ${HARD_STOP_GB} GB hard stop). Refusing to build." >&2
    exit 1
  fi
  if [ "$avail_gb" -lt "$MIN_FREE_GB" ]; then
    echo "ERROR: Only ${avail_gb} GB free (< ${MIN_FREE_GB} GB threshold). Clean up or set CARAMEL_BUILD_MIN_FREE_GB with orchestrator approval." >&2
    exit 1
  fi
}

acquire_lock() {
  mkdir -p "$SHARED_TARGET_DIR"
  local waited=0
  while ! mkdir "$LOCK_DIR" 2>/dev/null; do
    if [ "$waited" -eq 0 ]; then
      echo "Waiting for another Caramel build lock ($LOCK_DIR)..."
    fi
    sleep 2
    waited=$((waited + 2))
    if [ "$waited" -ge 300 ]; then
      echo "ERROR: Timed out waiting for build lock $LOCK_DIR." >&2
      exit 1
    fi
  done
  trap 'rmdir "$LOCK_DIR" 2>/dev/null || true' EXIT
}

export CARGO_TARGET_DIR="$SHARED_TARGET_DIR"
if command -v sccache >/dev/null 2>&1; then
  export RUSTC_WRAPPER="sccache"
fi

case "$CMD" in
  clean)
    echo "Cleaning shared target dir: $CARGO_TARGET_DIR"
    cargo clean
    ;;
  check)
    check_disk_space
    acquire_lock
    cargo check --workspace --all-targets "$@"
    ;;
  clippy)
    check_disk_space
    acquire_lock
    cargo clippy --workspace --all-targets -- -D warnings "$@"
    ;;
  test)
    check_disk_space
    acquire_lock
    cargo test --workspace "$@"
    ;;
  build)
    check_disk_space
    acquire_lock
    cargo build --workspace "$@"
    ;;
  *)
    echo "Usage: $0 <check|clippy|test|build|clean> [cargo args...]" >&2
    exit 2
    ;;
esac
