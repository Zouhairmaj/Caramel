#!/usr/bin/env python3
"""Build packaging/macos/AppIcon.icns from assets/brand/caramel-icon.svg.

The icon follows Apple's macOS grid: the rounded square is 824 px wide, centred on a
1024 px transparent canvas (100 px margin), so it lines up with other apps in the Dock
and Finder. Re-run after changing the SVG:

    pip install cairosvg pillow
    python3 packaging/macos/make-icns.py
"""

from io import BytesIO
from pathlib import Path

import cairosvg
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
SVG = ROOT / "assets" / "brand" / "caramel-icon.svg"
OUT = ROOT / "packaging" / "macos" / "AppIcon.icns"
CANVAS = 1024
BODY = 824


def main() -> None:
    png = cairosvg.svg2png(url=str(SVG), output_width=BODY, output_height=BODY)
    body = Image.open(BytesIO(png)).convert("RGBA")
    canvas = Image.new("RGBA", (CANVAS, CANVAS), (0, 0, 0, 0))
    offset = (CANVAS - BODY) // 2
    canvas.paste(body, (offset, offset), body)
    sizes = [(s, s) for s in (16, 32, 64, 128, 256, 512, 1024)]
    canvas.save(OUT, format="ICNS", sizes=sizes)
    print(f"wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
