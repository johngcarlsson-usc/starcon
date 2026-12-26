"""Lean, bubbly acrobat ship: slim body, red bubble canopy, ball pods on thin arms, four petal engines in an X.
    blender -b -P scripts/hadrv_bubble.py -- <code>     (last digit = variant 1 / 2)
Helpers and export from bustr_model.py. Env PREVIEW=n renders n times larger."""
import os, sys
from pathlib import Path
SRC = (Path(__file__).resolve().parent / "bustr_model.py").read_text()
i0, i2 = SRC.index("# ---- helmet dome"), SRC.index("dg = bpy.context")
exec(SRC[:i0])
VAR = CODE[-1] if CODE[-1].isdigit() else "1"
def paint(m, c, k=1.):
    b = m.node_tree.nodes["Principled BSDF"]; b.inputs["Base Color"].default_value = [min(1, ((v / 255 + .055) / 1.055) ** 2.4 * k) for v in c] + [1]
paint(MAIN, (250, 234, 204)); paint(LINE, (250, 234, 204), .25); paint(SEC, (232, 10, 18))
for m in (MAIN, SEC): b = m.node_tree.nodes["Principled BSDF"]; b.inputs["Roughness"].default_value = .28; b.inputs["Coat Weight"].default_value = .6
GLASS = mat("canopy", (150, 0, 16), .12, 0, .1); GLASS.node_tree.nodes["Principled BSDF"].inputs["Coat Weight"].default_value = 1
SHEEN = mat("sheen", (255, 120, 120), .3, 0, .25); HOTL = mat("jet", (255, 90, 60), .4, 0, 1.6); X = 512

def smooth(P, n=8):
    """Catmull-Rom through a lathe profile: soft, inflated shapes."""
    Q = [P[0]] + list(P) + [P[-1]]; out = []
    for a, b, c, d in zip(Q, Q[1:], Q[2:], Q[3:]):
        for i in range(n):
            t = i / n; out.append(tuple(.5 * (2 * b[j] + (c[j] - a[j]) * t + (2 * a[j] - 5 * b[j] + 4 * c[j] - d[j]) * t * t + (3 * b[j] - a[j] - 3 * c[j] + d[j]) * t ** 3) for j in (0, 1)))
    return [(y, max(r, 1)) for y, r in out + [P[-1]]]
def radius(P, y):
    for (a, r), (b, q) in zip(P, P[1:]):
        if a <= y <= b: return r + (q - r) * (y - a) / max(b - a, 1e-6)
    return 0
def band(x, z, P, y0, y1, m, k=5, zs=1.):
    """Raised ring that follows the profile P."""
    n = 6; ys = [y0 + (y1 - y0) * i / n for i in range(n + 1)]
    lathe(x, z, [(y0 - 2, radius(P, y0) - 3)] + [(y, radius(P, y) + k) for y in ys] + [(y1 + 2, radius(P, y1) - 3)], m, zs, sharp=50)
def group(fn, M):
    old = set(bpy.data.objects); fn(); bpy.context.view_layer.update(); dg = bpy.context.evaluated_depsgraph_get()
    for o in [o for o in bpy.data.objects if o not in old]:
        me = bpy.data.meshes.new_from_object(o.evaluated_get(dg)); o.modifiers.clear(); o.data = me; me.transform(M)
def about(x, y, z, M): c = V(x, y, z); return Matrix.Translation(c) @ M.to_4x4() @ Matrix.Translation(-c)
def rot(d, ax): return Matrix.Rotation(math.radians(d), 3, ax)

def nozzle(x, y, z, r):
    lathe(x, z, [(y - 14, r * .9), (y, r), (y + 24, r * .92), (y + 28, r * .8)], GREY); cyl((x, y + 20, z), (x, y + 30, z), r * .74, BLACK, bev=0); cyl((x, y + 22, z), (x, y + 33, z), r * .5, HOTL, bev=0)
def petal(y, L, r):
    """Bubbly engine pod hung from its front end at (X, y, 0)."""
    P = smooth([(y, 6), (y + L * .1, r * .55), (y + L * .35, r * .92), (y + L * .62, r), (y + L * .86, r * .8), (y + L, r * .56)])
    lathe(X, 0, P, MAIN, sharp=60); band(X, 0, P, y + L * .52, y + L * .70, SEC); band(X, 0, P, y + L * .85, y + L * .87, LINE, 1); nozzle(X, y + L, 0, r * .52)
def petals(y, L, r, off, splay, angs):
    for a in angs:  # a: clock angle about the nose axis, 0 = up
        group(lambda: petal(y, L, r), rot(a, "Y").to_4x4() @ Matrix.Translation((0, 0, off)) @ about(X, y, 0, rot(-splay, "X")))
def ballpod(x, y, z, r, s, gun):
    """Bubble thruster: ring along the flight axis, gun in front, jet behind. Never a hub: must not read as a wheel."""
    P = [(y - r * math.cos(math.radians(t)), max(1, r * math.sin(math.radians(t)))) for t in range(0, 151, 5)]
    lathe(x, z, P, MAIN, sharp=60); band(x, z, P, y - r * .16, y + r * .24, SEC); nozzle(x, y + r * .92, z, r * .46)
    if not gun: cyl((x, y - r * .8, z), (x, y - r * 1.12, z), r * .4, GREY, r * .32); cyl((x, y - r * 1.1, z), (x, y - r * 1.15, z), r * .22, BLACK, bev=0); return
    cyl((x, y - r * .8, z), (x, y - gun, z), r * .2, GREY); lathe(x, z, [(y - gun - 4, r * .2), (y - gun, r * .28), (y - gun + 30, r * .28), (y - gun + 34, r * .2)], DARK); cyl((x, y - gun - 2, z), (x, y - gun - 7, z), r * .15, LIGHT, bev=0)
def strut(a, b, r):
    cyl(a, b, r, MAIN, r * .8, bev=2); m = [(p + q) / 2 for p, q in zip(a, b)]; d = [(q - p) * .09 for p, q in zip(a, b)]
    cyl([p - q for p, q in zip(m, d)], [p + q for p, q in zip(m, d)], r * 1.12, SEC, bev=3)
def fin(P, w, m):
    """Upright blade from a side outline [(y, z), ...]."""
    bm = bmesh.new(); a, b = [[bm.verts.new(V(X + d, y, z)) for y, z in P] for d in (-w / 2, w / 2)]; n = len(P)
    bm.faces.new(a); bm.faces.new(b[::-1])
    for i in range(n): bm.faces.new((a[i], b[i], b[(i + 1) % n], a[(i + 1) % n]))
    done(bm, m, 5)
def canopy(y, z, rx, ry, rz):
    ball(X, y, z, rx, ry, rz, GLASS); ball(X - rx * .36, y - ry * .3, z + rz * .66, rx * .2, ry * .3, rz * .2, SHEEN); ball(X, y + 3, z - 7, rx + 9, ry + 11, rz * .62, DARK)

def barrel(x, z, y0, y1, r):
    cyl((x, y0, z), (x, y1, z), r, DARK); lathe(x, z, [(y0 - 4, r), (y0, r * 1.45), (y0 + 34, r * 1.45), (y0 + 38, r)], GREY); cyl((x, y0 - 2, z), (x, y0 - 7, z), r * .8, LIGHT, bev=0)
    lathe(x, z, [(y0 + 70, r), (y0 + 72, r * 1.25), (y0 + 84, r * 1.25), (y0 + 86, r)], SEC); lathe(x, z, smooth([(y1 - 50, r), (y1 - 30, r * 1.9), (y1 + 30, r * 2.1), (y1 + 70, r)]), MAIN)
if VAR == "1":  # swallow: slim low body, four petals flaring like a tail, twin long barrels
    F = smooth([(150, 6), (166, 30), (220, 50), (320, 76), (420, 90), (520, 86), (620, 66), (720, 42), (770, 32)])
    lathe(X, 0, F, MAIN, .82, 72, 60); band(X, 0, F, 206, 222, SEC, 4, .82); band(X, 0, F, 470, 473, LINE, 1, .82); nozzle(X, 770, 0, 32)
    canopy(330, 48, 50, 100, 52)
    petals(470, 330, 60, 58, 24, (62, -62, 118, -118))
    for s in (-1, 1):
        strut((X + s * 60, 420, -4), (X + s * 232, 380, -4), 17); ballpod(X + s * 270, 372, -4, 64, s, 0); barrel(X + s * 62, -34, 60, 330, 13)
    fin([(490, 50), (560, 84), (800, 196), (862, 210), (850, 176), (690, 40)], 17, MAIN); fin([(776, 180), (862, 216), (872, 212), (858, 166), (800, 148)], 20, SEC)
    for i in range(3): box(X, 380 + i * 34, -72, 60 - i * 8, 14, 16, DARK, 4)
    cyl((X, 310, -54), (X, 310, -74), 26, GREY); ball(X, 310, -74, 15, 15, 9, LIGHT)
else:  # star: one big glass bubble in an egg, four long limbs thrown wide, gun balls held in front
    F = smooth([(214, 8), (232, 50), (280, 88), (360, 112), (440, 110), (520, 84), (580, 46), (600, 30)])
    lathe(X, 0, F, MAIN, .92, 72, 60); band(X, 0, F, 452, 474, SEC, 5, .92); nozzle(X, 598, 0, 30); canopy(340, 62, 74, 106, 66)
    petals(430, 390, 50, 66, 34, (66, -66, 114, -114))
    for s in (-1, 1):
        ball(X + s * 102, 350, 0, 32, 32, 32, SEC); strut((X + s * 102, 350, 0), (X + s * 196, 262, 0), 17); ballpod(X + s * 218, 236, 0, 58, s, 150)
    for i in range(3): box(X, 330 + i * 34, -98, 62 - i * 8, 14, 16, DARK, 4)
GX = X
exec(SRC[i2:].replace("math.hypot(p[0] - c[0], p[1] - c[1])", "math.dist(p, c)"))
f = int(os.environ.get("PREVIEW", 1))
if f > 1:
    p = A / f"work/inputs/{CODE}/info.json"; j = json.loads(p.read_text())
    for q in ("orig_w", "orig_h", "hd_w", "hd_h"): j[q] *= f
    j["orig_bbox"] = [v * f for v in j["orig_bbox"]]; p.write_text(json.dumps(j))
