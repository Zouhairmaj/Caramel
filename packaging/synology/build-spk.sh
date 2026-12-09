#!/usr/bin/env bash
# Construit un paquet natif Synology DSM 7 (.spk) à partir d'un binaire statique Linux musl.
# Usage :
#   packaging/synology/build-spk.sh <armv8|x86_64> <semver> <binary-path> [output-dir]
set -euo pipefail

ARCH_KEY="${1:?usage: build-spk.sh <armv8|x86_64> <semver> <binary-path> [output-dir]}"
RAW_VERSION="${2:?missing semver}"
BINARY_PATH="${3:?missing binary path}"
OUTPUT_DIR="${4:-dist/spk}"

RAW_VERSION="${RAW_VERSION#v}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
ICONS_DIR="$ROOT/packaging/synology/icons"

if [[ ! -f "$BINARY_PATH" ]]; then
  echo "ERREUR : binaire introuvable : $BINARY_PATH" >&2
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
    echo "ERREUR : architecture non supportée '$ARCH_KEY' (attendu : armv8 ou x86_64)" >&2
    exit 2
    ;;
esac

# DSM 7 impose un format X.Y.Z-BBBB (ex. 0.1.0-beta.2 -> 0.1.0-0002, 0.1.0 -> 0.1.0-1000)
BASE_VER="${RAW_VERSION%%-*}"
if [[ "$RAW_VERSION" =~ -beta\.([0-9]+)$ ]]; then
  BUILD_NUM="$(printf '%04d' "${BASH_REMATCH[1]}")"
elif [[ "$RAW_VERSION" =~ -alpha\.([0-9]+)$ ]]; then
  BUILD_NUM="0000"
else
  BUILD_NUM="1000"
fi
DSM_VERSION="${BASE_VER}-${BUILD_NUM}"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK/pkg/bin" "$WORK/pkg/ui" "$WORK/spk/conf" "$WORK/spk/scripts" "$OUTPUT_DIR"

# 1. Binaire statique + config UI DSM
cp "$BINARY_PATH" "$WORK/pkg/bin/caramel"
chmod 0755 "$WORK/pkg/bin/caramel"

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

# Empaquetage de package.tgz (sans métadonnées étendues macOS)
COPYFILE_DISABLE=1 tar -czf "$WORK/spk/package.tgz" -C "$WORK/pkg" .

# 2. Métadonnées DSM 7 (INFO, icônes, privilege)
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

# 3. Scripts de cycle de vie DSM 7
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
PID_FILE="${VAR_DIR}/caramel.pid"
# Journal de Caramel (écrit par Caramel lui-même, rotation à 10 Mo, 2 copies .1/.2 gardées).
LOG_FILE="${VAR_DIR}/caramel.log"
# Sortie console : seulement les erreurs fatales avant l'ouverture du journal.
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

start_daemon() {
  mkdir -p "${VAR_DIR}"
  if is_running; then
    return 0
  fi
  # Garde la sortie console petite : on repart de zéro au-delà de 1 Mo.
  if [ -f "${CONSOLE_FILE}" ] && [ "$(wc -c < "${CONSOLE_FILE}")" -gt 1048576 ]; then
    : > "${CONSOLE_FILE}"
  fi
  CARAMEL_DATA_DIR="${VAR_DIR}" \
  CARAMEL_DATABASE_URL="sqlite://${VAR_DIR}/caramel.db" \
  CARAMEL_LISTEN_ADDR="0.0.0.0:8098" \
  CARAMEL_LOG_LEVEL="info" \
  CARAMEL_LOG_FILE="${LOG_FILE}" \
  CARAMEL_LOG_MAX_SIZE_MB="10" \
  nohup "${BIN}" >> "${CONSOLE_FILE}" 2>&1 &
  echo "$!" > "${PID_FILE}"
  sleep 1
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

echo "[build-spk] Paquet généré : $SPK_OUT (DSM version=${DSM_VERSION}, arch=${DSM_ARCH})"
