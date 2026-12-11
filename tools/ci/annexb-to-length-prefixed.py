#!/usr/bin/env python3
"""Turns an Annex B H.264/HEVC stream (start codes) into the seed format of the
`bitstream` fuzz target (CAR-250): one byte that picks the NAL length size (2 -> 4 bytes),
then every NAL unit with a 4-byte big-endian length, as MP4 and MKV store them.

Usage: annexb-to-length-prefixed.py <in.hevc> <out.bin>
"""

import re
import struct
import sys


def nal_units(data: bytes) -> list[bytes]:
    # Split on 00 00 01 (a 4-byte start code 00 00 00 01 leaves a trailing zero, removed).
    parts = re.split(b"\x00\x00\x01", data)
    return [p.rstrip(b"\x00") for p in parts[1:] if p.rstrip(b"\x00")]


def main() -> None:
    src, dst = sys.argv[1], sys.argv[2]
    with open(src, "rb") as f:
        nals = nal_units(f.read())
    if not nals:
        sys.exit(f"no NAL unit found in {src}")
    out = bytearray(b"\x02")
    for nal in nals:
        out += struct.pack(">I", len(nal)) + nal
    with open(dst, "wb") as f:
        f.write(out)
    print(f"{dst}: {len(nals)} NAL units, {len(out)} bytes")


if __name__ == "__main__":
    main()
