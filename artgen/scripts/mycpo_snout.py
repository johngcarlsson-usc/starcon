"""mycpo with a real front: the hull's grey webbing draws in to a short blunt snout with a tilted opening.
    .venv/bin/python scripts/mycpo_snout.py <variant> <out.glb> [lite]        variants: see V below
Body shape, patches and bounding box come from the round model (models/mycpo_round.glb, the pre-snout hull), so
scale and centre stay the same in render_turntable.py. x right, y nose, z up; one texture, u = round the nose axis, v = nose to tail."""
import sys
from pathlib import Path
import numpy as np, trimesh
from PIL import Image
from scipy.interpolate import PchipInterpolator
from scipy.ndimage import gaussian_filter, gaussian_filter1d, map_coordinates
A = Path(__file__).resolve().parent.parent
# knots: hull radius (fraction of the body) at y from the shoulder to the lip; tilt: how far the upper lip sits back;
# mouth: opening radius / lip radius; web: y where the bare webbing starts; ember: warm glow in the throat
V = {"a": dict(knots=[(.50, .845), (.62, .70), (.72, .545), (.80, .435), (.88, .375), (.95, .345)], tilt=.40, mouth=.58, web=.60, folds=7, depth=.014, ember=0.),
     "b": dict(knots=[(.52, .83), (.64, .67), (.74, .50), (.83, .405), (.89, .37), (.95, .35)], tilt=.44, mouth=.54, web=.62, folds=6, depth=.012, ember=1.),
     "c": dict(knots=[(.42, .885), (.55, .75), (.66, .585), (.76, .445), (.86, .345), (.95, .285)], tilt=.50, mouth=.62, web=.52, folds=8, depth=.016, ember=0.)}
v = V[sys.argv[1]]; ss = lambda a, b, x: (lambda t: t * t * (3 - 2 * t))(np.clip((x - a) / (b - a), 0, 1))

old = trimesh.load(A / "models/mycpo_round.glb", force="scene").to_geometry()
P = np.asarray(old.vertices); 
if np.ptp(P[:, 1]) < np.ptp(P[:, 2]): P = np.c_[P[:, 0], -P[:, 2], P[:, 1]]  # glTF is Y up
uv = np.asarray(old.visual.uv); tex = np.asarray(old.visual.material.baseColorTexture.convert("RGB")).astype(float); th_, tw_ = tex.shape[:2]
rad = (P.max(0) - P.min(0)) / 2; mid = (P.max(0) + P.min(0)) / 2
def azim(p):
    n = (p - mid) / rad; t = np.arccos(np.clip(np.abs(n[..., 2]) / np.maximum(np.linalg.norm(n, axis=-1), 1e-9), 0, 1)) / (np.pi / 2); f = np.arctan2(n[..., 1], n[..., 0]); return t * np.cos(f), t * np.sin(f)
q = P[:, 1] < .5; a_, b_ = azim(P[q]); X = np.linalg.lstsq(np.c_[a_, np.ones(q.sum())], uv[q, 0], rcond=None)[0]; Y = np.linalg.lstsq(np.c_[b_, np.ones(q.sum())], uv[q, 1], rcond=None)[0]
print("texture map fit error", np.abs(np.c_[a_, np.ones(q.sum())] @ X - uv[q, 0]).max().round(4), np.abs(np.c_[b_, np.ones(q.sum())] @ Y - uv[q, 1]).max().round(4), "radii", rad.round(3))

# ---- side profile: (y, r) from the throat out over the lip and back to the tail
rx, ry, rz = rad; y0 = v["knots"][0][0]; yl, rl = v["knots"][-1]; yc = -.03; rb = ry + yc  # body ellipsoid, tail at -ry
t = np.linspace(0, 1, 500); yb = -ry + (y0 - .12 + ry) * (1 - np.cos(np.pi / 2 * t)); body = [(y, np.sqrt(max(0, 1 - ((y - yc) / rb) ** 2))) for y in yb]
kn = body[-60::20] + [body[-1]] + v["knots"]; ky, kr = map(np.array, zip(*sorted(set(kn)))); f = PchipInterpolator(ky, kr); ys = np.linspace(y0 - .12, yl, 260)[1:]
R = body + [(y, float(f(y))) for y in ys]
m = v["mouth"] * rl; w = (rl - m) / 2  # rolled lip, then the throat
R += [(yl + w * .8 * np.sin(s), rl - w + w * np.cos(s)) for s in np.linspace(0, np.pi, 60)[1:]] + [(yl - .34 * s, m * (1 - .35 * s ** 2)) for s in np.linspace(0, 1, 60)[1:]] + [(yl - .34, m * .65 * (1 - s)) for s in np.linspace(0, 1, 20)[1:]]
R = np.array(R); d = np.r_[0, np.cumsum(np.hypot(*np.diff(R, axis=0).T))]; NV, NU = 700, 512; s = np.linspace(0, d[-1], NV); R = np.c_[np.interp(s, d, R[:, 0]), np.interp(s, d, R[:, 1])]
e = R[[0, -1]].copy(); R = gaussian_filter1d(R, 4, axis=0, mode="nearest"); R[[0, -1]] = e; R[:, 1] = np.maximum(R[:, 1], 0)
tip = int(np.argmax(R[:, 0])); inside = np.arange(NV) > tip

def surface(nu, nv):
    """Positions on a nu x nv grid, plus the fields used for painting."""
    k = np.linspace(0, NV - 1, nv); y = np.interp(k, np.arange(NV), R[:, 0])[:, None]; r = np.interp(k, np.arange(NV), R[:, 1])[:, None]; a = (np.arange(nu) / (nu - 1) * 2 * np.pi)[None]
    ins = ss(tip - 3, tip + 12, k)[:, None]; sn = ss(v["web"] - .12, yl, y) * (1 - ins) + ins  # 0 on the body, 1 at the lip and inside
    fold = np.sin(v["folds"] * a + 1.1 * np.sin(2 * a + .6) + .7 * np.sin(3 * a + 2) + 1.6 * (1 - sn)); fold = np.sign(fold) * np.abs(fold) ** 1.15
    lift = 1 + v["depth"] * 3 * fold * sn ** 1.2 * (1 - ss(yl - .06, yl, y) * .55) * (1 - .8 * ins); rr = r * lift
    x, z = rx * rr * np.cos(a), rz * rr * np.sin(a); up = np.clip((z / (rz * rl) + 1) / 2, 0, 1)
    yy = y - v["tilt"] * np.clip((np.where(k[:, None] > tip, yl, y) + .15) / (yl + .15), 0, 1) ** 1.6 * up  # shear: the opening looks up and ahead
    return np.stack([x, np.broadcast_to(yy, x.shape), z], -1), dict(y=np.broadcast_to(y, x.shape), a=np.broadcast_to(a, x.shape), sn=np.broadcast_to(sn, x.shape), ins=np.broadcast_to(ins, x.shape), fold=np.broadcast_to(fold, x.shape), k=np.broadcast_to(k[:, None], x.shape))
Q, _ = surface(NU, NV); lo, hi = Q.reshape(-1, 3).min(0), Q.reshape(-1, 3).max(0)
fix = lambda p: np.stack([p[..., 0] * rx / max(-lo[0], hi[0]), (p[..., 1] - (lo[1] + hi[1]) / 2) * ry / ((hi[1] - lo[1]) / 2), p[..., 2]], -1); Q = fix(Q)

# ---- paint
W, Hh = 2048, 2048; T, F = surface(W, Hh); T = fix(T); p, q_ = azim(T); u, w_ = p * X[0] + X[1], q_ * Y[0] + Y[1]
C = np.stack([map_coordinates(tex[..., c], [(1 - w_) * th_ - .5, u * tw_ - .5], order=1, mode="nearest") for c in range(3)], -1)
org = ((C[..., 0] - C[..., 2]) > 22).astype(float); org = gaussian_filter(org, 2.5, mode=("nearest", "wrap"))
webc = np.median(tex[(np.ptp(tex, axis=2) < 14) & (tex.mean(2) > 35) & (tex.mean(2) < 170)], axis=0); print("webbing grey", webc)
edge = v["web"] + .05 * np.sin(3 * F["a"] + 1) + .035 * np.sin(5 * F["a"] + 2.4) - .17 * np.abs(np.cos(F["a"])) ** 5; g = (F["y"] - edge) / .035; g = np.where(F["k"] > tip, 9, g)  # >0: bare webbing
bare = ss(-.35, .35, g)[..., None]; groove = .5 + .5 * F["fold"]
rng = np.random.default_rng(3); n = gaussian_filter(rng.standard_normal((Hh, W)), 6, mode=("nearest", "wrap")); n /= n.std(); n2 = gaussian_filter(rng.standard_normal((Hh, W)), (22, 7), mode=("nearest", "wrap")); n2 /= n2.std()
snout = webc * (1 - .42 * F["sn"] * (1 - groove) + .14 * F["sn"] * groove + .03 * n + .05 * n2)[..., None]
orig_web = C * (1 - org[..., None]) + webc * org[..., None]  # patches inside the bare zone become webbing
near = ss(0, 2.2, g)[..., None]; out = C * (1 - bare) + (orig_web * (1 - near) + snout * near) * bare
out *= (1 - .6 * np.exp(-(g / .55) ** 2) * ss(.2, .6, gaussian_filter(org, 6)))[..., None]  # dark seam where a patch is cut
lip = ss(tip - 45, tip, F["k"] * 1.) * (1 - ss(tip + 1, tip + 8, F["k"] * 1.)); out = out * (1 + .16 * lip[..., None])
dk = ss(tip + 3, tip + 20, F["k"] * 1.)[..., None]; out = out * (1 - dk) + np.array([13, 10, 11]) * dk
glow = ss(tip + 12, tip + 50, F["k"] * 1.)[..., None] * v["ember"] * np.array([200, 62, 14]) * (.8 + .2 * n[..., None])
img, gl = (Image.fromarray(np.clip(i_, 0, 255).astype(np.uint8)) for i_ in (out, glow))

du = np.gradient(Q, axis=1); du[:, [0, -1]] = (Q[:, [1]] - Q[:, [-2]]) / 2; nr = np.cross(du, np.gradient(Q, axis=0)); nr /= np.maximum(np.linalg.norm(nr, axis=-1, keepdims=True), 1e-12); nr[0] = (0, -1, 0); nr[-1] = nr[-3]
c = Q[200:210].reshape(-1, 3); 
if np.sum(nr[200:210].reshape(-1, 3) * c) < 0: nr = -nr; nr[0] = (0, -1, 0)
U_, V_ = np.linspace(.5 / W, 1 - .5 / W, NU), 1 - np.linspace(.5 / Hh, 1 - .5 / Hh, NV)
if "lite" in sys.argv:  # small copy for the repo
    r_, c_ = np.unique(np.linspace(0, NV - 1, 240).astype(int)), np.unique(np.linspace(0, NU - 1, 160).astype(int)); Q, nr, U_, V_ = Q[r_][:, c_], nr[r_][:, c_], U_[c_], V_[r_]; NV, NU = len(r_), len(c_); img = img.resize((1024, 1024), Image.LANCZOS)
i, j = np.meshgrid(np.arange(NV - 1), np.arange(NU - 1), indexing="ij"); I = lambda a, b: a * NU + b
fc = np.concatenate([np.stack([I(i, j), I(i + 1, j), I(i, j + 1)], -1).reshape(-1, 3), np.stack([I(i, j + 1), I(i + 1, j), I(i + 1, j + 1)], -1).reshape(-1, 3)])
if np.sum(np.cross(Q.reshape(-1, 3)[fc[:, 1]] - Q.reshape(-1, 3)[fc[:, 0]], Q.reshape(-1, 3)[fc[:, 2]] - Q.reshape(-1, 3)[fc[:, 0]]) * nr.reshape(-1, 3)[fc[:, 0]]) < 0: fc = fc[:, ::-1]
uvg = np.stack(np.meshgrid(U_, V_), -1).reshape(-1, 2); yup = lambda a: a.reshape(-1, 3)[:, [0, 2, 1]] * (1, 1, -1)
rough = float(old.visual.material.roughnessFactor if old.visual.material.roughnessFactor is not None else 1); met = float(old.visual.material.metallicFactor if old.visual.material.metallicFactor is not None else 1); print("material", rough, met)
mat = trimesh.visual.material.PBRMaterial(name="mycpo", baseColorTexture=img, roughnessFactor=rough, metallicFactor=met, **(dict(emissiveTexture=gl, emissiveFactor=[1, 1, 1]) if v["ember"] else {}))
trimesh.Trimesh(yup(Q), fc, vertex_normals=yup(nr), visual=trimesh.visual.TextureVisuals(uv=uvg, material=mat), process=False).export(sys.argv[2]); print(sys.argv[2], "size", np.ptp(Q.reshape(-1, 3), axis=0).round(3))
