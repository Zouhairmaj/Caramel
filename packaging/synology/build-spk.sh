#!/usr/bin/env bash
# Builds a native Synology DSM 7 package (.spk) from a static Linux musl binary (plus, on
# x86_64, an optional glibc build and the Intel video chip libraries, see below).
# Usage:
#   packaging/synology/build-spk.sh <armv8|x86_64> <semver> <binary-path> [output-dir]
#
# Video chip on Intel models (x86_64 only, CAR-317): with both variables below set, the
# package also holds a glibc build of Caramel, which can load drivers, and the Intel
# VA-API libraries. The start script uses that build only when the video chip is turned on
# (caramel.env), on a NAS that has one and where the build runs (DSM 7.2 or newer);
# everywhere else, and by default, the static binary starts as before.
#   CARAMEL_SPK_CHIP_BINARY  glibc build of caramel (x86_64-unknown-linux-gnu)
#   CARAMEL_SPK_CHIP_LIBS    output directory of fetch-video-drivers.sh (lib/, licenses/)
set -euo pipefail

ARCH_KEY="${1:?usage: build-spk.sh <armv8|x86_64> <semver> <binary-path> [output-dir]}"
RAW_VERSION="${2:?missing semver}"
BINARY_PATH="${3:?missing binary path}"
OUTPUT_DIR="${4:-dist/spk}"

RAW_VERSION="${RAW_VERSION#v}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
ICONS_DIR="$ROOT/packaging/synology/icons"

if [[ ! -f "$BINARY_PATH" ]]; then
  echo "ERROR: binary not found: $BINARY_PATH" >&2
  exit 1
fi

case "$ARCH_KEY" in
  armv8|arm64|aarch64)
    ARCH_KEY="armv8"
    DSM_ARCH="armv8 rtd1619b"
    ;;
  x86_64|amd64)
    ARCH_KEY="x86_64"
    DSM_ARCH="x86_64"
    ;;
  *)
    echo "ERROR: unsupported architecture '$ARCH_KEY' (expected: armv8 or x86_64)" >&2
    exit 2
    ;;
esac

# DSM 7 requires an X.Y.Z-BBBB format (e.g. 0.1.0-beta.2 -> 0.1.0-0002, 0.1.0 -> 0.1.0-1000)
BASE_VER="${RAW_VERSION%%-*}"
if [[ "$RAW_VERSION" =~ -beta\.([0-9]+)$ ]]; then
  BUILD_NUM="$(printf '%04d' "${BASH_REMATCH[1]}")"
elif [[ "$RAW_VERSION" =~ -alpha\.([0-9]+)$ ]]; then
  BUILD_NUM="0000"
else
  BUILD_NUM="1000"
fi
DSM_VERSION="${BASE_VER}-${BUILD_NUM}"

CHIP_BINARY="${CARAMEL_SPK_CHIP_BINARY:-}"
CHIP_LIBS="${CARAMEL_SPK_CHIP_LIBS:-}"
if [[ -n "$CHIP_BINARY" || -n "$CHIP_LIBS" ]]; then
  if [[ "$ARCH_KEY" != "x86_64" ]]; then
    echo "ERROR: the video chip build is for x86_64 packages only" >&2
    exit 2
  fi
  if [[ ! -f "$CHIP_BINARY" || ! -f "$CHIP_LIBS/lib/libva-drm.so.2" || ! -d "$CHIP_LIBS/lib/dri" || ! -d "$CHIP_LIBS/licenses" ]]; then
    echo "ERROR: CARAMEL_SPK_CHIP_BINARY and CARAMEL_SPK_CHIP_LIBS must both be set (binary, lib/libva-drm.so.2, lib/dri/, licenses/)" >&2
    exit 1
  fi
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK/pkg/bin" "$WORK/pkg/ui" "$WORK/spk/conf" "$WORK/spk/scripts" "$OUTPUT_DIR"

# 1. Static binary + DSM UI config
cp "$BINARY_PATH" "$WORK/pkg/bin/caramel"
chmod 0755 "$WORK/pkg/bin/caramel"

# 1b. Intel video chip (x86_64): glibc build + VA-API libraries, under chip/
if [[ -n "$CHIP_BINARY" ]]; then
  mkdir -p "$WORK/pkg/chip"
  cp "$CHIP_BINARY" "$WORK/pkg/chip/caramel"
  chmod 0755 "$WORK/pkg/chip/caramel"
  cp -R "$CHIP_LIBS/lib" "$CHIP_LIBS/licenses" "$WORK/pkg/chip/"
fi

cat <<'EOF' > "$WORK/pkg/ui/config"
{
  ".url": {
    "SYNO.SDS.Caramel": {
      "type": "url",
      "allUsers": true,
      "title": "Caramel",
      "desc": "Caramel Media Server",
      "icon": "images/caramel_{0}.png",
      "protocol": "http",
      "port": "8098",
      "url": "/"
    }
  }
}
EOF

mkdir -p "$WORK/pkg/ui/images"
cp "$ICONS_DIR/PACKAGE_ICON.PNG" "$WORK/pkg/ui/images/caramel_72.png"
cp "$ICONS_DIR/PACKAGE_ICON_256.PNG" "$WORK/pkg/ui/images/caramel_256.png"

# Packing package.tgz (without macOS extended attributes)
COPYFILE_DISABLE=1 tar -czf "$WORK/spk/package.tgz" -C "$WORK/pkg" .

# 2. DSM 7 metadata (INFO, icons, privilege)
CHECKSUM="$(md5sum "$WORK/spk/package.tgz" 2>/dev/null | awk '{print $1}' || md5 -q "$WORK/spk/package.tgz")"
EXTRACT_SIZE="$(du -sk "$WORK/pkg" | awk '{print $1}')"

cat <<EOF > "$WORK/spk/INFO"
package="Caramel"
version="${DSM_VERSION}"
os_min_ver="7.0-40000"
arch="${DSM_ARCH}"
displayname="Caramel"
maintainer="Caramel"
maintainer_url="https://caramel.video"
distributor="Caramel"
distributor_url="https://github.com/Zouhairmaj/caramel"
support_url="https://github.com/Zouhairmaj/caramel/issues"
description="Fast, lightweight open-source media server in Rust (low memory footprint, Direct Play, native MKV/MP4 probe, zero telemetry)."
dsmuidir="ui"
dsmappname="SYNO.SDS.Caramel"
adminport="8098"
adminprotocol="http"
ctl_stop="yes"
startable="yes"
reloadui="yes"
checksum="${CHECKSUM}"
extractsize="${EXTRACT_SIZE}"
EOF

cp "$ICONS_DIR/PACKAGE_ICON.PNG" "$WORK/spk/PACKAGE_ICON.PNG"
cp "$ICONS_DIR/PACKAGE_ICON_256.PNG" "$WORK/spk/PACKAGE_ICON_256.PNG"

cat <<'EOF' > "$WORK/spk/conf/privilege"
{
  "defaults": {
    "run-as": "package"
  }
}
EOF

# Access to the video chip (/dev/dri): DSM adds the package's user to its `videodriver`
# group. Only in the package that ships the chip build.
if [[ -n "$CHIP_BINARY" ]]; then
  cat <<'EOF' > "$WORK/spk/conf/resource"
{
  "video-driver": {}
}
EOF
fi

# 3. DSM 7 lifecycle scripts
for hook in preinst postinst preuninst postuninst preupgrade postupgrade; do
  cat <<'EOF' > "$WORK/spk/scripts/$hook"
#!/bin/sh
exit 0
EOF
  chmod 0755 "$WORK/spk/scripts/$hook"
done

cat <<'EOF' > "$WORK/spk/scripts/start-stop-status"
#!/bin/sh
PACKAGE="Caramel"
DNAME="Caramel"
PKG_DIR="${SYNOPKG_PKGDEST:-/var/packages/${PACKAGE}/target}"
VAR_DIR="${SYNOPKG_PKGVAR:-/var/packages/${PACKAGE}/var}"
BIN="${PKG_DIR}/bin/caramel"
# Intel models: a second build that can load the video chip drivers shipped beside it.
CHIP_DIR="${PKG_DIR}/chip"
CHIP_BIN="${CHIP_DIR}/caramel"
# Optional settings: today one line, CARAMEL_TRANSCODE_HW=0 or CARAMEL_TRANSCODE_HW=1.
ENV_FILE="${VAR_DIR}/caramel.env"
PID_FILE="${VAR_DIR}/caramel.pid"
# Caramel log (written by Caramel itself, rotated at 10 MB, 2 copies .1/.2 kept).
LOG_FILE="${VAR_DIR}/caramel.log"
# Console output: only fatal errors before the log is opened.
CONSOLE_FILE="${VAR_DIR}/caramel-console.log"

is_running() {
  if [ -f "${PID_FILE}" ]; then
    PID="$(cat "${PID_FILE}" 2>/dev/null || true)"
    if [ -n "${PID}" ] && kill -0 "${PID}" 2>/dev/null; then
      return 0
    fi
  fi
  return 1
}

# True when the video chip is turned on (HW=1), the NAS has one, and the chip build runs
# here (it needs the glibc of DSM 7.2 or newer). In every other case, the default one
# included, the static build starts, as it always did.
use_chip_build() {
  [ "${HW}" = "1" ] || return 1
  [ -x "${CHIP_BIN}" ] || return 1
  ls /dev/dri/renderD* >/dev/null 2>&1 || return 1
  LD_LIBRARY_PATH="${CHIP_DIR}/lib" "${CHIP_BIN}" --version >/dev/null 2>&1
}

start_static() {
  nohup "${BIN}" >> "${CONSOLE_FILE}" 2>&1 &
  echo "$!" > "${PID_FILE}"
  sleep 1
}

start_daemon() {
  mkdir -p "${VAR_DIR}"
  if is_running; then
    return 0
  fi
  # Keep the console output small: start again from zero beyond 1 MB.
  if [ -f "${CONSOLE_FILE}" ] && [ "$(wc -c < "${CONSOLE_FILE}")" -gt 1048576 ]; then
    : > "${CONSOLE_FILE}"
  fi
  export CARAMEL_DATA_DIR="${VAR_DIR}"
  export CARAMEL_DATABASE_URL="sqlite://${VAR_DIR}/caramel.db"
  export CARAMEL_LISTEN_ADDR="0.0.0.0:8098"
  export CARAMEL_LOG_LEVEL="info"
  export CARAMEL_LOG_FILE="${LOG_FILE}"
  export CARAMEL_LOG_MAX_SIZE_MB="10"
  # The video chip stays off unless caramel.env or Settings > Playback turns it on
  # (experimental, see the docs).
  HW="$(sed -n 's/^CARAMEL_TRANSCODE_HW=\([01]\)[[:space:]]*$/\1/p' "${ENV_FILE}" 2>/dev/null | tail -n 1)"
  if [ -n "${HW}" ]; then
    export CARAMEL_TRANSCODE_HW="${HW}"
  elif [ -f "${VAR_DIR}/.video_chip_on" ] && [ ! -f "${VAR_DIR}/.video_chip_off" ]; then
    # Turned on in Settings > Playback: start the build that loads the chip drivers. Caramel
    # reads the same file itself, so the variable stays unset and Settings keeps the switch.
    HW="1"
  fi
  if use_chip_build; then
    # The library paths go to Caramel only, not to the tools this script runs.
    LD_LIBRARY_PATH="${CHIP_DIR}/lib" LIBVA_DRIVERS_PATH="${CHIP_DIR}/lib/dri" \
      nohup "${CHIP_BIN}" >> "${CONSOLE_FILE}" 2>&1 &
    echo "$!" > "${PID_FILE}"
    sleep 1
    if ! is_running; then
      echo "start-stop-status: the video chip build stopped at start, starting the static build" >> "${CONSOLE_FILE}"
      start_static
    fi
  else
    start_static
  fi
  if is_running; then
    return 0
  fi
  rm -f "${PID_FILE}"
  return 1
}

stop_daemon() {
  if ! is_running; then
    rm -f "${PID_FILE}"
    return 0
  fi
  PID="$(cat "${PID_FILE}")"
  kill "${PID}" 2>/dev/null || true
  i=0
  while [ "$i" -lt 15 ]; do
    if ! kill -0 "${PID}" 2>/dev/null; then
      rm -f "${PID_FILE}"
      return 0
    fi
    sleep 1
    i=$((i + 1))
  done
  kill -9 "${PID}" 2>/dev/null || true
  rm -f "${PID_FILE}"
  return 0
}

case "${1:-status}" in
  start)
    start_daemon
    exit $?
    ;;
  stop)
    stop_daemon
    exit $?
    ;;
  status)
    if is_running; then
      exit 0
    fi
    exit 3
    ;;
  log)
    echo "${LOG_FILE}"
    exit 0
    ;;
  *)
    exit 1
    ;;
esac
EOF
chmod 0755 "$WORK/spk/scripts/start-stop-status"

SPK_NAME="caramel-${RAW_VERSION}-${ARCH_KEY}.spk"
SPK_OUT="$(cd "$OUTPUT_DIR" && pwd)/${SPK_NAME}"

COPYFILE_DISABLE=1 tar -cf "$SPK_OUT" -C "$WORK/spk" \
  INFO \
  PACKAGE_ICON.PNG \
  PACKAGE_ICON_256.PNG \
  package.tgz \
  conf \
  scripts

echo "[build-spk] Package built: $SPK_OUT (DSM version=${DSM_VERSION}, arch=${DSM_ARCH})"
