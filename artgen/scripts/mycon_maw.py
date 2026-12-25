#!/usr/bin/env python3
"""Paint the Podship's muzzle onto its HD frames, so its front reads at a glance.

The rendered hull has its opening edge-on to the camera. This draws a dark
mouth with a metal lip and a deep blue plasma glow on the nose of every
rotation. Run once on freshly rendered frames:
    python3 artgen/scripts/mycon_maw.py [SRC_DIR] [DST_DIR]
"""
import math, sys
from pathlib import Path
import numpy as np
from PIL import Image

src = Path(sys.argv[1] if len(sys.argv) > 1 else "assets/ships_hd/mycpo")
dst = Path(sys.argv[2] if len(sys.argv) > 2 else src)
SS = 4
FWD, HALF_W, HALF_D = 53.0, 35.0, 21.0  # mouth centre and half axes, HD pixels


def smooth(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


for i in range(64):
    im = Image.open(src / f"r{i:02}.png").convert("RGBA")
    n = im.width
    base = np.asarray(im.resize((n * SS, n * SS), Image.LANCZOS), float) / 255
    yy, xx = np.mgrid[0:n * SS, 0:n * SS]
    x = (xx + 0.5) / SS - n / 2
    y = n / 2 - (yy + 0.5) / SS
    a = i * math.tau / 64  # clockwise from north
    f = x * math.sin(a) + y * math.cos(a) - FWD
    s = x * math.cos(a) - y * math.sin(a)
    u, v = s / HALF_W, f / HALF_D
    r = np.hypot(u, v)
    rgb, alpha = base[..., :3].copy(), base[..., 3]

    def over(col, k):
        global rgb
        rgb = rgb * (1 - k[..., None]) + col * k[..., None]

    # Shadow on the hull round the lip, then the lip, lit from the top left.
    over(np.array([0.05, 0.05, 0.06]), 0.55 * smooth(1.32, 1.02, r))
    nx = np.sin(a) * v / HALF_D + np.cos(a) * u / HALF_W
    ny = np.cos(a) * v / HALF_D - np.sin(a) * u / HALF_W
    ln = np.hypot(nx, ny) + 1e-9
    lit = (nx * -0.5 + ny * 0.86) / ln
    tube = np.clip(1 - ((r - 0.98) / 0.15) ** 2, 0, 1) ** 0.5
    shade = 0.27 + 0.24 * lit * np.sign(r - 0.98) + 0.2 * tube
    over(np.stack([shade, shade * 0.99, shade * 1.03], -1), smooth(1.14, 1.08, r))
    # The hole: black at the rim, plasma glowing far down.
    hole = smooth(0.9, 0.82, r)
    deep = np.exp(-((u / 0.42) ** 2 + ((v + 0.12) / 0.42) ** 2))
    core = np.exp(-((u / 0.2) ** 2 + ((v + 0.12) / 0.2) ** 2))
    inside = np.stack([0.01 + 0.07 * deep + 0.10 * core,
                       0.01 + 0.17 * deep + 0.22 * core,
                       0.02 + 0.50 * deep + 0.30 * core], -1)
    over(np.clip(inside, 0, 1), hole)
    alpha = np.maximum(alpha, smooth(1.14, 1.08, r) * (np.abs(x) < n / 2 - 1) * (np.abs(y) < n / 2 - 1))
    out = np.dstack([np.clip(rgb, 0, 1), alpha])
    out = Image.fromarray((out * 255 + 0.5).astype("uint8"), "RGBA").resize((n, n), Image.LANCZOS)
    out.save(dst / f"r{i:02}.png", optimize=True)
