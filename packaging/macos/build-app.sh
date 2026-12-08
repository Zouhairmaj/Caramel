#!/usr/bin/env bash
# Assemble Caramel.app (menu bar app, no Dock icon) around an already built macOS binary,
# sign it ad hoc and zip it for GitHub releases.
#
# Usage: packaging/macos/build-app.sh <version> <caramel binary> <output dir>
#   <caramel binary>  universal (lipo) or single-arch binary built with `--features tray`
#
# Output: <output dir>/Caramel.app and <output dir>/Caramel-<version>-macos-universal.zip (+ .sha256)
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <version> <caramel binary> <output dir>" >&2
  exit 2
fi

VERSION="${1#v}"
BINARY="$2"
OUT_DIR="$3"
HERE="$(cd "$(dirname "$0")" && pwd)"

[ -f "$BINARY" ] || { echo "binary not found: $BINARY" >&2; exit 1; }

# CFBundleShortVersionString only accepts up to three integers: 0.3.0-beta.3 -> 0.3.0.
SHORT_VERSION="${VERSION%%-*}"

APP="$OUT_DIR/Caramel.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHORT_VERSION@/$SHORT_VERSION/g" \
  "$HERE/Info.plist.in" > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"
cp "$HERE/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
cp "$BINARY" "$APP/Contents/MacOS/caramel"
chmod 755 "$APP/Contents/MacOS/caramel"

if command -v plutil >/dev/null 2>&1; then
  plutil -lint "$APP/Contents/Info.plist"
fi

# Ad hoc signature: required to run on Apple Silicon. Not a Developer ID, so a copy
# downloaded by a browser (quarantined) is still stopped by Gatekeeper; the
# caramel.video/install script downloads with curl, which sets no quarantine.
if command -v codesign >/dev/null 2>&1; then
  # Finder/iCloud metadata (e.g. in ~/Documents) makes codesign fail with
  # "resource fork, Finder information, or similar detritus not allowed".
  xattr -cr "$APP"
  codesign --force --deep --sign - --timestamp=none "$APP"
  codesign --verify --strict --verbose=2 "$APP"
fi

ZIP="$OUT_DIR/Caramel-$VERSION-macos-universal.zip"
rm -f "$ZIP"
if command -v ditto >/dev/null 2>&1; then
  # ditto keeps the signature, permissions and extended attributes intact.
  ditto -c -k --keepParent "$APP" "$ZIP"
else
  (cd "$OUT_DIR" && zip -qry "$(basename "$ZIP")" Caramel.app)
fi

if command -v shasum >/dev/null 2>&1; then
  (cd "$OUT_DIR" && shasum -a 256 "$(basename "$ZIP")" > "$(basename "$ZIP").sha256")
else
  (cd "$OUT_DIR" && sha256sum "$(basename "$ZIP")" > "$(basename "$ZIP").sha256")
fi

ls -lh "$ZIP" "$ZIP.sha256"
