"""Slylandro lightning: for each frame, trace the original sprite's
lightning (its cyan pixels and outer outline) at HD scale as jagged, randomly
broken bolts with a glow, over the Blender render of the spheres
(work/slypr/bNN.png from render_slypr.py). New random bolts every frame, so
the probe crackles as it turns, like the original.

    .venv/bin/python scripts/slypr_lightning.py [--out DIR]
"""
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ARTGEN = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ARTGEN / "scripts"))
from shiplib import rotation_frames  # noqa: E402

out = Path(sys.argv[sys.argv.index("--out") + 1]) if "--out" in sys.argv else ARTGEN.parent / "assets" / "ships_hd" / "slypr"
out.mkdir(parents=True, exist_ok=True)
K = 2
frames = rotation_frames("slypr")


def bolts(draw, pts, rng, closed, width, col):
    """Jagged polyline along pts (HD px), random gaps."""
    n = len(pts)
    if n < 4:
        return
    step = 3
    idx = list(range(0, n, step)) + ([0] if closed else [])
    seg = []
    for j in idx:
        p = pts[j % n].astype(float)
        p += rng.normal(0, 1.1, 2)
        seg.append(tuple(p))
        if len(seg) > 2 and rng.random() < 0.12:   # break the bolt
            draw.line(seg, fill=col, width=width, joint="curve")
            seg = [] if rng.random() < 0.5 else [seg[-1]]
    if len(seg) > 1:
        draw.line(seg, fill=col, width=width, joint="curve")


for i, f in enumerate(frames):
    rng = np.random.default_rng(1000 + i)
    o = np.asarray(Image.open(f).convert("RGBA")).astype(int)
    h, w = o.shape[:2]
    alpha = (o[:, :, 3] > 127).astype(np.uint8)
    cyan = ((o[:, :, 2] > 150) & (o[:, :, 1] > 140) & (o[:, :, 0] < 200) & (o[:, :, 3] > 127)).astype(np.uint8)
    big = lambda m: cv2.resize(m * 255, (w * K, h * K), interpolation=cv2.INTER_LINEAR)
    cs = []
    c_out, _ = cv2.findContours((big(alpha) > 127).astype(np.uint8), cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_NONE)
    cs += [(c[:, 0, :] - 0.0, True) for c in c_out]
    # inner lightning strands: thin cyan pixels away from the outline
    c_in, _ = cv2.findContours((big(cyan) > 127).astype(np.uint8), cv2.RETR_LIST, cv2.CHAIN_APPROX_NONE)
    cs += [(c[:, 0, :], True) for c in c_in if len(c) > 12]

    glow = Image.new("RGBA", (w * K, h * K), (0, 0, 0, 0))
    core = Image.new("RGBA", (w * K, h * K), (0, 0, 0, 0))
    dg, dc = ImageDraw.Draw(glow), ImageDraw.Draw(core)
    for pts, closed in cs:
        bolts(dg, pts, rng, closed, 4, (60, 210, 255, 190))
        bolts(dc, pts, rng, closed, 2, (150, 245, 255, 255))
    glow = glow.filter(ImageFilter.GaussianBlur(1.6))
    base = Image.open(ARTGEN / "work" / "slypr" / f"b{i:02}.png").convert("RGBA")
    img = Image.new("RGBA", base.size, (0, 0, 0, 0))
    img.alpha_composite(glow)
    img.alpha_composite(base)
    img.alpha_composite(core)
    img.save(out / f"r{i:02}.png")
print(f"64 frames -> {out}")
