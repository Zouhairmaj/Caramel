#!/bin/sh
# Caramel installer: curl -fsSL https://caramel.video/install | sh
#
# macOS: installs Caramel.app (Apple Silicon + Intel) into /Applications (or
# ~/Applications without write access) and starts it in the menu bar.
# Other systems: not available yet, points to the right package.
#
# Options (after `sh -s --`):
#   --beta        install the newest pre-release instead of the newest stable release
#   --no-launch   do not open Caramel after installing
#
# Environment:
#   CARAMEL_INSTALL_DIR   folder that receives Caramel.app (default /Applications)
#
# Source: https://github.com/Zouhairmaj/caramel/blob/alpha/site/src/install.sh
set -eu

REPO="Zouhairmaj/caramel"
API="https://api.github.com/repos/$REPO/releases"
ASSET_SUFFIX="-macos-universal.zip"

CHANNEL="stable"
LAUNCH=1
for arg in "$@"; do
  case "$arg" in
    --beta) CHANNEL="beta" ;;
    --no-launch) LAUNCH=0 ;;
    -h | --help)
      echo "usage: curl -fsSL https://caramel.video/install | sh -s -- [--beta] [--no-launch]"
      exit 0
      ;;
    *)
      echo "caramel-install: unknown option: $arg" >&2
      exit 2
      ;;
  esac
done

say() { printf '%s\n' "$*"; }
fail() {
  printf 'caramel-install: %s\n' "$*" >&2
  exit 1
}

OS="$(uname -s)"
case "$OS" in
  Darwin) ;;
  Linux)
    fail "Linux is not supported by this installer yet. Synology NAS: add the package source https://caramel.video/synology in Package Center."
    ;;
  *)
    fail "$OS is not supported by this installer yet."
    ;;
esac

command -v curl >/dev/null 2>&1 || fail "curl is required."
command -v ditto >/dev/null 2>&1 || fail "ditto is required (part of macOS)."

MACOS_MAJOR="$(sw_vers -productVersion | cut -d. -f1)"
if [ "$MACOS_MAJOR" -lt 11 ]; then
  fail "Caramel needs macOS 11 Big Sur or later (this Mac runs $(sw_vers -productVersion))."
fi

# First browser_download_url ending with the macOS zip in a GitHub releases JSON document.
first_asset_url() {
  grep -o '"browser_download_url": *"[^"]*'"$ASSET_SUFFIX"'"' |
    head -n 1 |
    sed 's/.*"\(https:[^"]*\)"$/\1/'
}

URL=""
if [ "$CHANNEL" = "stable" ]; then
  URL="$(curl -fsSL "$API/latest" | first_asset_url || true)"
  if [ -z "$URL" ]; then
    say "No stable release of Caramel for Mac yet, installing the newest beta."
  fi
fi
if [ -z "$URL" ]; then
  # Releases are listed newest first; pre-releases included.
  URL="$(curl -fsSL "$API?per_page=30" | first_asset_url || true)"
fi
[ -n "$URL" ] || fail "no Caramel for Mac download found in the GitHub releases of $REPO."

ZIP_NAME="${URL##*/}"
VERSION="${ZIP_NAME#Caramel-}"
VERSION="${VERSION%"$ASSET_SUFFIX"}"

TMP="$(mktemp -d "${TMPDIR:-/tmp}/caramel-install.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT INT TERM

say "Downloading Caramel $VERSION..."
curl -fL --progress-bar -o "$TMP/$ZIP_NAME" "$URL"

if curl -fsSL -o "$TMP/$ZIP_NAME.sha256" "$URL.sha256" 2>/dev/null; then
  EXPECTED="$(cut -d' ' -f1 "$TMP/$ZIP_NAME.sha256")"
  ACTUAL="$(shasum -a 256 "$TMP/$ZIP_NAME" | cut -d' ' -f1)"
  [ "$EXPECTED" = "$ACTUAL" ] || fail "checksum mismatch for $ZIP_NAME, nothing was installed."
else
  say "No checksum published for this release, skipping the check."
fi

ditto -x -k "$TMP/$ZIP_NAME" "$TMP/unpacked"
[ -d "$TMP/unpacked/Caramel.app" ] || fail "the download does not contain Caramel.app."

DEST_DIR="${CARAMEL_INSTALL_DIR:-/Applications}"
if [ -z "${CARAMEL_INSTALL_DIR:-}" ] && [ ! -w "$DEST_DIR" ]; then
  DEST_DIR="$HOME/Applications"
fi
mkdir -p "$DEST_DIR"
DEST="$DEST_DIR/Caramel.app"

# Quit a running copy so its files can be replaced.
if pgrep -f "Caramel.app/Contents/MacOS/caramel" >/dev/null 2>&1; then
  say "Quitting the running Caramel..."
  osascript -e 'tell application id "video.caramel.app" to quit' >/dev/null 2>&1 || true
  sleep 2
  pkill -f "Caramel.app/Contents/MacOS/caramel" >/dev/null 2>&1 || true
  sleep 1
fi

if [ -e "$DEST" ]; then
  rm -rf "$DEST" || fail "cannot replace $DEST (no write access)."
fi
ditto "$TMP/unpacked/Caramel.app" "$DEST"

# curl sets no quarantine flag; clear one anyway in case the folder inherited it.
xattr -dr com.apple.quarantine "$DEST" 2>/dev/null || true

say "Caramel $VERSION installed in $DEST"

if [ "$LAUNCH" -eq 1 ]; then
  open "$DEST"
  say "Caramel is starting: look for the candy icon in the menu bar."
  say "Web interface: http://localhost:8096"
fi
