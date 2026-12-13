"""Shield sprite sets (plopl@shot_b: Ploxis reflecting shield): the ship's
own HD frames inside a translucent energy oval, instead of meshing the oval
as a solid plate. The oval follows the original set's outline, frame by
frame.

    .venv/bin/python scripts/shield_overlay.py <ship@set> [r,g,b]
"""
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

ARTGEN = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ARTGEN / "scripts"))
from shiplib import base_code, hd_dir, rotation_frames  # noqa: E402

code = sys.argv[1]
rim = np.array([int(x) for x in (sys.argv[2] if len(sys.argv) > 2 else "200,130,255").split(",")], float)
out = hd_dir(code)
out.mkdir(parents=True, exist_ok=True)
ship = hd_dir(base_code(code))
for i, f in enumerate(rotation_frames(code)):
    o = np.asarray(Image.open(f).convert("RGBA"))
    s = Image.open(ship / f"r{i:02}.png").convert("RGBA")
    W, H = s.size
    m = cv2.resize((o[:, :, 3] > 127).astype(np.float32), (W, H), interpolation=cv2.INTER_LINEAR)
    m = (cv2.GaussianBlur(m, (0, 0), 1.2) > 0.5).astype(np.uint8)
    d = cv2.distanceTransform(m, cv2.DIST_L2, 5)
    edge = np.exp(-d / 2.0) * m                    # bright rim
    inner = np.clip(d / 10.0, 0, 1)                # fill fades in from the rim
    rgb = np.zeros((H, W, 3))
    rgb[:] = (30, 26, 48)
    rgb = rgb * (1 - edge[..., None]) + rim * edge[..., None]
    a = m * (160 + 95 * edge - 20 * inner)
    sh = Image.fromarray(np.dstack([rgb, np.clip(a, 0, 255)]).astype(np.uint8), "RGBA")
    sh.alpha_composite(s)
    sh.save(out / f"r{i:02}.png")
print(f"{code}: shield over {base_code(code)} frames -> {out}")
