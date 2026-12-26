"""Two-tone side-cannon ship (owner's pick: concept B). Exact Blender model.
    blender -b -P scripts/bustr_model.py -- <code>
Units: pixels of the 1024 px layout (scripts/bustr_layouts.py, Bs): x right, y down, z up.
Material names main* / second* are the two recolourable paints (see two_tone_render.py)."""
import bpy, bmesh, json, math, sys
from mathutils import Vector, Matrix
from pathlib import Path
A = Path(__file__).resolve().parent.parent
CODE = sys.argv[-1]
bpy.ops.wm.read_factory_settings(use_empty=True)
CX, CY = 512, 520
V = lambda x, y, z: Vector((x - CX, CY - y, z))

def mat(n, c, rough=.42, metal=0., glow=0.):
    m = bpy.data.materials.new(n); m.use_nodes = True; b = m.node_tree.nodes["Principled BSDF"]
    lin = [((v / 255 + .055) / 1.055) ** 2.4 if v > 10 else v / 255 / 12.92 for v in c] + [1]
    b.inputs["Base Color"].default_value = lin; b.inputs["Roughness"].default_value = rough; b.inputs["Metallic"].default_value = metal
    if glow: b.inputs["Emission Color"].default_value = lin; b.inputs["Emission Strength"].default_value = glow
    return m
MAIN = mat("main", (30, 68, 205)); LINE = mat("main_line", (10, 24, 96), .5); RIDGE = mat("main_ridge", (44, 88, 226))
SEC = mat("second", (70, 214, 240)); SLINE = mat("second_line", (30, 130, 160), .5)
GREY = mat("grey", (150, 156, 164), .32, .4); DARK = mat("dark", (52, 56, 64), .4, .3); BLACK = mat("black", (14, 15, 18), .6)
RED = mat("gem", (232, 24, 30), .12, 0, .25); LIGHT = mat("light", (235, 248, 255), .4, 0, .8)

def done(bm, m, bev=0., sharp=35):
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new("p"); bm.to_mesh(me); bm.free(); me.materials.append(m)
    o = bpy.data.objects.new("p", me); bpy.context.collection.objects.link(o)
    for p in me.polygons: p.use_smooth = True
    me.set_sharp_from_angle(angle=math.radians(sharp))
    if bev:
        b = o.modifiers.new("b", "BEVEL"); b.width = bev; b.segments = 3; b.limit_method = "ANGLE"; b.angle_limit = math.radians(25); b.harden_normals = True
    return o

def ball(x, y, z, rx, ry, rz, m, cut=None, n=72):
    """Ellipsoid; cut = 'up'/'down' keeps that half."""
    bm = bmesh.new(); bmesh.ops.create_uvsphere(bm, u_segments=n, v_segments=n // 2, radius=1)
    if cut:
        s = 1 if cut == "up" else -1
        bmesh.ops.bisect_plane(bm, geom=bm.verts[:] + bm.edges[:] + bm.faces[:], plane_co=(0, 0, 0), plane_no=(0, 0, -s), clear_outer=True)
        bmesh.ops.holes_fill(bm, edges=[e for e in bm.edges if e.is_boundary])
    bmesh.ops.scale(bm, vec=(rx, ry, rz), verts=bm.verts); bmesh.ops.translate(bm, vec=V(x, y, z), verts=bm.verts)
    return done(bm, m)

def lathe(x, z, prof, m, zs=1., n=64, sharp=35):
    """Round body along the nose axis: prof = [(y, r), ...]."""
    bm = bmesh.new(); R = []
    for y, r in prof:
        R.append([bm.verts.new(V(x + r * math.cos(t), y, z + r * zs * math.sin(t))) for t in (2 * math.pi * i / n for i in range(n))])
    for a, b in zip(R, R[1:]):
        for i in range(n): bm.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]))
    bm.faces.new(R[0]); bm.faces.new(R[-1][::-1])
    return done(bm, m, 0, sharp)

def cyl(a, b, r, m, r2=None, bev=3., n=48):
    a, b = V(*a), V(*b); d = b - a; bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=n, radius1=r, radius2=r if r2 is None else r2, depth=d.length,
                          matrix=Matrix.Translation((a + b) / 2) @ d.to_track_quat("Z", "Y").to_matrix().to_4x4())
    return done(bm, m, bev)

def box(x, y, z, dx, dy, dz, m, bev=6., rx=0.):
    bm = bmesh.new(); bmesh.ops.create_cube(bm, size=1); bmesh.ops.scale(bm, vec=(dx, dy, dz), verts=bm.verts)
    if rx: bmesh.ops.rotate(bm, cent=(0, 0, 0), matrix=Matrix.Rotation(rx, 3, "X"), verts=bm.verts)
    bmesh.ops.translate(bm, vec=V(x, y, z), verts=bm.verts); return done(bm, m, bev)

def strip(cx, cy, ry, rz, z0, w, t0, t1, lo, hi, m, side=1, n=40, bev=3.):
    """Raised band over an ellipsoid along the nose axis, from angle t0 to t1 (0 = nose, 180 = tail)."""
    bm = bmesh.new(); R = []
    for i in range(n + 1):
        t = math.radians(t0 + (t1 - t0) * i / n); q = []
        for dx, k in ((-w, lo), (w, lo), (w, hi), (-w, hi)):
            q.append(bm.verts.new(V(cx + dx, cy - (ry + k) * math.cos(t), z0 + side * (rz + k) * math.sin(t))))
        R.append(q)
    for a, b in zip(R, R[1:]):
        for i in range(4): bm.faces.new((a[i], a[(i + 1) % 4], b[(i + 1) % 4], b[i]))
    bm.faces.new(R[0]); bm.faces.new(R[-1][::-1]); return done(bm, m, bev)

# ---- helmet dome: cyan rim, blue shell, blue belly
X, Y = 490, 452
ball(X, Y + 8, 0, 208, 290, 62, SEC)
ball(X, Y - 12, 14, 184, 262, 158, MAIN, "up"); ball(X, Y - 6, -14, 184, 262, 118, MAIN, "down")
strip(X, Y - 12, 262, 158, 14, 25, 12, 158, -8, 12, RIDGE)
def on(t, k=0): a = math.radians(t); return Y - 12 - (262 + k) * math.cos(a), 14 + (158 + k) * math.sin(a)
y, z = on(47, 12); sl = math.radians(90 - 47) * .62
box(X, y, z, 64, 64, 18, SEC, 7, sl); box(X, y - 3, z + 8, 42, 42, 18, RED, 7, sl)
# seam across the dome
bm = bmesh.new(); n = 64; R = []
for i in range(n + 1):
    a = math.pi * i / n
    R.append([bm.verts.new(V(X + (184 * .986 + k) * math.cos(a), Y + 32 + dy, 14 + (158 * .986 + k) * math.sin(a))) for dy, k in ((-2.4, -4), (2.4, -4), (2.4, 1.2), (-2.4, 1.2))])
for a, b in zip(R, R[1:]):
    for i in range(4): bm.faces.new((a[i], a[(i + 1) % 4], b[(i + 1) % 4], b[i]))
done(bm, LINE)
# ---- belly detail (seen during the roll)
strip(X, Y - 6, 262, 118, -14, 46, 38, 140, -8, 8, SEC, -1)
cyl((X, Y + 10, -118), (X, Y + 10, -146), 40, GREY); cyl((X, Y + 10, -140), (X, Y + 10, -149), 27, DARK, bev=1.5); ball(X, Y + 10, -146, 14, 14, 9, LIGHT)
for s in (-1, 1):
    for i in range(3): box(X + s * 92, Y - 34 + i * 34, -112, 54, 15, 16, DARK, 4)
    box(X + s * 78, Y + 120, -92, 40, 54, 20, GREY, 6)
# ---- ear discs: left in the open, right as the cannon's shoulder
for s, x0 in ((-1, 290), (1, 662)):
    for r, d, m in ((74, 34, SEC), (54, 42, MAIN), (30, 50, GREY)):
        cyl((x0 - s * 26, 408, 12), (x0 + s * d, 408, 12), r, m, bev=6)
# ---- arm cannon: round, oversized, bore glowing
GX = 776
lathe(GX, 6, [(232, 62), (236, 74), (262, 88), (300, 94), (372, 96), (470, 94), (520, 84), (556, 62), (572, 36), (578, 8)], MAIN, sharp=60)
lathe(GX, 6, [(296, 92), (300, 99), (376, 101), (380, 94)], SEC)
for q in (420, 474): lathe(GX, 6, [(q, 90), (q + 1, 96.4), (q + 4, 96.4), (q + 5, 90)], LINE)
lathe(GX, 6, [(128, 62), (240, 62)], GREY); lathe(GX, 6, [(228, 66), (232, 74), (244, 74), (248, 66)], DARK)
bm = bmesh.new(); prof = [(104, 58), (100, 64), (100, 72), (106, 78), (146, 78), (154, 70), (156, 62), (156, 40), (112, 48)]; R = []
for yy, r in prof: R.append([bm.verts.new(V(GX + r * math.cos(t), yy, 6 + r * math.sin(t))) for t in (2 * math.pi * i / 64 for i in range(64))])
for a, b in zip(R, R[1:] + R[:1]):
    for i in range(64): bm.faces.new((a[i], a[(i + 1) % 64], b[(i + 1) % 64], b[i]))
done(bm, GREY); cyl((GX, 150, 6), (GX, 126, 6), 47, LIGHT, bev=0)
box(GX, 440, 98, 30, 76, 18, GREY, 6); box(GX, 440, -86, 34, 90, 18, DARK, 6)
# ---- port pod
PX = 262
lathe(PX, -4, [(414, 34), (420, 50), (440, 62), (480, 68), (600, 68), (634, 56), (656, 34), (662, 8)], MAIN, sharp=60)
lathe(PX, -4, [(498, 66), (501, 72.5), (568, 72.5), (571, 66)], SEC)
lathe(PX, -4, [(392, 30), (396, 38), (420, 38)], GREY); cyl((PX, 396, -4), (PX, 389, -4), 25, LIGHT, bev=0)
cyl((PX, 540, -4), (X - 120, 520, -4), 34, DARK)
# ---- engine boots
for bx, s in ((372, -1), (624, 1)):
    bz = -16
    lathe(bx, bz, [(610, 34), (620, 48), (650, 60), (720, 72), (800, 88), (880, 92), (906, 86), (914, 72)], MAIN, sharp=60)
    lathe(bx, bz, [(772, 80), (775, 90), (838, 97), (841, 88)], SEC)
    lathe(bx, bz, [(872, 88), (873, 92.8), (876, 92.8), (877, 88)], LINE)
    lathe(bx, bz, [(908, 62), (912, 66), (950, 58), (954, 52)], GREY); cyl((bx, 950, bz), (bx, 957, bz), 42, BLACK, bev=0); cyl((bx, 952, bz), (bx, 960, bz), 22, LIGHT, bev=0)
    box(bx, 690, 56, 26, 70, 16, GREY, 6, -.17); box(bx, 700, -88, 30, 80, 14, DARK, 5, .17)
box(X + 6, 736, -4, 96, 90, 74, SEC, 22); box(X + 6, 742, 36, 52, 46, 12, DARK, 5)

dg = bpy.context.evaluated_depsgraph_get(); P = []; G = {}
for o in list(bpy.data.objects):
    me = bpy.data.meshes.new_from_object(o.evaluated_get(dg)); o.modifiers.clear(); o.data = me
    P += [tuple(v.co) for v in me.vertices]; G.setdefault(me.materials[0].name, []).append(o)
for n, obs in G.items():
    bpy.ops.object.select_all(action="DESELECT")
    for o in obs: o.select_set(True)
    bpy.context.view_layer.objects.active = obs[0]
    if len(obs) > 1: bpy.ops.object.join()
    obs[0].name = n
lo = [min(p[i] for p in P) for i in range(3)]; hi = [max(p[i] for p in P) for i in range(3)]
c = [(a + b) / 2 for a, b in zip(lo, hi)]; R = max(math.hypot(p[0] - c[0], p[1] - c[1]) for p in P)
C = 72; k = (C / 2 - .7) / R; hw, hh = (hi[0] - lo[0]) / 2 * k, (hi[1] - lo[1]) / 2 * k
(A / f"work/inputs/{CODE}/info.json").write_text(json.dumps({"code": CODE, "name": CODE, "scale": 2, "orig_w": C, "orig_h": C, "hd_w": 2 * C, "hd_h": 2 * C,
    "single_sprite": False, "orig_bbox": [C / 2 - hw, C / 2 - hh, C / 2 + hw, C / 2 + hh]}, indent=2))
bpy.ops.export_scene.gltf(filepath=str(A / f"work/models/{CODE}.glb"), export_format="GLB")
print("MODEL size px", 2 * hw, 2 * hh, "k", k, "muzzle", (GX - CX - c[0]) * k, -(CY - 100 - c[1]) * k, "verts", len(P))
