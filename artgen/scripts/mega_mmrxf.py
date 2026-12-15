"""Mmrnmhrm hyper combo: the mega ship that assembles over the Mmrnmhrm.

About 18 separate pieces (armour, wings, engines and several weapons) fly
in over 1.2 s and lock onto the ship. The core shell covers the ship's
footprint in either form (T or Y), so the assembly does not depend on which
form the ship is in. Every piece is its own sprite set, so the game can
shoot pieces off one at a time.

Units: original sprite px, ship-local, origin at the ship's pivot, +x right,
+y forward (nose), +z up. The HD frames are rendered at 2 px per unit
(SCALE), like every other ship.

    blender -b -P scripts/mega_mmrxf.py -- --mode preview   # video frames
    blender -b -P scripts/mega_mmrxf.py -- --mode sprites   # 64 frames per piece + manifest
    blender -b -P scripts/mega_mmrxf.py -- --mode glb       # GLB with an "assemble" animation

The piece list and the assembly timeline are defined once here (PIECES,
TIMELINE) and written to assets/ships_hd/mmrxf/mega/manifest.json, so the
game plays exactly the motion the preview shows.
"""

import argparse
import json
import math
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Euler, Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
from render_turntable import add_sun, setup_lights, setup_render  # noqa: E402

ART = Path(__file__).resolve().parents[1]
HD = ART.parent / "assets" / "ships_hd"
SCALE = 2
WORK = ART / "work" / "mega_mmrxf"

# ---------------------------------------------------------------- materials
MATS = {
    # name: (rgb, metallic, roughness, emission strength)
    # Metal pieces get a procedural finish in make_materials (roughness that
    # varies across the surface + a fine hammered bump), so they read as
    # worked metal rather than plastic. The owner asked for "shiny but rough".
    "hull": ((0.90, 0.91, 0.93), 0.78, 0.34, 0.0),
    "hull_dark": ((0.64, 0.66, 0.71), 0.82, 0.38, 0.0),
    "blue": ((0.16, 0.31, 0.66), 0.70, 0.34, 0.0),
    "gold": ((0.95, 0.70, 0.18), 1.00, 0.30, 0.0),
    "gun": ((0.17, 0.18, 0.21), 0.95, 0.40, 0.0),
    "red": ((0.80, 0.11, 0.07), 0.70, 0.38, 0.0),
    "glass": ((0.15, 0.45, 1.00), 0.10, 0.08, 0.6),
    "glow": ((0.35, 0.75, 1.00), 0.00, 0.40, 6.0),
    "redglow": ((1.00, 0.25, 0.10), 0.00, 0.40, 4.0),
}
METAL_FINISH = {"hull", "hull_dark", "blue", "gold", "gun", "red"}


def _metal_finish(m, rough):
    """Roughness that wanders +-0.08 over large patches (wear) and a fine
    noise bump (hammered plate). Object-space coordinates, so each piece
    keeps its pattern while it flies and tumbles. glTF export keeps only
    the base factors; the sprites carry the full finish."""
    nt = m.node_tree
    b = nt.nodes["Principled BSDF"]
    tc = nt.nodes.new("ShaderNodeTexCoord")
    wear = nt.nodes.new("ShaderNodeTexNoise")
    wear.inputs["Scale"].default_value = 0.09
    wear.inputs["Detail"].default_value = 6.0
    nt.links.new(tc.outputs["Object"], wear.inputs["Vector"])
    ramp = nt.nodes.new("ShaderNodeMapRange")
    ramp.inputs["From Min"].default_value = 0.3
    ramp.inputs["From Max"].default_value = 0.7
    ramp.inputs["To Min"].default_value = max(0.05, rough - 0.08)
    ramp.inputs["To Max"].default_value = rough + 0.08
    nt.links.new(wear.outputs["Fac"], ramp.inputs["Value"])
    nt.links.new(ramp.outputs["Result"], b.inputs["Roughness"])
    fine = nt.nodes.new("ShaderNodeTexNoise")
    fine.inputs["Scale"].default_value = 1.6
    fine.inputs["Detail"].default_value = 4.0
    nt.links.new(tc.outputs["Object"], fine.inputs["Vector"])
    bump = nt.nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.22
    bump.inputs["Distance"].default_value = 0.25
    nt.links.new(fine.outputs["Fac"], bump.inputs["Height"])
    nt.links.new(bump.outputs["Normal"], b.inputs["Normal"])


def make_materials():
    out = {}
    for name, (rgb, metal, rough, emit) in MATS.items():
        m = bpy.data.materials.new(name)
        m.use_nodes = True
        b = m.node_tree.nodes["Principled BSDF"]
        b.inputs["Base Color"].default_value = (*rgb, 1)
        b.inputs["Metallic"].default_value = metal
        b.inputs["Roughness"].default_value = rough
        if emit:
            b.inputs["Emission Color"].default_value = (*rgb, 1)
            b.inputs["Emission Strength"].default_value = emit
        if name in METAL_FINISH:
            _metal_finish(m, rough)
        out[name] = m
    return out


# ------------------------------------------------------------ mesh helpers
PARTS = []  # objects of the piece being built


def _obj_from_bm(bm, mat, name="part"):
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o)
    o.data.materials.append(M[mat])
    PARTS.append(o)
    return o


def hull(points, mat, bevel=0.8):
    """Convex hull of [x, y, z] points, bevelled: plates, wedges, blocks."""
    bm = bmesh.new()
    vs = [bm.verts.new(p) for p in points]
    r = bmesh.ops.convex_hull(bm, input=vs)
    junk = list({e for e in r["geom_interior"] + r["geom_unused"] if isinstance(e, bmesh.types.BMVert)})
    if junk:
        bmesh.ops.delete(bm, geom=junk, context="VERTS")
    o = _obj_from_bm(bm, mat)
    if bevel:
        md = o.modifiers.new("bevel", "BEVEL")
        md.width = bevel
        md.segments = 2
        md.limit_method = "ANGLE"
    return o


def box(c, size, mat, bevel=0.6):
    x, y, z = c
    sx, sy, sz = (s / 2 for s in size)
    return hull([(x + a * sx, y + b * sy, z + d * sz) for a in (-1, 1) for b in (-1, 1) for d in (-1, 1)],
                mat, bevel)


def plate(outline, z0, z1, mat, inset=0.0, bevel=0.6):
    """Extruded convex outline [(x, y)] from z0 to z1, top optionally inset
    toward its centroid (a chamfered armour plate)."""
    cx = sum(p[0] for p in outline) / len(outline)
    cy = sum(p[1] for p in outline) / len(outline)
    top = []
    for x, y in outline:
        dx, dy = x - cx, y - cy
        d = math.hypot(dx, dy) or 1
        top.append((x - dx / d * inset, y - dy / d * inset, z1))
    return hull([(x, y, z0) for x, y in outline] + top, mat, bevel)


def _align(o, a, b):
    a, b = Vector(a), Vector(b)
    d = b - a
    o.location = (a + b) / 2
    o.rotation_euler = d.to_track_quat("Z", "Y").to_euler()


def cyl(a, b, r, mat, seg=32, r2=None):
    L = (Vector(b) - Vector(a)).length
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=seg, radius1=r,
                          radius2=r if r2 is None else r2, depth=L)
    o = _obj_from_bm(bm, mat)
    for f in o.data.polygons:
        f.use_smooth = len(f.vertices) == 4
    _align(o, a, b)
    return o


def sphere(c, r, mat, scale=(1, 1, 1)):
    bm = bmesh.new()
    bmesh.ops.create_uvsphere(bm, u_segments=32, v_segments=16, radius=r)
    o = _obj_from_bm(bm, mat)
    for f in o.data.polygons:
        f.use_smooth = True
    o.location = c
    o.scale = scale
    return o


def ring(c, axis_b, R, r, mat):
    bpy.ops.mesh.primitive_torus_add(major_radius=R, minor_radius=r, major_segments=40, minor_segments=12)
    o = bpy.context.active_object
    o.data.materials.append(M[mat])
    for f in o.data.polygons:
        f.use_smooth = True
    _align(o, c, axis_b)
    o.location = c
    PARTS.append(o)
    return o


def finish_piece(name, attach):
    """Join the parts built since the last call into one object whose
    origin is the piece's attach point (x, y, 0)."""
    bpy.ops.object.select_all(action="DESELECT")
    for o in PARTS:
        o.select_set(True)
        bpy.context.view_layer.objects.active = o
        for md in list(o.modifiers):
            bpy.ops.object.modifier_apply(modifier=md.name)
    bpy.context.view_layer.objects.active = PARTS[0]
    bpy.ops.object.join()
    o = bpy.context.active_object
    o.name = name
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    bpy.context.scene.cursor.location = (attach[0], attach[1], 0)
    bpy.ops.object.origin_set(type="ORIGIN_CURSOR")
    PARTS.clear()
    return o


def mirror(pts):
    return [(-p[0], *p[1:]) for p in pts]


# ------------------------------------------------------------------ pieces
# Each builder takes s = -1 (left) or +1 (right) where it is mirrored.
# Ship footprint to cover (both forms, original px from the pivot):
# x -29..29, y -33..33. The core halves plus the prow and stern cover
# x -33..33, y -62..105.

def b_prow():
    plate([(0, 106), (-9, 80), (-22, 36), (22, 36), (9, 80)], 2, 15, "hull", inset=5)
    hull([(0, 106, 9), (0, 104, 16.5), (-1.2, 40, 16.5), (1.2, 40, 16.5), (0, 40, 14)], "gold", 0.3)
    cyl((0, 98, 9), (0, 112, 9), 3.2, "red", r2=0.6)
    for s in (-1, 1):
        hull([(s * 9, 80, 12), (s * 21, 38, 12), (s * 18, 38, 15.5), (s * 7.5, 80, 14.5)], "gold", 0.3)


def b_core(s):
    out = [(0, 40), (s * 22, 40), (s * 33, 22), (s * 33, -44), (0, -44)]
    plate(out, 3, 16, "hull", inset=0)
    hull([(s * 33, 22, 16), (s * 33, -44, 16), (s * 30, -44, 18.5), (s * 30, 20, 18.5),
          (s * 33, 22, 13), (s * 33, -44, 13)], "gold", 0.3)
    plate([(s * 6, 30), (s * 20, 30), (s * 27, 16), (s * 27, -36), (s * 6, -36)], 15.5, 17, "blue", inset=1.2, bevel=0.3)
    for y in (2, -16):  # armour seams / vents
        box((s * 16, y, 17.2), (16, 1.6, 0.6), "hull_dark", 0.2)


def b_canopy():
    sphere((0, 18, 16), 10, "glass", scale=(0.95, 1.7, 0.6))
    ring((0, 18, 16), (0, 18, 30), 10.2, 1.2, "gold")


def b_stern():
    plate([(-28, -44), (28, -44), (24, -66), (-24, -66)], 2, 14, "hull_dark", inset=3)
    for x in (-14, 0, 14):
        cyl((x, -60, 8), (x, -74, 8), 6.0, "gun", r2=7.0)
        cyl((x, -73.6, 8), (x, -74.6, 8), 5.6, "glow")


def b_wing(s):
    plate([(s * 33, 22), (s * 33, -40), (s * 108, -62), (s * 112, -48), (s * 62, 2)], 1, 6, "hull", inset=2.5)
    hull([(s * 33, 22, 6), (s * 62, 2, 6), (s * 112, -48, 6), (s * 112, -45, 7.5),
          (s * 62, 5.5, 7.5), (s * 33, 25, 7.5)], "gold", 0.3)
    plate([(s * 40, 6), (s * 40, -34), (s * 92, -52), (s * 64, -12)], 5.5, 6.8, "blue", inset=1.0, bevel=0.3)


def b_rail(s):
    x = s * 44
    box((x, -6, 11), (13, 40, 10), "hull_dark", 0.8)
    cyl((x, 12, 11), (x, 98, 11), 2.8, "gun")
    for y in (24, 38, 52, 66):
        ring((x, y, 11), (x, y + 1, 11), 4.2, 1.0, "gold")
    cyl((x, 97, 11), (x, 101, 11), 3.6, "red")


def b_missiles(s):
    # open-top rack of six missiles lying nose-forward, red warheads
    x = s * 100
    box((x, -36, 8), (20, 36, 6), "hull_dark", 0.8)
    for wall in (-1, 1):
        box((x + wall * 9.5, -36, 12), (1.6, 36, 4), "gold", 0.2)
    for dx in (-5.5, 0, 5.5):
        cyl((x + dx, -50, 12.5), (x + dx, -22, 12.5), 2.3, "hull")
        cyl((x + dx, -22, 12.5), (x + dx, -14, 12.5), 2.3, "red", r2=0.4)
        for fy in (-50,):
            box((x + dx, fy + 2, 12.5), (6.5, 3, 0.6), "gun", 0.1)


def b_laser():
    cyl((0, -22, 16), (0, -22, 21), 11, "hull_dark")
    sphere((0, -22, 21), 8, "hull", scale=(1, 1, 0.6))
    for dx in (-3.5, 3.5):
        cyl((dx, -16, 22), (dx, 14, 22), 1.5, "gun")
        cyl((dx, 13, 22), (dx, 15.5, 22), 1.6, "glow")


def b_flak(s):
    # ball turret with four barrels side by side, readable from above
    x, y = s * 66, -24
    cyl((x, y, 7), (x, y, 10), 7.5, "hull_dark")
    sphere((x, y, 12), 6.5, "hull", scale=(1, 1, 0.7))
    box((x, y + 5, 13), (11, 6, 3), "gun", 0.4)
    for dx in (-3.9, -1.3, 1.3, 3.9):
        cyl((x + dx, y + 6, 13.5), (x + dx, y + 24, 13.5), 0.9, "gun")
    cyl((x - 4.6, y + 23.5, 13.5), (x + 4.6, y + 23.5, 13.5), 0.7, "red")


def b_nacelle(s):
    x = s * 52
    cyl((x, -30, 3), (x, -86, 3), 8.5, "hull", r2=7.0)
    cyl((x, -84, 3), (x, -92, 3), 7.2, "gun", r2=8.0)
    cyl((x, -91.6, 3), (x, -92.6, 3), 6.8, "glow")
    ring((x, -40, 3), (x, -39, 3), 8.9, 1.0, "gold")


def b_fin(s):
    # V-tail fin leaning outward out of the plane
    a = math.radians(35)
    pts = []
    for y, h in ((-46, 0), (-74, 0), (-80, 26), (-64, 26)):
        pts += [(s * (26 + h * math.sin(a)) + s * t, y, 12 + h * math.cos(a)) for t in (-1, 1)]
    hull(pts, "hull", 0.5)
    cyl((s * (26 + 26 * math.sin(a)), -64, 12 + 26 * math.cos(a)),
        (s * (26 + 26 * math.sin(a)), -81, 12 + 26 * math.cos(a)), 1.4, "red")


# name, builder, attach (x, y), layer (draw order: higher on top), weapon,
# hit radius (px), suggested hit points
PIECES = [
    ("wing_l", lambda: b_wing(-1), (-68, -22), 1, None, 30, 6),
    ("wing_r", lambda: b_wing(1), (68, -22), 1, None, 30, 6),
    ("nacelle_l", lambda: b_nacelle(-1), (-52, -60), 2, None, 14, 4),
    ("nacelle_r", lambda: b_nacelle(1), (52, -60), 2, None, 14, 4),
    ("core_l", lambda: b_core(-1), (-17, -2), 3, None, 26, 8),
    ("core_r", lambda: b_core(1), (17, -2), 3, None, 26, 8),
    ("stern", b_stern, (0, -56), 3, None, 22, 6),
    ("prow", b_prow, (0, 64), 3, None, 22, 6),
    ("fin_l", lambda: b_fin(-1), (-36, -64), 4, None, 12, 3),
    ("fin_r", lambda: b_fin(1), (36, -64), 4, None, 12, 3),
    ("canopy", b_canopy, (0, 18), 5, None, 12, 3),
    ("railgun_l", lambda: b_rail(-1), (-44, 30), 5, "railgun", 14, 4),
    ("railgun_r", lambda: b_rail(1), (44, 30), 5, "railgun", 14, 4),
    ("missiles_l", lambda: b_missiles(-1), (-100, -32), 5, "missile_pod", 12, 3),
    ("missiles_r", lambda: b_missiles(1), (100, -32), 5, "missile_pod", 12, 3),
    ("flak_l", lambda: b_flak(-1), (-66, -18), 6, "flak_turret", 9, 2),
    ("flak_r", lambda: b_flak(1), (66, -18), 6, "flak_turret", 9, 2),
    ("laser", b_laser, (0, -14), 6, "laser_turret", 11, 3),
]


# ======================================================= chunkier variants
def cone(base, tip, r, mat):
    return cyl(base, tip, r, mat, seg=24, r2=0.05)


def gun(a, b, r, mat="gun", brake=True):
    cyl(a, b, r, mat)
    if brake:
        bx, by, bz = b
        box((bx, by - 1.5, bz), (r * 2.8, 4, r * 2.4), "gun", 0.3)
        cyl((bx, by, bz), (bx, by + 1.2, bz), r * 0.9, "red")


# ---- A: brawler (armoured knight: ram prow, pauldrons with heavy cannons)
def a_core(s):
    plate([(0, 42), (s * 24, 42), (s * 37, 26), (s * 38, -46), (0, -46)], 3, 24, "hull", inset=4, bevel=1.0)
    plate([(s * 6, 32), (s * 20, 32), (s * 29, 18), (s * 30, -38), (s * 6, -38)], 23, 25.5, "blue", inset=1.5, bevel=0.4)
    hull([(s * 37, 26, 22), (s * 38, -46, 22), (s * 34, -46, 27), (s * 33, 24, 27), (s * 38, 26, 16), (s * 39, -46, 16)], "gold", 0.4)
    for y in (6, -6, -18):
        box((s * 18, y, 25.8), (14, 2.2, 0.8), "gun", 0.2)


def a_prow():
    plate([(-8, 102), (8, 102), (30, 40), (-30, 40)], 3, 22, "hull", inset=6, bevel=1.0)
    hull([(-8, 102, 14), (8, 102, 14), (-6, 104, 9), (6, 104, 9), (-8, 98, 18), (8, 98, 18)], "red", 0.4)
    for s in (-1, 1):  # mandible prongs
        hull([(s * 20, 46, 6), (s * 32, 46, 6), (s * 32, 62, 6), (s * 20, 46, 16), (s * 32, 50, 16),
              (s * 23, 98, 9), (s * 24, 96, 12)], "gold", 0.5)
    hull([(-2, 100, 22), (2, 100, 22), (-2, 46, 25), (2, 46, 25), (0, 46, 21), (0, 100, 19)], "gold", 0.3)


def a_canopy():
    hull([(-10, 22, 24), (10, 22, 24), (7, 34, 24), (-7, 34, 24), (-8, 24, 29), (8, 24, 29), (-5, 32, 27.5), (5, 32, 27.5)], "gun", 0.5)
    hull([(-7, 26, 29.2), (7, 26, 29.2), (-4.5, 31, 28), (4.5, 31, 28), (-7, 26, 28), (7, 26, 28)], "glass", 0.2)


def a_shoulder(s):
    plate([(s * 37, 38), (s * 58, 32), (s * 64, -4), (s * 38, -12)], 4, 27, "hull", inset=5, bevel=1.0)
    plate([(s * 42, 30), (s * 56, 26), (s * 59, 0), (s * 42, -4)], 26, 28.5, "blue", inset=1.2, bevel=0.4)
    for y in (24, 10, -2):  # spikes on the pauldron, pointing out and up
        cone((s * 60, y, 16), (s * 74, y + 4, 26), 3.0, "gold")


def a_cannon(s):
    x = s * 50
    box((x, 12, 32), (18, 24, 9), "hull_dark", 1.0)
    for dx in (-4, 4):
        gun((x + dx, 22, 33), (x + dx, 94, 33), 3.0)
    box((x, 4, 37), (10, 8, 2), "red", 0.3)


def a_wing(s):
    plate([(s * 38, -8), (s * 38, -48), (s * 104, -72), (s * 114, -58), (s * 64, -16)], 2, 12, "hull", inset=3, bevel=0.8)
    plate([(s * 46, -16), (s * 46, -42), (s * 92, -60), (s * 64, -24)], 11.5, 13.5, "blue", inset=1.0, bevel=0.3)
    for k in range(4):  # sawtooth spikes on the leading edge
        f = 0.18 + 0.2 * k
        x, y = 64 + (114 - 64) * f, -16 + (-58 + 16) * f
        cone((s * x, y, 8), (s * (x + 4), y + 13, 8), 3.2, "gold")


def a_vls(s):
    x, y = s * 86, -50
    box((x, y, 16), (26, 26, 10), "hull_dark", 1.0)
    for i in (-1, 0, 1):
        for j in (-1, 0, 1):
            cyl((x + i * 7.5, y + j * 7.5, 18), (x + i * 7.5, y + j * 7.5, 21.6), 2.8, "gun")
            sphere((x + i * 7.5, y + j * 7.5, 21.4), 2.2, "red", scale=(1, 1, 0.7))


def a_flak(s):
    x, y = s * 62, -30
    cyl((x, y, 12), (x, y, 16), 8.5, "hull_dark")
    hull([(x - 7, y - 6, 16), (x + 7, y - 6, 16), (x - 7, y + 7, 16), (x + 7, y + 7, 16),
          (x - 5, y - 4, 22), (x + 5, y - 4, 22), (x - 5, y + 6, 21), (x + 5, y + 6, 21)], "hull", 0.6)
    for dx in (-4.5, -1.5, 1.5, 4.5):
        cyl((x + dx, y + 6, 19), (x + dx, y + 26, 19), 1.1, "gun")


def a_engine(s):
    x = s * 48
    cyl((x, -34, 6), (x, -90, 6), 12, "hull", r2=10.5)
    plate([(x - 9, -40), (x + 9, -40), (x + 8, -84), (x - 8, -84)], 16, 19.5, "hull_dark", inset=1.5, bevel=0.5)
    cyl((x, -88, 6), (x, -98, 6), 10.5, "gun", r2=12)
    cyl((x, -97.6, 6), (x, -98.6, 6), 10, "glow")
    for y in (-46, -78):
        ring((x, y, 6), (x, y + 1, 6), 12.3, 1.3, "gold")


def a_stern():
    plate([(-34, -46), (34, -46), (30, -72), (-30, -72)], 2, 20, "hull_dark", inset=4, bevel=1.0)
    for x in (-18, -6, 6, 18):
        cyl((x, -66, 10), (x, -80, 10), 5.5, "gun", r2=6.5)
        cyl((x, -79.6, 10), (x, -80.6, 10), 5.0, "glow")


def a_laser():
    cyl((0, -22, 25), (0, -22, 30), 15, "hull_dark")
    hull([(-11, -32, 30), (11, -32, 30), (-11, -12, 30), (11, -12, 30), (-8, -29, 37), (8, -29, 37), (-8, -14, 36), (8, -14, 36)], "hull", 0.8)
    for dx in (-5, 5):
        gun((dx, -14, 34), (dx, 26, 34), 2.3)
        cyl((dx, 25, 34), (dx, 26.5, 34), 2.0, "glow")


def a_fin(s):
    a = math.radians(30)
    pts = []
    for y, h in ((-48, 0), (-82, 0), (-96, 34), (-70, 30)):
        pts += [(s * (30 + h * math.sin(a)) + s * t, y, 18 + h * math.cos(a)) for t in (-1.4, 1.4)]
    hull(pts, "hull", 0.6)
    tip = (s * (30 + 34 * math.sin(a)), -96, 18 + 34 * math.cos(a))
    cone((tip[0], -84, tip[2]), (tip[0], -104, tip[2]), 2.4, "red")


VARIANT_A = [
    ("wing_l", lambda: a_wing(-1), (-74, -40), 1, None, 32, 6),
    ("wing_r", lambda: a_wing(1), (74, -40), 1, None, 32, 6),
    ("engine_l", lambda: a_engine(-1), (-48, -64), 2, None, 16, 5),
    ("engine_r", lambda: a_engine(1), (48, -64), 2, None, 16, 5),
    ("core_l", lambda: a_core(-1), (-19, -2), 3, None, 28, 10),
    ("core_r", lambda: a_core(1), (19, -2), 3, None, 28, 10),
    ("stern", a_stern, (0, -60), 3, None, 24, 6),
    ("prow", a_prow, (0, 68), 3, "ram", 26, 8),
    ("shoulder_l", lambda: a_shoulder(-1), (-50, 14), 4, None, 18, 6),
    ("shoulder_r", lambda: a_shoulder(1), (50, 14), 4, None, 18, 6),
    ("fin_l", lambda: a_fin(-1), (-40, -74), 4, None, 14, 3),
    ("fin_r", lambda: a_fin(1), (40, -74), 4, None, 14, 3),
    ("canopy", a_canopy, (0, 28), 5, None, 10, 3),
    ("cannon_l", lambda: a_cannon(-1), (-50, 40), 5, "heavy_cannon", 14, 4),
    ("cannon_r", lambda: a_cannon(1), (50, 40), 5, "heavy_cannon", 14, 4),
    ("vls_l", lambda: a_vls(-1), (-86, -50), 5, "missile_vls", 14, 3),
    ("vls_r", lambda: a_vls(1), (86, -50), 5, "missile_vls", 14, 3),
    ("flak_l", lambda: a_flak(-1), (-62, -22), 6, "flak_turret", 11, 2),
    ("flak_r", lambda: a_flak(1), (62, -22), 6, "flak_turret", 11, 2),
    ("laser", a_laser, (0, -14), 6, "laser_turret", 14, 4),
]


# ---- B: dreadnought (hammerhead prow echoing the T-form, broadside batteries)
def b2_neck():
    plate([(-18, 42), (18, 42), (16, 72), (-16, 72)], 3, 22, "hull", inset=3, bevel=1.0)
    plate([(-28, 70), (28, 70), (28, 96), (-28, 96)], 3, 22, "hull", inset=4, bevel=1.0)
    box((0, 98, 12), (40, 3, 8), "red", 0.4)
    for x in (-12, 0, 12):
        gun((x, 92, 14), (x, 106, 14), 2.6)


def b2_hammer(s):
    plate([(s * 27, 66), (s * 78, 62), (s * 86, 80), (s * 76, 98), (s * 27, 98)], 3, 19, "hull", inset=3.5, bevel=1.0)
    plate([(s * 34, 72), (s * 70, 70), (s * 76, 82), (s * 70, 92), (s * 34, 92)], 18.5, 21, "blue", inset=1.0, bevel=0.3)
    for x in (44, 58, 72):
        gun((s * x, 92, 12), (s * x, 108, 12), 2.4)
    cone((s * 86, 80, 10), (s * 102, 84, 10), 4.0, "gold")


def b2_core(s):
    plate([(0, 44), (s * 30, 44), (s * 38, 30), (s * 38, -50), (0, -50)], 3, 16, "hull", inset=0, bevel=1.0)
    plate([(0, 36), (s * 24, 36), (s * 30, 24), (s * 30, -44), (0, -44)], 15, 25, "hull", inset=3, bevel=0.8)
    hull([(s * 38, 30, 14), (s * 38, -50, 14), (s * 35, -50, 17.5), (s * 35, 28, 17.5), (s * 38, 30, 10), (s * 38, -50, 10)], "gold", 0.4)


def b2_bridge():
    plate([(-12, 10), (12, 10), (10, -8), (-10, -8)], 24, 34, "hull_dark", inset=3, bevel=0.8)
    hull([(-8, 9, 33), (8, 9, 33), (-8, 11, 30), (8, 11, 30), (-6, 6, 34.5), (6, 6, 34.5)], "glass", 0.2)


def b2_battery(s):
    plate([(s * 38, 30), (s * 50, 26), (s * 50, -40), (s * 38, -44)], 8, 22, "hull_dark", inset=2.5, bevel=0.8)
    for y in (18, 0, -18, -34):
        cyl((s * 50, y, 16), (s * 64, y, 16), 2.4, "gun")
        cyl((s * 63, y, 16), (s * 65, y, 16), 2.0, "red")


def b2_wing(s):
    plate([(s * 50, 20), (s * 50, -52), (s * 108, -70), (s * 112, -28), (s * 80, 6)], 1, 9, "hull", inset=3, bevel=0.8)
    plate([(s * 58, 8), (s * 58, -44), (s * 100, -58), (s * 102, -32), (s * 80, -6)], 8.5, 10.5, "blue", inset=1, bevel=0.3)


def b2_vls(s):
    x, y = s * 84, -26
    box((x, y, 14), (20, 36, 9), "hull_dark", 1.0)
    for i in (-1, 1):
        for j in (-1.5, -0.5, 0.5, 1.5):
            cyl((x + i * 4.6, y + j * 8, 16), (x + i * 4.6, y + j * 8, 19.2), 2.7, "gun")
            sphere((x + i * 4.6, y + j * 8, 19), 2.1, "red", scale=(1, 1, 0.7))


def b2_turret(y0, big):
    r = 14 if big else 11
    cyl((0, y0, 25), (0, y0, 29), r, "hull_dark")
    hull([(-r * .7, y0 - r * .6, 29), (r * .7, y0 - r * .6, 29), (-r * .7, y0 + r * .5, 29), (r * .7, y0 + r * .5, 29),
          (-r * .5, y0 - r * .5, 35), (r * .5, y0 - r * .5, 35), (-r * .5, y0 + r * .4, 34), (r * .5, y0 + r * .4, 34)], "hull", 0.8)
    for dx in ((-6, 0, 6) if big else (-4, 4)):
        gun((dx, y0 + r * .4, 32), (dx, y0 + r * .4 + (34 if big else 26), 32), 2.2)


def b2_stern():
    plate([(-40, -50), (40, -50), (36, -80), (-36, -80)], 2, 22, "hull_dark", inset=4, bevel=1.0)
    for x in (-24, -8, 8, 24):
        cyl((x, -76, 11), (x, -92, 11), 7.0, "gun", r2=8.0)
        cyl((x, -91.6, 11), (x, -92.6, 11), 6.5, "glow")


VARIANT_B = [
    ("wing_l", lambda: b2_wing(-1), (-80, -24), 1, None, 30, 6),
    ("wing_r", lambda: b2_wing(1), (80, -24), 1, None, 30, 6),
    ("core_l", lambda: b2_core(-1), (-19, -3), 2, None, 30, 10),
    ("core_r", lambda: b2_core(1), (19, -3), 2, None, 30, 10),
    ("stern", b2_stern, (0, -66), 2, None, 30, 8),
    ("prow", b2_neck, (0, 70), 3, "bow_guns", 24, 8),
    ("hammer_l", lambda: b2_hammer(-1), (-56, 82), 4, "forward_guns", 22, 6),
    ("hammer_r", lambda: b2_hammer(1), (56, 82), 4, "forward_guns", 22, 6),
    ("battery_l", lambda: b2_battery(-1), (-48, -6), 4, "broadside", 16, 5),
    ("battery_r", lambda: b2_battery(1), (48, -6), 4, "broadside", 16, 5),
    ("vls_l", lambda: b2_vls(-1), (-84, -26), 5, "missile_vls", 14, 3),
    ("vls_r", lambda: b2_vls(1), (84, -26), 5, "missile_vls", 14, 3),
    ("bridge", b2_bridge, (0, 2), 5, None, 12, 4),
    ("turret_f", lambda: b2_turret(30, True), (0, 30), 6, "main_battery", 14, 4),
    ("turret_a", lambda: b2_turret(-32, False), (0, -32), 6, "laser_turret", 12, 3),
]


# ---- C: raptor (pincer claws with cannons, swept serrated blades)
def claw_pts(s, k):
    # centreline of the claw arm, shoulder to inward-pointing tip
    pts = [(34, 18), (58, 34), (70, 60), (66, 88), (48, 108), (34, 114)]
    return [(s * x, y) for x, y in pts]


def c_claw(s):
    c = claw_pts(s, 0)
    w = [11, 10, 9, 7, 5, 2]
    for (p, q, wa, wb) in zip(c, c[1:], w, w[1:]):
        dx, dy = q[0] - p[0], q[1] - p[1]
        L = math.hypot(dx, dy)
        nx, ny = -dy / L, dx / L
        hull([(p[0] + nx * wa, p[1] + ny * wa, 4), (p[0] - nx * wa, p[1] - ny * wa, 4),
              (q[0] + nx * wb, q[1] + ny * wb, 4), (q[0] - nx * wb, q[1] - ny * wb, 4),
              (p[0] + nx * wa * .6, p[1] + ny * wa * .6, 18), (p[0] - nx * wa * .6, p[1] - ny * wa * .6, 18),
              (q[0] + nx * wb * .6, q[1] + ny * wb * .6, 18), (q[0] - nx * wb * .6, q[1] - ny * wb * .6, 18)],
             "hull", 0.6)
    for (p, q) in zip(c[2:5], c[3:6]):  # gold inner edge teeth
        cone((p[0] - s * 4, p[1], 10), (p[0] - s * 13, p[1] + 3, 10), 2.6, "gold")
    cone((c[-1][0], c[-1][1], 10), (c[-1][0] - s * 10, c[-1][1] + 2, 10), 2.8, "red")


def c_clawgun(s):
    box((s * 62, 44, 22), (12, 20, 7), "hull_dark", 0.8)
    gun((s * 62, 52, 23), (s * 64, 100, 23), 2.8)


def c_prow():
    hull([(0, 100, 12), (-20, 40, 4), (20, 40, 4), (-20, 40, 20), (20, 40, 20), (0, 60, 24), (0, 100, 9)], "hull", 0.8)
    hull([(0, 100, 12.5), (-1.5, 44, 22), (1.5, 44, 22), (0, 60, 24.8)], "red", 0.3)


def c_core(s):
    plate([(0, 42), (s * 22, 42), (s * 36, 20), (s * 34, -48), (0, -48)], 3, 22, "hull", inset=5, bevel=1.0)
    hull([(0, 40, 22), (0, -46, 22), (s * 3, 38, 28), (s * 3, -44, 28), (0, 38, 28), (0, -44, 28)], "gold", 0.4)
    plate([(s * 8, 30), (s * 20, 30), (s * 28, 14), (s * 27, -38), (s * 8, -38)], 21.5, 23.5, "blue", inset=1.2, bevel=0.3)


def c_canopy():
    hull([(-7, 30, 23), (7, 30, 23), (0, 44, 23), (-5, 30, 27), (5, 30, 27), (0, 40, 26)], "glass", 0.3)


def c_wing(s):
    plate([(s * 34, 4), (s * 34, -44), (s * 122, -96), (s * 98, -54)], 2, 10, "hull", inset=3, bevel=0.8)
    plate([(s * 42, -6), (s * 42, -38), (s * 104, -78), (s * 90, -54)], 9.5, 11.5, "blue", inset=1, bevel=0.3)
    for k in range(3):  # serrations on the trailing edge
        f = 0.25 + 0.25 * k
        x, y = 34 + (122 - 34) * f, -44 + (-96 + 44) * f
        cone((s * x, y, 6), (s * (x - 4), y - 12, 6), 3.0, "gold")


def c_missiles(s):
    for k, (x, y) in enumerate(((68, -52), (82, -62), (96, -72))):
        cyl((s * x, y - 12, 14), (s * x, y + 10, 14), 2.6, "hull")
        cone((s * x, y + 10, 14), (s * x, y + 18, 14), 2.6, "red")
        box((s * x, y - 11, 14), (8, 3, 0.8), "gun", 0.1)
    box((s * 82, -62, 11), (36, 8, 2), "hull_dark", 0.4)


def c_laser():
    cyl((0, -20, 22), (0, -20, 27), 13, "hull_dark")
    hull([(-9, -28, 27), (9, -28, 27), (-9, -10, 27), (9, -10, 27), (-6, -26, 33), (6, -26, 33), (-6, -12, 32), (6, -12, 32)], "hull", 0.7)
    for dx in (-4.5, 4.5):
        gun((dx, -12, 30), (dx, 24, 30), 2.0)


def c_fin(s):
    a = math.radians(25)
    pts = []
    for y, h in ((-44, 0), (-76, 0), (-100, 40), (-82, 38)):
        pts += [(s * (22 + h * math.sin(a)) + s * t, y, 18 + h * math.cos(a)) for t in (-1.2, 1.2)]
    hull(pts, "hull", 0.6)


def c_stern():
    plate([(-30, -48), (30, -48), (22, -76), (-22, -76)], 2, 18, "hull_dark", inset=4, bevel=1.0)
    for x in (-12, 0, 12):
        cyl((x, -70, 9), (x, -86, 9), 6.0, "gun", r2=7.0)
        cyl((x, -85.6, 9), (x, -86.6, 9), 5.6, "glow")


VARIANT_C = [
    ("wing_l", lambda: c_wing(-1), (-72, -52), 1, None, 32, 6),
    ("wing_r", lambda: c_wing(1), (72, -52), 1, None, 32, 6),
    ("core_l", lambda: c_core(-1), (-17, -3), 2, None, 28, 10),
    ("core_r", lambda: c_core(1), (17, -3), 2, None, 28, 10),
    ("stern", c_stern, (0, -64), 2, None, 22, 6),
    ("prow", c_prow, (0, 66), 3, "ram", 22, 6),
    ("claw_l", lambda: c_claw(-1), (-56, 66), 3, "pincer", 26, 8),
    ("claw_r", lambda: c_claw(1), (56, 66), 3, "pincer", 26, 8),
    ("fin_l", lambda: c_fin(-1), (-34, -76), 4, None, 14, 3),
    ("fin_r", lambda: c_fin(1), (34, -76), 4, None, 14, 3),
    ("canopy", c_canopy, (0, 36), 5, None, 8, 2),
    ("clawgun_l", lambda: c_clawgun(-1), (-63, 66), 5, "claw_cannon", 12, 3),
    ("clawgun_r", lambda: c_clawgun(1), (63, 66), 5, "claw_cannon", 12, 3),
    ("missiles_l", lambda: c_missiles(-1), (-82, -62), 5, "missile_rail", 14, 3),
    ("missiles_r", lambda: c_missiles(1), (82, -62), 5, "missile_rail", 14, 3),
    ("laser", c_laser, (0, -14), 6, "laser_turret", 13, 4),
]


def auto_timeline(pieces):
    """Fly-in for a piece list: outer and lower layers first, each piece from
    straight outward of where it lands, centred ones dropping in (scale)."""
    starts = {1: 0.0, 2: 0.10, 3: 0.24, 4: 0.40, 5: 0.56, 6: 0.72}
    tl = {}
    for k, (name, _, (x, y), layer, *_) in enumerate(pieces):
        t0 = starts[layer] + 0.03 * (k % 2)
        t1 = min(TOTAL_S, t0 + 0.46)
        if layer == 6:
            t1 = TOTAL_S
        spin = (1 if x >= 0 else -1) * (140 + 15 * layer)
        if math.hypot(x, y) < 24:
            tl[name] = (t0, t1, 0, 0, spin * 0.5, 2.8)
        else:
            tl[name] = (t0, t1, math.degrees(math.atan2(x, y)), 300, spin, 1.0)
    return tl


VARIANTS = {"a": VARIANT_A, "b": VARIANT_B, "c": VARIANT_C}

# ---------------------------------------------------------------- timeline
TOTAL_S = 1.2
# name: (t0, t1, start direction in degrees (0 = from ahead, 90 = from the
# right), start distance px, start spin degrees, start scale)
TIMELINE = {
    "wing_l": (0.00, 0.50, 250, 300, -150, 1.0),
    "wing_r": (0.00, 0.50, 110, 300, 150, 1.0),
    "nacelle_l": (0.08, 0.55, 210, 280, 120, 1.0),
    "nacelle_r": (0.08, 0.55, 150, 280, -120, 1.0),
    "core_l": (0.18, 0.66, 275, 260, -90, 1.0),
    "core_r": (0.18, 0.66, 85, 260, 90, 1.0),
    "stern": (0.28, 0.74, 180, 280, 180, 1.0),
    "prow": (0.30, 0.76, 0, 300, -180, 1.0),
    "fin_l": (0.48, 0.90, 225, 240, -200, 1.0),
    "fin_r": (0.48, 0.90, 135, 240, 200, 1.0),
    "canopy": (0.52, 0.88, 0, 0, 0, 2.6),
    "railgun_l": (0.56, 0.98, 315, 280, -160, 1.0),
    "railgun_r": (0.56, 0.98, 45, 280, 160, 1.0),
    "missiles_l": (0.62, 1.04, 270, 280, 220, 1.0),
    "missiles_r": (0.62, 1.04, 90, 280, -220, 1.0),
    "flak_l": (0.70, 1.10, 240, 260, 260, 1.0),
    "flak_r": (0.70, 1.10, 120, 260, -260, 1.0),
    "laser": (0.78, 1.20, 0, 0, 90, 3.0),
}
EASE = "outBack(1.2) for position and scale, outCubic for spin"


def out_back(t, c=1.2):
    return 1 + (c + 1) * (t - 1) ** 3 + c * (t - 1) ** 2


def out_cubic(t):
    return 1 - (1 - t) ** 3


def piece_state(name, attach, t):
    """(x, y, angle_deg, scale, visible) of a piece at time t seconds."""
    t0, t1, ddeg, dist, spin, sc0 = TIMELINE[name]
    if t < t0:
        return None
    u = min(1.0, (t - t0) / (t1 - t0))
    p, q = out_back(u), out_cubic(u)
    a = math.radians(ddeg)
    sx, sy = attach[0] + dist * math.sin(a), attach[1] + dist * math.cos(a)
    x = sx + (attach[0] - sx) * p
    y = sy + (attach[1] - sy) * p
    return x, y, spin * (1 - q), sc0 + (1 - sc0) * p


# -------------------------------------------------------------- scene setup
def build_all():
    objs = {}
    for name, fn, attach, layer, *_ in PIECES:
        fn()
        o = finish_piece(name, attach)
        o["layer"] = layer
        objs[name] = o
    return objs


def ship_plane(path, size_px):
    """The ship's own HD frame 0 as an emissive image plane (size in units)."""
    img = bpy.data.images.load(str(path))
    m = bpy.data.materials.new("shipimg")
    m.use_nodes = True
    nt = m.node_tree
    nt.nodes.clear()
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.image = img
    em = nt.nodes.new("ShaderNodeEmission")
    tr = nt.nodes.new("ShaderNodeBsdfTransparent")
    mix = nt.nodes.new("ShaderNodeMixShader")
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    nt.links.new(tex.outputs["Color"], em.inputs["Color"])
    nt.links.new(tex.outputs["Alpha"], mix.inputs["Fac"])
    nt.links.new(tr.outputs[0], mix.inputs[1])
    nt.links.new(em.outputs[0], mix.inputs[2])
    nt.links.new(mix.outputs[0], out.inputs["Surface"])
    bpy.ops.mesh.primitive_plane_add(size=size_px, location=(0, 0, 0))
    p = bpy.context.active_object
    p.data.materials.append(m)
    return p


def ortho_cam(scale, z=400):
    cd = bpy.data.cameras.new("cam")
    cd.type = "ORTHO"
    cd.ortho_scale = scale
    cd.clip_end = z * 4
    cam = bpy.data.objects.new("cam", cd)
    cam.location = (0, 0, z)
    bpy.context.scene.collection.objects.link(cam)
    bpy.context.scene.camera = cam
    return cam


def pose(objs, t):
    for name, _, attach, *_ in PIECES:
        o = objs[name]
        st = piece_state(name, attach, t)
        o.hide_render = st is None
        if st:
            x, y, ang, sc = st
            o.location = (x, y, 0)
            o.rotation_euler = (0, 0, math.radians(-ang))
            o.scale = (sc, sc, sc)


def render(path):
    bpy.context.scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)


# ------------------------------------------------------------------- modes
def mode_preview(objs, out):
    """Frames for the preview video: slow motion of the assembly at 240
    frames/s (every 4th frame is the real-time version), an orbit of the
    finished ship, and pieces being shot off one at a time."""
    W = 720
    setup_render(W, W, "eevee", 32)
    sc = bpy.context.scene
    sc.render.film_transparent = False
    ship_plane(HD / "mmrxf" / "r00.png", 80)
    cam = ortho_cam(520)
    d = out / "assemble"
    d.mkdir(parents=True, exist_ok=True)
    n = int(TOTAL_S * 240) + 1
    for i in range(n):
        pose(objs, i / 240)
        render(d / f"f{i:04d}.png")
    # orbit of the finished ship
    pose(objs, 99)
    cd = cam.data
    cd.type = "PERSP"
    cd.lens = 50
    d = out / "orbit"
    d.mkdir(parents=True, exist_ok=True)
    for i in range(240):
        a = 2 * math.pi * i / 240
        cam.location = (520 * math.sin(a), -520 * math.cos(a), 300)
        cam.rotation_euler = (Vector((0, 0, 0)) - cam.location).to_track_quat("-Z", "Z").to_euler()
        render(d / f"f{i:04d}.png")
    # shot off: back to the game view, pieces fly off one at a time
    cd.type = "ORTHO"
    cam.location = (0, 0, 400)
    cam.rotation_euler = (0, 0, 0)
    order = ["missiles_r", "flak_l", "railgun_r", "fin_l", "wing_r", "laser", "missiles_l", "prow"]
    d = out / "shotoff"
    d.mkdir(parents=True, exist_ok=True)
    base = {n_: objs[n_].location.copy() for n_ in objs}
    for i in range(300):
        t = i / 60
        for k, name in enumerate(order):
            o = objs[name]
            tk = 0.35 * k + 0.4
            if t < tk:
                continue
            dt = t - tk
            att = Vector(base[name])
            v = att.normalized() if att.length > 1 else Vector((0.3, 1, 0)).normalized()
            o.location = att + v * (220 * dt) + Vector((0, 0, 30))
            o.rotation_euler = (0, 0, (1 if k % 2 else -1) * 7 * dt)
        render(d / f"f{i:04d}.png")


def mode_sprites(objs, out):
    """64 rotation frames per piece, each about its own attach point, plus
    the manifest the game reads."""
    sc = bpy.context.scene
    mani = {"ship": "mmrxf", "units": "original sprite px; HD frames are 2 px per unit",
            "axes": "ship-local: +x right, +y forward (nose), origin at the ship's pivot",
            "duration_s": TOTAL_S, "easing": EASE, "frames": 64,
            "frame_rule": "frame i = piece heading rotated i * 5.625 deg clockwise, like the hull sets",
            "pieces": []}
    for name, _, attach, layer, weapon, hit_r, hp in PIECES:
        o = objs[name]
        for p in objs.values():
            p.hide_render = p is not o
        o.location = (0, 0, 0)
        o.rotation_euler = (0, 0, 0)
        bpy.context.view_layer.update()
        rad = max(math.hypot(*(o.matrix_world @ v.co).xy) for v in o.data.vertices)
        units = 2 * math.ceil(rad + 2)
        px = units * SCALE
        setup_render(px, px, "eevee", 64)
        sc.render.film_transparent = True
        cam = sc.camera
        cam.data.ortho_scale = units
        d = out / name
        d.mkdir(parents=True, exist_ok=True)
        for i in range(64):
            o.rotation_euler = (0, 0, -math.radians(i * 5.625))
            render(d / f"r{i:02d}.png")
        t0, t1, ddeg, dist, spin, sc0 = TIMELINE[name]
        a = math.radians(ddeg)
        mani["pieces"].append({
            "name": name, "dir": f"{name}/", "canvas_px": px, "pivot": "canvas centre",
            "attach": list(attach), "layer": layer, "weapon": weapon,
            "hit_radius": hit_r, "hp": hp,
            "fly_in": {"t0": t0, "t1": t1,
                       "start_offset": [round(dist * math.sin(a), 1), round(dist * math.cos(a), 1)],
                       "start_spin_deg": spin, "start_scale": sc0},
        })
    (out / "manifest.json").write_text(json.dumps(mani, indent=1) + "\n")


def mode_glb(objs, path):
    sc = bpy.context.scene
    sc.render.fps = 60
    n = int(TOTAL_S * 60)
    sc.frame_start, sc.frame_end = 0, n
    for f in range(n + 1):
        pose(objs, f / 60)
        for o in objs.values():
            o.hide_render = False
            o.keyframe_insert("location", frame=f)
            o.keyframe_insert("rotation_euler", frame=f)
            o.keyframe_insert("scale", frame=f)
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.export_scene.gltf(filepath=str(path), export_format="GLB", export_animations=True,
                              export_force_sampling=True, export_frame_range=True)


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--mode", choices=["still", "preview", "sprites", "glb"], required=True)
    ap.add_argument("--out")
    ap.add_argument("--variant", default="v1", help="v1 (first draft) or a, b, c")
    a = ap.parse_args(argv)
    global PIECES, TIMELINE
    if a.variant in VARIANTS:
        PIECES = VARIANTS[a.variant]
        TIMELINE = auto_timeline(PIECES)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    global M
    M = make_materials()
    objs = build_all()
    setup_lights()
    if a.mode == "still":  # quick look: finished ship and two moments of the assembly
        out = Path(a.out or WORK / f"still_{a.variant}")
        out.mkdir(parents=True, exist_ok=True)
        setup_render(720, 720, "eevee", 32)
        bpy.context.scene.render.film_transparent = False
        ship_plane(HD / "mmrxf" / "r00.png", 80)
        ortho_cam(300)
        for t in (99, 0.45, 0.8):
            pose(objs, t)
            render(out / f"t{t}.png")
        pose(objs, 99)
        for o in bpy.data.objects:
            if o.type == "MESH" and o.name.startswith("Plane"):
                o.hide_render = True
        cam = bpy.context.scene.camera
        cam.data.type = "PERSP"
        cam.data.lens = 50
        cam.location = (210, -250, 190)
        cam.rotation_euler = (Vector((0, -10, 0)) - cam.location).to_track_quat("-Z", "Z").to_euler()
        render(out / "three_quarter.png")
    elif a.mode == "preview":
        mode_preview(objs, Path(a.out or WORK / "preview"))
    elif a.mode == "sprites":
        ortho_cam(100)
        mode_sprites(objs, Path(a.out or HD / "mmrxf" / "mega"))
    else:
        mode_glb(objs, Path(a.out or ART / "models" / "mmrxf_mega.glb"))


M = {}
if __name__ == "__main__":
    main()
