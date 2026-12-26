"""Janari Threshold (janth): exact 3D model measured from reference views.
    blender -b -P scripts/janth_model.py
Units: pixels of the top view. s = distance from the nose side (small = nose), x = right,
z = up. Writes work/models/janth.glb (nose +Y, top +Z) and work/inputs/janth/info.json."""
import bpy, bmesh, json, math
from mathutils import Vector, Matrix
from pathlib import Path
A = Path(__file__).resolve().parent.parent
bpy.ops.wm.read_factory_settings(use_empty=True)
S0 = 760
V = lambda x, s, z: Vector((x, S0 - s, z))

def mat(n, c, rough=.3, metal=0., glow=0., coat=0.):
    m = bpy.data.materials.new(n); m.use_nodes = True; b = m.node_tree.nodes["Principled BSDF"]
    lin = [((v / 255 + .055) / 1.055) ** 2.4 if v > 10 else v / 255 / 12.92 for v in c] + [1]
    b.inputs["Base Color"].default_value = lin
    b.inputs["Roughness"].default_value = rough; b.inputs["Metallic"].default_value = metal
    if glow:
        b.inputs["Emission Color"].default_value = lin; b.inputs["Emission Strength"].default_value = glow
    return m
RED = mat("red", (205, 16, 22), .28); DRED = mat("darkred", (96, 6, 10), .5)
WHITE = mat("white", (238, 240, 243), .3); GREY = mat("grey", (140, 147, 155), .35, .5)
DGREY = mat("darkgrey", (62, 66, 72), .45, .4); BLACK = mat("black", (50, 52, 60), .38, .2)
GLASS = mat("glass", (26, 36, 42), .08, .2); BLUE = mat("blue", (20, 90, 225), .3)
LIME = mat("lime", (150, 235, 20), .5, 0, 1.2)

def finish(bm, m, bev=0., smooth=False, seg=2):
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new("p"); bm.to_mesh(me); bm.free(); me.materials.append(m)
    o = bpy.data.objects.new("p", me); bpy.context.collection.objects.link(o)
    if bev:
        b = o.modifiers.new("b", "BEVEL"); b.width = bev; b.segments = seg; b.limit_method = "ANGLE"
        b.angle_limit = math.radians(20); b.harden_normals = True
    for p in me.polygons: p.use_smooth = True
    if not smooth or bev:
        me.set_sharp_from_angle(angle=math.radians(35))
    return o

def loft(secs, m, bev=0.):
    """secs: list of (s, [(x, z), ...]) with equal point counts."""
    bm = bmesh.new(); rings = [[bm.verts.new(V(x, s, z)) for x, z in pts] for s, pts in secs]
    n = len(rings[0])
    for a, b in zip(rings, rings[1:]):
        for i in range(n): bm.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]))
    bm.faces.new(rings[0]); bm.faces.new(rings[-1][::-1])
    return finish(bm, m, bev)

def octo(w, h, fw=.75, fh=.36, cx=0, cz=0):
    a, b = w * fw, h * fh
    return [(cx + x, cz + z) for x, z in ((-a, h), (a, h), (w, b), (w, -b), (a, -h), (-a, -h), (-w, -b), (-w, b))]

def box(x, s, z, dx, ds, dz, m, bev=1., rot=0., about=None):
    bm = bmesh.new(); bmesh.ops.create_cube(bm, size=1)
    bmesh.ops.scale(bm, vec=(dx, ds, dz), verts=bm.verts); bmesh.ops.translate(bm, vec=V(x, s, z), verts=bm.verts)
    if rot: bmesh.ops.rotate(bm, cent=about or V(x, s, z), matrix=Matrix.Rotation(rot, 3, "Y"), verts=bm.verts)
    return finish(bm, m, bev)

def rod(a, b, r, m, r2=None, bev=.6, n=40):
    a, b = V(*a), V(*b); d = b - a; bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=n, radius1=r, radius2=r if r2 is None else r2, depth=d.length,
                          matrix=Matrix.Translation((a + b) / 2) @ d.to_track_quat("Z", "Y").to_matrix().to_4x4())
    return finish(bm, m, bev)

def ball(x, s, z, r, m, sc=(1, 1, 1)):
    bm = bmesh.new(); bmesh.ops.create_uvsphere(bm, u_segments=48, v_segments=28, radius=r)
    bmesh.ops.scale(bm, vec=sc, verts=bm.verts); bmesh.ops.translate(bm, vec=V(x, s, z), verts=bm.verts)
    return finish(bm, m, 0, True)

# ---- main hull
loft([(666, octo(43, 27, .82, .5)), (672, octo(48, 32, .82, .48)), (692, octo(61, 43, .78, .42)), (735, octo(75, 52)),
      (958, octo(75, 52)), (966, octo(72, 49))], RED, 1.6)
loft([(898, octo(76.6, 53.6)), (916, octo(76.6, 53.6))], WHITE, .8)
for s in (772, 812, 886, 928, 944): loft([(s, octo(75.35, 52.35)), (s + 1.3, octo(75.35, 52.35))], DRED)
for sx in (-32, 32):
    for sg in (1, -1): box(sx * 1.05, 830, sg * 52.0, 1.2, 130, .7, DRED, 0)
# stern: black frame, lime engine
box(0, 965, 0, 124, 10, 74, BLACK, 1.5); box(0, 969, 0, 108, 8, 58, LIME, .5)
for i in range(-3, 4): box(i * 15.4, 973, 0, 1.4, 1.5, 58, DGREY, 0)
# lengthwise nose stripes wrapping over the nose, with ribs beside them
prof = [(664.5, 0), (664.5, 27.5), (691, 44.2), (735, 53.2), (752, 53.2)]
for x, w, m, lift in ((14, 7, WHITE, 1.2), (-14, 7, WHITE, 1.2), (27, 5, RED, 2.2), (0, 6, RED, 2.2), (-27, 5, RED, 2.2)):
    for sg in (1, -1):
        for (s0, z0), (s1, z1) in zip(prof, prof[1:]):
            q = [(x - w / 2, x + w / 2)]
            bm = bmesh.new(); d = Vector((s1 - s0, z1 - z0)).normalized(); nn = Vector((-d.y, d.x)) * lift
            pts = [(s0, z0), (s1, z1), (s1 + nn.x, z1 + nn.y), (s0 + nn.x, z0 + nn.y)]
            a = [bm.verts.new(V(x - w / 2, s, sg * z)) for s, z in pts]; b = [bm.verts.new(V(x + w / 2, s, sg * z)) for s, z in pts]
            bm.faces.new(a); bm.faces.new(b[::-1])
            for i in range(4): bm.faces.new((a[i], b[i], b[(i + 1) % 4], a[(i + 1) % 4]))
            finish(bm, m)
# turbine hatch
tx, ts = -17, 848
rod((tx, ts, 50), (tx, ts, 56), 35, GREY, bev=1.5, n=64); rod((tx, ts, 55), (tx, ts, 56.6), 28, DGREY, n=64)
for i in range(12):
    a = i * math.pi / 6; bm = bmesh.new(); bmesh.ops.create_cube(bm, size=1)
    bmesh.ops.scale(bm, vec=(13, 4.2, 3), verts=bm.verts); bmesh.ops.translate(bm, vec=(22.5, 0, 0), verts=bm.verts)
    bmesh.ops.rotate(bm, cent=(0, 0, 0), matrix=Matrix.Rotation(a, 3, "Z") @ Matrix.Rotation(.35, 3, "X"), verts=bm.verts)
    bmesh.ops.translate(bm, vec=V(tx, ts, 57.2), verts=bm.verts); finish(bm, GREY, .4)
ball(tx, ts, 55, 17, RED, (1, 1, .42))
# blue-tipped fitting, stern bolts, belly grille, port side dome
rod((31, 798, 57), (31, 780, 57), 6, GREY); rod((31, 781, 57), (31, 767, 57), 6.6, BLUE, 5)
for x in (38, -46):
    for s in (926, 953): rod((x, s, 51), (x, s, 53.6), 4, DRED, bev=.3, n=20)
for i in range(9): box(18, 772 + i * 7.6, -53, 32, 5, 4, GREY, .6)
rod((-31, 855, -51), (-31, 855, -56), 8, GREY)
ball(-74, 775, 0, 24, WHITE, (.5, 1, 1)); rod((-85, 775, 0), (-87.5, 775, 0), 3.5, BLACK, bev=.2, n=20)
# ---- pylon
loft([(731, [(130, -2), (140, -2), (140, -16), (130, -16)]), (817, [(130, -2), (140, -2), (140, -16), (130, -16)])], WHITE)
bm = bmesh.new()
t = [(140, 731), (140, 818), (68, 834), (68, 748)]
up = [bm.verts.new(V(x, s, -1)) for x, s in t]; dn = [bm.verts.new(V(x, s, -17)) for x, s in t]
bm.faces.new(up); bm.faces.new(dn[::-1])
for i in range(4): bm.faces.new((up[i], dn[i], dn[(i + 1) % 4], up[(i + 1) % 4]))
finish(bm, WHITE, 1.4)
for x in (92, 104): box(x, 783, -.6, 5, 34, 1.4, RED, .2)
box(80, 790, 0, 14, 36, 10, RED, 1.5)
# ---- cockpit pod
PX, B = 169.5, -63
out = [(553, 14), (560, 19), (620, 33.5), (836, 33.5), (881, 18)]
loft([(s, [(PX - w, -44), (PX + w, -44), (PX + w * .98, B + 5), (PX + w * .8, B), (PX - w * .8, B), (PX - w * .98, B + 5)]) for s, w in out], RED, 1.2)
def pod(w, top, f=.62): return [(PX - w * f, top), (PX + w * f, top), (PX + w, top - 15), (PX + w, -45), (PX - w, -45), (PX - w, top - 15)]
loft([(680, pod(33, 8)), (836, pod(33, 8)), (879, pod(18, 2))], RED, 1.2)
gl = [(558, 14, -40), (572, 19, -28), (590, 24, -15), (612, 28.5, -4), (640, 31, 4), (681, 32, 8)]
loft([(s, [(PX - w * .55, t), (PX + w * .55, t), (PX + w * .93, max(t - 13, -43.5)), (PX + w, -44), (PX - w, -44), (PX - w * .93, max(t - 13, -43.5))]) for s, w, t in gl], GLASS, 1.0)
for s, w, t in ((641, 31.6, 4.6),): loft([(q, [(PX - w * .55, t), (PX + w * .55, t), (PX + w * .94, t - 13), (PX + w, -44), (PX - w, -44), (PX - w * .94, t - 13)]) for q in (s, s + 3)], DGREY)
box(PX, 763, 10, 35, 164, 8, WHITE, 1.5)
for s in (715, 750, 785, 815): box(PX, s, 14, 35.4, 1.1, .8, GREY, 0)
box(PX, 836, 15, 20, 38, 12, RED, 4); rod((PX, 838, 18), (PX, 838, 27), 8, BLACK); rod((PX, 855, 14), (PX, 868, 14), 6, GREY)
# dish and sensors
rod((PX, 716, 24), (PX, 712, 24), 13, GREY, 9); rod((PX, 712, 24), (PX, 696, 24), 2, GREY, bev=0)
box(PX + 3, 722, 19, 9, 10, 14, GREY, 1)
for dx in (-6, 4): rod((PX + dx, 676, 14), (PX + dx, 650, 13), 4.2, GREY)
rod((PX + 13, 684, 13), (PX + 13, 628, 12), 2, GREY, bev=0)
# sphere, side vents, underside gun and blue antenna
ball(PX + 47, 732, -26, 33, WHITE); rod((PX + 30, 732, -26), (PX + 38, 732, -26), 28, WHITE)
for i in range(3): box(PX + 33, 800, -22 - i * 7, 3, 28, 3.4, GREY, .4)
for sx in (-9, 0, 9): box(PX + sx, 880, -26, 7, 5, 36, BLACK, .6)
rod((PX, 696, -66), (PX, 575, -71), 4, BLACK); rod((PX, 585, -70.6), (PX, 566, -71.4), 6, BLACK); rod((PX, 696, -62), (PX, 696, -74), 11, BLACK)
for s in (612, 640, 668): rod((PX, s, -69.5), (PX, s + 7, -69.2), 6, BLACK)
rod((PX + 4, 772, -62), (PX + 4, 772, -72), 5, GREY); rod((PX + 4, 772, -72), (PX + 4, 772, -98), 4.4, BLUE, 2.5)
# ---- port arms, gun housings, guns
def housing(x, s, z, ang):
    o = V(x, s, z)
    b = box(x, s, z, 66, 72, 66, WHITE, 23, ang)
    b.modifiers["b"].segments = 5
    for dz in (-15, 0, 15):
        for face in (-1, 1):  # vent slots, outer end and top/bottom
            box(x - 32.6, s + 4 + dz, z + face * 15, 2.4, 6, 13, BLACK, 1, ang, o)
            box(x - 6, s + 4 + dz, z + face * 32.6, 15, 6, 2.4, BLACK, 1, ang, o)
    box(x, s + 35.5, z, 26, 3, 24, BLACK, 1, ang, o); box(x, s - 35, z, 34, 4, 30, DGREY, 1, ang, o)
    rod((x - 26, s + 4, z), (x - 34, s + 4, z), 0.01, BLACK)
for (x, s, z), (ax, as_, az) in (((-165, 880, 71), (-55, 868, 20)), ((-143, 862, -68), (-52, 872, -20))):
    d = Vector((x - ax, z - az)); ang = -math.atan2(d.y, -d.x) * (-1)
    rod((ax, as_, az), (x, s, z), 15.5, RED, bev=0)
    a, b = Vector((ax, as_, az)), Vector((x, s, z))
    for f in (.36, .5): 
        p, q = a.lerp(b, f), a.lerp(b, f + .012); rod(p, q, 15.9, DRED, bev=0)
    p, q = a.lerp(b, .60), a.lerp(b, .72); rod(p, q, 18.5, GREY, bev=1.2)
    housing(x, s, z, ang)
# upper: twin blaster
for dz in (17, -17):
    z = 71 + dz; x = -167
    rod((x, 850, z), (x, 762, z), 5, BLACK); rod((x, 768, z), (x, 742, z), 6, BLACK, 9.5)
    for s in (780, 796, 812, 828): rod((x, s, z), (x, s + 8, z), 7.6, BLACK)
    rod((x, 850, z), (x, 832, z), 10, DGREY)
# lower: long two-pronged rail gun (the portal gun)
x, z = -136, -66
for dz in (12, -12):
    box(x, 676, z + dz, 18, 144, 9, BLACK, 1.2)
    for s in (640, 676, 712): box(x, s, z + dz * .62, 12, 10, 5, DGREY, .5)
box(x, 786, z, 23, 88, 35, BLACK, 2.5)
for s in (758, 770, 782, 794): box(x, s, z + 17.6, 16, 5, 2, DGREY, .4)
rod((x - 16, 822, z + 4), (x - 16, 758, z + 4), 6, GREY); rod((x - 16, 800, z + 4), (x - 16, 780, z + 4), 8, GREY)

# ---- join by material, export, write info.json
dg = bpy.context.evaluated_depsgraph_get(); pts = []; groups = {}
for o in list(bpy.data.objects):
    me = bpy.data.meshes.new_from_object(o.evaluated_get(dg)); o.modifiers.clear(); o.data = me
    pts += [(v.co.x, v.co.y) for v in me.vertices]; groups.setdefault(me.materials[0].name, []).append(o)
for n, obs in groups.items():
    bpy.ops.object.select_all(action="DESELECT")
    for o in obs: o.select_set(True)
    bpy.context.view_layer.objects.active = obs[0]
    if len(obs) > 1: bpy.ops.object.join()
    obs[0].name = n
x0, x1 = min(p[0] for p in pts), max(p[0] for p in pts); y0, y1 = min(p[1] for p in pts), max(p[1] for p in pts)
cx, cy = (x0 + x1) / 2, (y0 + y1) / 2; R = max(math.hypot(p[0] - cx, p[1] - cy) for p in pts)
C = 72; k = (C / 2 - .7) / R
hw, hh = (x1 - x0) / 2 * k, (y1 - y0) / 2 * k
info = {"code": "janth", "name": "Janari Threshold", "origin": "starcon (new design)", "description": "Portal-gun ship.",
        "scale": 2, "orig_w": C, "orig_h": C, "hd_w": 2 * C, "hd_h": 2 * C, "single_sprite": False,
        "orig_bbox": [C / 2 - hw, C / 2 - hh, C / 2 + hw, C / 2 + hh]}
(A / "work/inputs/janth/info.json").write_text(json.dumps(info, indent=2))
bpy.ops.export_scene.gltf(filepath=str(A / "work/models/janth.glb"), export_format="GLB")
print("JANTH bbox", x1 - x0, y1 - y0, "R", R, "scale", k, "hull px", 301 * k, "size px", 2 * hw, 2 * hh, "verts", len(pts))
