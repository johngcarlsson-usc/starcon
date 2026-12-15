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
import json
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


def strip_rim(rgba, frac=0.012):
    """Replace the concept's outer rim (the pixel-art black outline the
    concept inherits, plus the light fringe where it met the white background)
    with the colour just inside it. Side walls and undersides get their
    colour from this rim through the top-down projection, which is where grey
    or white bands on hulls came from. Parts thinner than the rim (struts,
    antennae) are left as they are."""
    a = (rgba[:, :, 3] > 127).astype(np.uint8)
    rim = frac * max(a.shape)
    dt = cv2.distanceTransform(a, cv2.DIST_L2, 5)
    core = dt >= rim
    if not core.any():
        return rgba
    d2, lab = cv2.distanceTransformWithLabels((~core).astype(np.uint8), cv2.DIST_L2, 5,
                                              labelType=cv2.DIST_LABEL_PIXEL)
    ys, xs = np.nonzero(core)
    idx = np.zeros(lab.max() + 1, np.int64)
    idx[lab[ys, xs]] = np.arange(len(ys))
    near = idx[lab]
    sel = (a > 0) & ~core & (d2 <= 2 * rim)
    out = rgba.copy()
    out[sel, :3] = rgba[ys[near[sel]], xs[near[sel]], :3]
    return out


NO_SEAMS = set()  # ships that should stay one smooth piece (organic hulls)


def part_seams(rgba, k=7, min_frac=0.004):
    """Split the concept's hull into colour parts and return
    (labels HxW int, groove HxW float 0..1): groove is 1 on the border
    between two parts and falls to 0 a few px away. Used to cut seams and
    height steps into the model so it reads as separate pieces fastened
    together, not one carved block."""
    a = rgba[:, :, 3] > 127
    H, W = a.shape
    small = cv2.resize(rgba[:, :, :3], (W // 2, H // 2), interpolation=cv2.INTER_AREA)
    small = cv2.bilateralFilter(small, 9, 40, 9)
    lab = cv2.cvtColor(small, cv2.COLOR_RGB2LAB).astype(np.float32)
    lab[:, :, 0] *= 0.5  # shading matters less than hue
    am = cv2.resize(a.astype(np.uint8), (W // 2, H // 2), interpolation=cv2.INTER_NEAREST) > 0
    pts = lab[am]
    if len(pts) < 100:
        return np.zeros((H, W), int), np.zeros((H, W), np.float32)
    cv2.setRNGSeed(1)
    _, lbl, _ = cv2.kmeans(pts, k, None, (cv2.TERM_CRITERIA_EPS + cv2.TERM_CRITERIA_MAX_ITER, 30, 0.5),
                           3, cv2.KMEANS_PP_CENTERS)
    cl = np.full(am.shape, -1, np.int32)
    cl[am] = lbl.ravel()
    # connected regions per colour cluster; small ones merge into neighbours
    parts = np.zeros(am.shape, np.int32)
    n = 0
    for c in range(k):
        m = cv2.morphologyEx((cl == c).astype(np.uint8), cv2.MORPH_OPEN, np.ones((5, 5), np.uint8))
        cnt, cc, st, _ = cv2.connectedComponentsWithStats(m)
        for i in range(1, cnt):
            if st[i, 4] >= min_frac * am.sum():
                n += 1
                parts[cc == i] = n
    if n < 2:
        return np.zeros((H, W), int), np.zeros((H, W), np.float32)
    # grow parts over the unassigned hull pixels (nearest part)
    _, near = cv2.distanceTransformWithLabels((parts == 0).astype(np.uint8), cv2.DIST_L2, 5,
                                              labelType=cv2.DIST_LABEL_PIXEL)
    ys, xs = np.nonzero(parts)
    idx = np.zeros(near.max() + 1, np.int64)
    idx[near[ys, xs]] = np.arange(len(ys))
    parts = np.where(am, parts[ys[idx[near]], xs[idx[near]]], 0)
    parts = cv2.resize(parts.astype(np.float32), (W, H), interpolation=cv2.INTER_NEAREST).astype(int)
    parts[~a] = 0
    edge = np.zeros((H, W), np.uint8)
    edge[:, 1:] |= (parts[:, 1:] != parts[:, :-1]) & (parts[:, 1:] > 0) & (parts[:, :-1] > 0)
    edge[1:, :] |= (parts[1:, :] != parts[:-1, :]) & (parts[1:, :] > 0) & (parts[:-1, :] > 0)
    d = cv2.distanceTransform(1 - edge, cv2.DIST_L2, 5)
    wpx = 0.004 * max(H, W)
    return parts, np.exp(-(d / wpx) ** 2).astype(np.float32)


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


TWEAKS = ARTGEN / "model_tweaks.json"


def smoothstep(e0, e1, x):
    t = np.clip((x - e0) / (e1 - e0), 0, 1)
    return t * t * (3 - 2 * t)


def apply_tweaks(mesh, tweaks):
    """Shape edits from model_tweaks.json, Z only in effect (the top-down
    silhouette is preserved). mesh: +Y nose, +Z top. Returns a new mesh."""
    v = mesh.vertices.copy()
    lo, hi = v.min(0), v.max(0)
    wx, wy = hi[0] - lo[0], hi[1] - lo[1]
    u = (v[:, 0] - lo[0]) / wx            # 0 left .. 1 right
    vv = (hi[1] - v[:, 1]) / wy           # 0 nose .. 1 tail
    extra = []
    faces = mesh.faces
    for t in tweaks:
        if t["op"] == "drop":
            # lower everything away from the centre line (|u-0.5|/0.5 from t0 to t1),
            # behind v0..v1, by dz * width
            side = np.abs(u - 0.5) / 0.5
            w = smoothstep(t["t0"], t["t1"], side) * smoothstep(t["v0"], t["v1"], vv)
            v[:, 2] -= t["dz"] * wx * w
        elif t["op"] == "dome":
            # replace a half-disc pod (flat edge at u, centre v, radius r) with a
            # closed half-dome: top cap height top*r, underside bottom*r
            cx, cy, r = lo[0] + t["u"] * wx, hi[1] - t["v"] * wy, t["r"] * wx
            d = np.hypot(v[:, 0] - cx, v[:, 1] - cy)
            left = t["side"] == "left"
            outward = (v[:, 0] <= cx) if left else (v[:, 0] >= cx)
            sel = outward & (d < r * 1.03)
            if not sel.any():
                continue
            zmid = float(np.median(v[sel, 2]))
            faces = faces[~sel[faces].all(axis=1)]
            sph = trimesh.creation.uv_sphere(radius=1.0, count=[48, 96])
            sv = sph.vertices.copy()
            sv[:, 2] = np.where(sv[:, 2] > 0, sv[:, 2] * t["top"], sv[:, 2] * t["bottom"])
            sph = trimesh.Trimesh(sv * [r, r, r] + [cx, cy, zmid], sph.faces)
            normal = [-1, 0, 0] if left else [1, 0, 0]
            half = sph.slice_plane([cx, cy, zmid], normal, cap=True)
            extra.append(half)
        elif t["op"] == "scalez":
            # squash (or stretch) the whole hull's height by factor s
            zm = float(np.median(v[:, 2]))
            if "xband" in t:
                # only a central lengthwise band (|x - centre| < xband * width),
                # fading out over the next 30%: rounds a flat body without
                # thickening side panels (chmav satellite)
                xc = (v[:, 0].max() + v[:, 0].min()) / 2
                dx = np.abs(v[:, 0] - xc) / (t["xband"] * wx)
                f = np.clip((1.3 - dx) / 0.3, 0, 1)
                v[:, 2] = zm + (v[:, 2] - zm) * (1 + (t["s"] - 1) * f)
            else:
                v[:, 2] = zm + (v[:, 2] - zm) * t["s"]
        elif t["op"] == "cutbelow":
            # delete geometry more than h (fraction of width) below the top
            # of the hull: Hunyuan sometimes hangs an extruded block under a
            # flat ship (harra). Only seen from below once removed.
            ztop = float(np.percentile(v[:, 2], 99.5))
            keep = v[:, 2] >= ztop - t["h"] * wx
            faces = faces[keep[faces].all(axis=1)]
        elif t["op"] == "flattail":
            # squash everything behind v (0 nose .. 1 tail) to a thin sheet
            # at the hull's mid height: an exhaust plume baked into the
            # sprite otherwise becomes a solid lump (chmba). Deleting it
            # instead would change the fit scale (the renderer fits the
            # model to the sprite's bbox). Blends in over 0.04.
            zm = float(np.median(v[:, 2]))
            f = np.clip((vv - t["v"]) / 0.04, 0, 1)
            v[:, 2] = v[:, 2] + (zm + (v[:, 2] - zm) * t.get("s", 0.08) - v[:, 2]) * f
        elif t["op"] == "clampz":
            # flatten anything sticking more than h (fraction of width) above
            # or below the median height onto that limit, instead of
            # deleting it (clipz leaves a hole where a column ran through the
            # hull: ktacr)
            zm = float(np.median(v[:, 2]))
            v[:, 2] = np.clip(v[:, 2], zm - t["h"] * wx, zm + t["h"] * wx)
        elif t["op"] == "clipz":
            # delete geometry far above/below the hull's main plane (e.g. a
            # second ring Hunyuan crossed through a flat ring): keep faces
            # whose vertices all lie within +-h (fraction of width) of the
            # median height
            zm = float(np.median(v[:, 2]))
            keep = np.abs(v[:, 2] - zm) <= t["h"] * wx
            faces = faces[keep[faces].all(axis=1)]
        elif t["op"] == "ring":
            # thin a ring/hoop: vertices whose distance from the centre (u, v)
            # lies in [r0, r1] (fractions of width) move towards the ring's
            # outer edge by factor k (0.7 = 30% thinner); the outer edge stays. Changes XY a
            # little; use only on plain-coloured rings.
            cx, cy = lo[0] + t["u"] * wx, hi[1] - t["v"] * wy
            d = np.hypot(v[:, 0] - cx, v[:, 1] - cy)
            band = (d >= t["r0"] * wx) & (d <= t["r1"] * wx)
            if "vmax" in t:  # leave parts touching the ring lower down alone
                band &= vv <= t["vmax"]
            if band.any():
                R = float(np.percentile(d[band], 99.5))  # keep the outer edge (and the bbox)
                nd = R - (R - d[band]) * t["k"]
                sc = nd / np.maximum(d[band], 1e-9)
                v[band, 0] = cx + (v[band, 0] - cx) * sc
                v[band, 1] = cy + (v[band, 1] - cy) * sc
                v[band, 2] = np.median(v[band, 2]) + (v[band, 2] - np.median(v[band, 2])) * t["k"]
        elif t["op"] == "arms":
            # Tilt strut-and-ball arms out of the plane: each ball moves by
            # dz (fraction of width), its strut shears linearly from the hub (stays straight).
            # Each vertex outside the hub goes to the arm nearest in angle.
            X, Y = u * wx, vv * wy
            hx, hy, rh = t["hub"][0] * wx, t["hub"][1] * wy, t["hub_r"] * wx
            dh = np.hypot(X - hx, Y - hy)
            ang = np.arctan2(Y - hy, X - hx)
            arms = t["arms"]
            aang = np.array([np.arctan2(m["v"] * wy - hy, m["u"] * wx - hx) for m in arms])
            diff = np.abs((ang[:, None] - aang[None, :] + np.pi) % (2 * np.pi) - np.pi)
            near = diff.argmin(1)
            for k, m in enumerate(arms):
                bx, by, rb = m["u"] * wx, m["v"] * wy, m["r"] * wx
                L = np.hypot(bx - hx, by - hy)
                sel = (near == k) & (dh > rh)
                along = ((X - hx) * (bx - hx) + (Y - hy) * (by - hy)) / L
                w = np.clip((along - rh) / max(1e-6, L - rb - rh), 0, 1)  # linear: straight struts
                inball = np.hypot(X - bx, Y - by) < rb
                w = np.where(inball, 1.0, w)
                v[sel, 2] += m["dz"] * wx * w[sel]
    out = trimesh.Trimesh(v, faces, process=False)
    out.remove_unreferenced_vertices()
    if extra:
        out = trimesh.util.concatenate([out] + extra)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("code")
    ap.add_argument("--faces", type=int, default=60000)
    ap.add_argument("--tex", type=int, default=1024)
    ap.add_argument("--raw", help="raw mesh to use instead of work/models/<code>_raw.glb (e.g. PartCrafter parts)")
    ap.add_argument("--out", help="output GLB instead of work/models/<code>.glb")
    ap.add_argument("--seams", action="store_true",
                    help="experimental: cut seams and height steps between colour parts "
                         "(tested 2026-12-12 on kzedr and conca: ragged, crumpled look; off by default)")
    ap.add_argument("--step", type=float, default=0.012, help="part height step, fraction of width")
    a = ap.parse_args()

    raw = trimesh.load(a.raw or WORK / "models" / f"{a.code}_raw.glb", force="mesh")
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
    if json.loads((ARTGEN / "ship_build.json").read_text()).get(a.code, {}).get("flip"):
        # near-symmetric ships (druma): the search can pick the underside;
        # roll 180 degrees about the nose axis
        m = np.diag([-1.0, 1.0, -1.0]) @ m
    _fix = json.loads((ARTGEN / "ship_build.json").read_text()).get(a.code, {}).get("orient")
    if _fix:
        # meshes we build ourselves (inflate_mesh.py) are already in Hunyuan's
        # frame: x right, y up, z toward the tail -> nose +Y, top +Z
        m = np.array([[1, 0, 0], [0, 0, -1], [0, 1, 0]], float)
        v = v0 @ m.T
        tm, _ = topdown_mask(v, raw.faces)
        ys, xs = np.nonzero(tm)
        tm = tm[ys.min():ys.max() + 1, xs.min():xs.max() + 1]
        h, w = tm.shape
        s_ = (R - 1) / max(h, w)
        tm = cv2.resize(tm, (max(1, round(w * s_)), max(1, round(h * s_))), interpolation=cv2.INTER_NEAREST)
        pad = np.zeros((R, R), np.uint8)
        pad[:tm.shape[0], :tm.shape[1]] = tm
        score = iou(pad, cmask)
    # Resolve the remaining up/down ambiguity: the input view is the side that
    # Hunyuan models in most detail; keep +Z, but flip if the mesh is mirrored
    # relative to the concept (checked by IoU above). Recompute mesh.
    mesh = trimesh.Trimesh(v0 @ m.T, raw.faces, process=True)
    # Hunyuan sometimes extrudes a top-down outline into a tall column (vuxin
    # came out 2.6x taller than long). A ship taller than 0.6x its larger
    # top-down dimension is squashed to 0.45x, unless ship_build.json says
    # {"keep_height": true}.
    ex = mesh.extents
    bopt = json.loads((ARTGEN / "ship_build.json").read_text()).get(a.code, {}) if (ARTGEN / "ship_build.json").exists() else {}
    if ex[2] > 0.6 * max(ex[0], ex[1]) and not bopt.get("keep_height"):
        f = 0.45 * max(ex[0], ex[1]) / ex[2]
        vz = mesh.vertices.copy()
        vz[:, 2] *= f
        mesh = trimesh.Trimesh(vz, mesh.faces, process=False)
        print(f"{a.code}: too tall ({ex[2] / max(ex[0], ex[1]):.1f}x its length); height scaled by {f:.2f}")
    tweaks = json.loads(TWEAKS.read_text()).get(a.code, []) if TWEAKS.exists() else []
    base_bounds = mesh.bounds.copy()  # texture registration uses the untweaked bbox
    if tweaks:
        mesh = apply_tweaks(mesh, tweaks)
        print(f"{a.code}: applied {len(tweaks)} shape tweak(s): {', '.join(t['op'] for t in tweaks)}")
    if len(mesh.faces) > a.faces:
        mesh = mesh.simplify_quadric_decimation(face_count=a.faces)

    # Planar UVs from above: map mesh XY bbox onto the concept hull bbox.
    lo, hi = base_bounds
    H, W = rgba.shape[:2]
    u = (bx0 + (mesh.vertices[:, 0] - lo[0]) / (hi[0] - lo[0]) * (bx1 - bx0)) / W
    py = by0 + (hi[1] - mesh.vertices[:, 1]) / (hi[1] - lo[1]) * (by1 - by0)
    seams = a.seams and a.code not in NO_SEAMS
    if seams:
        parts, groove = part_seams(rgba)
        seams = parts.max() >= 2
    if seams:
        # Each colour part is raised or lowered a little (its thickness grows
        # or shrinks about the mid-plane), so neighbouring parts meet at a
        # step like separate plates; the groove pinches the surface in.
        rng = np.random.default_rng(7)
        offs = np.r_[0.0, rng.uniform(-1, 1, parts.max())]
        offmap = cv2.GaussianBlur(offs[parts].astype(np.float32), (0, 0), 1.5)
        ixs = np.clip((u * W).astype(int), 0, W - 1)
        iys = np.clip(py.astype(int), 0, H - 1)
        zmid = float(np.median(mesh.vertices[:, 2]))
        sign = np.sign(mesh.vertices[:, 2] - zmid)
        wgt = np.abs(mesh.vertex_normals[:, 2])  # walls stay put
        step = a.step * (hi[0] - lo[0])
        vz = mesh.vertices.copy()
        vz[:, 2] += sign * wgt * (step * offmap[iys, ixs] - 1.2 * step * groove[iys, ixs])
        mesh = trimesh.Trimesh(vz, mesh.faces, process=False)
    # Steep faces (walls, dome rims) would sample the concept's outline and
    # highlight pixels and smear them down the wall. Pull their texture
    # lookup inward (along the gradient of the inside-distance field) by up to
    # PULL px, scaled by steepness, never past the local hull centre.
    inside = (rgba[:, :, 3] > 127).astype(np.uint8)
    # signed distance (positive inside): its gradient points into the hull from
    # both sides of the outline, so wall vertices sitting in a gap still move in
    dt = cv2.GaussianBlur(cv2.distanceTransform(inside, cv2.DIST_L2, 5)
                          - cv2.distanceTransform(1 - inside, cv2.DIST_L2, 5), (0, 0), 2)
    gy, gx = np.gradient(dt)
    PULL = 0.02 * max(H, W)
    nz = np.abs(mesh.vertex_normals[:, 2])
    px = np.clip(u * W, 0, W - 1)
    pyc = np.clip(py, 0, H - 1)
    ix, iy = px.astype(int), pyc.astype(int)
    g = np.c_[gx[iy, ix], gy[iy, ix]]
    gn = np.linalg.norm(g, axis=1, keepdims=True)
    step = (PULL * (1 - nz) ** 2)[:, None] * g / np.maximum(gn, 1e-6)
    step = np.where(gn > 1e-3, step, 0)
    # never step further than the distance to the medial axis (keeps thin parts' colour)
    cand = np.c_[px, pyc] + step
    cx2 = np.clip(cand[:, 0], 0, W - 1).astype(int)
    cy2 = np.clip(cand[:, 1], 0, H - 1).astype(int)
    ok = dt[cy2, cx2] >= dt[iy, ix]
    px = np.where(ok, cand[:, 0], px)
    py = np.where(ok, cand[:, 1], py)
    if bopt.get("uv") == "azimuthal":
        # Round hulls (mycpo): wrap the top-down concept around the body.
        # A vertex's angle from the vertical axis maps linearly to the
        # distance from the image centre (equator -> outline); the underside
        # mirrors the top. No smearing down steep sides.
        c = (lo + hi) / 2
        rad = np.maximum((hi - lo) / 2, 1e-6)
        n = (mesh.vertices - c) / rad
        th = np.arccos(np.clip(np.abs(n[:, 2]) / np.maximum(np.linalg.norm(n, axis=1), 1e-9), 0, 1))
        ph = np.arctan2(n[:, 1], n[:, 0])
        rr = th / (np.pi / 2)
        cxi, cyi = (bx0 + bx1) / 2, (by0 + by1) / 2
        px = cxi + rr * np.cos(ph) * (bx1 - bx0) / 2
        py = cyi - rr * np.sin(ph) * (by1 - by0) / 2
    if bopt.get("cavity_dark"):
        # Hollows (mycpo's mouth) sample one dark spot of the concept instead
        # of whatever lies above them.
        # round hull: a vertex well inside the body's ellipsoid is in a hollow
        c0 = (mesh.vertices.max(0) + mesh.vertices.min(0)) / 2
        r0 = np.maximum(mesh.extents / 2, 1e-6)
        cav = np.linalg.norm((mesh.vertices - c0) / r0, axis=1) < 0.95
        inside = rgba[:, :, 3] > 127
        lum = rgba[:, :, :3].astype(float).mean(axis=2)
        lum[~inside] = 1e9
        ys_, xs_ = np.unravel_index(np.argsort(lum, axis=None)[:200], lum.shape)
        px = np.where(cav, float(np.median(xs_)), px)
        py = np.where(cav, float(np.median(ys_)), py)
        print(f"{a.code}: {cav.sum()} cavity vertices set dark")
    # Dome walls (flat inner faces made by the "dome" tweak): every vertex sits
    # on one column of the concept, so sample the dome body instead.
    vx = mesh.vertices
    for t in tweaks:
        if t["op"] != "dome":
            continue
        cxm = lo[0] + t["u"] * (hi[0] - lo[0])
        rm = t["r"] * (hi[0] - lo[0])
        cym = hi[1] - t["v"] * (hi[1] - lo[1])
        wall = (np.abs(vx[:, 0] - cxm) < 0.02 * rm) & (np.abs(vx[:, 1] - cym) < 1.02 * rm)
        sgn = -1 if t["side"] == "left" else 1
        # one plain spot on the dome (rear-outer quadrant), so the wall is flat colour
        spot_x = bx0 + (cxm + sgn * 0.5 * rm - lo[0]) / (hi[0] - lo[0]) * (bx1 - bx0)
        spot_y = by0 + (hi[1] - (cym - 0.5 * rm)) / (hi[1] - lo[1]) * (by1 - by0)
        px = np.where(wall, spot_x, px)
        py = np.where(wall, spot_y, py)
    u = px / W
    v = 1.0 - py / H
    base = strip_rim(rgba)
    normal_tex = None
    if seams:
        # dark seam line in the colour + a groove in the normal map
        g = cv2.GaussianBlur(groove, (0, 0), 1.0)
        base = base.copy()
        base[:, :, :3] = (base[:, :, :3] * (1 - 0.6 * g[:, :, None])).astype(np.uint8)
        hgt = -g * 6.0  # groove depth in px
        gy_, gx_ = np.gradient(cv2.GaussianBlur(hgt, (0, 0), 1.2))
        nrm = np.dstack([-gx_, gy_, np.ones_like(gx_)])  # image y is down, v is up
        nrm /= np.linalg.norm(nrm, axis=2, keepdims=True)
        normal_tex = Image.fromarray(((nrm * 0.5 + 0.5) * 255).astype(np.uint8)).resize((a.tex, a.tex), Image.LANCZOS)
    tex = Image.fromarray(fill_background(base)).resize((a.tex, a.tex), Image.LANCZOS)
    mat = trimesh.visual.material.PBRMaterial(baseColorTexture=tex, normalTexture=normal_tex, metallicFactor=0.35,
                                              roughnessFactor=0.55, doubleSided=True)
    mesh.visual = trimesh.visual.TextureVisuals(uv=np.c_[u, v], material=mat)
    out = Path(a.out) if a.out else WORK / "models" / f"{a.code}.glb"
    # glTF is Y-up: Blender (x, y, z) == glTF (x, z, -y). Convert on export so
    # Blender imports the ship nose +Y, top +Z.
    gl = mesh.copy()
    gl.vertices = np.c_[mesh.vertices[:, 0], mesh.vertices[:, 2], -mesh.vertices[:, 1]]
    gl.export(out)
    print(f"{a.code}: orientation IoU {score:.3f}, faces {len(mesh.faces)}, "
          f"size {out.stat().st_size / 1e6:.1f} MB, extents {np.round(mesh.extents, 3)} -> {out}")


if __name__ == "__main__":
    main()
