"""Thin animated limbs (dakvi's manipulator arms): the original frames draw
1-px arms whose pose changes from frame to frame. The body is rendered in 3D
(build_primitives.py <code>_body); this script takes each original frame's
limb pixels (everything outside the rendered body), scales them up to HD
and composites them behind the body, keeping the animation and silhouette.

    blender -b -P scripts/render_turntable.py -- --model work/models/<code>_body.glb --code <code> --out work/<code>_body
    .venv/bin/python scripts/arms_overlay.py <code>
"""
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

ARTGEN = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ARTGEN / "scripts"))
from shiplib import hd_dir, rotation_frames  # noqa: E402

code = sys.argv[1]
src = ARTGEN / "work" / f"{code}_body"
out = hd_dir(code)
out.mkdir(parents=True, exist_ok=True)
for i, f in enumerate(rotation_frames(code)):
    o = np.asarray(Image.open(f).convert("RGBA"))
    body = Image.open(src / f"r{i:02}.png").convert("RGBA")
    W, H = body.size
    k = W // o.shape[1]
    bmask = np.asarray(body)[:, :, 3] > 64
    small = cv2.resize(bmask.astype(np.uint8), (o.shape[1], o.shape[0]), interpolation=cv2.INTER_AREA) > 0
    small = cv2.dilate(small.astype(np.uint8), np.ones((3, 3), np.uint8)) > 0
    limb = (o[:, :, 3] > 127) & ~small
    arr = o.copy()
    arr[~limb] = 0
    up = cv2.resize(arr, (W, H), interpolation=cv2.INTER_NEAREST)
    # soften the pixel staircase a little, keep the lines crisp
    a = cv2.GaussianBlur(up[:, :, 3].astype(np.float32), (0, 0), 0.6 * k / 2)
    up[:, :, 3] = np.clip(a * 1.4, 0, 255).astype(np.uint8)
    layer = Image.fromarray(up, "RGBA")
    layer.alpha_composite(body)
    layer.save(out / f"r{i:02}.png")
print(f"{code}: limbs from the original over the 3D body -> {out}")
