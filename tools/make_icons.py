#!/usr/bin/env python3
"""Draw Lattice's app/tray icons (enabled + disabled) as multi-size .ico files.

Geometry is snapped to the target pixel grid at every size, then drawn 4x
supersampled, so the 16 px tray icon stays crisp instead of blurring.
"""
from pathlib import Path
from PIL import Image, ImageDraw

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SS = 4
OUT = Path(__file__).resolve().parent.parent / "res"


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def draw(size, top, bottom, tile):
    s = size * SS
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))

    # Diagonal gradient background.
    grad = Image.new("RGBA", (s, s))
    px = grad.load()
    for y in range(s):
        for x in range(s):
            t = (x + y) / (2 * (s - 1))
            px[x, y] = (*lerp(top, bottom, t), 255)
    mask = Image.new("L", (s, s), 0)
    margin = 0 if size <= 20 else round(size / 32) * SS
    radius = max(2, round(size * 0.22)) * SS
    ImageDraw.Draw(mask).rounded_rectangle(
        (margin, margin, s - 1 - margin, s - 1 - margin), radius=radius, fill=255)
    img.paste(grad, (0, 0), mask)

    # Tiles: a tall master on the left, two stacked on the right. Snap to whole pixels.
    pad = max(3, round(size * 0.22))
    gap = max(1, round(size * 0.07))
    inner = size - 2 * pad
    mid = pad + round(inner * 0.55)
    half = pad + (inner - gap) // 2
    tr = max(1, round(size * 0.05)) * SS
    d = ImageDraw.Draw(img)
    rects = [
        (pad, pad, mid - gap, size - pad),
        (mid, pad, size - pad, half),
        (mid, half + gap, size - pad, size - pad),
    ]
    for i, (x0, y0, x1, y1) in enumerate(rects):
        alpha = 255 if i == 0 else 205
        d.rounded_rectangle((x0 * SS, y0 * SS, x1 * SS - 1, y1 * SS - 1),
                            radius=tr if size >= 24 else 0, fill=(*tile, alpha))
    return img.resize((size, size), Image.LANCZOS)


def build(name, top, bottom, tile):
    imgs = [draw(sz, top, bottom, tile) for sz in SIZES]
    imgs[-1].save(OUT / name, format="ICO", sizes=[(s, s) for s in SIZES],
                  append_images=imgs[:-1])
    imgs[-1].save(OUT / name.replace(".ico", ".png"))


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    build("lattice.ico", (99, 102, 241), (168, 85, 247), (255, 255, 255))
    build("lattice-off.ico", (113, 113, 122), (82, 82, 91), (228, 228, 231))
    print("icons written to", OUT)
