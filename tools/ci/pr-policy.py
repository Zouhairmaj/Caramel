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
- adds a `pull_request_target` or `workflow_run` trigger (an event under `on:`);
- adds a write permission (`<scope>: write`, any scope, or `write-all`) to the
  workflow or to a job that did not have it;
- reads a secret the workflow did not read before (`secrets: inherit` counts);
- writes untrusted event text (PR title or body, branch name, comment, commit
  message…) as `${{ … }}` into a value that could run as shell code: anything
  but an `env:` value, an `if:` condition, or a `KEY: ${{ … }}` value alone that
  is not `run:`/`shell:`/`script:` (pass it through `env:` instead);
- adds a compiled binary (.exe, .dll, .so, .dylib, .o, .a, .obj, .pyc, .class,
  .jar), anything under a `target/` folder, a file over 5 MiB, a git submodule,
  or a symlink under `.github/` or `tools/ci/`.

Workflows are read as YAML (PyYAML's node tree, with line numbers), so quoting
a key, a `#` inside a value or text shaped like `KEY: value` inside a `run:`
script changes nothing.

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
from collections.abc import Iterator

try:
    import yaml
except ImportError:  # pragma: no cover - the CI job installs python3-yaml first
    sys.exit("pr-policy.py needs PyYAML (python3-yaml)")

FULL_SHA_REF = re.compile(r"^[^@\s]+@[0-9a-f]{40}$")
DOCKER_DIGEST_REF = re.compile(r"^docker://[^@\s]+@sha256:[0-9a-f]{64}$")
RISKY_TRIGGERS = ("pull_request_target", "workflow_run")
SECRET = re.compile(r"\bsecrets\s*(?:\.\s*([A-Za-z0-9_]+)|\[\s*['\"]([^'\"]+)['\"]\s*\])")
UNTRUSTED = re.compile(
    r"\$\{\{[^}]*\bgithub\.(?:head_ref|event\.(?:"
    r"pull_request\.(?:title|body|head\.ref|head\.label)|"
    r"issue\.(?:title|body)|comment\.body|review\.body|review_comment\.body|"
    r"head_commit\.(?:message|author)|commits|pages|discussion\.(?:title|body)|workflow_run\.head_branch))"
)
# A value that is one `${{ … }}` expression and nothing else.
ONE_EXPRESSION = re.compile(r"^\s*\$\{\{[^}]*\}\}\s*$")
# Keys whose value is run as code, even when it is one expression.
CODE_KEYS = {"run", "shell", "script"}
BINARY_SUFFIXES = {".exe", ".dll", ".so", ".dylib", ".o", ".a", ".obj", ".pyc", ".class", ".jar"}
MAX_NEW_FILE_BYTES = 5 * 1024 * 1024
CONTROL_PREFIXES = (".github/", "tools/ci/")
GITLINK_MODE = "160000"
SYMLINK_MODE = "120000"


def git(*args: str) -> str:
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout


def file_at(rev: str, path: str) -> str:
    """The file's text at `rev`, or "" when it does not exist there."""
    result = subprocess.run(["git", "show", f"{rev}:{path}"], capture_output=True, text=True)
    return result.stdout if result.returncode == 0 else ""


Path = tuple[str, ...]


def parse(text: str) -> yaml.Node | None:
    """The YAML node tree of `text`, None when empty. Raises yaml.YAMLError when not YAML."""
    if not text.strip():
        return None
    return yaml.compose(text, Loader=yaml.SafeLoader)


def scalars(node: yaml.Node | None, path: Path = ()) -> Iterator[tuple[Path, yaml.ScalarNode]]:
    """Every scalar value with the keys above it (`[]` for a list item). Keys are their text,
    quoted or not; comments are not in the tree."""
    if isinstance(node, yaml.MappingNode):
        for key, value in node.value:
            name = key.value if isinstance(key, yaml.ScalarNode) else "?"
            yield from scalars(value, (*path, name))
    elif isinstance(node, yaml.SequenceNode):
        for item in node.value:
            yield from scalars(item, (*path, "[]"))
    elif isinstance(node, yaml.ScalarNode):
        yield path, node


def entry(node: yaml.Node | None, key: str) -> yaml.Node | None:
    """The value of `key` in a mapping node."""
    if isinstance(node, yaml.MappingNode):
        for k, v in node.value:
            if isinstance(k, yaml.ScalarNode) and k.value == key:
                return v
    return None


def events(root: yaml.Node | None) -> set[str]:
    """The events under `on:` (a name, a list of names or a mapping)."""
    on = entry(root, "on")
    if isinstance(on, yaml.ScalarNode):
        return {on.value}
    if isinstance(on, yaml.SequenceNode):
        return {n.value for n in on.value if isinstance(n, yaml.ScalarNode)}
    if isinstance(on, yaml.MappingNode):
        return {k.value for k, _ in on.value if isinstance(k, yaml.ScalarNode)}
    return set()


def write_grants(root: yaml.Node | None) -> set[tuple[str, str]]:
    """(where, scope) of every write grant: `where` is `workflow` or `job <id>`, `scope` is the
    permission or `*` for `write-all`."""
    places: list[tuple[str, yaml.Node | None]] = [("workflow", entry(root, "permissions"))]
    jobs = entry(root, "jobs")
    if isinstance(jobs, yaml.MappingNode):
        for k, v in jobs.value:
            places.append((f"job {k.value}", entry(v, "permissions")))
    grants: set[tuple[str, str]] = set()
    for where, permissions in places:
        if isinstance(permissions, yaml.ScalarNode) and permissions.value == "write-all":
            grants.add((where, "*"))
        elif isinstance(permissions, yaml.MappingNode):
            for k, v in permissions.value:
                if isinstance(v, yaml.ScalarNode) and v.value == "write":
                    grants.add((where, k.value))
    return grants


def secrets(root: yaml.Node | None) -> set[str]:
    found: set[str] = set()
    for path, node in scalars(root):
        for m in SECRET.finditer(node.value):
            found.add(m.group(1) or m.group(2))
        if path and path[-1] == "secrets" and node.value == "inherit":
            found.add("(all, through `secrets: inherit`)")
    return found


def runs_as_code(path: Path, value: str) -> bool:
    """Whether untrusted text in this value could run as shell code."""
    # An environment variable (a value right under an `env:` mapping): data for the script,
    # never code. A job, service or input that happens to be named `env` is not exempt.
    if len(path) >= 2 and path[-2] == "env":
        return False
    key = path[-1] if path else ""
    if key == "if":  # an expression evaluated by Actions, not by a shell
        return False
    return key in CODE_KEYS or not ONE_EXPRESSION.match(value)


def is_workflow(path: str) -> bool:
    return (path.startswith(".github/workflows/") and path.endswith((".yml", ".yaml"))) or (
        path.startswith(".github/actions/") and path.endswith(("/action.yml", "/action.yaml"))
    )


def check_workflow(path: str, before: str, after: str) -> list[str]:
    errors: list[str] = []
    try:
        root_after = parse(after)
    except yaml.YAMLError as err:
        return [f"{path}: cannot be read as YAML ({err.__class__.__name__}), so it cannot be checked"]
    try:
        root_before = parse(before)
    except yaml.YAMLError:
        root_before = None  # a broken base: everything in the PR's copy counts as new

    for keys, node in scalars(root_after):
        if not keys or keys[-1] != "uses":
            continue
        number = node.start_mark.line + 1
        ref = node.value.strip()
        if ref.startswith("./"):
            continue
        if ref.startswith("docker://"):
            if not DOCKER_DIGEST_REF.match(ref):
                errors.append(f"{path}:{number}: container action not pinned to a sha256 digest: {ref}")
        elif not FULL_SHA_REF.match(ref):
            errors.append(f"{path}:{number}: action not pinned to a full commit SHA: {ref}")

    new_events = events(root_after) - events(root_before)
    for trigger in RISKY_TRIGGERS:
        if trigger in new_events:
            errors.append(f"{path}: adds a `{trigger}` trigger (runs with the base's secrets on outside code)")
    for where, scope in sorted(write_grants(root_after) - write_grants(root_before)):
        if scope == "*":
            errors.append(f"{path}: adds a write-all permission ({where})")
        else:
            errors.append(f"{path}: adds a write permission (`{scope}: write`, {where})")

    new_secrets = sorted(secrets(root_after) - secrets(root_before))
    if new_secrets:
        errors.append(f"{path}: reads secrets it did not read before: {', '.join(new_secrets)}")

    in_base = Counter((keys, node.value) for keys, node in scalars(root_before))
    for keys, node in scalars(root_after):
        if not UNTRUSTED.search(node.value) or not runs_as_code(keys, node.value):
            continue
        if in_base[(keys, node.value)] > 0:  # already in the base: not this PR's doing
            in_base[(keys, node.value)] -= 1
            continue
        number = node.start_mark.line + 1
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
        if mode == SYMLINK_MODE and path.startswith(CONTROL_PREFIXES):
            errors.append(f"{path}: symlink in a CI folder")
        if mode == GITLINK_MODE:
            # A submodule: code from another repository, and no blob to measure here.
            errors.append(f"{path}: adds or moves a git submodule")
            continue
        if status != "A":
            continue
        lower = path.lower()
        if "/target/" in f"/{lower}" or any(lower.endswith(s) for s in BINARY_SUFFIXES):
            errors.append(f"{path}: compiled binary or build output committed")
        if mode != SYMLINK_MODE:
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
