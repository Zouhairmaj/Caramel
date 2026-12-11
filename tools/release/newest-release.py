#!/usr/bin/env python3
"""Which moving Docker tags a release may take (CAR-254).

Usage: newest-release.py <tag> < list of release tags, one per line

Prints "beta" when <tag> is the newest release of all (stable or beta), and "latest"
when it is also the newest stable release, so rebuilding an old release by hand never
moves `beta` or `latest` back to an older image. Prints nothing otherwise.
Tags look like v0.4.0 or v0.4.0-beta.5; others are ignored.
"""
import re
import sys

PATTERN = re.compile(r"^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$")


def key(tag):
    """Semver order: 0.4.0-beta.5 < 0.4.0 < 0.4.1-beta.1."""
    m = PATTERN.match(tag.strip())
    if not m:
        return None
    core = tuple(int(x) for x in m.group(1, 2, 3))
    pre = m.group(4)
    if pre is None:
        return core + (1, ())
    parts = tuple((0, int(p), "") if p.isdigit() else (1, 0, p) for p in pre.split("."))
    return core + (0, parts)


def main():
    tag = sys.argv[1]
    own = key(tag)
    if own is None:
        return
    keys = [k for k in (key(line) for line in sys.stdin) if k is not None]
    keys.append(own)
    moves = []
    if own >= max(keys):
        moves.append("beta")
        if own[3] == 1:
            moves.append("latest")
    elif own[3] == 1 and own >= max(k for k in keys if k[3] == 1):
        moves.append("latest")
    print(" ".join(moves))


if __name__ == "__main__":
    main()
