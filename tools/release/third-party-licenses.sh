#!/usr/bin/env bash
# Writes THIRD_PARTY_LICENSES.md: the license of every crate (cargo-about, about.toml)
# and every JavaScript package (pnpm, web/) that ships inside the Caramel binaries.
# Usage: tools/release/third-party-licenses.sh [output file]   (needs cargo-about and pnpm)
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
OUT="${1:-$ROOT/THIRD_PARTY_LICENSES.md}"
cd "$ROOT"

# --all-features: the Mac release enables `tray` (tao, tray-icon), the Linux one does not.
cargo about generate --all-features -c about.toml tools/release/third-party-licenses.hbs -o "$OUT"

# The embedded web app: production dependencies only (what Vite bundles into web/dist).
(cd web && pnpm install --frozen-lockfile --silent >/dev/null && pnpm licenses list --prod --json) |
  python3 -c '
import json, sys
data = json.load(sys.stdin)
print("\n## JavaScript packages of the embedded web app\n")
print("Production dependencies of `web/`, bundled into the binary. Their license texts are in each package (linked).\n")
for license in sorted(data):
    for pkg in sorted(data[license], key=lambda p: p["name"]):
        # Replaced by an empty module in web/vite.config.ts: not shipped (GPL-3.0).
        if pkg["name"] == "rvfc-polyfill":
            continue
        versions = ", ".join(pkg.get("versions") or [])
        home = pkg.get("homepage") or ("https://www.npmjs.com/package/" + pkg["name"])
        name = pkg["name"]
        print(f"- [{name} {versions}]({home}): {license}")
' >>"$OUT"

echo "Wrote $OUT"
