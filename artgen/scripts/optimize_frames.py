"""Lossless PNG shrink for HD frames: zero the RGB of fully transparent
pixels (invisible, but noisy for the compressor) and re-save with
optimize=True. Pixels with any alpha are untouched.

    python scripts/optimize_frames.py <code> [code ...]
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image

HD = Path(__file__).resolve().parent.parent.parent / "assets" / "ships_hd"
for code in sys.argv[1:]:
    before = after = 0
    for p in sorted((HD / code).glob("r*.png")):
        before += p.stat().st_size
        a = np.asarray(Image.open(p).convert("RGBA")).copy()
        a[a[:, :, 3] == 0, :3] = 0
        Image.fromarray(a, "RGBA").save(p, optimize=True)
        after += p.stat().st_size
    print(f"{code}: {before / 1e6:.1f} MB -> {after / 1e6:.1f} MB")
