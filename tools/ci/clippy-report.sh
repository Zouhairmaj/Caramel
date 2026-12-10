#!/usr/bin/env bash
# Rapport NON bloquant des règles BeautifulRust pas encore adoptées (CAR-222).
#
# Les règles bloquantes sont dans Cargo.toml ([workspace.lints]) et la CI les vérifie
# avec `cargo clippy -- -D warnings`. Celles-ci restent visibles ici, comptées par règle
# et par crate, pour les corriger crate par crate. Quand une règle arrive à 0 dans une
# crate (ou partout), la passer dans Cargo.toml pour qu'elle devienne bloquante.
#
# Écartées volontairement (faites pour les bibliothèques publiées, Caramel est une appli) :
# missing_docs, missing_errors_doc, missing_panics_doc, exhaustive_enums,
# print_stdout, print_stderr.
#
# Usage : ./tools/ci/clippy-report.sh [args cargo en plus]   (sort toujours en 0)
set -uo pipefail

REPORT_LINTS=(
  # rustc
  -W missing_debug_implementations
  -W unreachable_pub
  -W rust_2018_idioms
  # clippy : groupe pedantic, moins le bruit
  -W clippy::pedantic
  -A clippy::module_name_repetitions
  -A clippy::must_use_candidate
  -A clippy::module_inception
  -A clippy::enum_glob_use
  -A clippy::missing_errors_doc
  -A clippy::missing_panics_doc
  # clippy : règles BeautifulRust hors pedantic
  -W clippy::unwrap_used
  -W clippy::panic_in_result_fn
  -W clippy::missing_assert_message
  -W clippy::allow_attributes
  -W clippy::fn_params_excessive_bools
  -W clippy::struct_excessive_bools
  -W clippy::as_conversions
  -W clippy::cast_possible_truncation
  -W clippy::cast_sign_loss
)

JSON="$(mktemp "${TMPDIR:-/tmp}/clippy-report.XXXXXX")"
trap 'rm -f "$JSON"' EXIT

cargo clippy --workspace --all-targets --message-format=json "$@" -- "${REPORT_LINTS[@]}" \
  >"$JSON" 2>/dev/null

python3 - "$JSON" <<'PY'
import collections, json, sys

by_lint, by_crate, seen = collections.Counter(), collections.Counter(), set()
for line in open(sys.argv[1], encoding="utf-8"):
    try:
        msg = json.loads(line)
    except ValueError:
        continue
    if msg.get("reason") != "compiler-message":
        continue
    m = msg["message"]
    if m["level"] != "warning" or not m.get("code"):
        continue
    spans = [s for s in m["spans"] if s["is_primary"]]
    if not spans:
        continue
    s = spans[0]
    key = (m["code"]["code"], s["file_name"], s["line_start"], s["column_start"])
    if key in seen:
        continue
    seen.add(key)
    by_lint[m["code"]["code"]] += 1
    parts = s["file_name"].split("/")
    by_crate[parts[1] if parts[0] == "crates" and len(parts) > 1 else parts[0]] += 1

total = sum(by_lint.values())
print(f"Règles BeautifulRust non bloquantes : {total} avertissements")
print("\nPar crate :")
for name, n in by_crate.most_common():
    print(f"  {n:6}  {name}")
print("\nPar règle :")
for name, n in by_lint.most_common():
    print(f"  {n:6}  {name}")
PY
exit 0
