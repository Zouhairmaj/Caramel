#!/usr/bin/env bash
# Assemble Caramel.app (menu bar app, no Dock icon) around an already built macOS binary,
# sign it ad hoc and zip it for GitHub releases.
#
# Usage: packaging/macos/build-app.sh <version> <caramel binary> <output dir>
#   <caramel binary>  universal (lipo) or single-arch binary built with `--features tray`
#
# Output: <output dir>/Caramel.app (copy for local tests) and <output dir>/Caramel-<version>-macos-universal.zip (+ .sha256)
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
# CFBundleVersion must be numeric too, and grow from one build to the next:
# MAJOR.MINOR.(PATCH*1000 + N) for beta N, PATCH*1000 + 999 for the stable release.
# 0.3.0-beta.3 -> 0.3.3, 0.3.0 -> 0.3.999, 0.3.1-beta.1 -> 0.3.1001.
MAJOR="${SHORT_VERSION%%.*}"
REST="${SHORT_VERSION#*.}"
MINOR="${REST%%.*}"
PATCH="${REST#*.}"
case "$VERSION" in
  *-*)
    PRE_NUM="${VERSION##*.}"
    case "$PRE_NUM" in '' | *[!0-9]*) PRE_NUM=0 ;; esac
    ;;
  *) PRE_NUM=999 ;;
esac
BUILD_VERSION="$MAJOR.$MINOR.$((PATCH * 1000 + PRE_NUM))"

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
# Assemble and sign outside the output folder: iCloud/File Provider folders (~/Documents)
# put com.apple.FinderInfo back on the bundle, which codesign refuses.
WORK="$(mktemp -d "${TMPDIR:-/tmp}/caramel-app.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
APP="$WORK/Caramel.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

sed -e "s/@BUILD_VERSION@/$BUILD_VERSION/g" -e "s/@SHORT_VERSION@/$SHORT_VERSION/g" \
  "$HERE/Info.plist.in" > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"
cp "$HERE/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
# macOS 26+ draws the icon from Assets.car (Icon Composer source AppIcon.icon, found
# through CFBundleIconName); older macOS keep AppIcon.icns. Needs actool from Xcode 26+;
# without it the app still has the .icns.
XCODE_MAJOR="$( { xcodebuild -version 2>/dev/null || true; } | awk 'NR==1 {split($2, v, "."); print v[1]}')"
if ACTOOL="$(xcrun --find actool 2>/dev/null)" && [ "${XCODE_MAJOR:-0}" -ge 26 ] 2>/dev/null; then
  ICON_WORK="$WORK/icon"
  mkdir -p "$ICON_WORK/out"
  cp -R "$HERE/AppIcon.icon" "$ICON_WORK/AppIcon.icon"
  "$ACTOOL" "$ICON_WORK/AppIcon.icon" --compile "$ICON_WORK/out" \
    --output-format human-readable-text --notices --warnings --errors \
    --output-partial-info-plist "$ICON_WORK/out/partial.plist" \
    --app-icon AppIcon --include-all-app-icons \
    --enable-on-demand-resources NO --development-region en \
    --target-device mac --minimum-deployment-target 26.0 --platform macosx
  cp "$ICON_WORK/out/Assets.car" "$APP/Contents/Resources/Assets.car"
else
  echo "actool 26+ not found: Caramel.app ships the .icns only" >&2
fi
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
  (cd "$WORK" && zip -qry "$ZIP" Caramel.app)
fi
# Unsigned-by-Apple copy next to the zip, for local tests.
rm -rf "$OUT_DIR/Caramel.app"
if command -v ditto >/dev/null 2>&1; then
  ditto "$APP" "$OUT_DIR/Caramel.app"
else
  cp -R "$APP" "$OUT_DIR/Caramel.app"
fi

if command -v shasum >/dev/null 2>&1; then
  (cd "$OUT_DIR" && shasum -a 256 "$(basename "$ZIP")" > "$(basename "$ZIP").sha256")
else
  (cd "$OUT_DIR" && sha256sum "$(basename "$ZIP")" > "$(basename "$ZIP").sha256")
fi

ls -lh "$ZIP" "$ZIP.sha256"
