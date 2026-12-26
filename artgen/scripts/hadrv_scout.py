"""Lopsided bubble scout, measured from the owner's reference photos (photos not in the repo).
    blender -b -P scripts/hadrv_scout.py -- <code>     env PAINT=ref for the reference colours, PREVIEW=n for n times larger
Units: reference photo pixels. l = to starboard, p = along the hull (nose small), z = up."""
import os, sys
from pathlib import Path
H = (Path(__file__).resolve().parent / "hadrv_parts.py").read_text()
exec(H[:H.index("# ---- end")].replace("K = 2.", "K = 4.").replace("(p - 790)", "(p - 352)"))
REF = os.environ.get("PAINT") == "ref"
def M(n, c, r, rough=.28, metal=0., glow=0., coat=.6):
    m = mat(n, r if REF else c, rough, metal, glow); m.node_tree.nodes["Principled BSDF"].inputs["Coat Weight"].default_value = coat; return m
CREAM, HOT = (240, 224, 192), (250, 22, 72)  # renders as the owner's neon Red Pink #FA2A55 (250, 42, 85) under the rig
BODY = M("body", CREAM, (112, 118, 124), .42, coat=.25); SEAM = M("seam", (140, 122, 96), (60, 64, 68), .5, coat=0); RED = M("red", HOT, (226, 8, 16), .45, coat=.2)
GUNB = M("gunbody", HOT, (22, 23, 26), .45, coat=.2); PAD = M("pad", HOT, (112, 118, 124), .45, coat=.2); DARKP = M("darkp", (44, 46, 54), (22, 23, 26), .3)
ARM = M("arm", (150, 156, 166), (120, 128, 136), .3, .2); TRIM = M("trim", CREAM, (22, 23, 26)); BORE = M("bore", (6, 6, 8), (6, 6, 8), .7, coat=0)
SKIN = M("skin", (236, 176, 130), (236, 176, 130), .5, coat=0); SUIT = M("suit", (232, 226, 214), (150, 155, 160)); VIS = M("visor", (18, 22, 34), (18, 22, 34), .1); LAMP = M("lamp", (255, 246, 214), (225, 228, 215), .2, 0, .7)
BACK = M("bubble_back", (150, 116, 106), (150, 128, 116), .5, coat=0); BACK.use_backface_culling = True
GLASS = M("bubble_glass", (120, 84, 78), (110, 92, 82), .05, coat=1); GLASS.node_tree.nodes["Principled BSDF"].inputs["Alpha"].default_value = .13; GLASS.surface_render_method = "BLENDED"
SHEEN = M("sheen", (255, 250, 244), (255, 250, 244), .4, 0, .5, 0)

if not REF:
    for m in (RED, GUNB, PAD):  # neon: part of the colour is its own light, so shade never turns it brick red
        b = m.node_tree.nodes["Principled BSDF"]; e = list(b.inputs["Base Color"].default_value); b.inputs["Emission Color"].default_value = e; b.inputs["Emission Strength"].default_value = .52; b.inputs["Base Color"].default_value = [v * .62 for v in e[:3]] + [1]

def prism(out, z0, z1, m, bev=5.):
    """Slab with plan outline [(l, p), ...]."""
    bm = bmesh.new(); n = len(out); a, b = [[bm.verts.new(V(l, p, z)) for l, p in out] for z in (z0, z1)]
    bm.faces.new(a); bm.faces.new(b[::-1])
    for i in range(n): bm.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]))
    return done(bm, m, bev, 30)
def plan(k=0.):  # hull outline: round front corners, tapering tail
    R = [(29 - 15 * (1 - math.sin(t)), 321 + 15 * (1 - math.cos(t))) for t in [math.pi / 2 * i / 8 for i in range(9)]]
    R += [(27.5, 372), (26, 380), (23.5, 398), (19.5, 414), (15, 425), (8.5, 436)]
    R = [(l - k, p + (k if p < 340 else -k if p > 430 else 0)) for l, p in R]; return R + [(-l, p) for l, p in R[::-1]]
def ell(l, p, z, rl, rp, rz, m, n=64, flip=False):
    bm = bmesh.new(); bmesh.ops.create_uvsphere(bm, u_segments=n, v_segments=n // 2, radius=1); bmesh.ops.scale(bm, vec=(rl * K, rp * K, rz * K), verts=bm.verts); bmesh.ops.translate(bm, vec=V(l, p, z), verts=bm.verts)
    o = done(bm, m)
    if flip: o.data.flip_normals()
    return o
def turn(obs0, fn, ang, l, z):  # build fn() and roll it about the line (l, z) along p
    old = set(bpy.data.objects); fn(); bpy.context.view_layer.update(); dg = bpy.context.evaluated_depsgraph_get(); c = V(l, 352, z)
    X = Matrix.Translation(c) @ Matrix.Rotation(-math.radians(ang), 4, "Y") @ Matrix.Translation(-c)
    for o in [o for o in bpy.data.objects if o not in old]: me = bpy.data.meshes.new_from_object(o.evaluated_get(dg)); o.modifiers.clear(); o.data = me; me.transform(X)

# ---- hull: two slabs, a recessed waist, pillars and the red drum
prism(plan(), 14, 28, BODY, 7); prism(plan(), -28, -14, BODY, 7)
prism([(20, 348), (20, 392), (14, 420), (7, 434), (-7, 434), (-14, 420), (-20, 392), (-20, 348)], -15, 15, BODY, 2)
for s in (1, -1):
    bx(s * 23, 334, 0, 8, 12, 30, BODY, 3); prism([(s * a, p) for a, p in ((18, 340), (27.5, 340), (27.5, 377), (18, 377))], -15, 15, BODY, 3)
    for z in (21, -21): bx(s * 28.3, 357, z, 4, 42, 11, PAD, 4)
    # hinged flap and twin exhausts
    prism([(s * 24, 384), (s * 27, 382), (s * 41.5, 412), (s * 39, 414)], -14.5, 14.5, PAD, 2.5); rod((s * 25, 384, -13), (s * 25, 384, 13), 3, ARM)
    d = (s * .56, .83); a = (s * 15, 396)
    for z in (7.2, -7.2):
        rod((a[0], a[1], z), (a[0] + d[0] * 20, a[1] + d[1] * 20, z), 7, DARKP, bev=3); rod((a[0] + d[0] * 18, a[1] + d[1] * 18, z), (a[0] + d[0] * 20.4, a[1] + d[1] * 20.4, z), 4.6, BORE, bev=0)
rod((-19, 336, 0), (19, 336, 0), 13, RED, bev=4); rod((-1, 336, 0), (1, 336, 0), 13.4, SEAM, bev=0); bx(0, 349, 0, 40, 4, 28, DARKP)
for z in (28.05, -28.05):
    if z > 0: bx(0, 378, z, .7, 112, .5, SEAM, 0)
    bx(0, 349, z, 55, .7, .5, SEAM, 0); bx(0, 407, z, 40, .7, .5, SEAM, 0)
prism([(-3.6, 323), (3.6, 323), (3.6, 434), (-3.6, 434)], 27, 28.7, RED if not REF else BODY, 1)  # racing stripe
prism([(-3.6, 323), (3.6, 323), (3.6, 434), (-3.6, 434)], -28.7, -27, RED if not REF else BODY, 1)
# headlight, skid, antenna
rod((-15, 340, 35), (-15, 349, 35), 6, ARM, bev=3); rod((-15, 329, 35), (-15, 340, 35), 5.2, LAMP); rod((-15, 325, 35), (-15, 330, 35), 7, LAMP, bev=5); rod((-15, 334, 35), (-15, 336.5, 35), 6.6, LAMP); bx(-15, 342, 29, 6, 8, 4, ARM)
bx(10, 336, -31, 11, 12, 6, ARM); bx(10, 331, -39, 7, 6, 14, ARM); bx(10, 328.5, -45, 7, 9, 4, ARM)
AP = 484  # the reference's antenna runs to 532; shortened so the ship can be drawn larger
rod((-5, 393, -35), (-5, 400, -35), 5.6, ARM, bev=3); rod((-5, 401, -35), (-5, 409, -35), 6.2, ARM, bev=3); rod((-5, 408, -35), (-5, 427, -35), 3, ARM); rod((-5, 426, -35), (-5, AP, -35), 1.5, DARKP, bev=0); ell(-5, AP, -35, 3.2, 3.2, 3.2, RED, 24); bx(-5, 400, -30, 6, 8, 5, DARKP)

# ---- guns
def arm(a, b):
    f = lambda t: tuple(q + (u - q) * t for q, u in zip(a, b)); rod(a, b, 4.8, ARM); ell(*a, 6.6, 6.6, 6.6, ARM, 32)
    for i in range(11): t = .16 + .062 * i; rod(f(t), f(t + .036), 6.6 if i != 5 else 7.4, ARM if i != 5 else DARKP, bev=1.5)
def gun(l, z, ang):
    def g():
        # cross-section: a plus with chunky arms; -x side faces the hull
        for w, h in ((27, 14), (14, 27), (20, 20)): bx(l, 348, z, w, 62 if w != 20 else 60, h, GUNB, 5)
        prism([(l - 16, 344), (l - 9, 338), (l - 9, 374), (l - 16, 364)], z - 6, z + 6, DARKP, 3)
        for e in (328, 368): loft([[(l + a * 13.8, p, z + b * 7.3) for a, b in ((-1, -1), (-1, 1), (1, 1), (1, -1))] for p in (e - 1.4, e + 1.4)], TRIM, 0); loft([[(l + a * 7.3, p, z + b * 13.8) for a, b in ((-1, -1), (-1, 1), (1, 1), (1, -1))] for p in (e - 1.4, e + 1.4)], TRIM, 0)
    turn(None, g, ang, l, z)
    tubeP(l, z, [(272, 4.4), (273, 5), (290, 7.4), (292, 7.4)], DARKP); rod((l, 271.7, z), (l, 276, z), 3.2, BORE, bev=0)
    for p0, p1, r, m in ((291, 298, 8, RED), (298, 304, 10, DARKP), (304, 311, 8, RED), (311, 319, 10.4, DARKP), (377, 383, 5, DARKP)): rod((l, p0, z), (l, p1, z), r, m, bev=3)
G = ((82, 58, 40), (90, -47, -22))
GUNS = G
for l, z, a in G:
    s = 1 if z > 0 else -1; t = math.radians(a); arm((28, 356, s * 20), (l - 14 * math.cos(t), 356, z - 14 * math.sin(t))); gun(l, z, a)

# ---- bubble cockpit on the port side
BL, BP, BZ = -82, 351, 0
for p in (344, 359): bx(-37, p, 0, 20, 10, 36, DARKP, 4)
bx(-37, 351, 0, 16, 5, 28, ARM, 2)
for z in (24, -24): bx(-45, 351, z, 8, 27, 6, DARKP)
for p in (339.5, 362.5): bx(-45, p, 0, 8, 5, 52, DARKP)
ell(BL, BP, BZ, 40, 46, 41, BACK, 72, True); ell(BL, BP, BZ, 41, 47, 42, GLASS, 72)
n = 72; loft([[(BL + r * 41 * math.cos(t), BP + d, BZ + r * 42 * math.sin(t)) for t in (2 * math.pi * i / n for i in range(n))] for d, r in ((-.9, 1.0), (-.9, 1.014), (.9, 1.014), (.9, 1.0))], RED if not REF else DARKP, 0, closed=True)
# tub, seat, pilot
loft([octa(BP - 36, BL - 9, BL + 9, -16, -4), octa(BP - 24, BL - 24, BL + 24, -28, -2), octa(BP, BL - 31, BL + 31, -31, -2), octa(BP + 22, BL - 25, BL + 25, -26, 2), octa(BP + 34, BL - 12, BL + 12, -16, 2)], DARKP, 3)
bx(BL, BP + 14, 8, 26, 7, 28, DARKP, 6); bx(BL, BP - 24, 1, 22, 8, 8, ARM, 3); bx(BL, BP - 21, 5.4, 14, 3, 1.6, LAMP, 0)
ell(BL, BP + 3, 4, 11, 8.5, 12, SUIT, 32); ell(BL, BP + 2, 22, 12, 12.5, 12, RED, 40); ell(BL, BP - 3.4, 21.5, 9.4, 9.4, 7, VIS, 32)
for s in (1, -1): rod((BL + s * 11, BP + 2, 9), (BL + s * 13, BP - 9, 1), 4, RED); rod((BL + s * 13, BP - 9, 1), (BL + s * 7, BP - 19, 3), 3.6, RED); ell(BL + s * 7, BP - 20, 4, 4, 4, 4, SUIT, 20); ell(BL + s * 11, BP + 3, 9, 5, 5, 5, RED, 20)
# painted highlights on the glass, so it reads as a bubble from every side
def sheen(a0, a1, e, w):
    N = 14; bm = bmesh.new(); R = []
    for i in range(N + 1):
        a = math.radians(a0 + (a1 - a0) * i / N); h = w * math.sin(math.pi * i / N) ** .6 + .05; R.append([bm.verts.new(V(BL + 41.4 * math.cos(q) * math.cos(a), BP - 47.4 * math.cos(q) * math.sin(a), BZ + 42.4 * math.sin(q))) for q in (math.radians(e - h), math.radians(e + h))])
    for x, y in zip(R, R[1:]): bm.faces.new((x[0], x[1], y[1], y[0]))
    done(bm, SHEEN)
sheen(105, 165, 42, 5); sheen(172, 186, 42, 4); sheen(280, 325, -40, 4)

T = SRC[SRC.index("dg = bpy.context"):]; exec(T[:T.index("lo = [min")])
PL, PP = -6, 356  # pivot: middle of the visible mass
c = V(PL, PP, 0); zs = [q[2] for q in P]; c.z = (min(zs) + max(zs)) / 2
R = max(math.dist(q, c) for q in P); C = 72; f = int(os.environ.get("PREVIEW", 1)); k = (C / 2 - .7) / R
B = [C / 2 + (min(q[0] for q in P) - c.x) * k, C / 2 - (max(q[1] for q in P) - c.y) * k, C / 2 + (max(q[0] for q in P) - c.x) * k, C / 2 - (min(q[1] for q in P) - c.y) * k]
(A / f"work/inputs/{CODE}/info.json").write_text(json.dumps({"code": CODE, "name": CODE, "scale": 2, "orig_w": C * f, "orig_h": C * f, "hd_w": 2 * C * f, "hd_h": 2 * C * f, "single_sprite": False, "orig_bbox": [v * f for v in B]}, indent=2))
bpy.ops.export_scene.gltf(filepath=str(A / f"work/models/{CODE}.glb"), export_format="GLB")
at = lambda l, p: [round((v - q) * k * e, 2) for v, q, e in zip(V(l, p, 0)[:2], c, (1, -1))]
print("MODEL size px", B[2] - B[0], B[3] - B[1], "verts", len(P), "MUZZLES", [at(l, 272) for l, z, a in GUNS], "NOZZLES", [at(s * 26, 413) for s in (-1, 1)], "BUBBLE", at(BL, BP))
