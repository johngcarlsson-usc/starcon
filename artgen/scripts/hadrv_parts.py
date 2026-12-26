"""Shared part builders (loft, octa, rod, box, tube) for hadrv_scout.py, on top of bustr_model.py's helpers."""
import os, sys
from pathlib import Path
SRC = (Path(__file__).resolve().parent / "bustr_model.py").read_text()
exec(SRC[:SRC.index("# ---- helmet dome")])
K = 2.; CX = CY = 0
V = lambda l, p, z: Vector((l * K, -(p - 790) * K, z * K))
WHITE = mat("white", (224, 220, 210), .36); WLINE = mat("wline", (120, 118, 112), .5); PALE = mat("pale", (186, 194, 204), .4)
CORE = mat("core", (26, 27, 31), .5); GUN = mat("gun", (12, 12, 15), .3); STEEL = mat("steel", (120, 130, 140), .35, .3); GREYD = mat("greyd", (62, 68, 78), .4, .2)
YEL = mat("yellow", (250, 196, 10), .7); BLK = mat("blk", (14, 14, 16), .7); CAN = mat("canopy", (165, 2, 16), .1, 0, .12); GLOW = mat("glow", (255, 40, 70), .3, 0, 2.2)
for m in (WHITE, PALE, CAN): m.node_tree.nodes["Principled BSDF"].inputs["Coat Weight"].default_value = .6

def loft(R, m, bev=1.6, sharp=25, closed=False):
    """Skin over rings of (l, p, z) points. closed joins last ring to first (hollow shells)."""
    bm = bmesh.new(); Q = [[bm.verts.new(V(*q)) for q in r] for r in R]; n = len(R[0])
    for a, b in list(zip(Q, Q[1:])) + ([(Q[-1], Q[0])] if closed else []):
        for i in range(n): bm.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]))
    if not closed: bm.faces.new(Q[0]); bm.faces.new(Q[-1][::-1])
    return done(bm, m, bev, sharp)
def octa(p, l0, l1, z0, z1, c=.3):
    dl, dz = (l1 - l0) * c, (z1 - z0) * c
    return [(l0 + dl, p, z1), (l1 - dl, p, z1), (l1, p, z1 - dz), (l1, p, z0 + dz), (l1 - dl, p, z0), (l0 + dl, p, z0), (l0, p, z0 + dz), (l0, p, z1 - dz)]
def tubeP(l, z, prof, m, n=40, sharp=35):  # round body along p
    bm = bmesh.new(); R = [[bm.verts.new(V(l + r * math.cos(t), p, z + r * math.sin(t))) for t in (2 * math.pi * i / n for i in range(n))] for p, r in prof]
    for a, b in zip(R, R[1:]):
        for i in range(n): bm.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]))
    bm.faces.new(R[0]); bm.faces.new(R[-1][::-1]); return done(bm, m, 0, sharp)
def bx(l, p, z, dl, dp, dz, m, bev=1.6):
    bm = bmesh.new(); bmesh.ops.create_cube(bm, size=1); bmesh.ops.scale(bm, vec=(dl * K, dp * K, dz * K), verts=bm.verts); bmesh.ops.translate(bm, vec=V(l, p, z), verts=bm.verts); return done(bm, m, bev)
def rod(a, b, r, m, r2=None, bev=1.): return cyl(a, b, r * K, m, None if r2 is None else r2 * K, bev, 32)

# ---- end
