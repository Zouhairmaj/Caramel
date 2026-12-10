#!/bin/sh
# Caramel installer: curl -fsSL https://caramel.video/install | sh
#
# macOS: installs Caramel.app (Apple Silicon + Intel) into /Applications (or
# ~/Applications without write access) and starts it in the menu bar.
# Other systems: not available yet, points to the right package.
#
# Options (after `sh -s --`):
#   --beta        install the newest build, betas included (default: newest stable release)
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
    fail "Caramel for Linux is coming soon: this same line will install it as soon as it is published (https://github.com/Zouhairmaj/caramel/releases). Synology NAS: add the package source https://caramel.video/synology in Package Center."
    ;;
  *)
    fail "$OS is not supported by this installer yet."
    ;;
esac

command -v curl >/dev/null 2>&1 || fail "curl is required."
command -v ditto >/dev/null 2>&1 || fail "ditto is required (part of macOS)."

MACOS_MAJOR="$(sw_vers -productVersion | cut -d. -f1)"
if [ "$MACOS_MAJOR" -lt 12 ]; then
  fail "Caramel needs macOS 12 Monterey or later (this Mac runs $(sw_vers -productVersion))."
fi

TMP="$(mktemp -d "${TMPDIR:-/tmp}/caramel-install.XXXXXX")"
STAGE=""
cleanup() {
  rm -rf "$TMP"
  if [ -n "$STAGE" ]; then rm -rf "$STAGE"; fi
}
trap cleanup EXIT INT TERM

# Pick the download from the GitHub releases list (newest first) with the JSON parser
# that ships with macOS (JavaScript for Automation): prints "<url> <prerelease>".
#   stable: newest stable release with a Mac zip, else the newest beta that has one.
#   beta:   newest release with a Mac zip, stable or beta.
pick_release() {
  osascript -l JavaScript -e '
function run(argv) {
  const raw = $.NSString.stringWithContentsOfFileEncodingError(argv[0], $.NSUTF8StringEncoding, null);
  const parsed = JSON.parse(ObjC.unwrap(raw));
  const releases = Array.isArray(parsed) ? parsed : [parsed];
  const suffix = argv[1];
  const withZip = releases
    .filter((r) => !r.draft)
    .map((r) => {
      const asset = (r.assets || []).find((a) => a.name.endsWith(suffix));
      return asset ? { url: asset.browser_download_url, pre: !!r.prerelease } : null;
    })
    .filter((r) => r !== null);
  const pick =
    argv[2] === "beta"
      ? withZip[0]
      : withZip.find((r) => !r.pre) || withZip[0];
  return pick ? pick.url + " " + pick.pre : "";
}' "$1" "$ASSET_SUFFIX" "$CHANNEL"
}

PICK=""
if [ "$CHANNEL" = "stable" ] && curl -fsSL -o "$TMP/latest.json" "$API/latest" 2>/dev/null; then
  # GitHub's "latest" is the newest stable release, whatever the length of the list.
  PICK="$(pick_release "$TMP/latest.json" || true)"
fi
if [ -z "$PICK" ]; then
  curl -fsSL -o "$TMP/releases.json" "$API?per_page=100" ||
    fail "cannot reach GitHub to find the latest Caramel (check your internet connection)."
  PICK="$(pick_release "$TMP/releases.json")" || fail "cannot read the GitHub releases list."
fi
[ -n "$PICK" ] || fail "no Caramel for Mac download found in the GitHub releases of $REPO."
URL="${PICK%% *}"
if [ "$CHANNEL" = "stable" ] && [ "${PICK##* }" = "true" ]; then
  say "No stable release of Caramel for Mac yet, installing the newest beta."
fi

ZIP_NAME="${URL##*/}"
VERSION="${ZIP_NAME#Caramel-}"
VERSION="${VERSION%"$ASSET_SUFFIX"}"

say "Downloading Caramel $VERSION..."
curl -fL --progress-bar -o "$TMP/$ZIP_NAME" "$URL"

curl -fsSL -o "$TMP/$ZIP_NAME.sha256" "$URL.sha256" ||
  fail "cannot download the checksum of $ZIP_NAME, nothing was installed."
EXPECTED="$(cut -d' ' -f1 "$TMP/$ZIP_NAME.sha256")"
ACTUAL="$(shasum -a 256 "$TMP/$ZIP_NAME" | cut -d' ' -f1)"
[ "$EXPECTED" = "$ACTUAL" ] || fail "checksum mismatch for $ZIP_NAME, nothing was installed."

ditto -x -k "$TMP/$ZIP_NAME" "$TMP/unpacked"
[ -d "$TMP/unpacked/Caramel.app" ] || fail "the download does not contain Caramel.app."

DEST_DIR="${CARAMEL_INSTALL_DIR:-/Applications}"
if [ -z "${CARAMEL_INSTALL_DIR:-}" ] && [ ! -w "$DEST_DIR" ]; then
  DEST_DIR="$HOME/Applications"
fi
mkdir -p "$DEST_DIR"
DEST="$DEST_DIR/Caramel.app"

# Copy the new app next to the destination first: the installed one stays untouched
# until the copy is complete.
STAGE="$(mktemp -d "$DEST_DIR/.caramel-install.XXXXXX")" ||
  fail "cannot write to $DEST_DIR (no write access)."
ditto "$TMP/unpacked/Caramel.app" "$STAGE/Caramel.app" ||
  fail "cannot copy Caramel.app to $DEST_DIR (disk full?), the installed version was kept."

PROC="Caramel.app/Contents/MacOS/caramel"
# Wait up to $1 seconds for every running copy to exit.
wait_for_exit() {
  i=0
  while pgrep -f "$PROC" >/dev/null 2>&1; do
    [ "$i" -ge "$1" ] && return 1
    sleep 1
    i=$((i + 1))
  done
  return 0
}

# Quit a running copy so its files can be replaced and the new version starts.
if pgrep -f "$PROC" >/dev/null 2>&1; then
  say "Quitting the running Caramel..."
  osascript -e 'tell application id "video.caramel.app" to quit' >/dev/null 2>&1 || true
  if ! wait_for_exit 15; then
    pkill -f "$PROC" >/dev/null 2>&1 || true
    wait_for_exit 10 ||
      fail "Caramel is still running. Quit it from the menu bar, then run this installer again."
  fi
fi

if [ -e "$DEST" ]; then
  mv "$DEST" "$STAGE/Caramel-old.app" || fail "cannot replace $DEST (no write access)."
fi
if ! mv "$STAGE/Caramel.app" "$DEST"; then
  [ -e "$STAGE/Caramel-old.app" ] && mv "$STAGE/Caramel-old.app" "$DEST"
  fail "cannot move the new Caramel.app into $DEST_DIR, the installed version was kept."
fi

# curl sets no quarantine flag; clear one anyway in case the folder inherited it.
xattr -dr com.apple.quarantine "$DEST" 2>/dev/null || true

say "Caramel $VERSION installed in $DEST"

if [ "$LAUNCH" -eq 1 ]; then
  open "$DEST"
  say "Caramel is starting: look for the candy icon in the menu bar."
  say "Web interface: http://localhost:8096"
fi
