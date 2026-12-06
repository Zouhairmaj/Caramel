#!/usr/bin/env python3
"""List the Jellyfin API operations called by open-source clients.

Reads the OpenAPI description of a Jellyfin server and the source trees of the clients,
finds every SDK call (Swift `Paths.x`, TypeScript `getXApi(api).x(`, Kotlin `xApi.x(`),
maps it to its operation in the spec, and writes client-calls.json.

    python3 extract-client-calls.py openapi.json swiftfin=<dir> jellyfin-web=<dir>/src \
        streamyfin=<dir> findroid=<dir> > client-calls.json

Limits: URLs built by hand in a client (images, video streams, the old jellyfin-web
`ApiClient` helpers) are not seen. Calls are found wherever they are in the source,
whether or not the client really reaches them at run time.
"""
import collections
import json
import os
import re
import sys

PATTERNS = {
    ".swift": [r"\bPaths\.(\w+)"],
    ".ts": [r"get\w+Api\([^()]*\)\s*\.\s*(\w+)\("],
    ".tsx": [r"get\w+Api\([^()]*\)\s*\.\s*(\w+)\("],
    ".js": [r"get\w+Api\([^()]*\)\s*\.\s*(\w+)\("],
    ".jsx": [r"get\w+Api\([^()]*\)\s*\.\s*(\w+)\("],
    ".kt": [r"\b\w+Api\s*\.\s*(\w+)\("],
}
SKIP_DIRS = {"node_modules", ".git", "Tests", "__tests__", "build"}


def main() -> None:
    spec = json.load(open(sys.argv[1], encoding="utf-8"))
    operations = {}
    for path, methods in spec["paths"].items():
        for method, operation in methods.items():
            if isinstance(operation, dict) and "operationId" in operation:
                operations[operation["operationId"].lower()] = (method.upper(), path, operation["operationId"])

    found = collections.defaultdict(lambda: collections.defaultdict(set))
    for arg in sys.argv[2:]:
        client, root = arg.split("=", 1)
        for directory, subdirs, files in os.walk(root):
            subdirs[:] = [d for d in subdirs if d not in SKIP_DIRS]
            for name in files:
                patterns = PATTERNS.get(os.path.splitext(name)[1])
                if not patterns:
                    continue
                full = os.path.join(directory, name)
                with open(full, encoding="utf-8", errors="ignore") as handle:
                    text = handle.read()
                for pattern in patterns:
                    for match in re.finditer(pattern, text):
                        operation = operations.get(match.group(1).lower())
                        if operation:
                            found[operation][client].add(os.path.relpath(full, root))

    out = [
        {
            "method": method,
            "path": path,
            "operationId": operation_id,
            "clients": {client: sorted(files)[:3] for client, files in sorted(clients.items())},
        }
        for (method, path, operation_id), clients in sorted(found.items(), key=lambda kv: (kv[0][1], kv[0][0]))
    ]
    json.dump(out, sys.stdout, indent=1)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main()
