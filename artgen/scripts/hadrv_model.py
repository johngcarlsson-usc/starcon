"""Kitamura (bustr) with tweaks: same helmet dome, trim and finish, on four toy wheels.
    blender -b -P scripts/hadrv_model.py -- <code>     (code hadrv1 / hadrv2 = concept variants)
Reuses the helpers, dome and export of bustr_model.py. Env PREVIEW=n renders n times larger."""
import os, sys
from pathlib import Path
SRC = (Path(__file__).resolve().parent / "bustr_model.py").read_text()
i0, i1, i2 = SRC.index("# ---- helmet dome"), SRC.index("# ---- ear discs"), SRC.index("dg = bpy.context")
exec(SRC[:i0])
VAR = CODE[-1] if CODE[-1].isdigit() else "1"
PAINT = {"1": ((244, 104, 16), (255, 226, 170)), "2": ((112, 44, 200), (255, 190, 40))}
def paint(m, c, k=1.):
    b = m.node_tree.nodes["Principled BSDF"]; b.inputs["Base Color"].default_value = [min(1, ((v / 255 + .055) / 1.055) ** 2.4 * k) for v in c] + [1]
p, q = PAINT[VAR]; paint(MAIN, p); paint(RIDGE, p, 1.35); paint(LINE, p, .25); paint(SEC, q); paint(SLINE, q, .35)
TYRE = mat("tyre", (44, 47, 55), .3); KNOB = mat("knob", (74, 79, 90), .5);
exec(SRC[i0:i1].replace("X, Y = 490, 452", "X, Y = 512, 450"))

def lathex(x, y, z, prof, m, s=1, n=64, sharp=60):
    """Round body about the left-right axis: prof = [(dx, r), ...], s = side."""
    bm = bmesh.new(); R = []
    for dx, r in prof: R.append([bm.verts.new(V(x + s * dx, y + r * math.cos(t), z + r * math.sin(t))) for t in (2 * math.pi * i / n for i in range(n))])
    for a, b in zip(R, R[1:]):
        for i in range(n): bm.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]))
    bm.faces.new(R[0]); bm.faces.new(R[-1][::-1]); return done(bm, m, 0, sharp)
def wheel(x, y, z, r, w, s, n=9):
    """Fat shiny toy wheel: rounded tyre, two rows of big knobs, paint band, dished hub."""
    e = [(math.sin(a), math.cos(a)) for a in [math.radians(t) for t in range(-90, 91, 10)]]
    lathex(x, y, z, [(w * u, r * .62 + r * .29 * c ** .6 if c > 1e-6 else r * .62) for u, c in e], TYRE, s)
    lathex(x, y, z, [(-w * .17, r * .8), (-w * .17, r * .945), (-w * .1, r * .965), (w * .1, r * .965), (w * .17, r * .945), (w * .17, r * .8)], SEC, s)
    for row in (-1, 1):
        for i in range(n):
            t = 2 * math.pi * (i + (row > 0) * .5) / n; bm = bmesh.new(); bmesh.ops.create_cube(bm, size=1)
            bmesh.ops.scale(bm, vec=(w * .62, r * .40, r * .26), verts=bm.verts)
            bmesh.ops.translate(bm, vec=(row * w * .56, 0, r * .87), verts=bm.verts)
            bmesh.ops.rotate(bm, cent=(0, 0, 0), matrix=Matrix.Rotation(t, 3, "X"), verts=bm.verts)
            bmesh.ops.translate(bm, vec=V(x, y, z), verts=bm.verts); done(bm, KNOB, r * .055)
    for d in (1, -1):
        lathex(x, y, z, [(w * .5, r * .66), (w * 1.0, r * .62), (w * 1.05, r * .54), (w * .95, r * .48), (w * .8, r * .44)], SEC, s * d)
        lathex(x, y, z, [(w * .5, r * .45), (w * .95, r * .42), (w * 1.12, r * .3), (w * 1.18, r * .1)], MAIN, s * d)
        lathex(x, y, z, [(w * .9, r * .17), (w * 1.24, r * .15), (w * 1.28, r * .08)], GREY, s * d)
def tube(pts, r, m):
    for a, b in zip(pts, pts[1:]): cyl(a, b, r, m, bev=0, n=20)
    for a in pts: ball(*a, r, r, r, m, n=20)
def hoop(y, k, r, m, a0=8, a1=172, n=22):
    """Roll-cage hoop across the dome."""
    c = math.sqrt(max(0, 1 - ((y - (Y - 12)) / 262) ** 2)); P = []
    for i in range(n + 1):
        a = math.radians(a0 + (a1 - a0) * i / n); P.append((X + (184 * c + k) * math.cos(a), y, 14 + (158 * c + k) * math.sin(a)))
    tube(P, r, m); return P
def gun(x, z, y0, y1):
    lathe(x, z, [(y0 + 34, 21), (y1, 21)], GREY); lathe(x, z, [(y0, 22), (y0 + 5, 30), (y0 + 36, 30), (y0 + 42, 22)], DARK)
    cyl((x, y0 + 3, z), (x, y0 - 3, z), 17, LIGHT, bev=0); lathe(x, z, [(y0 + 66, 22), (y0 + 69, 28), (y0 + 92, 28), (y0 + 95, 22)], SEC)
    lathe(x, z, [(y1 - 40, 20), (y1 - 24, 36), (y1 + 50, 40), (y1 + 70, 20)], MAIN, sharp=60)
def arm(s, x0, y0, x1, y1, z):
    cyl((X + s * x0, y0, -34), (X + s * x1, y1, z), 24, SEC, bev=4); cyl((X + s * (x0 * .5 + x1 * .5), y0 * .5 + y1 * .5, (z - 34) / 2), (X + s * (x1 - 2), y1, z), 32, GREY, bev=5)
    ball(X + s * x0, y0, -34, 40, 40, 40, MAIN)

FY, RY = (258, 760) if VAR == "1" else (246, 742)
FR, RR = (100, 120) if VAR == "1" else (104, 142)
FX, RX, WZ = 254, 282, -20
for s in (-1, 1):
    wheel(X + s * FX, FY, WZ, FR, 52, s); wheel(X + s * RX, RY, WZ, RR, 60 if VAR == "1" else 74, s, 10)
    arm(s, 128, 330, FX - 40, FY, WZ); arm(s, 120, 630, RX - 50, RY, WZ)
    gun(X + s * 92, -40, 112, 262)
    for r, d, m in ((66, 30, SEC), (48, 38, MAIN), (27, 46, GREY)): cyl((X + s * 170, 452, 8), (X + s * (196 + d), 452, 8), r, m, bev=6)
if VAR == "1":  # Kitamura's engine boots stay
    for bx in (X - 104, X + 104):
        bz = -16
        lathe(bx, bz, [(620, 34), (630, 48), (660, 60), (724, 68), (800, 80), (872, 84), (896, 78), (904, 66)], MAIN, sharp=60)
        lathe(bx, bz, [(772, 74), (775, 82), (838, 89), (841, 80)], SEC); lathe(bx, bz, [(864, 80), (865, 84.8), (868, 84.8), (869, 80)], LINE)
        lathe(bx, bz, [(898, 56), (902, 60), (938, 53), (942, 47)], GREY); cyl((bx, 938, bz), (bx, 945, bz), 38, BLACK, bev=0); cyl((bx, 940, bz), (bx, 948, bz), 20, LIGHT, bev=0)
        box(bx, 694, 48, 26, 66, 16, GREY, 6, -.17); box(bx, 700, -84, 30, 80, 14, DARK, 5, .17)
    EY = 730
else:  # open engine with fat fins and two round exhausts
    EY = 750
    for s in (-1, 1):
        lathe(X + s * 74, -6, [(700, 40), (712, 52), (850, 56), (862, 44)], DARK)
        for i in range(4): lathe(X + s * 74, -6, [(716 + i * 36, 50), (719 + i * 36, 66), (733 + i * 36, 66), (736 + i * 36, 50)], GREY)
        lathe(X + s * 74, -6, [(850, 40), (858, 52), (880, 56), (884, 50)], SEC); lathe(X + s * 74, -6, [(876, 48), (930, 58), (936, 52)], GREY)
        cyl((X + s * 74, 930, -6), (X + s * 74, 939, -6), 42, BLACK, bev=0); cyl((X + s * 74, 932, -6), (X + s * 74, 942, -6), 22, LIGHT, bev=0)
box(X, EY, -2, 60, 110, 90, DARK, 16)
for i in range(3): box(X, EY - 34 + i * 34, 44, 72, 16, 26, GREY, 5); box(X, EY - 34 + i * 34, -52, 72, 16, 22, GREY, 5)
# roll cage
h1, h2 = (Y - 40, Y + 130) if VAR == "1" else (Y - 70, Y + 170)
k = 24 if VAR == "1" else 34
a = hoop(h1, k, 11, SEC); b = hoop(h2, k, 11, SEC)
for i in (5, 17):
    m = [((1 - t) * a[i][0] + t * b[i][0], (1 - t) * a[i][1] + t * b[i][1]) for t in (0, .25, .5, .75, 1)]
    off = (math.hypot(a[i][0] - X, a[i][2] - 14)); P2 = []
    for t, (mx, my) in zip((0, .25, .5, .75, 1), m):
        zz = (1 - t) * a[i][2] + t * b[i][2] + 26 * math.sin(math.pi * t); P2.append((mx + (1 if mx > X else -1) * 10 * math.sin(math.pi * t), my, zz))
    tube(P2, 11, SEC)
GX = X + 92
exec(SRC[i2:])
f = int(os.environ.get("PREVIEW", 1))
if f > 1:
    p = A / f"work/inputs/{CODE}/info.json"; j = json.loads(p.read_text())
    for q in ("orig_w", "orig_h", "hd_w", "hd_h"): j[q] *= f
    j["orig_bbox"] = [v * f for v in j["orig_bbox"]]; p.write_text(json.dumps(j))
