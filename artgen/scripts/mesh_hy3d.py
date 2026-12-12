"""Image -> untextured mesh with Hunyuan3D-2.1 (shape DiT only).

    .venv/bin/python scripts/mesh_hy3d.py <code> [--concept s12] [--steps 50]
                     [--octree 384] [--guidance 5.0] [--seed 0] [--faces 150000]

Reads work/concepts/<code>/<concept>.png (white background) or the pick in
work/concepts/<code>/pick.txt. Writes:
  work/concepts/<code>/rgba.png   concept with the background matted out
  work/models/<code>_raw.glb      raw mesh in Hunyuan's frame
The texture comes later (build_model.py projects rgba.png from above).
"""

import argparse
import os
import sys
import time
from pathlib import Path

import numpy as np
from PIL import Image

ARTGEN = Path(__file__).resolve().parent.parent
WORK = ARTGEN / "work"
HY = WORK / "tools" / "Hunyuan3D-2.1"


def matte(img: Image.Image, tol: int = 18) -> Image.Image:
    """Flood-fill the near-white background from the borders, so white
    details inside the hull stay opaque. Soft 1-px edge."""
    import cv2
    rgb = np.asarray(img.convert("RGB")).astype(np.int16)
    near_white = (np.abs(rgb - 255).max(axis=2) <= tol).astype(np.uint8)
    h, w = near_white.shape
    ff = near_white.copy()
    mask = np.zeros((h + 2, w + 2), np.uint8)
    for x, y in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)]:
        if ff[y, x] == 1:
            cv2.floodFill(ff, mask, (x, y), 2)
    bg = (ff == 2).astype(np.uint8)
    fg = 1 - bg
    # drop specks, keep everything of a sensible size
    n, lab, stats, _ = cv2.connectedComponentsWithStats(fg, 8)
    keep = np.zeros_like(fg)
    for i in range(1, n):
        if stats[i, cv2.CC_STAT_AREA] >= 0.0005 * h * w:
            keep[lab == i] = 1
    alpha = cv2.GaussianBlur(keep.astype(np.float32), (3, 3), 0)
    out = np.dstack([rgb.astype(np.uint8), (alpha * 255).astype(np.uint8)])
    return Image.fromarray(out, "RGBA")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("code")
    ap.add_argument("--concept")
    ap.add_argument("--steps", type=int, default=50)
    ap.add_argument("--octree", type=int, default=384)
    ap.add_argument("--guidance", type=float, default=5.0)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--faces", type=int, default=150000)
    a = ap.parse_args()

    cdir = WORK / "concepts" / a.code
    pick = a.concept or (cdir / "pick.txt").read_text().strip()
    rgba = matte(Image.open(cdir / f"{pick}.png"))
    rgba.save(cdir / "rgba.png")
    (cdir / "pick.txt").write_text(pick + "\n")

    os.environ.setdefault("HY3DGEN_MODELS", str(HY))
    sys.path[:0] = [str(HY / "hy3dshape")]
    import torch
    from hy3dshape.pipelines import Hunyuan3DDiTFlowMatchingPipeline
    from hy3dshape.postprocessors import DegenerateFaceRemover, FaceReducer, FloaterRemover

    t = time.time()
    pipe = Hunyuan3DDiTFlowMatchingPipeline.from_pretrained("weights", subfolder="hunyuan3d-dit-v2-1")
    gen = torch.Generator("cuda").manual_seed(a.seed)
    mesh = pipe(image=rgba, num_inference_steps=a.steps, guidance_scale=a.guidance,
                octree_resolution=a.octree, num_chunks=20000, generator=gen)[0]
    peak = torch.cuda.max_memory_allocated() / 2**30
    mesh = FloaterRemover()(mesh)
    mesh = DegenerateFaceRemover()(mesh)
    mesh = FaceReducer()(mesh, max_facenum=a.faces)
    out = WORK / "models" / f"{a.code}_raw.glb"
    out.parent.mkdir(parents=True, exist_ok=True)
    mesh.export(out)
    print(f"{a.code}: {out} faces={len(mesh.faces)} peak_vram={peak:.1f}GiB {time.time() - t:.0f}s")


if __name__ == "__main__":
    main()
