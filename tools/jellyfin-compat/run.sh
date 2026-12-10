#!/usr/bin/env bash
# Differential test of Caramel's Jellyfin API against a real Jellyfin server.
#
# Generates a tiny library with ffmpeg, starts the official Jellyfin image and a Caramel
# binary on that same library, then runs compare.mjs. Needs docker, ffmpeg, node, curl.
#
#   CARAMEL_BIN=target/debug/caramel tools/jellyfin-compat/run.sh [--keep] [compare.mjs args]
#
# --keep leaves both servers running (Jellyfin :8096, Caramel :8097) to iterate with
# `node tools/jellyfin-compat/compare.mjs`.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# The Jellyfin version Caramel announces (JELLYFIN_COMPAT_VERSION in jellyfin/mod.rs).
# Pinned build of 12.4.0: the `12.4` tag moves with every 12.4.x.
JELLYFIN_IMAGE="${JELLYFIN_IMAGE:-jellyfin/jellyfin:12.4.20261026-211555}"
CARAMEL_BIN="${CARAMEL_BIN:-target/debug/caramel}"
WORK="${COMPAT_WORK_DIR:-$(mktemp -d)}"
JF_PORT="${JF_PORT:-8096}"
CAR_PORT="${CAR_PORT:-8097}"
JF="http://127.0.0.1:${JF_PORT}"
CAR="http://127.0.0.1:${CAR_PORT}"
NAME="caramel-compat-jellyfin"
USER_NAME=compat
PASSWORD=compat-password
KEEP=0
if [ "${1:-}" = "--keep" ]; then KEEP=1; shift; fi

cleanup() {
  if [ "$KEEP" = 0 ]; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    [ -n "${CAR_PID:-}" ] && kill "$CAR_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

# ---- 1. media: 2 movies (one long enough to be resumable in Jellyfin), 1 show, 3 episodes
MEDIA="$WORK/media"
mkdir -p "$MEDIA/movies/Caramel Test Movie (2021)" "$MEDIA/movies/Second Film (2019)" \
  "$MEDIA/shows/Caramel Test Show (2020)/Season 01"
printf '1\n00:00:01,000 --> 00:00:04,000\nHello from Caramel\n\n2\n00:00:05,000 --> 00:00:08,000\nSecond line\n' > "$WORK/sub.srt"
# Three chapters for the long movie: both servers send them in the item's `Chapters`.
# Neutral titles: "Opening" or "Credits" would also become skippable segments in Caramel.
printf ';FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=90000\ntitle=Part One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=90000\nEND=300000\ntitle=Part Two\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=300000\nEND=400000\ntitle=Part Three\n' > "$WORK/chapters.txt"
gen() { # <output> <seconds> [with-subtitle-and-chapters]
  local sub=()
  local map=(-map 0:v -map 1:a)
  if [ "${3:-}" = sub ]; then
    sub=(-i "$WORK/sub.srt" -f ffmetadata -i "$WORK/chapters.txt")
    map+=(-map 2:s -c:s srt -metadata:s:s:0 language=fre -map_chapters 3)
  fi
  ffmpeg -v error -y -f lavfi -i "testsrc=size=160x90:rate=5" -f lavfi -i "sine=frequency=440:sample_rate=48000" \
    "${sub[@]}" "${map[@]}" -t "$2" -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac -ac 2 \
    -metadata:s:a:0 language=eng "$1"
}
if [ ! -f "$MEDIA/.done" ]; then
  gen "$MEDIA/movies/Caramel Test Movie (2021)/Caramel Test Movie (2021).mkv" 400 sub
  gen "$MEDIA/movies/Second Film (2019)/Second Film (2019).mp4" 12
  # A subtitle file next to the video (an external track on both servers).
  cp "$WORK/sub.srt" "$MEDIA/movies/Second Film (2019)/Second Film (2019).en.srt"
  for e in 1 2 3; do
    gen "$MEDIA/shows/Caramel Test Show (2020)/Season 01/Caramel Test Show - S01E0$e.mkv" 12
  done
  touch "$MEDIA/.done"
fi

wait_for() { # <url>
  for _ in $(seq 1 90); do curl -fsS -m 3 -o /dev/null "$1" 2>/dev/null && return 0; sleep 1; done
  echo "timeout waiting for $1" >&2; return 1
}

# ---- 2. the real Jellyfin
docker rm -f "$NAME" >/dev/null 2>&1 || true
mkdir -p "$WORK/jf-config" "$WORK/jf-cache"
docker run -d --name "$NAME" -p "127.0.0.1:${JF_PORT}:8096" \
  -v "$WORK/jf-config:/config" -v "$WORK/jf-cache:/cache" -v "$MEDIA:/media:ro" "$JELLYFIN_IMAGE" >/dev/null
wait_for "$JF/System/Info/Public"
json=(-H 'Content-Type: application/json')
# The startup wizard answers 503/404 for a moment after the port opens.
for _ in $(seq 1 30); do
  curl -fs -o /dev/null -X POST "$JF/Startup/Configuration" "${json[@]}" \
    -d '{"UICulture":"en-US","MetadataCountryCode":"US","PreferredMetadataLanguage":"en"}' && wizard=ok && break
  sleep 1
done
[ "${wizard:-}" = ok ] || { echo "Jellyfin's startup wizard did not answer (is $WORK a fresh folder?)" >&2; exit 1; }
curl -fsS -o /dev/null "$JF/Startup/User"
curl -fsS -o /dev/null -X POST "$JF/Startup/User" "${json[@]}" -d "{\"Name\":\"$USER_NAME\",\"Password\":\"$PASSWORD\"}"
curl -fsS -o /dev/null -X POST "$JF/Startup/Complete"
AUTH='Authorization: MediaBrowser Client="caramel-compat", Device="ci", DeviceId="caramel-compat-setup", Version="1.0.0"'
JF_TOKEN=$(curl -fsS -X POST "$JF/Users/AuthenticateByName" -H "$AUTH" "${json[@]}" \
  -d "{\"Username\":\"$USER_NAME\",\"Pw\":\"$PASSWORD\"}" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).AccessToken))')
# No internet metadata or images: the comparison must not depend on TMDB & co.
# <path> [trickplay]: preview thumbnails (tile sheets) are made during the scan of the movies.
lib_opts() {
  local types="" trickplay=false
  [ "${2:-}" = trickplay ] && trickplay=true
  for t in Movie Series Season Episode; do types+="{\"Type\":\"$t\",\"MetadataFetchers\":[],\"ImageFetchers\":[]},"; done
  echo "{\"LibraryOptions\":{\"Enabled\":true,\"EnableRealtimeMonitor\":false,\"EnableInternetProviders\":false,\"EnableChapterImageExtraction\":false,\"ExtractChapterImagesDuringLibraryScan\":false,\"EnableTrickplayImageExtraction\":$trickplay,\"ExtractTrickplayImagesDuringLibraryScan\":$trickplay,\"PathInfos\":[{\"Path\":\"$1\"}],\"TypeOptions\":[${types%,}]}}"
}
curl -fsS -o /dev/null -X POST "$JF/Library/VirtualFolders?name=Movies&collectionType=movies&refreshLibrary=false" \
  -H "Authorization: MediaBrowser Token=\"$JF_TOKEN\"" "${json[@]}" -d "$(lib_opts /media/movies trickplay)"
curl -fsS -o /dev/null -X POST "$JF/Library/VirtualFolders?name=Shows&collectionType=tvshows&refreshLibrary=false" \
  -H "Authorization: MediaBrowser Token=\"$JF_TOKEN\"" "${json[@]}" -d "$(lib_opts /media/shows)"
curl -fsS -o /dev/null -X POST "$JF/Library/Refresh" -H "Authorization: MediaBrowser Token=\"$JF_TOKEN\""
count_items() {
  curl -fsS "$1/Items?Recursive=true&IncludeItemTypes=Movie,Series,Season,Episode" -H "Authorization: MediaBrowser Token=\"$2\"" \
    | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).TotalRecordCount))'
}
scan_running() {
  curl -fsS "$JF/ScheduledTasks" -H "Authorization: MediaBrowser Token=\"$JF_TOKEN\"" \
    | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).some(t=>t.Key==="RefreshLibrary"&&t.State!=="Idle")?1:0))'
}
for _ in $(seq 1 120); do
  if [ "$(count_items "$JF" "$JF_TOKEN")" = 7 ] && [ "$(scan_running)" = 0 ]; then break; fi
  sleep 1
done
[ "$(count_items "$JF" "$JF_TOKEN")" = 7 ] || { echo "Jellyfin did not find the 7 test items" >&2; exit 1; }

# ---- 3. Caramel on the same folders
mkdir -p "$WORK/caramel-data"
CARAMEL_DATA_DIR="$WORK/caramel-data" CARAMEL_LISTEN_ADDR="127.0.0.1:${CAR_PORT}" CARAMEL_DISABLE_WATCHER=1 \
  "$CARAMEL_BIN" > "$WORK/caramel.log" 2>&1 &
CAR_PID=$!
wait_for "$CAR/api/v1/health"
CAR_TOKEN=$(curl -fsS -X POST "$CAR/api/v1/onboarding" "${json[@]}" \
  -d "{\"username\":\"$USER_NAME\",\"password\":\"$PASSWORD\",\"libraryName\":\"Movies\",\"libraryType\":\"movies\",\"libraryPath\":\"$MEDIA/movies\",\"scanNow\":true}" \
  | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).token))')
SHOWS_ID=$(curl -fsS -X POST "$CAR/api/v1/libraries" -H "Authorization: Bearer $CAR_TOKEN" "${json[@]}" \
  -d "{\"name\":\"Shows\",\"kind\":\"shows\",\"root_path\":\"$MEDIA/shows\"}" \
  | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).id))')
curl -fsS -o /dev/null -X POST "$CAR/api/v1/libraries/$SHOWS_ID/scan" -H "Authorization: Bearer $CAR_TOKEN"
[ "$(count_items "$CAR" "$CAR_TOKEN")" = 7 ] || { echo "Caramel did not find the 7 test items" >&2; exit 1; }

# ---- 3b. preview thumbnails of both movies, ready on both sides before comparing:
# Jellyfin makes them during its scan, Caramel once an app opens a film's details.
movies_with_trickplay() { # <server> <token>: how many movies' details carry thumbnails
  local auth="Authorization: MediaBrowser Token=\"$2\"" id n=0
  for id in $(curl -fsS "$1/Items?Recursive=true&IncludeItemTypes=Movie" -H "$auth" \
    | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>JSON.parse(s).Items.forEach(i=>console.log(i.Id)))'); do
    n=$((n + $(curl -fsS "$1/Items/$id" -H "$auth" \
      | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(Object.keys(JSON.parse(s).Trickplay??{}).length>0?1:0))')))
  done
  echo "$n"
}
for _ in $(seq 1 120); do
  if [ "$(movies_with_trickplay "$JF" "$JF_TOKEN")" = 2 ] && [ "$(movies_with_trickplay "$CAR" "$CAR_TOKEN")" = 2 ]; then trickplay=ok; break; fi
  sleep 1
done
[ "${trickplay:-}" = ok ] || { echo "preview thumbnails of the test movies were not ready on both servers" >&2; exit 1; }

# ---- 4. compare
if [ "$KEEP" = 1 ]; then
  echo "Jellyfin: $JF  Caramel: $CAR  (work dir: $WORK)"
  disown "$CAR_PID" 2>/dev/null || true
fi
node "$HERE/compare.mjs" --jellyfin "$JF" --caramel "$CAR" --user "$USER_NAME" --password "$PASSWORD" "$@"
