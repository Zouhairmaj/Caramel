#!/usr/bin/env python3
"""Size of an OCI image layout: what a pull downloads (gzip layers) and what it unpacks to.

Usage: measure-images.py <label> <oci-layout-dir>
"""
import json
import pathlib
import subprocess
import sys


def blob(root: pathlib.Path, digest: str) -> pathlib.Path:
    algorithm, value = digest.split(":", 1)
    return root / "blobs" / algorithm / value


def main() -> None:
    label, root = sys.argv[1], pathlib.Path(sys.argv[2])
    manifest = json.loads((root / "index.json").read_text())["manifests"][0]
    document = json.loads(blob(root, manifest["digest"]).read_text())
    if "manifests" in document:  # an index around one image
        images = [m for m in document["manifests"] if m.get("platform", {}).get("os") != "unknown"]
        document = json.loads(blob(root, images[0]["digest"]).read_text())
    downloaded = unpacked = 0
    for layer in document["layers"]:
        downloaded += layer["size"]
        tool = "zstd" if "zstd" in layer["mediaType"] else "gzip"
        with subprocess.Popen([tool, "-dc", blob(root, layer["digest"])], stdout=subprocess.PIPE) as process:
            while chunk := process.stdout.read(1 << 20):
                unpacked += len(chunk)
        if process.returncode != 0:
            raise SystemExit(f"{label}: cannot unpack a {layer['mediaType']} layer")
    print(f"| {label} | {downloaded / 1e6:.0f} MB | {unpacked / 1e6:.0f} MB |")


main()
