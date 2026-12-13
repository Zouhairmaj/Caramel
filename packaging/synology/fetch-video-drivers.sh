#!/usr/bin/env bash
# Collects the Intel video chip libraries the x86_64 Synology package ships (CAR-317):
# libva, the two Intel VA-API drivers and everything they load besides the C library.
#
# They come from Debian 12, whose glibc (2.36) is the one of DSM 7.2: a library built
# there loads on DSM 7.2 and newer. Each library's Debian copyright file is kept next to
# it, with the exact package versions.
#
# Usage:
#   packaging/synology/fetch-video-drivers.sh <output-dir>
# Result:
#   <output-dir>/lib/*.so*            libva and what the drivers need
#   <output-dir>/lib/dri/*_drv_video.so
#   <output-dir>/licenses/            copyright files + VERSIONS
set -euo pipefail

OUT="${1:?usage: fetch-video-drivers.sh <output-dir>}"
IMAGE="${CARAMEL_SPK_DRIVER_IMAGE:-debian:12-slim}"

mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

docker run --rm --platform linux/amd64 -v "$OUT:/out" -e HOST_OWNER="$(id -u):$(id -g)" "$IMAGE" sh -euc '
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends \
    libva2 libva-drm2 intel-media-va-driver i965-va-driver >/dev/null

  DRI=/usr/lib/x86_64-linux-gnu/dri
  ROOTS="/usr/lib/x86_64-linux-gnu/libva.so.2 /usr/lib/x86_64-linux-gnu/libva-drm.so.2 $DRI/iHD_drv_video.so $DRI/i965_drv_video.so"
  mkdir -p /out/lib/dri /out/licenses
  cp -L "$DRI/iHD_drv_video.so" "$DRI/i965_drv_video.so" /out/lib/dri/

  # Everything the roots load, except the C library itself (DSM has its own).
  LIBS="$(for root in $ROOTS; do
            case "$root" in */dri/*) ;; *) echo "$root" ;; esac
            ldd "$root" | awk "/=> \\// {print \$3}"
          done | sort -u)"
  for lib in $LIBS; do
    case "$(basename "$lib")" in
      libc.so.* | libm.so.* | libdl.so.* | libpthread.so.* | librt.so.* | ld-linux*) continue ;;
    esac
    cp -L "$lib" "/out/lib/$(basename "$lib")"
  done

  # Licenses: the copyright file of each package a shipped file comes from. dpkg may know
  # a file under /lib where ldd shows /usr/lib (merged /usr), so both spellings are tried.
  owner() {
    real="$(readlink -f "$1")"
    for path in "$1" "$real" "${real#/usr}"; do
      if dpkg -S "$path" >/dev/null 2>&1; then
        dpkg -S "$path" | cut -d: -f1 | head -n 1
        return 0
      fi
    done
    echo "no Debian package owns $1" >&2
    return 1
  }
  : > /out/licenses/VERSIONS
  seen=""
  for file in $ROOTS $LIBS; do
    case "$(basename "$file")" in
      libc.so.* | libm.so.* | libdl.so.* | libpthread.so.* | librt.so.* | ld-linux*) continue ;;
    esac
    pkg="$(owner "$file")"
    # Once per package in this run, whatever an earlier run left in the folder.
    case " $seen " in *" $pkg "*) continue ;; esac
    seen="$seen $pkg"
    cp "/usr/share/doc/$pkg/copyright" "/out/licenses/$pkg.txt"
    dpkg-query -W -f "\${Package} \${Version} (Debian 12)\n" "$pkg" >> /out/licenses/VERSIONS
  done
  sort -o /out/licenses/VERSIONS /out/licenses/VERSIONS

  chmod -R u=rwX,go=rX /out/lib /out/licenses
  chown -R "$HOST_OWNER" /out/lib /out/licenses
'

echo "[fetch-video-drivers] libraries:"
(cd "$OUT" && ls -lh lib lib/dri && cat licenses/VERSIONS)
