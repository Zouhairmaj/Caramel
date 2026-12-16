#!/usr/bin/env bash
# Prepares the Docker build context of packaging/docker/Dockerfile (CAR-174).
# Usage: prepare-context.sh <context-dir> <amd64-binary> <arm64-binary>
# The amd64 binary is the glibc build (it runs on the image's Debian and loads the video chip
# libraries, CAR-295), the arm64 one the static musl build.
# Either binary may be "-" to build an image for one architecture only.
set -euo pipefail

CONTEXT="${1:?context dir}"
AMD64="${2:?amd64 binary or -}"
ARM64="${3:?arm64 binary or -}"
CA_BUNDLE="${CA_BUNDLE:-/etc/ssl/certs/ca-certificates.crt}"

rm -rf "$CONTEXT"
mkdir -p "$CONTEXT/rootfs/tmp"
cp "$(dirname "$0")/Dockerfile" "$CONTEXT/Dockerfile"
[ -s "$CA_BUNDLE" ] || { echo "no CA bundle at $CA_BUNDLE" >&2; exit 1; }
cp "$CA_BUNDLE" "$CONTEXT/ca-certificates.crt"
for pair in "amd64:$AMD64" "arm64:$ARM64"; do
  arch="${pair%%:*}"
  bin="${pair#*:}"
  [ "$bin" = "-" ] && continue
  mkdir -p "$CONTEXT/$arch"
  cp "$bin" "$CONTEXT/$arch/caramel"
  chmod 0755 "$CONTEXT/$arch/caramel"
done
# /tmp goes in as a tar archive that ADD unpacks with its mode: `COPY --chmod` drops
# the sticky bit, and COPY of a folder's contents creates the folder as 0755.
touch "$CONTEXT/rootfs/tmp/.keep"
chmod 1777 "$CONTEXT/rootfs/tmp"
tar --owner=0 --group=0 --numeric-owner -C "$CONTEXT/rootfs" -cf "$CONTEXT/rootfs.tar" tmp
rm -rf "$CONTEXT/rootfs"
ls -lR "$CONTEXT" | head -n 20
