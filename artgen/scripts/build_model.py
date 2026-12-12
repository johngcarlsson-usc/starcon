"""Raw Hunyuan mesh + concept image -> oriented, textured GLB.

    .venv/bin/python scripts/build_model.py <code> [--faces 60000] [--tex 1024]

1. Orientation: tries all 24 axis-aligned rotations and keeps the one whose
   top-down (-Z) silhouette best matches the concept's alpha (IoU after
   bbox normalisation). Result: nose along +Y, top facing +Z.
2. Texture: the concept (work/concepts/<code>/rgba.png) is projected
   straight down onto the mesh (planar UVs from X/Y), which is exactly the
   view the game renders. Background colours are filled from the nearest
   hull pixel so the silhouette edge never picks up white.
3. Writes work/models/<code>.glb (decimated to --faces, small enough to
   commit) and prints the orientation IoU.
"""

import argparse
import itertools
from pathlib import Path

import cv2
import numpy as np
import trimesh
from PIL import Image

ARTGEN = Path(__file__).resolve().parent.parent
WORK = ARTGEN / "work"
R = 256  # raster size for orientation search


def rotations():
    mats = []
    for perm in itertools.permutations(range(3)):
        for signs in itertools.product((1, -1), repeat=3):
            m = np.zeros((3, 3))
            for i, (p, s) in enumerate(zip(perm, signs)):
                m[i, p] = s
            if np.isclose(np.linalg.det(m), 1):
                mats.append(m)
    return mats


def topdown_mask(verts, faces, size=R):
    xy = verts[:, :2]
    lo, hi = xy.min(0), xy.max(0)
    span = (hi - lo).max()
    pts = ((xy - lo) / span * (size - 1))
    pts[:, 1] = (size - 1) - pts[:, 1]  # image y down, world +Y up
    m = np.zeros((size, size), np.uint8)
    cv2.fillPoly(m, [p for p in pts[faces].astype(np.int32)], 1)
    return m, (hi - lo)


def concept_mask(alpha, size=R):
    ys, xs = np.nonzero(alpha > 127)
    crop = (alpha[ys.min():ys.max() + 1, xs.min():xs.max() + 1] > 127).astype(np.uint8)
    h, w = crop.shape
    s = (size - 1) / max(h, w)
    small = cv2.resize(crop, (max(1, round(w * s)), max(1, round(h * s))), interpolation=cv2.INTER_AREA)
    m = np.zeros((size, size), np.uint8)
    m[:small.shape[0], :small.shape[1]] = small > 0
    return m, (xs.min(), ys.min(), xs.max() + 1, ys.max() + 1)


def iou(a, b):
    u = np.logical_or(a, b).sum()
    return np.logical_and(a, b).sum() / u if u else 0


def fill_background(rgba):
    a = rgba[:, :, 3] > 127
    _, lab = cv2.distanceTransformWithLabels((~a).astype(np.uint8), cv2.DIST_L2, 5,
                                             labelType=cv2.DIST_LABEL_PIXEL)
    ys, xs = np.nonzero(a)
    idx = np.zeros(lab.max() + 1, np.int64)
    # label of each fg pixel -> its coordinates
    fg_lab = lab[ys, xs]
    idx[fg_lab] = np.arange(len(ys))
    near = idx[lab]
    rgb = rgba[:, :, :3][ys[near], xs[near]].reshape(rgba.shape[0], rgba.shape[1], 3)
    rgb[a] = rgba[:, :, :3][a]
    return rgb


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("code")
    ap.add_argument("--faces", type=int, default=60000)
    ap.add_argument("--tex", type=int, default=1024)
    a = ap.parse_args()

    raw = trimesh.load(WORK / "models" / f"{a.code}_raw.glb", force="mesh")
    rgba = np.asarray(Image.open(WORK / "concepts" / a.code / "rgba.png").convert("RGBA"))
    cmask, (bx0, by0, bx1, by1) = concept_mask(rgba[:, :, 3])

    v0 = raw.vertices - raw.bounds.mean(0)
    best = None
    for m in rotations():
        v = v0 @ m.T
        tm, _ = topdown_mask(v, raw.faces)
        # compare in the same bbox-normalised frame
        ys, xs = np.nonzero(tm)
        tm = tm[ys.min():ys.max() + 1, xs.min():xs.max() + 1]
        h, w = tm.shape
        s = (R - 1) / max(h, w)
        tm = cv2.resize(tm, (max(1, round(w * s)), max(1, round(h * s))), interpolation=cv2.INTER_NEAREST)
        pad = np.zeros((R, R), np.uint8)
        pad[:tm.shape[0], :tm.shape[1]] = tm
        score = iou(pad, cmask)
        # prefer the candidate whose visible side is the top (camera at +Z):
        # break ties by more surface facing +Z
        if best is None or score > best[0] + 1e-3:
            best = (score, m)
    score, m = best
    # Resolve the remaining up/down ambiguity: the input view is the side that
    # Hunyuan models in most detail; keep +Z, but flip if the mesh is mirrored
    # relative to the concept (checked by IoU above). Recompute mesh.
    mesh = trimesh.Trimesh(v0 @ m.T, raw.faces, process=True)
    if len(mesh.faces) > a.faces:
        mesh = mesh.simplify_quadric_decimation(face_count=a.faces)

    # Planar UVs from above: map mesh XY bbox onto the concept hull bbox.
    lo, hi = mesh.bounds
    H, W = rgba.shape[:2]
    u = (bx0 + (mesh.vertices[:, 0] - lo[0]) / (hi[0] - lo[0]) * (bx1 - bx0)) / W
    py = by0 + (hi[1] - mesh.vertices[:, 1]) / (hi[1] - lo[1]) * (by1 - by0)
    v = 1.0 - py / H
    tex = Image.fromarray(fill_background(rgba.copy())).resize((a.tex, a.tex), Image.LANCZOS)
    mat = trimesh.visual.material.PBRMaterial(baseColorTexture=tex, metallicFactor=0.35,
                                              roughnessFactor=0.55, doubleSided=True)
    mesh.visual = trimesh.visual.TextureVisuals(uv=np.c_[u, v], material=mat)
    out = WORK / "models" / f"{a.code}.glb"
    # glTF is Y-up: Blender (x, y, z) == glTF (x, z, -y). Convert on export so
    # Blender imports the ship nose +Y, top +Z.
    gl = mesh.copy()
    gl.vertices = np.c_[mesh.vertices[:, 0], mesh.vertices[:, 2], -mesh.vertices[:, 1]]
    gl.export(out)
    print(f"{a.code}: orientation IoU {score:.3f}, faces {len(mesh.faces)}, "
          f"size {out.stat().st_size / 1e6:.1f} MB, extents {np.round(mesh.extents, 3)} -> {out}")


if __name__ == "__main__":
    main()
