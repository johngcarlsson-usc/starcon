"""Starbase Vault props, modelled procedurally and rendered top-down with the
hull's light (from the north-east, 30 deg elevation). Every prop faces north.

  blender -b -P artgen/scripts/heist_props.py -- [name ...] [--preview]

Output: assets/heist/props/<name>.png (2 px per world unit, centred) and
assets/heist/props/props.json.
"""
import json
import math
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Matrix

sys.path.insert(0, str(Path(__file__).resolve().parent))
import heist_hull3d as H  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "assets" / "heist" / "props"
K = H.K


class B(H.Builder):
    """Builder with colour (rgb) or grey shade per part."""

    def _paint(self, faces, shade):
        c = shade if isinstance(shade, tuple) else (shade, shade, shade)
        for f in faces:
            for lp in f.loops:
                lp[self.col] = (*c, 1.0)

    def ring(self, x, y, R, r_in, z0, z1, shade, seg=48):
        """Flat annulus (thick)."""
        m = Matrix.Translation((x * K, y * K, z0 * K))
        res = bmesh.ops.create_circle(self.bm, cap_ends=False, segments=seg, radius=R * K, matrix=m)
        outer = res["verts"]
        res2 = bmesh.ops.create_circle(self.bm, cap_ends=False, segments=seg, radius=r_in * K, matrix=m)
        inner = res2["verts"]
        faces = []
        for i in range(seg):
            j = (i + 1) % seg
            faces.append(self.bm.faces.new((outer[i], outer[j], inner[j], inner[i])))
        ext = bmesh.ops.extrude_face_region(self.bm, geom=faces)
        top = [v for v in ext["geom"] if isinstance(v, bmesh.types.BMVert)]
        for v in top:
            v.co.z = z1 * K
        new = list({f for v in outer + inner + top for f in v.link_faces})
        bmesh.ops.recalc_face_normals(self.bm, faces=new)
        self._paint(new, shade)

    def rbox(self, cx, cy, w, h, ang, z0, z1, shade):
        """Box rotated by ang degrees (0 = north) about its centre."""
        a = math.radians(ang)
        dx, dy = math.sin(a), math.cos(a)        # forward
        px, py = dy, -dx                         # right
        pts = [(cx + px * w / 2 + dx * h / 2, cy + py * w / 2 + dy * h / 2),
               (cx - px * w / 2 + dx * h / 2, cy - py * w / 2 + dy * h / 2),
               (cx - px * w / 2 - dx * h / 2, cy - py * w / 2 - dy * h / 2),
               (cx + px * w / 2 - dx * h / 2, cy + py * w / 2 - dy * h / 2)]
        self.prism(pts, z0, z1, shade)


def emit(name, rgb, strength):
    return H.emit_material(name, rgb, strength)


CANVAS = {}
_cur = {"c": 0}


def new_scene(canvas_units, shadow_catcher):
    if shadow_catcher:
        canvas_units = int(round(canvas_units * 1.35 / 2) * 2)   # room for the soft shadow
    _cur["c"] = canvas_units
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    cam_d = bpy.data.cameras.new("cam")
    cam_d.type = "ORTHO"
    cam_d.ortho_scale = canvas_units * K
    cam_d.clip_end = 100
    cam = bpy.data.objects.new("cam", cam_d)
    cam.location = (0, 0, 20)
    sc.collection.objects.link(cam)
    sc.camera = cam
    sun_d = bpy.data.lights.new("sun", "SUN")
    sun_d.energy = 4.0
    sun_d.angle = math.radians(8)
    sun = bpy.data.objects.new("sun", sun_d)
    sun.rotation_euler = (math.radians(60), 0, math.radians(135))
    sc.collection.objects.link(sun)
    world = bpy.data.worlds.new("w")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.10, 0.11, 0.15, 1)
    sc.world = world
    if shadow_catcher:
        me = bpy.data.meshes.new("ground")
        bm = bmesh.new()
        bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=canvas_units * K)
        bm.to_mesh(me)
        g = bpy.data.objects.new("ground", me)
        g.location.z = -0.001
        g.is_shadow_catcher = True
        sc.collection.objects.link(g)
    sc.render.engine = "CYCLES"
    prefs = bpy.context.preferences.addons["cycles"].preferences
    prefs.compute_device_type = "CUDA"
    prefs.get_devices()
    for d in prefs.devices:
        d.use = True
    sc.cycles.device = "GPU"
    sc.cycles.samples = 128
    sc.cycles.use_denoising = True
    sc.render.film_transparent = True
    sc.view_settings.view_transform = "AgX"
    sc.view_settings.look = "AgX - Medium High Contrast"
    sc.render.resolution_x = sc.render.resolution_y = int(canvas_units * 2)
    sc.render.image_settings.file_format = "PNG"
    sc.render.image_settings.color_mode = "RGBA"
    sc.use_nodes = True
    nt = sc.node_tree
    gl = nt.nodes.new("CompositorNodeGlare")
    gl.glare_type = "FOG_GLOW"
    gl.quality = "HIGH"
    gl.threshold = 1.0
    gl.size = 6
    nt.links.new(nt.nodes["Render Layers"].outputs["Image"], gl.inputs["Image"])
    nt.links.new(gl.outputs["Image"], nt.nodes["Composite"].inputs["Image"])
    return sc


def render(name):
    sc = bpy.context.scene
    sc.render.filepath = str(OUT / f"{name}.png")
    CANVAS[name] = _cur["c"]
    bpy.ops.render.render(write_still=True)
    print("wrote", sc.render.filepath, flush=True)


def finish(b, lights):
    o = b.obj(H.hull_material())
    bev = o.modifiers.new("bevel", "BEVEL")
    bev.width = 0.5 * K
    bev.segments = 2
    bev.limit_method = "ANGLE"
    for lb, mat in lights:
        if lb.bm.faces:
            lb.obj(mat)
        else:
            lb.bm.free()


# ---------------------------------------------------------------- props
GUN = (0.36, 0.37, 0.4)
DARK = (0.18, 0.19, 0.21)
HAZ = (0.85, 0.62, 0.12)


def sentry_base():
    new_scene(64, True)
    b = B("p")
    b.cyl(0, 0, 26, 0, 4, 0.5, seg=8)
    b.ring(0, 0, 24, 17, 4, 7, 0.68, seg=8)
    b.cyl(0, 0, 16, 4, 5, DARK, seg=32)
    for k in range(8):
        a = math.radians(k * 45 + 22.5)
        b.cyl(math.sin(a) * 21, math.cos(a) * 21, 1.6, 7, 8.2, 0.8, seg=10)
    red = B("r")
    for k in range(4):
        a = math.radians(k * 90 + 45)
        red.cyl(math.sin(a) * 24.5, math.cos(a) * 24.5, 1.2, 4, 5.5, 1.0, seg=10)
    finish(b, [(red, emit("red", (1, 0.15, 0.08), 14))])
    render("sentry_base")


def sentry_head():
    new_scene(64, False)
    b = B("p")
    b.cyl(0, 0, 14, 0, 5, 0.62, seg=24)
    b.dome(0, -1, 11, 5, 0.75)
    for s in (-1, 1):
        b.box(s * 5 - 1.8, 4, s * 5 + 1.8, 27, 6, 9.5, GUN)
        b.box(s * 5 - 2.4, 24, s * 5 + 2.4, 28, 6, 10, DARK)
    b.box(-6, -13, 6, -9, 5, 8, 0.55)
    eye = B("e")
    eye.cyl(0, 9.5, 2.6, 9, 12, 1.0, seg=14)
    finish(b, [(eye, emit("eye", (1, 0.12, 0.06), 30))])
    render("sentry_head")


def drone():
    new_scene(40, False)
    b = B("p")
    b.cyl(0, 0, 8, 0, 5, 0.66, seg=24)
    b.dome(0, 0, 6, 5, 0.8)
    for k in range(4):
        a = math.radians(45 + k * 90)
        x, y = math.sin(a) * 10, math.cos(a) * 10
        b.rbox(x / 2, y / 2, 2.4, 10, 45 + k * 90, 2, 4, 0.5)
        b.ring(x, y, 4.6, 3.4, 1, 4, 0.6, seg=20)
        b.cyl(x, y, 1.2, 1, 4.5, DARK, seg=10)
    e = B("e")
    e.cyl(0, 6.5, 1.6, 4, 7, 1.0, seg=12)
    t = B("t")
    t.cyl(0, -7.5, 1.8, 2, 4, 1.0, seg=12)
    finish(b, [(e, emit("eye", (1, 0.12, 0.06), 30)), (t, emit("thr", (0.4, 0.7, 1), 16))])
    render("drone")


def warden():
    new_scene(150, True)
    b = B("p")
    hexa = [(math.sin(math.radians(a)) * 56, math.cos(math.radians(a)) * 56) for a in range(0, 360, 60)]
    b.prism(hexa, 0, 10, 0.45)
    # heavy front armour: layered wedge plates on the north half
    b.prism([(-54, 4), (54, 4), (40, 46), (0, 58), (-40, 46)], 10, 22, 0.7)
    b.prism([(-42, 14), (42, 14), (30, 44), (0, 52), (-30, 44)], 22, 30, 0.8)
    b.prism([(-18, 26), (18, 26), (12, 44), (-12, 44)], 30, 34, 0.86)
    for s in (-1, 1):                                    # twin heavy cannons
        b.box(s * 24 - 4, 40, s * 24 + 4, 74, 24, 31, GUN)
        b.box(s * 24 - 5.5, 68, s * 24 + 5.5, 75, 23, 32, DARK)
        b.box(s * 46 - 6, -20, s * 46 + 6, 20, 10, 18, 0.6)   # side armour
    # rear reactor housing: open ring with vents, exposed core
    b.ring(0, -26, 24, 16, 10, 22, 0.62, seg=40)
    for k in range(12):
        a = math.radians(k * 30)
        b.rbox(math.sin(a) * 20, -26 + math.cos(a) * 20, 1.6, 7, k * 30, 22, 23.5, DARK)
    b.cyl(0, -26, 16, 6, 8, DARK, seg=40)
    core = B("c")
    core.dome(0, -26, 11, 8, 1.0)
    rim = B("r")
    rim.ring(0, -26, 15.5, 13.5, 8, 10, 1.0, seg=40)
    red = B("l")
    for s in (-1, 1):
        red.cyl(s * 30, 50, 1.8, 22, 24, 1.0, seg=10)
    finish(b, [(core, emit("core", (1.0, 0.45, 0.1), 6)), (rim, emit("rim", (1.0, 0.3, 0.08), 6)),
               (red, emit("red", (1, 0.15, 0.08), 18))])
    render("warden")


def junction_core(powered):
    new_scene(220, True)
    b = B("p")
    b.cyl(0, 0, 90, 0, 6, 0.42, seg=8)
    b.ring(0, 0, 86, 70, 6, 10, 0.6, seg=8)
    for k in range(8):
        b.rbox(math.sin(math.radians(k * 45)) * 52, math.cos(math.radians(k * 45)) * 52, 10, 34, k * 45, 6, 12,
               0.66)
    b.ring(0, 0, 38, 30, 6, 18, 0.72, seg=40)
    b.cyl(0, 0, 30, 6, 8, DARK, seg=40)
    glow = B("g")
    glow.dome(0, 0, 22, 8, 1.0)
    cond = B("k")
    for k in range(8):
        a = math.radians(k * 45)
        cond.rbox(math.sin(a) * 52, math.cos(a) * 52, 3, 30, k * 45, 12, 12.6, 1.0)
    col = (0.3, 0.85, 1.0) if powered else (0.25, 0.45, 0.7)
    finish(b, [(glow, emit("core", col, 6 if powered else 0.35)),
               (cond, emit("cond", col, 7 if powered else 0.15))])
    render("junction_core_powered" if powered else "junction_core_idle")


def payload(locked):
    new_scene(100, True)
    b = B("p")
    b.box(-24, -24, 24, 24, 0, 16, 0.55)
    b.box(-20, -20, 20, 20, 16, 20, 0.7)
    b.cyl(0, 0, 11, 20, 22, DARK, seg=32)
    off = 0 if locked else 9
    for s in (-1, 1):                                  # clamps
        b.box(-30 - off if s < 0 else 24 + off, -16, -24 - off if s < 0 else 30 + off, 16, 0, 22, GUN)
        b.box(-16, -30 - off if s < 0 else 24 + off, 16, -24 - off if s < 0 else 30 + off, 0, 22, GUN)
    core = B("c")
    core.dome(0, 0, 9, 22, 1.0)
    strip = B("s")
    for s in (-1, 1):
        strip.box(-18, s * 21 - 1, 18, s * 21 + 1, 20, 20.6, 1.0)
        strip.box(s * 21 - 1, -18, s * 21 + 1, 18, 20, 20.6, 1.0)
    c = (1, 0.18, 0.1) if locked else (0.25, 1, 0.45)
    finish(b, [(core, emit("core", (0.75, 0.35, 1.0), 4)), (strip, emit("strip", c, 8))])
    render("payload_locked" if locked else "payload_free")


def gate(opened):
    new_scene(230, True)
    b = B("p")
    b.ring(0, 0, 95, 70, 0, 14, 0.58, seg=64)
    b.ring(0, 0, 99, 93, 0, 8, 0.42, seg=64)
    for k in range(8):
        a = math.radians(k * 45 + 22.5)
        b.rbox(math.sin(a) * 84, math.cos(a) * 84, 22, 18, k * 45 + 22.5, 14, 22, 0.72)
    lights = B("l")
    for k in range(16):
        a = math.radians(k * 22.5)
        lights.cyl(math.sin(a) * 72, math.cos(a) * 72, 1.8, 14, 15, 1.0, seg=10)
    field = B("f")
    if opened:
        field.cyl(0, 0, 69, 0, 1, 1.0, seg=64)
    else:                                              # iris blades closing the ring
        for k in range(8):
            a0 = math.radians(k * 45)
            a1 = math.radians(k * 45 + 60)
            b.prism([(0, 0), (math.sin(a0) * 72, math.cos(a0) * 72), (math.sin(a1) * 72, math.cos(a1) * 72)],
                    4 + k * 0.6, 6 + k * 0.6, 0.5 + 0.03 * (k % 3))
    c = (0.35, 0.75, 1.0)
    finish(b, [(lights, emit("lt", c if opened else (1, 0.5, 0.15), 10)), (field, emit("field", (0.15, 0.5, 1.0), 0.9))])
    render("gate_open" if opened else "gate_closed")


def door_leaf(width):
    """One sliding leaf of a two-leaf door: width/2 x 44, the meeting edge on
    the east side (mirror it for the other leaf)."""
    w = width / 2
    new_scene(max(w, 44) + 8, True)
    b = B("p")
    b.box(-w / 2, -22, w / 2, 22, 0, 10, 0.55)
    b.box(-w / 2 + 3, -18, w / 2 - 6, 18, 10, 13, 0.68)
    for k in range(int(w // 14)):
        x = -w / 2 + 8 + k * 14
        b.box(x, -15, x + 8, 15, 13, 14, 0.6)
    for k in range(6):                                 # hazard chevrons on the meeting edge
        y = -21 + k * 7
        b.box(w / 2 - 5, y, w / 2, y + 3.5, 10, 11, HAZ if k % 2 == 0 else DARK)
    lt = B("l")
    lt.box(w / 2 - 9, -2, w / 2 - 7, 2, 13, 13.6, 1.0)
    finish(b, [(lt, emit("lt", (1, 0.5, 0.15), 14))])
    render(f"door_leaf_{width}")


def pillar(half):
    new_scene(2 * half + 16, True)
    b = B("p")
    b.box(-half, -half, half, half, 0, 30, 0.5)
    b.box(-half + 4, -half + 4, half - 4, half - 4, 30, 34, 0.68)
    b.box(-half * 0.45, -half * 0.45, half * 0.45, half * 0.45, 34, 38, 0.78)
    b.cyl(0, 0, half * 0.22, 38, 40, DARK, seg=20)
    lt = B("l")
    for sx in (-1, 1):
        for sy in (-1, 1):
            lt.cyl(sx * (half - 7), sy * (half - 7), 1.4, 34, 35, 1.0, seg=10)
    finish(b, [(lt, emit("lt", (1, 0.9, 0.75), 12))])
    render(f"pillar_{half}")


PROPS = {
    "sentry_base": (sentry_base, 64, "sentry turret base, ring radius ~26"),
    "sentry_head": (sentry_head, 64, "sentry head, rotates; pivot = image centre, barrels north"),
    "drone": (drone, 40, "drone, radius ~14, faces north"),
    "warden": (warden, 150, "warden heavy turret, radius ~60; reactor (weak point) at world offset (0,-26)"),
    "junction_core_idle": (lambda: junction_core(False), 220, "junction core, idle"),
    "junction_core_powered": (lambda: junction_core(True), 220, "junction core, powered"),
    "payload_locked": (lambda: payload(True), 100, "payload, locked (red strips, clamps shut)"),
    "payload_free": (lambda: payload(False), 100, "payload, free (green strips, clamps open)"),
    "gate_closed": (lambda: gate(False), 230, "exit jump gate, closed (iris shut), radius ~95"),
    "gate_open": (lambda: gate(True), 230, "exit jump gate, open (blue field)"),
    "door_leaf_180": (lambda: door_leaf(180), 98, "one leaf of the 180-wide door (90 x 44); meeting edge east; mirror for the west leaf"),
    "door_leaf_200": (lambda: door_leaf(200), 108, "one leaf of the 200-wide door (100 x 44); meeting edge east"),
    "pillar_30": (lambda: pillar(30), 76, "cover pillar, half size 30"),
    "pillar_34": (lambda: pillar(34), 84, "cover pillar, half size 34"),
    "pillar_40": (lambda: pillar(40), 96, "cover pillar, half size 40"),
}


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    names = [a for a in argv if not a.startswith("--")] or list(PROPS)
    OUT.mkdir(parents=True, exist_ok=True)
    for n in names:
        PROPS[n][0]()
    old = json.load(open(OUT / "props.json")) if (OUT / "props.json").exists() else {}
    man = {n: {"file": f"props/{n}.png", "px": [CANVAS[n] * 2] * 2, "world": [CANVAS[n]] * 2,
               "anchor": "image centre = prop centre", "faces": "north", "use": PROPS[n][2]}
           for n in PROPS if n in CANVAS}
    old.update(man)
    man = old
    json.dump(man, open(OUT / "props.json", "w"), indent=1)


if __name__ == "__main__":
    main()
