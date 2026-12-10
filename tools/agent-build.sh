#!/usr/bin/env bash
set -euo pipefail

# Caramel agent-build.sh — shared Rust build cache, build lock, and free-disk guard.
# Usage: ./tools/agent-build.sh <check|test|clippy|build|clean> [extra cargo args...]
#
# Build cache (CARAMEL_BUILD_CACHE, default "auto"):
#   mbx     — mr-boxington (https://mr-boxington.jdx.dev). Reuses compiled crates,
#             workspace crates included, across worktrees at different paths, and
#             keeps each checkout's target/ in its own store with a disk budget.
#   sccache — RUSTC_WRAPPER=sccache with one CARGO_TARGET_DIR shared by every worktree.
#   none    — plain cargo with one CARGO_TARGET_DIR shared by every worktree.
#   auto    — mbx if it is on PATH, else sccache if it is on PATH, else none.
#
# mbx disk budget (only read in mbx mode, environment wins):
#   MBX_GC_MAX_TOTAL_SIZE (default 20GiB) — cache store + managed targets + incremental state.
#   MBX_GC_MIN_FREE_SIZE  (default 15GiB) — mbx evicts below this much free disk, so the
#                                           release runner keeps the 10 GB it needs.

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

BUILD_CACHE="${CARAMEL_BUILD_CACHE:-auto}"
if [ "$BUILD_CACHE" = "auto" ]; then
  if command -v mbx >/dev/null 2>&1; then
    BUILD_CACHE="mbx"
  elif command -v sccache >/dev/null 2>&1; then
    BUILD_CACHE="sccache"
  else
    BUILD_CACHE="none"
  fi
fi

case "$BUILD_CACHE" in
  mbx)
    if ! command -v mbx >/dev/null 2>&1; then
      echo "ERROR: CARAMEL_BUILD_CACHE=mbx but mbx is not on PATH." >&2
      exit 1
    fi
    # mbx only manages (and prunes) target directories when no target dir is forced.
    unset CARGO_TARGET_DIR
    export MBX_GC_MAX_TOTAL_SIZE="${MBX_GC_MAX_TOTAL_SIZE:-20GiB}"
    export MBX_GC_MIN_FREE_SIZE="${MBX_GC_MIN_FREE_SIZE:-15GiB}"
    CARGO=(mbx)
    ;;
  sccache)
    if ! command -v sccache >/dev/null 2>&1; then
      echo "ERROR: CARAMEL_BUILD_CACHE=sccache but sccache is not on PATH." >&2
      exit 1
    fi
    export CARGO_TARGET_DIR="$SHARED_TARGET_DIR"
    export RUSTC_WRAPPER="sccache"
    CARGO=(cargo)
    ;;
  none)
    export CARGO_TARGET_DIR="$SHARED_TARGET_DIR"
    CARGO=(cargo)
    ;;
  *)
    echo "ERROR: CARAMEL_BUILD_CACHE must be auto, mbx, sccache or none (got '$BUILD_CACHE')." >&2
    exit 2
    ;;
esac

case "$CMD" in
  clean)
    if [ "$BUILD_CACHE" = "mbx" ]; then
      echo "Removing this checkout's mbx-managed target and incremental state"
      mbx clean
    else
      echo "Cleaning shared target dir: $CARGO_TARGET_DIR"
      cargo clean
    fi
    ;;
  check)
    check_disk_space
    acquire_lock
    echo "agent-build: build cache = $BUILD_CACHE"
    "${CARGO[@]}" check --workspace --all-targets "$@"
    ;;
  clippy)
    check_disk_space
    acquire_lock
    echo "agent-build: build cache = $BUILD_CACHE"
    "${CARGO[@]}" clippy --workspace --all-targets -- -D warnings "$@"
    ;;
  test)
    check_disk_space
    acquire_lock
    echo "agent-build: build cache = $BUILD_CACHE"
    "${CARGO[@]}" test --workspace "$@"
    ;;
  build)
    check_disk_space
    acquire_lock
    echo "agent-build: build cache = $BUILD_CACHE"
    "${CARGO[@]}" build --workspace "$@"
    ;;
  *)
    echo "Usage: $0 <check|clippy|test|build|clean> [cargo args...]" >&2
    exit 2
    ;;
esac
