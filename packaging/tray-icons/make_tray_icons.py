#!/usr/bin/env python3
"""Render the menu bar / system tray icons from the validated candy.

Candy: assets/brand/caramel-candy-2048.png (Kite, Branding page, frame "08 · Icône par
OS" (icon per OS), approved on 2026-12-09). It is the reference drawing: only scaled and placed.
- macOS: black template images, the candy silhouette with the C cut out (as the
  single-colour versions of the planche: the C is the light part of the drawing).
- Windows: the candy itself, in colour.

The state signs (play triangle, loading ring, update arrow, offline slash) come from the
previous menu bar drawing, packaging/tray-icons/kite-menubar-icons.svg (Kite page MAC,
frame 9.0), moved onto the new candy's C.

Output: crates/caramel-server/assets/tray/*.rgba (raw RGBA, loaded with include_bytes!)
- mac-<state>.rgba       70x44 black template images (macOS tints them for the menu bar)
- mac-loading-<n>.rgba   8 frames of the spinning ring (scan / start-up)
- win-<state>.rgba       64x64 colour icons for the Windows notification area
- *-badge-update / *-badge-error variants with a dot (update available / error)

    pip install cairosvg pillow numpy opencv-python-headless
    python3 packaging/tray-icons/make_tray_icons.py
"""

from __future__ import annotations

import copy
import math
import re
import sys
import xml.etree.ElementTree as ET
from io import BytesIO
from pathlib import Path

import cairosvg
import cv2
import numpy as np
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "packaging" / "icons"))
import make_icons  # noqa: E402  (same folder layout, shared C detection)

SIGNS = ROOT / "packaging" / "tray-icons" / "kite-menubar-icons.svg"
OUT = ROOT / "crates" / "caramel-server" / "assets" / "tray"
PREVIEW = ROOT / "packaging" / "tray-icons" / "preview"
SVG_NS = "http://www.w3.org/2000/svg"
ET.register_namespace("", SVG_NS)

ORANGE = (0xE2, 0x5B, 0x13)
CREAM = (0xFA, 0xF5, 0xEC)
RED = (0xFF, 0x6B, 0x5E)

# The icon frame of the previous drawing, in its own units (kept so the badge dot and the
# image sizes do not move): 25.5 x 16, candy on the full height.
FRAME_W, FRAME_H = 25.5, 16.0
S = 100  # working resolution: px per frame unit
MAC_SIZE = (70, 44)
WIN_SIZE = 64
SPIN_FRAMES = 8
OLD_RING_CENTER = (12.55, 8.22)
STOPPED_OPACITY = 0.38  # as the previous "stopped" icon


def q(tag: str) -> str:
    return f"{{{SVG_NS}}}{tag}"


# --------------------------------------------------------------------------- new candy


class Candy:
    """The candy placed in the 25.5 x 16 frame at S px per unit (2550 x 1600)."""

    def __init__(self) -> None:
        src = make_icons.load_candy()
        a = np.asarray(src)[..., 3]
        ys, xs = np.where(a > 128)
        x0, x1, y0, y1 = xs.min(), xs.max() + 1, ys.min(), ys.max() + 1
        # Candy on the frame's height (0.05 .. 15.95), centred where the old one was.
        units = (FRAME_H - 0.1) / (y1 - y0)  # frame units per source px
        scale = units * S
        size = round(2048 * scale)
        big = src.resize((size, size), Image.LANCZOS)
        cx_src = (x0 + x1) / 2
        ox = round(13.11 * S - cx_src * scale)
        oy = round(0.05 * S - y0 * scale)
        self.rgba = Image.new("RGBA", (round(FRAME_W * S), round(FRAME_H * S)), (0, 0, 0, 0))
        self.rgba.alpha_composite(_crop_paste(big, ox, oy, self.rgba.size))
        cm = make_icons.c_mask(src)
        cm_img = Image.fromarray((cm * 255).astype(np.uint8)).resize((size, size), Image.LANCZOS)
        cm_canvas = Image.new("L", self.rgba.size, 0)
        cm_canvas.paste(_crop_paste_l(cm_img, ox, oy, self.rgba.size))
        self.c = np.asarray(cm_canvas).astype(np.float32) / 255
        self.alpha = np.asarray(self.rgba).astype(np.float32)[..., 3] / 255
        ys, xs = np.where(self.c > 0.5)
        self.c_centre = (xs.mean() / S, ys.mean() / S)
        # Body = the round part, without the wrappers (a wide opening removes them).
        k = int(3.9 * S)
        disk = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (2 * k + 1, 2 * k + 1))
        body = cv2.morphologyEx((self.alpha > 0.5).astype(np.uint8), cv2.MORPH_OPEN, disk)
        self.body = body.astype(np.float32)
        self._plain = None

    def plain(self) -> Image.Image:
        """The candy in colour without its C (filled from the surrounding orange)."""
        if self._plain is None:
            rgb = np.asarray(self.rgba.convert("RGB")).astype(np.float32)
            # The C and its drop shadow (down and to the right of it).
            c = (self.c > 0.2).astype(np.uint8)
            hole = cv2.dilate(c, np.ones((121, 121), np.uint8))
            hole = np.maximum(hole, np.roll(np.roll(hole, 45, axis=0), 30, axis=1))
            # Fill it with the orange around it: normalised blur of the body outside the hole.
            w = (self.body * (1 - hole)).astype(np.float32)
            sigma = 70
            num = cv2.GaussianBlur(rgb * w[..., None], (0, 0), sigma)
            den = cv2.GaussianBlur(w, (0, 0), sigma)[..., None]
            fill = num / np.maximum(den, 1e-3)
            m = cv2.GaussianBlur(hole.astype(np.float32), (0, 0), 14)[..., None] * self.body[..., None]
            out = np.clip(rgb * (1 - m) + fill * m, 0, 255).astype(np.uint8)
            img = Image.fromarray(out).convert("RGBA")
            img.putalpha(self.rgba.getchannel("A"))
            self._plain = img
        return self._plain


def _crop_paste(img: Image.Image, ox: int, oy: int, size: tuple[int, int]) -> Image.Image:
    out = Image.new("RGBA", size, (0, 0, 0, 0))
    out.paste(img, (ox, oy))
    return out


def _crop_paste_l(img: Image.Image, ox: int, oy: int, size: tuple[int, int]) -> Image.Image:
    out = Image.new("L", size, 0)
    out.paste(img, (ox, oy))
    return out


# --------------------------------------------------------------------------- old signs


def load_old() -> dict[str, ET.Element]:
    root = ET.parse(SIGNS).getroot()
    icons = {}
    for g in root.iter(q("g")):
        icon_id = g.get("id")
        if icon_id:
            g.attrib.pop("transform", None)
            icons[icon_id] = g
    return icons


def parts(group: ET.Element) -> list[ET.Element]:
    return [el for el in group.iter() if el.get("data-part")]


def split_body(path: ET.Element) -> tuple[str, str | None]:
    d = path.get("d", "")
    pieces = re.split(r"\s(?=M)", d.strip(), maxsplit=1)
    return pieces[0], (pieces[1] if len(pieces) > 1 else None)


def rotate_polyline(d: str, angle: float, centre: tuple[float, float]) -> str:
    rad = math.radians(angle)
    cos, sin = math.cos(rad), math.sin(rad)
    cx, cy = centre

    def turn(m: re.Match) -> str:
        x, y = float(m.group(2)) - cx, float(m.group(3)) - cy
        return f"{m.group(1)}{cx + x * cos - y * sin:.2f} {cy + x * sin + y * cos:.2f}"

    return re.sub(r"([ML])(-?[\d.]+) (-?[\d.]+)", turn, d)


def raster(d: str, shift: tuple[float, float], stroke: float | None = None) -> np.ndarray:
    """One path of the old drawing as a mask at S px/unit, moved by `shift` units."""
    style = f'fill="none" stroke="#000" stroke-width="{stroke}"' if stroke else 'fill="#000"'
    svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{FRAME_W * S}" height="{FRAME_H * S}" '
        f'viewBox="0 0 {FRAME_W} {FRAME_H}"><g transform="translate({shift[0]} {shift[1]})">'
        f'<path d="{d}" {style}/></g></svg>'
    )
    png = cairosvg.svg2png(bytestring=svg.encode())
    return np.asarray(Image.open(BytesIO(png)).convert("RGBA")).astype(np.float32)[..., 3] / 255


def old_hole(icons: dict[str, ET.Element], state: str) -> str:
    body = next(el for el in parts(icons[state]) if el.get("data-part") == "body")
    _, hole = split_body(body)
    assert hole, state
    return hole


def old_c_centre(icons: dict[str, ET.Element]) -> tuple[float, float]:
    m = raster(old_hole(icons, "running"), (0, 0))
    ys, xs = np.where(m > 0.5)
    return xs.mean() / S, ys.mean() / S


# --------------------------------------------------------------------------- compose


def mac_image(alpha: np.ndarray) -> Image.Image:
    a = np.clip(alpha * 255, 0, 255).astype(np.uint8)
    img = Image.fromarray(np.dstack([np.zeros_like(a)] * 3 + [a]))
    return img.resize(MAC_SIZE, Image.LANCZOS)


def win_image(img: Image.Image) -> Image.Image:
    w = WIN_SIZE
    h = round(FRAME_H * w / FRAME_W)
    small = img.resize((w, h), Image.LANCZOS)
    canvas = Image.new("RGBA", (w, w), (0, 0, 0, 0))
    canvas.alpha_composite(small, (0, (w - h) // 2))
    return canvas


def paint(img: Image.Image, mask: np.ndarray, rgb: tuple[int, int, int]) -> Image.Image:
    out = img.copy()
    layer = Image.new("RGBA", img.size, rgb + (0,))
    layer.putalpha(Image.fromarray(np.clip(mask * 255, 0, 255).astype(np.uint8)))
    out.alpha_composite(layer)
    return out


def cut(img: Image.Image, mask: np.ndarray) -> Image.Image:
    out = img.copy()
    a = np.asarray(out.getchannel("A")).astype(np.float32) * (1 - np.clip(mask, 0, 1))
    out.putalpha(Image.fromarray(a.astype(np.uint8)))
    return out


def slash_masks(shift: tuple[float, float]) -> tuple[np.ndarray, np.ndarray]:
    """The offline slash of the old drawing (line 5.5,15.6 -> 20,0.4, 1.4 wide) and the
    gap cut on both sides so it reads against the candy."""
    w, h = round(FRAME_W * S), round(FRAME_H * S)
    p0 = ((5.5 + shift[0]) * S, (15.6 + shift[1]) * S)
    p1 = ((20 + shift[0]) * S, (0.4 + shift[1]) * S)

    def line(width: float) -> np.ndarray:
        m = Image.new("L", (w, h), 0)
        d = ImageDraw.Draw(m)
        r = width * S / 2
        d.line([p0, p1], fill=255, width=round(width * S))
        for p in (p0, p1):
            d.ellipse((p[0] - r, p[1] - r, p[0] + r, p[1] + r), fill=255)
        return np.asarray(m).astype(np.float32) / 255

    bar = line(1.4)
    gap = np.clip(line(1.4 + 2 * 0.8) - bar, 0, 1)
    return bar, gap


def add_badge(img: Image.Image, colour: tuple[int, int, int, int], knockout: bool) -> Image.Image:
    """Dot at the top right. On macOS (template image) a transparent ring separates it
    from the candy, so it stays readable once the menu bar tints the icon."""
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


def save(img: Image.Image, name: str) -> None:
    (OUT / f"{name}.rgba").write_bytes(img.tobytes())
    img.save(PREVIEW / f"{name}.png")


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    PREVIEW.mkdir(exist_ok=True)
    candy = Candy()
    icons = load_old()
    oc = old_c_centre(icons)
    shift = (candy.c_centre[0] - oc[0], candy.c_centre[1] - oc[1])
    sil, body = candy.alpha, candy.body

    def sign(state: str, angle: float = 0.0) -> np.ndarray:
        d = old_hole(icons, state)
        if angle:
            d = rotate_polyline(d, angle, OLD_RING_CENTER)
        return raster(d, shift) * body

    # Updating: the body as an outline (old stroke 1.3) around the arrow.
    upd = next(el for el in parts(icons["updating"]) if el.get("data-part") == "sign")
    arrow = raster(upd.get("d", ""), shift) * body
    ring_in = cv2.erode(body, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (131, 131)))
    bar, gap = slash_masks(shift)

    mac = {
        "running": sil * (1 - candy.c),
        "playing": sil * (1 - sign("playing")),
        "loading": sil * (1 - sign("loading")),
        "updating": np.clip(sil * (1 - ring_in) + arrow, 0, 1),
        "stopped": sil * (1 - candy.c) * STOPPED_OPACITY,
        "offline": np.clip(sil * (1 - candy.c) * (1 - gap) * (1 - bar) + bar * sil, 0, 1),
    }
    plain = candy.plain()
    real = candy.rgba
    grey = real.convert("LA").convert("RGBA")
    grey = Image.eval(grey, lambda v: v)  # keep
    g = np.asarray(grey).astype(np.float32)
    g[..., :3] = g[..., :3] * 0.55 + 140 * 0.45  # flat, light grey like before (#8C8580)
    grey = Image.fromarray(g.astype(np.uint8))
    grey.putalpha(real.getchannel("A"))
    win = {
        "running": real,
        "playing": paint(plain, sign("playing"), CREAM),
        "loading": paint(plain, sign("loading"), CREAM),
        "updating": paint(plain, arrow, CREAM),
        "stopped": grey,
        "offline": paint(cut(real, gap), bar * sil, ORANGE),
    }
    for state in mac:
        save(mac_image(mac[state]), f"mac-{state}")
        save(win_image(win[state]), f"win-{state}")

    for n in range(SPIN_FRAMES):
        angle = n * 360 / SPIN_FRAMES
        ring = sign("loading", angle)
        save(mac_image(sil * (1 - ring)), f"mac-loading-{n}")
        save(win_image(paint(plain, ring, CREAM)), f"win-loading-{n}")

    for kind, colour in (("update", ORANGE), ("error", RED)):
        save(add_badge(mac_image(mac["running"]), (0, 0, 0, 255), knockout=True), f"mac-running-badge-{kind}")
        save(add_badge(win_image(real), colour + (255,), knockout=True), f"win-running-badge-{kind}")

    print(f"wrote {len(list(OUT.glob('*.rgba')))} icons to {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
