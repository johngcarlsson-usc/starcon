"""Shrink HD frames to a per-ship size budget.

1. Zero the RGB of fully transparent pixels (invisible, compresses better).
2. Palette-quantize with pngquant (Floyd-Steinberg dither, speed 1): try
   COLORS in order and keep the largest palette whose 64 frames total
   <= --budget MB; if none fits, the smallest palette (FLOOR colours) is
   used anyway and reported. Below ~96 colours the dither grain shows on hull
   gradients (see NOTES.md), hence the floor.

    python scripts/optimize_frames.py [--budget 0.5] [--lossless] <code> [code ...]
Prints the chosen palette and size; writes "palette" into meta.json.
"""
import argparse
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image

ARTGEN = Path(__file__).resolve().parent.parent
from shiplib import HD, hd_dir  # noqa: E402
PNGQUANT = shutil.which("pngquant") or str(ARTGEN / ".venv" / "bin" / "pngquant")
COLORS = (256, 192, 128, 96)


def quantize(frames, n, dest):
    for p in frames:
        subprocess.run([PNGQUANT, str(n), "--speed", "1", "--strip", "--force",
                        "--output", str(dest / p.name), str(p)], check=True)
    return sum((dest / p.name).stat().st_size for p in frames)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("codes", nargs="+")
    ap.add_argument("--budget", type=float, default=0.5)
    ap.add_argument("--lossless", action="store_true")
    a = ap.parse_args()
    for code in a.codes:
        d = hd_dir(code)
        frames = sorted(d.glob("r*.png"))
        before = sum(p.stat().st_size for p in frames)
        for p in frames:
            px = np.asarray(Image.open(p).convert("RGBA")).copy()
            px[px[:, :, 3] == 0, :3] = 0
            Image.fromarray(px, "RGBA").save(p, optimize=True)
        chosen = "lossless"
        if not a.lossless:
            with tempfile.TemporaryDirectory() as tmp:
                tmp = Path(tmp)
                for n in COLORS:
                    size = quantize(frames, n, tmp)
                    if size <= a.budget * 1e6 or n == COLORS[-1]:
                        break
                for p in frames:
                    shutil.copy(tmp / p.name, p)
            chosen = n
        after = sum(p.stat().st_size for p in frames)
        meta = d / "meta.json"
        if meta.exists():
            m = json.loads(meta.read_text())
            m["palette"] = chosen
            meta.write_text(json.dumps(m, indent=2) + "\n")
        flag = "  (over budget at the colour floor)" if after > a.budget * 1e6 and not a.lossless else ""
        print(f"{code}: {before / 1e6:.2f} MB -> {after / 1e6:.2f} MB, palette {chosen}{flag}")


if __name__ == "__main__":
    main()
