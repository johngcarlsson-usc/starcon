"""Second Qwen-Image-Edit pass over a picked concept: removes the black
outlines the concept inherits from the pixel-art sprite (they end up as grey
or black bands on the model's sides). Writes work/concepts/<code>/<pick>c.png
and makes it the pick, unless the cleaned image's silhouette drifts
(IoU < 0.92 against the original pick) or recolours the hull (mean shift > COLOUR_MAX),
in which case the pick stays.

    ~/miniforge3/envs/comfy/bin/python scripts/cleanup_concept.py <code> [--seed 42]
"""

import argparse
import shutil
import sys
from pathlib import Path

import numpy as np
from PIL import Image

ARTGEN = Path(__file__).resolve().parent.parent
WORK = ARTGEN / "work"
sys.path[:0] = [str(Path.home() / "ai-tools"), str(ARTGEN / "scripts")]

PROMPT = ("Clean up this top-down 3D render of a spaceship: remove every black outline and "
          "dark edge line around and between the parts, so each part's edge is shaded only "
          "by lighting, like a real 3D model render. Keep the exact same shape, outline, "
          "parts, positions and colours. Plain pure white background.")


COLOUR_MAX = 18  # mean Lab (a, b) distance over the hull; see NOTES.md (ktacr went pink)


def colour_shift(p0, p1, mask):
    """Mean per-pixel hue/saturation distance over the hull, after a small blur so
    removed outlines (thin) barely count but a recoloured hull does."""
    from PIL import ImageFilter
    import cv2
    a0 = np.asarray(Image.open(p0).convert("RGB").filter(ImageFilter.GaussianBlur(3)))
    a1 = np.asarray(Image.open(p1).convert("RGB").resize(Image.open(p0).size).filter(ImageFilter.GaussianBlur(3)))
    # hue/saturation only (Lab a, b): the cleanup may lighten a dark hull a
    # little, but must not recolour it
    l0 = cv2.cvtColor(a0, cv2.COLOR_RGB2LAB)[:, :, 1:].astype(float)
    l1 = cv2.cvtColor(a1, cv2.COLOR_RGB2LAB)[:, :, 1:].astype(float)
    return float(np.linalg.norm(l0 - l1, axis=2)[mask].mean())


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("code")
    ap.add_argument("--seed", type=int, default=42)
    a = ap.parse_args()
    import qwen_edit
    from mesh_hy3d import matte
    cdir = WORK / "concepts" / a.code
    pick = (cdir / "pick.txt").read_text().strip()
    if pick.endswith("c"):
        print(f"{a.code}: {pick} is already cleaned")
        return
    comfy = Path(qwen_edit.COMFY)
    name = f"artgen_clean_{a.code}.png"
    shutil.copy(cdir / f"{pick}.png", comfy / "input" / name)
    res = qwen_edit.run(qwen_edit.build(name, PROMPT, "Qwen-Rapid-AIO-NSFW-v23.safetensors", 4, 1.0, a.seed))
    out = cdir / f"{pick}c.png"
    Image.open(res).convert("RGB").resize(Image.open(cdir / f"{pick}.png").size, Image.LANCZOS).save(out)
    m0 = np.asarray(matte(Image.open(cdir / f"{pick}.png")))[:, :, 3] > 127
    m1 = np.asarray(matte(Image.open(out)))[:, :, 3] > 127
    iou = (m0 & m1).sum() / max(1, (m0 | m1).sum())
    shift = colour_shift(cdir / f"{pick}.png", out, m0 & m1)
    if shift > COLOUR_MAX:
        print(f"{a.code}: cleanup changed the colours (shift {shift:.0f}); keeping {pick}")
        return
    if iou >= 0.92:
        (cdir / "pick.txt").write_text(f"{pick}c\n")
        print(f"{a.code}: cleaned {pick} -> {pick}c (silhouette IoU {iou:.2f})")
    else:
        print(f"{a.code}: cleanup drifted (IoU {iou:.2f}); keeping {pick}")


if __name__ == "__main__":
    main()
