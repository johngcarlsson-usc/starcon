"""One row per ship: prep (what the model saw) + every seed, labelled with
the seed's silhouette IoU against the prep (both matted from white, so a
quick predictor of check_frames.py's IoU).
    python scripts/review_concepts.py code [code ...] [--seeds s1,s2,s3,s4]
Writes work/review/concepts_<first>.png and prints the IoUs."""
import argparse
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).resolve().parent))
from mesh_hy3d import matte  # noqa: E402

W = Path(__file__).resolve().parent.parent / "work"


def mask(p):
    return np.asarray(matte(Image.open(p)))[:, :, 3] > 127


def iou(a, b):
    return np.logical_and(a, b).sum() / max(1, np.logical_or(a, b).sum())


def _main():
    ap = argparse.ArgumentParser(); ap.add_argument("codes", nargs="+"); ap.add_argument("--seeds", default="")
    a = ap.parse_args(); T = 230
    rows = []
    for c in a.codes:
        seeds = a.seeds.split(",") if a.seeds else sorted(
            (p.stem for p in (W / "concepts" / c).glob("s*.png")), key=lambda s: int(s[1:]))
        rows.append((c, seeds))
    ncol = 1 + max(len(s) for _, s in rows)
    out = Image.new("RGB", (T * ncol, T * len(rows)), (255, 255, 255)); d = ImageDraw.Draw(out)
    for r, (c, seeds) in enumerate(rows):
        pm = mask(W / "concepts" / c / "prep.png")
        line = []
        for k, n in enumerate(["prep"] + seeds):
            p = W / "concepts" / c / f"{n}.png"
            out.paste(Image.open(p).convert("RGB").resize((T, T)), (k * T, r * T))
            lab = f"{c} {n}"
            if n != "prep":
                v = iou(pm, mask(p)); lab += f"  IoU {v:.2f}"; line.append(f"{n}:{v:.2f}")
            d.text((k * T + 4, r * T + 4), lab, fill=(200, 0, 0))
        print(c, " ".join(line))
    out.save(W / "review" / f"concepts_{a.codes[0]}.png"); print(W / "review" / f"concepts_{a.codes[0]}.png")


if __name__ == "__main__":
    _main()
