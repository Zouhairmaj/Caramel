#!/usr/bin/env bash
# End-to-end test of the one-line Linux installer (CAR-176), without GitHub:
# serves a local copy of the releases API next to a Linux download, runs install.sh as a
# normal user with a throw-away HOME, then starts the installed binary and asks it for the
# web page. Also checks that a wrong checksum installs nothing.
#
# Usage: test-install.sh <dir with caramel-<v>-linux-x86_64.tar.gz(.sha256)> <install.sh>
set -euo pipefail

DL_DIR="$(cd "${1:?download dir}" && pwd)"
INSTALLER="$(cd "$(dirname "${2:?install.sh}")" && pwd)/$(basename "$2")"
PORT="${TEST_HTTP_PORT:-18765}"
APP_PORT="${TEST_APP_PORT:-18097}"

WORK="$(mktemp -d)"
cleanup() {
  [ -n "${HTTP_PID:-}" ] && kill "$HTTP_PID" 2>/dev/null || true
  [ -n "${APP_PID:-}" ] && kill "$APP_PID" 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

TAR="$(ls "$DL_DIR"/caramel-*-linux-x86_64.tar.gz | head -n 1)"
FILE="$(basename "$TAR")"
mkdir -p "$WORK/www/dl" "$WORK/www/releases"
cp "$TAR" "$TAR.sha256" "$WORK/www/dl/"
cat >"$WORK/www/releases/latest" <<JSON
{
  "tag_name": "test",
  "prerelease": false,
  "assets": [
    {
      "name": "$FILE.sha256",
      "browser_download_url": "http://127.0.0.1:$PORT/dl/$FILE.sha256"
    },
    {
      "name": "$FILE",
      "browser_download_url": "http://127.0.0.1:$PORT/dl/$FILE"
    }
  ]
}
JSON
(cd "$WORK/www" && exec python3 -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1) &
HTTP_PID=$!
for _ in $(seq 1 20); do
  curl -fsS "http://127.0.0.1:$PORT/releases/latest" >/dev/null 2>&1 && break
  sleep 0.5
done

run_installer() {
  env -i PATH="/usr/local/bin:/usr/bin:/bin" HOME="$WORK/home" TERM=dumb \
    CARAMEL_RELEASES_API="http://127.0.0.1:$PORT/releases" \
    sh "$INSTALLER" --no-launch
}

# 1. A wrong checksum: the installer stops and installs nothing.
mkdir -p "$WORK/home"
cp "$WORK/www/dl/$FILE.sha256" "$WORK/good.sha256"
echo "0000000000000000000000000000000000000000000000000000000000000000  $FILE" >"$WORK/www/dl/$FILE.sha256"
if run_installer >"$WORK/bad.log" 2>&1; then
  cat "$WORK/bad.log"
  echo "FAIL: the installer accepted a wrong checksum" >&2
  exit 1
fi
grep -q "checksum mismatch" "$WORK/bad.log" || { cat "$WORK/bad.log"; echo "FAIL: no checksum message" >&2; exit 1; }
[ ! -e "$WORK/home/.local/bin/caramel" ] || { echo "FAIL: binary installed despite a wrong checksum" >&2; exit 1; }
echo "ok: wrong checksum refused, nothing installed"
cp "$WORK/good.sha256" "$WORK/www/dl/$FILE.sha256"

# 2. The real install, as a normal user.
run_installer | tee "$WORK/install.log"
BIN="$WORK/home/.local/bin/caramel"
[ -x "$BIN" ] || { echo "FAIL: $BIN missing" >&2; exit 1; }
[ -d "$WORK/home/.local/share/caramel" ] || { echo "FAIL: data folder missing" >&2; exit 1; }
grep -q "installed in $BIN" "$WORK/install.log"
echo "ok: installed $("$BIN" --version)"

# 3. The installed binary starts and serves the web interface.
CARAMEL_DATA_DIR="$WORK/home/.local/share/caramel" CARAMEL_LISTEN_ADDR="127.0.0.1:$APP_PORT" \
  "$BIN" >"$WORK/server.log" 2>&1 &
APP_PID=$!
for _ in $(seq 1 30); do
  curl -fsS "http://127.0.0.1:$APP_PORT/" >/dev/null 2>&1 && break
  sleep 1
done
curl -fsS "http://127.0.0.1:$APP_PORT/" >/dev/null || { cat "$WORK/server.log"; echo "FAIL: no answer" >&2; exit 1; }
echo "ok: the installed Caramel answers on port $APP_PORT"

# 4. Running it again updates in place (same version here).
kill "$APP_PID" 2>/dev/null || true
wait "$APP_PID" 2>/dev/null || true
APP_PID=""
run_installer >/dev/null
"$BIN" --version >/dev/null || { echo "FAIL: binary broken after the second run" >&2; exit 1; }
[ ! -e "$WORK/home/.local/bin/.caramel.new" ] || { echo "FAIL: temporary copy left behind" >&2; exit 1; }
echo "ok: second run replaces the binary"

# 5. The service cannot be turned on (CAR-257): the installer says so, gives the command
#    to retry and ends with an error. Needs systemd on the machine (GitHub runners have it).
if [ -d /run/systemd/system ]; then
  mkdir -p "$WORK/fakebin"
  cat >"$WORK/fakebin/systemctl" <<'SH'
#!/bin/sh
case " $* " in
  *" enable "*) echo "Failed to enable unit: test refusal" >&2; exit 1 ;;
esac
exit 0
SH
  chmod +x "$WORK/fakebin/systemctl"
  if env -i PATH="$WORK/fakebin:/usr/local/bin:/usr/bin:/bin" HOME="$WORK/home" TERM=dumb \
    CARAMEL_RELEASES_API="http://127.0.0.1:$PORT/releases" \
    sh "$INSTALLER" --no-launch >"$WORK/enable.log" 2>&1; then
    cat "$WORK/enable.log"
    echo "FAIL: the installer ended in success although the service could not be enabled" >&2
    exit 1
  fi
  grep -q "test refusal" "$WORK/enable.log" || { cat "$WORK/enable.log"; echo "FAIL: systemctl error not shown" >&2; exit 1; }
  grep -q "systemctl --user enable caramel.service" "$WORK/enable.log" ||
    { cat "$WORK/enable.log"; echo "FAIL: no retry command" >&2; exit 1; }
  if grep -q "starts when you log in" "$WORK/enable.log"; then
    cat "$WORK/enable.log"
    echo "FAIL: claims the service starts at login" >&2
    exit 1
  fi
  echo "ok: a failed systemctl enable is reported, with the command to retry"
else
  echo "skip: no systemd here, systemctl enable failure not tested"
fi
