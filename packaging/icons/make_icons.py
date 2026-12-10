#!/usr/bin/env python3
"""Build every Caramel app icon from the validated candy (Kite, Branding page, frame
"08 · Icône par OS" (icon per OS), validated by Zouhair on 2026-12-09).

Source: assets/brand/caramel-candy-2048.png, the candy exactly as exported from Kite
(2048 px, transparent). It is Zouhair's drawing: it is only scaled and placed, never
retouched. Rules from the planche:
- the candy box is 82 % of the plate (macOS, iOS, NAS); night plate #141110 by default;
- Windows / Linux: the candy alone, no plate; at 16 px it is zoomed x1.18 so the C reads;
- single-colour versions (menu bar, Android monochrome, Linux symbolic): silhouette with
  the C cut out (the C is the light part of the drawing, found by a threshold).

Outputs (re-run after changing the source):
- packaging/macos/AppIcon.icns            macOS 15 and earlier (824 px squircle in 1024)
- packaging/macos/AppIcon.icon/           Icon Composer source for macOS 26+ (compiled by actool)
- packaging/synology/icons/PACKAGE_ICON*.PNG
- packaging/windows/caramel.ico           embedded in caramel.exe by build.rs
- web/public and site/public              favicons, apple-touch-icon, caramel-icon.png
- assets/brand/platforms/<os>/            ready for later packages (Linux, QNAP, TrueNAS,
                                          Unraid, iOS, Android)

    pip install pillow numpy opencv-python-headless
    python3 packaging/icons/make_icons.py
"""

from __future__ import annotations

import json
import shutil
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageChops, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "assets" / "brand" / "caramel-candy-2048.png"
NIGHT_TOP = (0x2E, 0x26, 0x22)
NIGHT = (0x14, 0x11, 0x10)
CANDY_RATIO = 0.82  # candy box / plate, from the planche (146/178, 108/132)
SMALL_ZOOM = 1.18  # 16 px: candy zoomed so the C stays readable (planche 03 and 08)


# --------------------------------------------------------------------------- source


def load_candy() -> Image.Image:
    img = Image.open(SRC).convert("RGBA")
    assert img.size == (2048, 2048), img.size
    return clean_edges(img)


def clean_edges(img: Image.Image) -> Image.Image:
    """The Kite export keeps a whitish colour in its half-transparent edge pixels (left
    over from the cut-out), which shows as a light hairline on a dark plate. Give those
    pixels the colour of the drawing just inside; the alpha (the shape) is unchanged."""
    a = np.asarray(img).astype(np.float32)
    alpha = a[..., 3]
    solid = (alpha >= 250).astype(np.float32)
    num = cv2.GaussianBlur(a[..., :3] * solid[..., None], (0, 0), 3)
    den = cv2.GaussianBlur(solid, (0, 0), 3)[..., None]
    edge = (alpha < 250)[..., None] & (den > 1e-4)
    rgb = np.where(edge, num / np.maximum(den, 1e-4), a[..., :3])
    out = np.dstack([np.clip(rgb, 0, 255), alpha]).astype(np.uint8)
    return Image.fromarray(out)


def c_mask(candy: Image.Image) -> np.ndarray:
    """The C, as in Kite: grayscale, brightness(0.59), contrast(20). Only the biggest
    light shape is kept, so the small shine spots on the candy are not cut out too."""
    a = np.asarray(candy).astype(np.float32) / 255
    lum = 0.2126 * a[..., 0] + 0.7152 * a[..., 1] + 0.0722 * a[..., 2]
    soft = np.clip((lum * 0.59 - 0.5) * 20 + 0.5, 0, 1) * (a[..., 3] > 0.99)
    n, lab, stats, _ = cv2.connectedComponentsWithStats((soft > 0.5).astype(np.uint8))
    biggest = 1 + int(np.argmax(stats[1:, cv2.CC_STAT_AREA]))
    keep = cv2.dilate((lab == biggest).astype(np.uint8), np.ones((5, 5), np.uint8))
    return soft * keep


def silhouette(candy: Image.Image) -> np.ndarray:
    return np.asarray(candy).astype(np.float32)[..., 3] / 255


def mono_c_cut(candy: Image.Image) -> Image.Image:
    """Black silhouette with the C cut out (alpha only), 2048 px."""
    alpha = silhouette(candy) * (1 - c_mask(candy))
    out = np.zeros((2048, 2048, 4), np.uint8)
    out[..., 3] = np.clip(alpha * 255, 0, 255).astype(np.uint8)
    return Image.fromarray(out)


def tint(img: Image.Image, rgb: tuple[int, int, int]) -> Image.Image:
    out = Image.new("RGBA", img.size, rgb + (0,))
    out.putalpha(img.getchannel("A"))
    return out


# --------------------------------------------------------------------------- drawing


def scaled(img: Image.Image, size: int, zoom: float = 1.0) -> Image.Image:
    """`img` (square box) at `size` px; zoom > 1 enlarges it around the centre and crops."""
    if zoom == 1.0:
        return img.resize((size, size), Image.LANCZOS)
    big = round(size * zoom)
    r = img.resize((big, big), Image.LANCZOS)
    off = (big - size) // 2
    return r.crop((off, off, off + size, off + size))


def squircle_mask(size: int, radius: float, ss: int = 4) -> Image.Image:
    """Rounded square whose corners follow a superellipse (CSS corner-shape: squircle)."""
    n = size * ss
    r = radius * ss
    y, x = np.mgrid[0:n, 0:n].astype(np.float32) + 0.5
    dx = np.maximum(np.maximum(r - x, x - (n - r)), 0) / r
    dy = np.maximum(np.maximum(r - y, y - (n - r)), 0) / r
    inside = (dx**4 + dy**4) <= 1.0
    m = Image.fromarray((inside * 255).astype(np.uint8))
    return m.resize((size, size), Image.LANCZOS)


def round_mask(size: int, radius: float, ss: int = 4) -> Image.Image:
    m = Image.new("L", (size * ss, size * ss), 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, size * ss - 1, size * ss - 1), radius * ss, fill=255)
    return m.resize((size, size), Image.LANCZOS)


def gradient(size: int, top=NIGHT_TOP, bottom=NIGHT) -> Image.Image:
    t = np.linspace(0, 1, size, dtype=np.float32)[:, None]
    rgb = np.array(top, np.float32) * (1 - t) + np.array(bottom, np.float32) * t
    rgb = np.repeat(rgb[:, None, :], size, axis=1)
    return Image.fromarray(np.dstack([rgb, np.full((size, size), 255, np.float32)]).astype(np.uint8))


def plate(
    candy: Image.Image,
    canvas: int,
    plate_size: int,
    radius: float,
    *,
    squircle: bool,
    shadow: tuple[float, float, float] | None,
    highlight: float = 0.0,
    zoom: float = 1.0,
    flat: tuple[int, int, int] | None = None,
) -> Image.Image:
    """Night plate centred on a transparent canvas, the candy box at 82 % of the plate.
    shadow = (offset y, blur radius, opacity) in canvas px."""
    out = Image.new("RGBA", (canvas, canvas), (0, 0, 0, 0))
    mask = squircle_mask(plate_size, radius) if squircle else round_mask(plate_size, radius)
    off = (canvas - plate_size) // 2
    if shadow:
        dy, blur, opacity = shadow
        sh = Image.new("L", (canvas, canvas), 0)
        sh.paste(mask, (off, off + round(dy)))
        sh = sh.filter(ImageFilter.GaussianBlur(blur))
        sh = sh.point(lambda v: round(v * opacity))
        black = Image.new("RGBA", (canvas, canvas), (0, 0, 0, 0))
        black.putalpha(sh)
        out.alpha_composite(black)
    body = gradient(plate_size) if flat is None else Image.new("RGBA", (plate_size,) * 2, flat + (255,))
    if highlight:
        # inset 0 1px 0 rgba(255,255,255,0.18): a thin light line along the top edge.
        line = max(1, round(plate_size / 178))
        inner = Image.new("L", (plate_size, plate_size), 0)
        inner.paste(mask, (0, line))
        edge = ImageChops.subtract(mask, inner).point(lambda v: round(v * highlight))
        white = Image.new("RGBA", (plate_size,) * 2, (255, 255, 255, 0))
        white.putalpha(edge)
        body.alpha_composite(white)
    body.putalpha(mask)
    out.alpha_composite(body, (off, off))
    box = round(plate_size * CANDY_RATIO)
    c = scaled(candy, box, zoom)
    bo = (canvas - box) // 2
    layer = Image.new("RGBA", (canvas, canvas), (0, 0, 0, 0))
    layer.alpha_composite(c, (bo, bo))
    layer.putalpha(ImageChops.multiply(layer.getchannel("A"), _canvas_mask(mask, canvas, off)))
    out.alpha_composite(layer)
    return out


def _canvas_mask(mask: Image.Image, canvas: int, off: int) -> Image.Image:
    m = Image.new("L", (canvas, canvas), 0)
    m.paste(mask, (off, off))
    return m


def candy_alone(candy: Image.Image, size: int, *, shadow: bool = False) -> Image.Image:
    """Windows / Linux: the candy alone, zoomed x1.18 at 16 px."""
    zoom = SMALL_ZOOM if size <= 16 else 1.0
    c = scaled(candy, size, zoom)
    if not shadow or size < 32:
        return c
    # Linux (Adwaita): drop-shadow(0 10px 6px rgba(0,0,0,.5)) on a 200 px candy.
    k = size / 200
    sh = Image.new("RGBA", c.size, (0, 0, 0, 0))
    a = c.getchannel("A").point(lambda v: round(v * 0.5))
    sh.putalpha(a)
    sh = sh.filter(ImageFilter.GaussianBlur(max(1, 6 * k / 2)))
    out = Image.new("RGBA", c.size, (0, 0, 0, 0))
    out.alpha_composite(sh, (0, round(10 * k)) if round(10 * k) < size else (0, 0))
    out.alpha_composite(c)
    return out


def save_gif(img: Image.Image, path: Path) -> None:
    """GIF has 1-bit transparency: palette of 255 colours + index 255 for the background."""
    alpha = img.getchannel("A")
    pal = img.convert("RGB").quantize(colors=255, method=Image.Quantize.MEDIANCUT)
    pal.paste(255, mask=alpha.point(lambda v: 255 if v < 128 else 0))
    path.parent.mkdir(parents=True, exist_ok=True)
    pal.save(path, transparency=255, optimize=False)


def save_png(img: Image.Image, path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    img.save(path, optimize=True)


# --------------------------------------------------------------------------- targets


def macos(candy: Image.Image) -> None:
    out = ROOT / "packaging" / "macos"
    # .icns (macOS 15 and earlier): 824 px squircle in 1024 (Apple grid), plate as in Kite.
    def mac_icon(size: int) -> Image.Image:
        k = size / 1024
        return plate(
            candy,
            size,
            round(824 * k),
            824 * k * 50 / 178,
            squircle=True,
            shadow=(12 * k, 14 * k, 0.5) if size >= 32 else None,
            highlight=0.18 if size >= 64 else 0.0,
            zoom=SMALL_ZOOM if size <= 16 else 1.0,
        )

    sizes = [16, 32, 64, 128, 256, 512, 1024]
    frames = {s: mac_icon(s) for s in sizes}
    big = frames[1024]
    write_icns(out / "AppIcon.icns", frames)
    save_png(big, out / "preview" / "AppIcon-1024.png")
    for s in (16, 32, 64, 128):
        save_png(frames[s], out / "preview" / f"AppIcon-{s}.png")

    # Icon Composer (macOS 26+): full-bleed 1024 square layers, no corners or shadow; the
    # system adds the shape, shadow and glass. Background = the night gradient as a fill.
    icon = out / "AppIcon.icon"
    if icon.exists():
        shutil.rmtree(icon)
    (icon / "Assets").mkdir(parents=True)
    layer = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
    box = round(1024 * CANDY_RATIO)
    layer.alpha_composite(scaled(candy, box), ((1024 - box) // 2,) * 2)
    save_png(layer, icon / "Assets" / "candy.png")

    def srgb(rgb):
        return "srgb:" + ",".join(f"{v / 255:.5f}" for v in rgb) + ",1.00000"

    (icon / "icon.json").write_text(
        json.dumps(
            {
                "fill": {"linear-gradient": [srgb(NIGHT_TOP), srgb(NIGHT)]},
                "groups": [
                    {
                        "layers": [{"image-name": "candy.png", "name": "candy"}],
                        # No glass highlight: it draws a dark ring around the candy and
                        # dulls its colours (checked with ictool on Xcode 27.2).
                        "specular": False,
                        "shadow": {"kind": "neutral", "opacity": 0.5},
                        "translucency": {"enabled": False, "value": 0.5},
                    }
                ],
                "supported-platforms": {"squares": "shared"},
            },
            indent=2,
        )
        + "\n"
    )


# Every slot iconutil writes for an .iconset (16 to 512 @1x and @2x), as PNG.
ICNS_TYPES = [
    (b"icp4", 16), (b"ic11", 32),  # 16, 16@2x
    (b"icp5", 32), (b"ic12", 64),  # 32, 32@2x
    (b"ic07", 128), (b"ic13", 256),  # 128, 128@2x
    (b"ic08", 256), (b"ic14", 512),  # 256, 256@2x
    (b"ic09", 512), (b"ic10", 1024),  # 512, 512@2x
]


def write_icns(path: Path, frames: dict[int, Image.Image]) -> None:
    """Pillow leaves out 16 and 32 px @1x; write the container ourselves."""
    import io
    import struct

    chunks = b""
    for kind, size in ICNS_TYPES:
        buf = io.BytesIO()
        frames[size].save(buf, format="PNG", optimize=True)
        data = buf.getvalue()
        chunks += kind + struct.pack(">I", len(data) + 8) + data
    path.write_bytes(b"icns" + struct.pack(">I", len(chunks) + 8) + chunks)


def synology(candy: Image.Image) -> None:
    out = ROOT / "packaging" / "synology" / "icons"
    for size, name in ((72, "PACKAGE_ICON.PNG"), (256, "PACKAGE_ICON_256.PNG")):
        # Plate 132 px, corners 30, shadow 0 8px 18px .4 in a 132 px tile: the plate fills
        # the icon (Package Center shows it as is), with a small margin for the shadow.
        p = round(size * 0.94)
        k = p / 132
        img = plate(candy, size, p, 30 * k, squircle=False, shadow=(2 * k, 3 * k, 0.35))
        save_png(img, out / name)


def windows(candy: Image.Image) -> None:
    out = ROOT / "packaging" / "windows"
    sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
    frames = [candy_alone(candy, s) for s in sizes]
    out.mkdir(parents=True, exist_ok=True)
    frames[-1].save(out / "caramel.ico", format="ICO", sizes=[(s, s) for s in sizes], append_images=frames[:-1])
    for s, f in zip(sizes, frames):
        if s in (16, 24, 32, 48, 256):
            save_png(f, out / "preview" / f"caramel-{s}.png")


def web(candy: Image.Image) -> None:
    def tile(size: int) -> Image.Image:
        # Same tile as before (night rounded square, full bleed), new candy at 82 %.
        return plate(candy, size, size, size * 30 / 132, squircle=False, shadow=None,
                     zoom=SMALL_ZOOM if size <= 16 else 1.0)

    # apple-touch-icon: iOS adds its own corners, so a full square without corners.
    touch = plate(candy, 180, 180, 0.001, squircle=False, shadow=None)
    for folder in (ROOT / "web" / "public", ROOT / "site" / "public"):
        save_png(tile(16), folder / "favicon-16.png")
        save_png(tile(32), folder / "favicon-32.png")
        save_png(tile(192), folder / "favicon.png")
        save_png(tile(256), folder / "caramel-icon.png")
        save_png(touch, folder / "apple-touch-icon.png")


def later_platforms(candy: Image.Image, mono: Image.Image) -> None:
    base = ROOT / "assets" / "brand" / "platforms"
    if base.exists():
        shutil.rmtree(base)

    # Linux (GNOME / freedesktop hicolor): the candy alone with a soft shadow + symbolic.
    for s in (16, 24, 32, 48, 64, 128, 256, 512):
        save_png(candy_alone(candy, s, shadow=True), base / "linux" / "hicolor" / f"{s}x{s}" / "apps" / "video.caramel.Caramel.png")
    for s in (16, 24, 32):
        save_png(scaled(mono, s, SMALL_ZOOM if s <= 16 else 1.0), base / "linux" / "symbolic" / f"video.caramel.Caramel-symbolic-{s}.png")

    def nas_plate(size: int, grey: bool = False) -> Image.Image:
        p = round(size * 0.94)
        k = p / 132
        img = plate(candy, size, p, 30 * k, squircle=False, shadow=(2 * k, 3 * k, 0.35))
        if grey:
            g = img.convert("LA").convert("RGBA")
            g.putalpha(img.getchannel("A"))
            img = g
        return img

    # QNAP: <name>.gif (64), <name>_80.gif, <name>_gray.gif (stopped) in the .qpkg.
    for name, size, grey in (("caramel", 64, False), ("caramel_80", 80, False), ("caramel_gray", 64, True)):
        img = nas_plate(size, grey)
        save_png(img, base / "qnap" / f"{name}.png")
        save_gif(img, base / "qnap" / f"{name}.gif")
    # TrueNAS (icon_url in the app catalogue) and Unraid (Docker template, 256 px).
    save_png(nas_plate(512), base / "truenas" / "caramel-512.png")
    save_png(nas_plate(256), base / "unraid" / "caramel-256.png")

    # iOS / iPadOS: 1024 square without corners, night by default; dark and tinted.
    full = plate(candy, 1024, 1024, 0.001, squircle=False, shadow=None)
    save_png(full.convert("RGB"), base / "ios" / "AppIcon-1024.png")
    dark = Image.new("RGBA", (1024, 1024), (0, 0, 0, 255))
    box = round(1024 * CANDY_RATIO)
    dimmed = Image.eval(scaled(candy, box).convert("RGB"), lambda v: round(v * 0.82)).convert("RGBA")
    dimmed.putalpha(scaled(candy, box).getchannel("A"))
    dark.alpha_composite(dimmed, ((1024 - box) // 2,) * 2)
    save_png(dark.convert("RGB"), base / "ios" / "AppIcon-1024-dark.png")
    tinted = Image.new("RGBA", (1024, 1024), (0, 0, 0, 255))
    grey = scaled(candy, box).convert("LA").convert("RGBA")
    grey.putalpha(scaled(candy, box).getchannel("A"))
    tinted.alpha_composite(grey, ((1024 - box) // 2,) * 2)
    save_png(tinted.convert("RGB"), base / "ios" / "AppIcon-1024-tinted.png")

    # Android adaptive icon (xxxhdpi, 108 dp = 432 px): candy box 94/118 of the layer so it
    # sits in the 66 dp safe zone; night background layer; monochrome with the C cut out.
    a = base / "android"
    box = round(432 * 94 / 118)
    fg = Image.new("RGBA", (432, 432), (0, 0, 0, 0))
    fg.alpha_composite(scaled(candy, box), ((432 - box) // 2,) * 2)
    save_png(fg, a / "ic_launcher_foreground.png")
    save_png(Image.new("RGB", (432, 432), NIGHT), a / "ic_launcher_background.png")
    mono_layer = Image.new("RGBA", (432, 432), (0, 0, 0, 0))
    mono_layer.alpha_composite(tint(scaled(mono, box), (255, 255, 255)), ((432 - box) // 2,) * 2)
    save_png(mono_layer, a / "ic_launcher_monochrome.png")
    save_png(full.resize((512, 512), Image.LANCZOS).convert("RGB"), a / "play-store-512.png")

    (base / "README.md").write_text(
        "# Icons ready for future packages\n\n"
        "Built by `packaging/icons/make_icons.py` from `assets/brand/caramel-candy-2048.png`\n"
        "(Kite board \"08 · Icon per OS\"). No package exists yet for these platforms.\n\n"
        "- `linux/`: hicolor 16 to 512 px (candy alone, soft shadow) and symbolic 16/24/32 (hollow C).\n"
        "- `qnap/`: `caramel.gif` 64, `caramel_80.gif`, `caramel_gray.gif` (Caramel stopped), plus the PNGs.\n"
        "- `truenas/`: PNG 512 for `icon_url`.\n"
        "- `unraid/`: PNG 256 for the Icon field of the Docker template.\n"
        "- `ios/`: 1024 without corners (default night, dark, tinted). The real rendering is set in Icon Composer.\n"
        "- `android/`: 108 dp adaptive icon in xxxhdpi (foreground, night background, hollow C monochrome) + Play Store 512.\n"
    )


def main() -> None:
    candy = load_candy()
    mono = mono_c_cut(candy)
    macos(candy)
    synology(candy)
    windows(candy)
    web(candy)
    later_platforms(candy, mono)
    print("icons written")


if __name__ == "__main__":
    main()
