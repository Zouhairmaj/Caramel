#!/usr/bin/env python3
"""Render the menu bar / system tray candy icons from the Kite export.

Source: packaging/tray-icons/kite-menubar-icons.svg, exported from the Kite file
https://kite.new/p/8jxb3pd62kxkr7qc (page MAC, frame "Icônes bonbon — utilisées dans
les menus"). Zouhair's drawing: do not retouch the paths, only colour and compose them.

Output: crates/caramel-server/assets/tray/*.rgba (raw RGBA, loaded with include_bytes!)
- mac-<state>.rgba       70x44 black template images (macOS tints them for the menu bar)
- mac-loading-<n>.rgba   8 frames of the spinning ring (scan / start-up)
- win-<state>.rgba       64x64 colour icons for the Windows notification area
- *-badge-update / *-badge-error variants with a dot (update available / error)

    pip install cairosvg pillow
    python3 packaging/tray-icons/make_tray_icons.py
"""

from __future__ import annotations

import copy
import math
import re
import xml.etree.ElementTree as ET
from io import BytesIO
from pathlib import Path

import cairosvg
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "packaging" / "tray-icons" / "kite-menubar-icons.svg"
OUT = ROOT / "crates" / "caramel-server" / "assets" / "tray"
PREVIEW = ROOT / "packaging" / "tray-icons" / "preview"
SVG_NS = "http://www.w3.org/2000/svg"
ET.register_namespace("", SVG_NS)

ORANGE = "#E25B13"
CREAM = "#FAF5EC"
GREY = "#8C8580"
RED = "#FF6B5E"

# Each icon is a 24.5 x 16 frame; a little room on the right for the badge dot.
FRAME_W, FRAME_H = 25.5, 16.0
MAC_SIZE = (70, 44)
WIN_SIZE = 64
SPIN_FRAMES = 8
RING_CENTER = (12.55, 8.22)  # centre of the loading ring, in the body's own coordinates


def q(tag: str) -> str:
    return f"{{{SVG_NS}}}{tag}"


def load_icons() -> dict[str, ET.Element]:
    root = ET.parse(SRC).getroot()
    icons = {}
    for g in root.iter(q("g")):
        icon_id = g.get("id")
        if icon_id:
            g.attrib.pop("transform", None)  # place every icon at 0,0
            icons[icon_id] = g
    return icons


def wrap(group: ET.Element, extra: list[ET.Element] | None = None) -> bytes:
    svg = ET.Element(
        q("svg"),
        {
            "width": str(FRAME_W),
            "height": str(FRAME_H),
            "viewBox": f"0 0 {FRAME_W} {FRAME_H}",
        },
    )
    svg.append(group)
    for el in extra or []:
        svg.append(el)
    return ET.tostring(svg)


def paths(group: ET.Element) -> list[ET.Element]:
    return [el for el in group.iter() if el.get("data-part")]


def split_body(path: ET.Element) -> tuple[str, str | None]:
    """Body path = candy outline + optional sign (C, triangle, ring) as an even-odd hole."""
    d = path.get("d", "")
    parts = re.split(r"\s(?=M)", d.strip(), maxsplit=1)
    return parts[0], (parts[1] if len(parts) > 1 else None)


def recolor_mono(group: ET.Element, colour: str) -> ET.Element:
    g = copy.deepcopy(group)
    for el in g.iter():
        if el.get("fill", "").upper() == "#FFFFFF":
            el.set("fill", colour)
        if el.get("stroke", "").upper() == "#FFFFFF":
            el.set("stroke", colour)
    return g


def recolor_windows(group: ET.Element, body: str, sign: str) -> ET.Element:
    """Orange candy with a cream sign instead of a see-through hole."""
    g = copy.deepcopy(group)
    for el in paths(g):
        part = el.get("data-part")
        if part in ("wrapper",):
            el.set("fill", body)
        elif part == "body":
            outline, hole = split_body(el)
            el.set("d", outline)
            el.set("fill", body)
            el.attrib.pop("fill-rule", None)
            if hole:
                sign_el = copy.deepcopy(el)
                sign_el.set("d", hole)
                sign_el.set("fill", sign)
                sign_el.set("data-part", "sign")
                parent = find_parent(g, el)
                parent.insert(list(parent).index(el) + 1, sign_el)
        elif part == "outline":
            el.set("fill", body)
            el.set("stroke", body)
        elif part == "sign":
            el.set("fill", sign)
        elif part == "slash":
            el.set("stroke", body)
    return g


def find_parent(root: ET.Element, child: ET.Element) -> ET.Element:
    for parent in root.iter():
        if child in list(parent):
            return parent
    raise ValueError("orphan element")


def rotate_polyline(d: str, angle: float, centre: tuple[float, float]) -> str:
    """Rotate a path made only of M/L/Z commands (the loading ring) around `centre`."""
    rad = math.radians(angle)
    cos, sin = math.cos(rad), math.sin(rad)
    cx, cy = centre

    def turn(m: re.Match) -> str:
        x, y = float(m.group(2)) - cx, float(m.group(3)) - cy
        return f"{m.group(1)}{cx + x * cos - y * sin:.2f} {cy + x * sin + y * cos:.2f}"

    return re.sub(r"([ML])(-?[\d.]+) (-?[\d.]+)", turn, d)


def spin(group: ET.Element, angle: float) -> ET.Element:
    """Loading icon with its ring turned by `angle` degrees (still an even-odd hole)."""
    g = copy.deepcopy(group)
    body = next(el for el in paths(g) if el.get("data-part") == "body")
    outline, ring = split_body(body)
    assert ring, "loading icon has no ring"
    body.set("d", f"{outline} {rotate_polyline(ring, angle, RING_CENTER)}")
    return g


def add_badge(img: Image.Image, colour: tuple[int, int, int, int], knockout: bool) -> Image.Image:
    """Dot at the top right. On macOS (template image) a transparent ring separates it
    from the candy, so it stays readable once the menu bar tints the icon."""
    from PIL import ImageDraw

    img = img.copy()
    w, h = img.size
    scale = w / FRAME_W
    cx, cy, r = 22.6 * scale, (3.0 * scale) + (h - FRAME_H * scale) / 2, 2.7 * scale
    if knockout:
        hole = Image.new("L", img.size, 0)
        gap = 1.3 * scale
        ImageDraw.Draw(hole).ellipse((cx - r - gap, cy - r - gap, cx + r + gap, cy + r + gap), fill=255)
        alpha = img.getchannel("A")
        alpha.paste(0, mask=hole)
        img.putalpha(alpha)
    ImageDraw.Draw(img).ellipse((cx - r, cy - r, cx + r, cy + r), fill=colour)
    return img


def render(svg: bytes, size: tuple[int, int], square: bool = False) -> Image.Image:
    w, h = size
    if square:
        # Fit the 25.5 x 16 frame in a square, centred vertically.
        scale = w / FRAME_W
        png = cairosvg.svg2png(bytestring=svg, output_width=w, output_height=round(FRAME_H * scale))
        img = Image.open(BytesIO(png)).convert("RGBA")
        canvas = Image.new("RGBA", (w, h), (0, 0, 0, 0))
        canvas.paste(img, (0, (h - img.height) // 2), img)
        return canvas
    png = cairosvg.svg2png(bytestring=svg, output_width=w, output_height=h)
    return Image.open(BytesIO(png)).convert("RGBA")


def save(img: Image.Image, name: str) -> None:
    (OUT / f"{name}.rgba").write_bytes(img.tobytes())
    img.save(PREVIEW / f"{name}.png")


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    PREVIEW.mkdir(exist_ok=True)
    icons = load_icons()
    states = ["running", "playing", "loading", "updating", "stopped", "offline"]

    for state in states:
        mono = recolor_mono(icons[state], "#000000")
        save(render(wrap(mono), MAC_SIZE), f"mac-{state}")

        if state == "stopped":
            win = recolor_windows(icons[state], GREY, CREAM)
            for el in win.iter():
                el.attrib.pop("opacity", None)
        else:
            win = recolor_windows(icons[state], ORANGE, CREAM)
        save(render(wrap(win), (WIN_SIZE, WIN_SIZE), square=True), f"win-{state}")

    for n in range(SPIN_FRAMES):
        angle = n * 360 / SPIN_FRAMES
        mono = recolor_mono(spin(icons["loading"], angle), "#000000")
        save(render(wrap(mono), MAC_SIZE), f"mac-loading-{n}")
        win = recolor_windows(spin(icons["loading"], angle), ORANGE, CREAM)
        save(render(wrap(win), (WIN_SIZE, WIN_SIZE), square=True), f"win-loading-{n}")

    for kind, colour in (("update", ORANGE), ("error", RED)):
        rgb = tuple(int(colour[i : i + 2], 16) for i in (1, 3, 5)) + (255,)
        mono = render(wrap(recolor_mono(icons["running"], "#000000")), MAC_SIZE)
        save(add_badge(mono, (0, 0, 0, 255), knockout=True), f"mac-running-badge-{kind}")
        win = render(wrap(recolor_windows(icons["running"], ORANGE, CREAM)), (WIN_SIZE, WIN_SIZE), square=True)
        save(add_badge(win, rgb, knockout=True), f"win-running-badge-{kind}")

    print(f"wrote {len(list(OUT.glob('*.rgba')))} icons to {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
