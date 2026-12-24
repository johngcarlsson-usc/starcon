"""Starbase Vault fitted outer hull, built as procedural 3D geometry and
rendered straight down (owner's request via the game session, 2026-12-24).

  blender -b -P artgen/scripts/heist_hull3d.py -- [--preview] [--seed N]

World units: +x east, +y north; 1 Blender unit = 100 world units. The
render covers x -1250..1250, y 170..1710 at 2 px per unit (5000 x 3080) with
a transparent background; the interior (x -900..900, y < 1100) is a notch in
the hull outline, so it is transparent too.
Output: artgen/work/heist/hull3d/render.png (or preview.png at 1/4 size).
"""
import math
import random
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Matrix, Vector

ROOT = Path(__file__).resolve().parents[2]
WORK = ROOT / "artgen" / "work" / "heist" / "hull3d"
TEX = ROOT / "artgen" / "work" / "heist" / "hull" / "s2_tile.png"
K = 0.01                                    # Blender units per world unit
X0, X1, Y0, Y1 = -1250, 1250, 170, 1710

OUTLINE = [(-1250, 178), (-900, 178), (-900, 1100), (900, 1100), (900, 178), (1250, 178),
           (1250, 760), (1190, 820), (1190, 1040), (1060, 1180), (760, 1420), (420, 1640),
           (150, 1700), (-150, 1700), (-420, 1640), (-760, 1420), (-1060, 1180), (-1190, 1040),
           (-1190, 820), (-1250, 760)]
# raised prow tier (world units) and the spine on top of it
PROW = [(-1120, 1110), (1120, 1110), (1120, 1150), (720, 1400), (390, 1600), (130, 1650),
        (-130, 1650), (-390, 1600), (-720, 1400), (-1120, 1150)]
SPINE = [(-120, 1110), (120, 1110), (80, 1640), (-80, 1640)]
TRENCH_W = 16


def inside(poly, x, y):
    c = False
    j = len(poly) - 1
    for i in range(len(poly)):
        xi, yi = poly[i]
        xj, yj = poly[j]
        if (yi > y) != (yj > y) and x < (xj - xi) * (y - yi) / (yj - yi + 1e-9) + xi:
            c = not c
        j = i
    return c


def rect_in(poly, x0, y0, x1, y1, pad=0):
    return all(inside(poly, x, y) for x, y in
               ((x0 - pad, y0 - pad), (x1 + pad, y0 - pad), (x0 - pad, y1 + pad), (x1 + pad, y1 + pad),
                ((x0 + x1) / 2, (y0 + y1) / 2)))


class Builder:
    """Accumulates boxes, cylinders and prisms into one mesh, with a
    per-face colour attribute (shade variation)."""

    def __init__(self, name):
        self.name = name
        self.bm = bmesh.new()
        self.col = self.bm.loops.layers.color.new("shade")

    def _paint(self, faces, shade):
        for f in faces:
            for lp in f.loops:
                lp[self.col] = (shade, shade, shade, 1.0)

    def box(self, x0, y0, x1, y1, z0, z1, shade=0.6):
        if x1 - x0 < 0.5 or y1 - y0 < 0.5 or z1 - z0 < 0.1:
            return
        m = (Matrix.Translation(((x0 + x1) / 2 * K, (y0 + y1) / 2 * K, (z0 + z1) / 2 * K)) @
             Matrix.Diagonal(((x1 - x0) * K, (y1 - y0) * K, (z1 - z0) * K, 1)))
        r = bmesh.ops.create_cube(self.bm, size=1.0, matrix=m)
        self._paint({f for v in r["verts"] for f in v.link_faces}, shade)

    def cyl(self, x, y, r, z0, z1, shade=0.6, seg=20, r2=None):
        m = Matrix.Translation((x * K, y * K, (z0 + z1) / 2 * K))
        res = bmesh.ops.create_cone(self.bm, cap_ends=True, segments=seg, radius1=r * K,
                                    radius2=(r if r2 is None else r2) * K, depth=(z1 - z0) * K, matrix=m)
        self._paint({f for v in res["verts"] for f in v.link_faces}, shade)

    def dome(self, x, y, r, z0, shade=0.6):
        m = Matrix.Translation((x * K, y * K, z0 * K)) @ Matrix.Diagonal((1, 1, 0.6, 1))
        res = bmesh.ops.create_uvsphere(self.bm, u_segments=20, v_segments=10, radius=r * K, matrix=m)
        for v in res["verts"]:
            if v.co.z < z0 * K:
                v.co.z = z0 * K
        self._paint({f for v in res["verts"] for f in v.link_faces}, shade)

    def prism(self, poly, z0, z1, shade=0.6):
        verts = [self.bm.verts.new((x * K, y * K, z0 * K)) for x, y in poly]
        f = self.bm.faces.new(verts)
        if f.normal.z < 0:
            f.normal_flip()
        r = bmesh.ops.extrude_face_region(self.bm, geom=[f])
        top = [v for v in r["geom"] if isinstance(v, bmesh.types.BMVert)]
        for v in top:
            v.co.z = z1 * K
        bmesh.ops.recalc_face_normals(self.bm, faces=self.bm.faces)
        self._paint({fc for v in verts + top for fc in v.link_faces}, shade)

    def obj(self, mat):
        me = bpy.data.meshes.new(self.name)
        self.bm.to_mesh(me)
        self.bm.free()
        o = bpy.data.objects.new(self.name, me)
        bpy.context.collection.objects.link(o)
        o.data.materials.append(mat)
        for p in o.data.polygons:
            p.use_smooth = False
        return o


def hull_material():
    m = bpy.data.materials.new("hull")
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    bsdf.inputs["Metallic"].default_value = 0.35
    bsdf.inputs["Roughness"].default_value = 0.55
    attr = nt.nodes.new("ShaderNodeVertexColor")
    attr.layer_name = "shade"
    # top-down detail texture (the greeble hull tile), tiled every 256 units
    tc = nt.nodes.new("ShaderNodeTexCoord")
    mp = nt.nodes.new("ShaderNodeMapping")
    mp.inputs["Scale"].default_value = (1 / (256 * K), 1 / (256 * K), 1)
    img = nt.nodes.new("ShaderNodeTexImage")
    img.image = bpy.data.images.load(str(TEX))
    img.image.colorspace_settings.name = "Non-Color"
    nt.links.new(tc.outputs["Object"], mp.inputs["Vector"])
    nt.links.new(mp.outputs["Vector"], img.inputs["Vector"])
    # detail = 0.75 + 0.5 * luminance(tile): gentle panel lines and grime
    lum = nt.nodes.new("ShaderNodeRGBToBW")
    nt.links.new(img.outputs["Color"], lum.inputs["Color"])
    det = nt.nodes.new("ShaderNodeMapRange")
    det.inputs["To Min"].default_value = 0.72
    det.inputs["To Max"].default_value = 1.18
    nt.links.new(lum.outputs["Val"], det.inputs["Value"])
    base = nt.nodes.new("ShaderNodeMix")
    base.data_type = "RGBA"
    base.blend_type = "MULTIPLY"
    base.inputs["Factor"].default_value = 1.0
    nt.links.new(attr.outputs["Color"], base.inputs["A"])
    tint = nt.nodes.new("ShaderNodeMix")
    tint.data_type = "RGBA"
    tint.blend_type = "MULTIPLY"
    tint.inputs["Factor"].default_value = 1.0
    tint.inputs["B"].default_value = (0.86, 0.88, 0.92, 1)
    nt.links.new(base.outputs["Result"], tint.inputs["A"])
    gray = nt.nodes.new("ShaderNodeCombineColor")
    for c in ("Red", "Green", "Blue"):
        nt.links.new(det.outputs["Result"], gray.inputs[c])
    nt.links.new(gray.outputs["Color"], base.inputs["B"])
    nt.links.new(tint.outputs["Result"], bsdf.inputs["Base Color"])
    # bump from the same tile gives panel lines real relief
    bump = nt.nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.35
    bump.inputs["Distance"].default_value = 0.02
    nt.links.new(lum.outputs["Val"], bump.inputs["Height"])
    nt.links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    return m


def emit_material(name, rgb, strength):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    for n in list(nt.nodes):
        nt.nodes.remove(n)
    e = nt.nodes.new("ShaderNodeEmission")
    e.inputs["Color"].default_value = (*rgb, 1)
    e.inputs["Strength"].default_value = strength
    o = nt.nodes.new("ShaderNodeOutputMaterial")
    nt.links.new(e.outputs["Emission"], o.inputs["Surface"])
    return m


BARE = "--bare" in sys.argv


def plates(b, rnd, poly, z, cell, depth, avoid=(), hmin=2, hmax=9, shade=(0.5, 0.75), greeble=0.6):
    """Recursive armour plates inside poly, raised from z, with gaps as panel
    lines; small greebles scattered on top."""
    xs = [p[0] for p in poly]
    ys = [p[1] for p in poly]
    tops = []
    if BARE:
        return tops

    def split(x0, y0, x1, y1, d):
        if any(rect_overlap((x0, y0, x1, y1), a) for a in avoid):
            if d < depth + 1 and (x1 - x0) > 24:
                mx, my = (x0 + x1) / 2, (y0 + y1) / 2
                for r in ((x0, y0, mx, my), (mx, y0, x1, my), (x0, my, mx, y1), (mx, my, x1, y1)):
                    split(*r, d + 1)
            return
        if d < depth and rnd.random() < 0.75:
            if (x1 - x0) > (y1 - y0) * rnd.uniform(0.7, 1.4):
                t = rnd.uniform(0.3, 0.7) * (x1 - x0) + x0
                split(x0, y0, t, y1, d + 1)
                split(t, y0, x1, y1, d + 1)
            else:
                t = rnd.uniform(0.3, 0.7) * (y1 - y0) + y0
                split(x0, y0, x1, t, d + 1)
                split(x0, t, x1, y1, d + 1)
            return
        gap = 1.6
        r = (x0 + gap, y0 + gap, x1 - gap, y1 - gap)
        if not rect_in(poly, *r):
            if d < depth + 2 and (x1 - x0) > 20:
                mx, my = (x0 + x1) / 2, (y0 + y1) / 2
                for q in ((x0, y0, mx, my), (mx, y0, x1, my), (x0, my, mx, y1), (mx, my, x1, y1)):
                    split(*q, d + 1)
            return
        h = rnd.uniform(hmin, hmax)
        sh = rnd.uniform(*shade)
        if rnd.random() < 0.08:
            sh *= 0.7                       # occasional dark service plate
        b.box(*r[:2], *r[2:], z, z + h, sh)
        tops.append((r, z + h))

    x = min(xs)
    while x < max(xs):
        y = min(ys)
        while y < max(ys):
            split(x, y, x + cell, y + cell, 0)
            y += cell
        x += cell
    for (x0, y0, x1, y1), zt in tops:
        area = (x1 - x0) * (y1 - y0)
        dens = greeble * (2.2 if rnd.random() < 0.35 else 0.12)
        for _ in range(int(area / 140 * dens)):
            w = rnd.uniform(1.5, 7) if rnd.random() < 0.8 else rnd.uniform(7, 16)
            hgt = rnd.uniform(1.5, 7) if rnd.random() < 0.8 else rnd.uniform(4, 12)
            cx, cy = rnd.uniform(x0 + w, x1 - w), rnd.uniform(y0 + hgt, y1 - hgt)
            if cx <= x0 or cy <= y0:
                continue
            kind = rnd.random()
            if kind < 0.72:
                b.box(cx - w / 2, cy - hgt / 2, cx + w / 2, cy + hgt / 2, zt, zt + rnd.uniform(0.6, 3.5),
                      rnd.uniform(0.45, 0.85))
            elif kind < 0.9:
                b.cyl(cx, cy, min(w, hgt) / 2, zt, zt + rnd.uniform(0.8, 3), rnd.uniform(0.5, 0.85), seg=12)
            else:
                b.dome(cx, cy, min(w, hgt) / 2, zt, rnd.uniform(0.55, 0.8))
    return tops


def rect_overlap(a, b):
    return a[0] < b[2] and b[0] < a[2] and a[1] < b[3] and b[1] < a[3]


def turret(b, x, y, z, ang, r=20):
    """Twin-barrel emplacement: armoured ring, rotating dome, two barrels
    pointing along ang (degrees, 0 = north)."""
    b.cyl(x, y, r, z, z + 4, 0.55, seg=28)
    b.cyl(x, y, r * 0.78, z + 4, z + 7, 0.7, seg=28)
    b.dome(x, y, r * 0.62, z + 7, 0.78)
    a = math.radians(ang)
    dx, dy = math.sin(a), math.cos(a)
    px_, py_ = dy, -dx
    for s in (-1, 1):
        ox, oy = x + px_ * s * r * 0.28, y + py_ * s * r * 0.28
        L = r * 1.7
        # barrel as a thin rotated box built from a prism
        hw = r * 0.09
        pts = [(ox + px_ * hw, oy + py_ * hw), (ox - px_ * hw, oy - py_ * hw),
               (ox - px_ * hw + dx * L, oy - py_ * hw + dy * L), (ox + px_ * hw + dx * L, oy + py_ * hw + dy * L)]
        b.prism(pts, z + 9, z + 12, 0.42)


def tower(b, x, y, w, h, z, rnd):
    """Stacked command tower with a bevelled crown."""
    zz = z
    for i, (sw, sh, dz) in enumerate(((1.0, 1.0, 34), (0.8, 0.76, 40), (0.6, 0.52, 36), (0.38, 0.32, 26))):
        b.box(x - w * sw / 2, y - h * sh / 2, x + w * sw / 2, y + h * sh / 2, zz, zz + dz, 0.8 + 0.05 * i)
        zz += dz
    b.cyl(x - w * 0.12, y, w * 0.08, zz, zz + 10, 0.8, seg=14)
    b.cyl(x + w * 0.12, y, w * 0.08, zz, zz + 10, 0.8, seg=14)
    return zz


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    preview = "--preview" in argv
    seed = int(argv[argv.index("--seed") + 1]) if "--seed" in argv else 7
    rnd = random.Random(seed)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    WORK.mkdir(parents=True, exist_ok=True)

    mat = hull_material()
    white = emit_material("light_white", (1.0, 0.95, 0.85), 18)
    red = emit_material("light_red", (1.0, 0.12, 0.08), 22)
    blue = emit_material("light_blue", (0.45, 0.75, 1.0), 10)

    b = Builder("hull")
    # base slab (dark, low): trenches are simply where nothing sits on it
    b.prism(OUTLINE, -30, 0, 0.22)
    # flank armour: three strips per side with trenches between
    trench_x = (1000, 1115)
    flank_avoid = []
    for sx in (-1, 1):
        edges = [904, trench_x[0] - TRENCH_W / 2, trench_x[0] + TRENCH_W / 2,
                 trench_x[1] - TRENCH_W / 2, trench_x[1] + TRENCH_W / 2, 1246]
        for i in range(0, 6, 2):
            xa, xb = sorted((sx * edges[i], sx * edges[i + 1]))
            strip = [(xa, 184), (xb, 184), (xb, 1060), (xa, 1060)]
            poly = [p for p in strip if inside(OUTLINE, *p)] if False else strip
            poly = [(x, min(y, 1040 if abs(x) > 1188 else y)) for x, y in poly]
            b.prism([(x, y) for x, y in poly], 0, 10, 0.5)
            plates(b, rnd, poly, 10, 90, 3, hmin=1, hmax=4, shade=(0.5, 0.66))
        for tx in trench_x:
            flank_avoid.append((sx * tx - 10, 180, sx * tx + 10, 1070))
    # band behind the vault's north wall
    band = [(-904, 1104), (904, 1104), (904, 1112), (-904, 1112)]
    b.prism(band, 0, 6, 0.5)
    # prow: tier 1 deck, tier 2 raised wedge, spine, towers
    prow_low = [(x, y) for x, y in OUTLINE if y >= 1040] + [(-1190, 1040)]
    prow_low = [(-1190, 1040), (-904, 1040), (-904, 1104), (904, 1104), (904, 1040), (1190, 1040),
                (1060, 1180), (760, 1420), (420, 1640), (150, 1700), (-150, 1700), (-420, 1640),
                (-760, 1420), (-1060, 1180)]
    plates(b, rnd, [(x * 0.995, 1040 + (y - 1040) * 0.995) for x, y in prow_low], 0, 110, 3, hmin=1, hmax=4,
           shade=(0.42, 0.56))
    b.prism(PROW, 0, 30, 0.66)
    # diagonal trenches cut across the prow tier: leave strips unplated
    diag = []
    for sx in (-1, 1):
        for (ax, ay, bx, by) in ((980, 1160, 330, 1590), (720, 1150, 220, 1490)):
            diag.append((sx * ax, ay, sx * bx, by))
    plates(b, rnd, PROW, 30, 120, 3, hmin=1, hmax=5, shade=(0.6, 0.74), greeble=0.8)
    # raised armour ribs along the prow edges
    for sx in (-1, 1):
        for (ax, ay, bx, by, w) in ((1000, 1165, 360, 1585, 26), (760, 1150, 250, 1500, 18)):
            dx, dy = bx - ax, by - ay
            n = math.hypot(dx, dy)
            nx, ny = -dy / n * w / 2, dx / n * w / 2
            b.prism([(sx * (ax + nx), ay + ny), (sx * (ax - nx), ay - ny),
                     (sx * (bx - nx), by - ny), (sx * (bx + nx), by + ny)], 30, 44, 0.8)
    b.prism(SPINE, 30, 64, 0.8)
    plates(b, rnd, SPINE, 64, 60, 2, hmin=1, hmax=4, shade=(0.76, 0.88))
    tz = tower(b, -46, 1350, 150, 120, 64, rnd)
    tz2 = tower(b, 52, 1480, 130, 104, 64, rnd)
    # turrets
    turrets = [(1060, 300, 90), (1060, 520, 90), (1060, 760, 80), (1150, 940, 60), (1000, 1210, 45),
               (820, 1330, 35), (620, 1460, 25), (420, 1580, 15), (560, 1230, 20), (380, 1340, 10)]
    for sx in (-1, 1):
        for x, y, ang in turrets:
            z = 24 if inside(PROW, sx * x, y) else (16 if abs(x) > 1000 else 10)
            z = 30 if inside(PROW, sx * x, y) else z
            turret(b, sx * x, y, z + 4, sx * ang, r=30 if y > 1100 else 27)
    hull = b.obj(mat)
    bev = hull.modifiers.new("bevel", "BEVEL")
    bev.width = 0.6 * K
    bev.segments = 2
    bev.limit_method = "ANGLE"

    # running lights
    L = Builder("lights_white")
    R = Builder("lights_red")
    Bl = Builder("lights_blue")
    for i in range(len(OUTLINE)):
        (ax, ay), (bx, by) = OUTLINE[i], OUTLINE[(i + 1) % len(OUTLINE)]
        n = int(math.hypot(bx - ax, by - ay) / 70)
        for k in range(1, n):
            t = k / n
            x, y = ax + (bx - ax) * t, ay + (by - ay) * t
            # nudge inward
            cx, cy = 0, 900
            d = math.hypot(cx - x, cy - y)
            x += (cx - x) / d * 7
            y += (cy - y) / d * 7
            if inside(OUTLINE, x, y):
                (R if k % 4 == 0 else L).cyl(x, y, 1.6, 0, 3, 1.0, seg=10)
    for sx in (-1, 1):
        for tx in trench_x:
            for y in range(220, 1040, 46):
                Bl.cyl(sx * tx, y, 1.8, 0, 1.0, 1.0, seg=10)
    for (x, y, w, h), zt in (((-46, 1350, 150, 120), tz), ((52, 1480, 130, 104), tz2)):
        for k in range(-4, 5):
            L.box(x + k * w * 0.07 - 2, y - h * 0.5 - 1.5, x + k * w * 0.07 + 2, y - h * 0.5 + 1.5, 96, 97, 1.0)
    L.obj(white)
    R.obj(red)
    Bl.obj(blue)

    # camera and light
    cam_d = bpy.data.cameras.new("cam")
    cam_d.type = "ORTHO"
    cam_d.ortho_scale = (X1 - X0) * K
    cam_d.clip_end = 100
    cam = bpy.data.objects.new("cam", cam_d)
    cam.location = ((X0 + X1) / 2 * K, (Y0 + Y1) / 2 * K, 20)
    sc.collection.objects.link(cam)
    sc.camera = cam
    sun_d = bpy.data.lights.new("sun", "SUN")
    sun_d.energy = 4.0
    sun_d.angle = math.radians(4)
    sun = bpy.data.objects.new("sun", sun_d)
    sun.rotation_euler = (math.radians(60), 0, math.radians(135))
    sc.collection.objects.link(sun)
    world = bpy.data.worlds.new("w")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.10, 0.11, 0.15, 1)
    world.node_tree.nodes["Background"].inputs["Strength"].default_value = 1.0
    sc.world = world

    sc.render.engine = "CYCLES"
    prefs = bpy.context.preferences.addons["cycles"].preferences
    prefs.compute_device_type = "CUDA"
    prefs.get_devices()
    for d in prefs.devices:
        d.use = True
    sc.cycles.device = "GPU"
    sc.cycles.samples = 32 if preview else 160
    sc.cycles.use_denoising = True
    sc.render.film_transparent = True
    sc.view_settings.view_transform = "AgX"
    sc.view_settings.look = "AgX - Medium High Contrast"
    sc.render.resolution_x = (X1 - X0) * 2
    sc.render.resolution_y = (Y1 - Y0) * 2
    sc.render.resolution_percentage = 25 if preview else 100
    sc.render.image_settings.file_format = "PNG"
    sc.render.image_settings.color_mode = "RGBA"
    # soft glow for the running lights (compositor fog glow)
    sc.use_nodes = True
    nt = sc.node_tree
    rl = nt.nodes["Render Layers"]
    comp = nt.nodes["Composite"]
    gl = nt.nodes.new("CompositorNodeGlare")
    gl.glare_type = "FOG_GLOW"
    gl.quality = "HIGH"
    gl.threshold = 1.2
    gl.size = 7
    nt.links.new(rl.outputs["Image"], gl.inputs["Image"])
    nt.links.new(gl.outputs["Image"], comp.inputs["Image"])
    sc.render.filepath = str(WORK / (("bare.png" if BARE else "preview.png") if preview else "render.png"))
    print("faces:", len(hull.data.polygons), flush=True)
    bpy.ops.render.render(write_still=True)
    print("wrote", sc.render.filepath)


if __name__ == "__main__":
    main()
