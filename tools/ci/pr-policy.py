#!/usr/bin/env python3
"""Pull request policy: risky workflow changes and committed binaries (CAR-287).

The repository is public and part of its CI runs on the maintainer's own Mac, so a
pull request must not quietly widen what the CI can do. Run by the `PR policy` CI
job, which takes this file from the PR's base when the base has it: a PR cannot
loosen these rules. The job itself lives in the PR's own ci.yml, so editing or
dropping the job is a workflow change a reviewer must catch.

Blocks a pull request that, compared with its base:
- uses a GitHub action not pinned to a full commit SHA (docker:// images: sha256
  digest) in a workflow it touches;
- adds a `pull_request_target` or `workflow_run` trigger;
- adds a write permission (`<scope>: write`, `write-all`);
- reads a secret the workflow did not read before (`secrets: inherit` counts);
- writes untrusted event text (PR title or body, branch name, comment, commit
  message…) as `${{ … }}` straight into a line other than a `KEY: value` mapping,
  or onto a `run:`/`script:` line, where it could run as shell code (pass it
  through `env:` instead);
- adds a compiled binary (.exe, .dll, .so, .dylib, .o, .a, .obj, .pyc, .class,
  .jar), anything under a `target/` folder, a file over 5 MiB, or a symlink under
  `.github/` or `tools/ci/`.

The `policy-ok` PR label (POLICY_OK=1) turns the errors into warnings: set it only
with Zouhair's agreement, for a change that needs one of these on purpose.

The idea and the list of checks follow scripts/ci/pr_policy.py of Obscura
(https://github.com/h4ckf0r0day/obscura, Apache-2.0); this file is written for
Caramel and compares each workflow with its base copy instead of reading diff lines.

Usage: tools/ci/pr-policy.py --base <sha> [--head HEAD]
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from collections import Counter

FULL_SHA_REF = re.compile(r"^[^@\s]+@[0-9a-f]{40}$")
DOCKER_DIGEST_REF = re.compile(r"^docker://[^@\s]+@sha256:[0-9a-f]{64}$")
USES = re.compile(r"^\s*-?\s*uses\s*:\s*(.+?)\s*$")
RISKY_TRIGGERS = ("pull_request_target", "workflow_run")
WRITE_PERMISSION = re.compile(
    r"\b(?:actions|attestations|checks|contents|deployments|discussions|id-token|issues|packages|pages|"
    r"pull-requests|repository-projects|security-events|statuses)\s*:\s*['\"]?write\b"
)
WRITE_ALL = re.compile(r"\bpermissions\s*:\s*['\"]?write-all\b")
SECRET = re.compile(r"\bsecrets\s*(?:\.\s*([A-Za-z0-9_]+)|\[\s*['\"]([^'\"]+)['\"]\s*\])")
UNTRUSTED = re.compile(
    r"\$\{\{[^}]*\bgithub\.(?:head_ref|event\.(?:"
    r"pull_request\.(?:title|body|head\.ref|head\.label)|"
    r"issue\.(?:title|body)|comment\.body|review\.body|review_comment\.body|"
    r"head_commit\.(?:message|author)|commits|pages|discussion\.(?:title|body)|workflow_run\.head_branch))"
)
# `KEY: ${{ … }}` alone on its line (env:, with:, outputs:): the value is data, not code.
MAPPING_ONLY = re.compile(r"^\s*-?\s*(?P<key>[A-Za-z_][A-Za-z0-9_.-]*)\s*:\s*['\"]?\$\{\{[^}]*\}\}['\"]?\s*$")
# Keys whose value is run as code, even alone on the line.
CODE_KEYS = {"run", "shell", "script"}
INHERIT_SECRETS = re.compile(r"^\s*secrets\s*:\s*inherit\b")
BINARY_SUFFIXES = {".exe", ".dll", ".so", ".dylib", ".o", ".a", ".obj", ".pyc", ".class", ".jar"}
MAX_NEW_FILE_BYTES = 5 * 1024 * 1024
CONTROL_PREFIXES = (".github/", "tools/ci/")


def git(*args: str) -> str:
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout


def file_at(rev: str, path: str) -> str:
    """The file's text at `rev`, or "" when it does not exist there."""
    result = subprocess.run(["git", "show", f"{rev}:{path}"], capture_output=True, text=True)
    return result.stdout if result.returncode == 0 else ""


def code_lines(text: str) -> list[str]:
    """Lines with YAML comments removed (a trailing `# v6` after a SHA included)."""
    out = []
    for line in text.splitlines():
        stripped = line.lstrip()
        if stripped.startswith("#"):
            out.append("")
            continue
        out.append(re.sub(r"\s+#.*$", "", line))
    return out


def is_workflow(path: str) -> bool:
    return (path.startswith(".github/workflows/") and path.endswith((".yml", ".yaml"))) or (
        path.startswith(".github/actions/") and path.endswith(("/action.yml", "/action.yaml"))
    )


def check_workflow(path: str, before: str, after: str) -> list[str]:
    errors: list[str] = []
    lines_after = code_lines(after)
    lines_before = code_lines(before)

    for number, line in enumerate(lines_after, 1):
        match = USES.match(line)
        if not match:
            continue
        ref = match.group(1).strip().strip("'\"")
        if ref.startswith("./"):
            continue
        if ref.startswith("docker://"):
            if not DOCKER_DIGEST_REF.match(ref):
                errors.append(f"{path}:{number}: container action not pinned to a sha256 digest: {ref}")
        elif not FULL_SHA_REF.match(ref):
            errors.append(f"{path}:{number}: action not pinned to a full commit SHA: {ref}")

    def count(pattern: re.Pattern[str] | str, lines: list[str]) -> int:
        if isinstance(pattern, str):
            return sum(bool(re.search(rf"\b{pattern}\b", line)) for line in lines)
        return sum(bool(pattern.search(line)) for line in lines)

    for trigger in RISKY_TRIGGERS:
        if count(trigger, lines_after) > count(trigger, lines_before):
            errors.append(f"{path}: adds a `{trigger}` trigger (runs with the base's secrets on outside code)")
    for name, pattern in (("write permission", WRITE_PERMISSION), ("write-all permission", WRITE_ALL)):
        if count(pattern, lines_after) > count(pattern, lines_before):
            errors.append(f"{path}: adds a {name}")

    def secrets(lines: list[str]) -> Counter[str]:
        found: Counter[str] = Counter()
        for line in lines:
            for m in SECRET.finditer(line):
                found[m.group(1) or m.group(2)] += 1
            if INHERIT_SECRETS.match(line):
                found["(all, through `secrets: inherit`)"] += 1
        return found

    new_secrets = sorted(set(secrets(lines_after)) - set(secrets(lines_before)))
    if new_secrets:
        errors.append(f"{path}: reads secrets it did not read before: {', '.join(new_secrets)}")

    before_set = Counter(line.strip() for line in lines_before)
    for number, line in enumerate(lines_after, 1):
        if not UNTRUSTED.search(line):
            continue
        mapping = MAPPING_ONLY.match(line)
        if mapping and mapping.group("key") not in CODE_KEYS:
            continue
        key = line.strip()
        if before_set[key] > 0:  # already in the base: not this PR's doing
            before_set[key] -= 1
            continue
        errors.append(f"{path}:{number}: untrusted event text inside a command; pass it through `env:`")
    return errors


def check_files(base: str, head: str) -> list[str]:
    errors: list[str] = []
    out = git("diff", "--no-renames", "--name-status", "-z", f"{base}...{head}")
    fields = [f for f in out.split("\0") if f]
    changes = list(zip(fields[0::2], fields[1::2]))
    for status, path in changes:
        if status == "D":
            continue
        if is_workflow(path):
            errors += check_workflow(path, file_at(base, path), file_at(head, path))
        mode_line = git("ls-tree", head, "--", path).split()
        mode = mode_line[0] if mode_line else ""
        if mode == "120000" and path.startswith(CONTROL_PREFIXES):
            errors.append(f"{path}: symlink in a CI folder")
        if status != "A":
            continue
        lower = path.lower()
        if "/target/" in f"/{lower}" or any(lower.endswith(s) for s in BINARY_SUFFIXES):
            errors.append(f"{path}: compiled binary or build output committed")
        if mode != "120000":
            size = int(git("cat-file", "-s", f"{head}:{path}").strip() or 0)
            if size > MAX_NEW_FILE_BYTES:
                errors.append(f"{path}: new file of {size / 1048576:.1f} MiB (limit {MAX_NEW_FILE_BYTES // 1048576} MiB)")
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--base", required=True, help="the PR's base commit")
    parser.add_argument("--head", default="HEAD")
    args = parser.parse_args()

    errors = check_files(args.base, args.head)
    accepted = os.environ.get("POLICY_OK") == "1"
    lines = ["### PR policy (workflows and binaries)", ""]
    if not errors:
        lines.append("- ✅ No risky workflow change, no committed binary.")
    for e in errors:
        lines.append(f"- {'⚠️' if accepted else '❌'} {e}")
        print(f"::{'warning' if accepted else 'error'}::{e}")
    if errors and accepted:
        lines.append("")
        lines.append("Accepted by the `policy-ok` label.")
    text = "\n".join(lines) + "\n"
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as out:
            out.write(text)
    return 1 if errors and not accepted else 0


if __name__ == "__main__":
    sys.exit(main())
