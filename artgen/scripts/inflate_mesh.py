"""Smooth "inflated" hull from the original sprite's outline, for round,
organic ships Hunyuan gets wrong (mycpo: a sphere with a mouth). The top-down
outline is exact; the height at each point is a circular profile of its
distance from the outline (a disc becomes a sphere). Optional mouths are
spherical cavities. Writes work/models/<code>_raw.glb in Hunyuan's frame (Y up,
nose -Z), so build_model.py textures it like any other raw mesh.

    .venv/bin/python scripts/inflate_mesh.py <code>

Options come from ship_build.json[<code>]["inflate"]:
  {"height": 1.0,            # height scale (1 = round profile)
   "mouths": [{"u": 0.5, "v": 0.05, "r": 0.18, "depth": 0.35}]}
  u, v: mouth centre (0..1 of the outline bbox, v = 0 at the nose);
  r: radius as a fraction of the bbox width; depth: how far the cavity
  centre sits outside the hull (fraction of r; smaller = deeper hole).
"""

import json
import sys
from pathlib import Path

import cv2
import numpy as np
import trimesh
from PIL import Image
from skimage import measure

ARTGEN = Path(__file__).resolve().parent.parent
WORK = ARTGEN / "work"
sys.path.insert(0, str(ARTGEN / "scripts"))
from shiplib import original_frame, rotation_frames  # noqa: E402


def ellipsoid(code, m, opt):
    """Egg-shaped hull: an ellipsoid fitted to the outline, wider towards
    the tail by `taper`, with a dimple for each mouth (v near 0 = nose)."""
    cnt, _ = cv2.findContours(m, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_NONE)
    (cx, cy), (w, h), ang = cv2.fitEllipse(max(cnt, key=cv2.contourArea))
    ys, xs = np.nonzero(m)
    rx, ry = (xs.max() - xs.min() + 1) / 2, (ys.max() - ys.min() + 1) / 2
    cx, cy = (xs.max() + xs.min()) / 2, (ys.max() + ys.min()) / 2
    rz = min(rx, ry) * opt.get("height", 1.0)
    sph = trimesh.creation.icosphere(subdivisions=6)
    v = sph.vertices.copy()  # unit sphere: x right, y nose(+), z up
    taper = opt.get("taper", 0.0)
    v[:, 0] *= rx * (1 - taper * v[:, 1])
    v[:, 2] *= rz * (1 - taper * v[:, 1])
    v[:, 1] *= ry
    for mo in opt.get("mouths", []):
        # dimple around the nose direction: vertices within `r` (fraction of
        # width) of the mouth axis move inward by up to depth * r
        r = mo["r"] * 2 * rx
        dx = v[:, 0] - (mo["u"] - 0.5) * 2 * rx
        lat = np.hypot(dx, v[:, 2])
        front = v[:, 1] > 0
        k = np.clip(1 - (lat / r) ** 2, 0, 1) * front
        v[:, 1] -= k * mo.get("depth", 0.35) * r * 2
    mesh = trimesh.Trimesh(v, sph.faces, process=True)
    trimesh.smoothing.filter_taubin(mesh, iterations=5)
    # Hunyuan frame: x right, y up, z toward tail
    vv = mesh.vertices
    mesh.vertices = np.c_[vv[:, 0], vv[:, 2], -vv[:, 1]] / max(rx, ry)
    out = WORK / "models" / f"{code}_raw.glb"
    mesh.export(out)
    print(f"{code}: ellipsoid hull, {len(mesh.faces)} faces, extents {np.round(mesh.extents, 3)} -> {out}")


def main():
    code = sys.argv[1]
    opt = json.loads((ARTGEN / "ship_build.json").read_text()).get(code, {}).get("inflate", {})
    N = 192
    a = np.asarray(original_frame(code, rotation_frames(code), 0))[:, :, 3]
    ys, xs = np.nonzero(a > 127)
    a = a[ys.min():ys.max() + 1, xs.min():xs.max() + 1]
    h0, w0 = a.shape
    s = (N - 16) / max(h0, w0)
    big = cv2.resize(a, (round(w0 * s), round(h0 * s)), interpolation=cv2.INTER_CUBIC)
    big = cv2.GaussianBlur(big, (0, 0), s * 0.6)
    m = np.zeros((N, N), np.uint8)
    oy, ox = (N - big.shape[0]) // 2, (N - big.shape[1]) // 2
    m[oy:oy + big.shape[0], ox:ox + big.shape[1]] = (big > 127)
    if opt.get("shape") == "ellipsoid":
        return ellipsoid(code, m, opt)
    d = cv2.distanceTransform(m, cv2.DIST_L2, cv2.DIST_MASK_PRECISE)
    R = d.max()
    hgt = np.sqrt(np.clip(R ** 2 - (R - d) ** 2, 0, None)) * opt.get("height", 1.0)
    hgt = cv2.GaussianBlur(hgt.astype(np.float32), (0, 0), 2.5)  # no ridges from the distance field
    hgt[m == 0] = -1
    Z = int(np.ceil(hgt.max())) + 4
    zz = np.arange(-Z, Z + 1)
    vol = hgt[None, :, :] - np.abs(zz)[:, None, None]  # >0 inside
    bw = big.shape[1]
    for mo in opt.get("mouths", []):
        cx = ox + mo["u"] * bw
        cy = oy + mo["v"] * big.shape[0]
        r = mo["r"] * bw
        # cavity centre pushed outward from the outline along -v (the nose)
        cy -= mo.get("depth", 0.35) * r
        Zg, Yg, Xg = np.meshgrid(zz, np.arange(N), np.arange(N), indexing="ij")
        cav = r - np.sqrt((Xg - cx) ** 2 + (Yg - cy) ** 2 + Zg ** 2)
        vol = np.minimum(vol, -cav)
        verts, faces, _, _ = measure.marching_cubes(vol, 0.0)
    # verts: (z, y, x) grid coords -> Hunyuan frame: x right, y up (=height), z toward tail
    z_, y_, x_ = verts[:, 0] - Z, verts[:, 1], verts[:, 2]
    v = np.c_[x_ - N / 2, z_, y_ - N / 2] / (N / 2)
    mesh = trimesh.Trimesh(v, faces[:, ::-1], process=True)
    trimesh.smoothing.filter_taubin(mesh, iterations=30)
    out = WORK / "models" / f"{code}_raw.glb"
    mesh.export(out)
    print(f"{code}: inflated hull, {len(mesh.faces)} faces, extents {np.round(mesh.extents, 3)} -> {out}")


if __name__ == "__main__":
    main()
