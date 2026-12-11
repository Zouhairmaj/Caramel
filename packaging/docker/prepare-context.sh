#!/usr/bin/env bash
# Prepares the Docker build context of packaging/docker/Dockerfile (CAR-174).
# Usage: prepare-context.sh <context-dir> <amd64-binary> <arm64-binary>
# Either binary may be "-" to build an image for one architecture only.
set -euo pipefail

CONTEXT="${1:?context dir}"
AMD64="${2:?amd64 binary or -}"
ARM64="${3:?arm64 binary or -}"
CA_BUNDLE="${CA_BUNDLE:-/etc/ssl/certs/ca-certificates.crt}"

rm -rf "$CONTEXT"
mkdir -p "$CONTEXT/tmp"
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
# An empty folder is not kept by every copy step: mark it.
touch "$CONTEXT/tmp/.keep"
ls -lR "$CONTEXT" | head -n 20
