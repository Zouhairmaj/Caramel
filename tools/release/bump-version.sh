#!/usr/bin/env bash
# Met à jour la version dans VERSION, Cargo.toml (workspace.package),
# Cargo.lock (crates caramel-*), web/package.json (si présent) et, pour une
# version stable seulement (sans « - »), la ligne « Current stable release » du README.
set -euo pipefail

VERSION="${1:?usage: bump-version.sh <version>}"
VERSION="${VERSION#v}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"

printf '%s\n' "$VERSION" > "$ROOT/VERSION"

python3 - "$ROOT" "$VERSION" <<'PY'
import json
import os
import re
import sys

root, version = sys.argv[1], sys.argv[2]

# 1. Cargo.toml ([workspace.package] version = "...")
cargo_toml = os.path.join(root, "Cargo.toml")
if os.path.exists(cargo_toml):
    content = open(cargo_toml, encoding="utf-8").read()
    updated, count = re.subn(
        r'(\[workspace\.package\][\s\S]*?^version\s*=\s*")[^"]+(")',
        rf'\g<1>{version}\g<2>',
        content,
        count=1,
        flags=re.M,
    )
    if count != 1:
        sys.exit("bump-version: impossible de trouver [workspace.package] version dans Cargo.toml")
    open(cargo_toml, "w", encoding="utf-8").write(updated)

# 2. Cargo.lock (workspace crates caramel-*)
cargo_lock = os.path.join(root, "Cargo.lock")
if os.path.exists(cargo_lock):
    content = open(cargo_lock, encoding="utf-8").read()
    updated = re.sub(
        r'(\[\[package\]\]\nname = "caramel-[^"]+"\nversion = ")[^"]+(")',
        rf'\g<1>{version}\g<2>',
        content,
    )
    open(cargo_lock, "w", encoding="utf-8").write(updated)

# 3. web/package.json (si présent)
web_pkg = os.path.join(root, "web", "package.json")
if os.path.exists(web_pkg):
    data = json.load(open(web_pkg, encoding="utf-8"))
    if "version" in data:
        data["version"] = version
        open(web_pkg, "w", encoding="utf-8").write(json.dumps(data, indent=2, ensure_ascii=False) + "\n")

# 4. README.md : ligne « Current stable release » (stables seulement, une bêta ne la touche pas)
readme = os.path.join(root, "README.md")
if "-" not in version and os.path.exists(readme):
    content = open(readme, encoding="utf-8").read()
    updated, count = re.subn(
        r"(Current stable release: \*\*v)[^*]+(\*\*)",
        rf"\g<1>{version}\g<2>",
        content,
        count=1,
    )
    if count != 1:
        sys.exit("bump-version: ligne « Current stable release: **v…** » introuvable dans README.md")
    open(readme, "w", encoding="utf-8").write(updated)
PY

echo "[bump-version] version mise à jour vers $VERSION"
