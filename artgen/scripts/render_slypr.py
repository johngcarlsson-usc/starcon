"""Slylandro Probe: custom 64-frame render. The original's frames are a
clockwise rotation of a dumbbell (two big red balls on a white rod) while two
small red balls spin about the rod axis (half a turn per 32 frames), all
wrapped in crackling cyan lightning. Geometry measured from the original
frames (see NOTES.md). Spheres and rod are rendered in Blender with the
standard rig; lightning is drawn per frame afterwards by slypr_lightning.py.

    blender -b -P scripts/render_slypr.py -- [--out DIR]
"""
import math
import sys
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
import render_turntable as rt  # noqa: E402

ARTGEN = Path(__file__).resolve().parent.parent
argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
out = Path(argv[argv.index("--out") + 1]) if "--out" in argv else ARTGEN.parent / "assets" / "ships_hd" / "slypr"
out.mkdir(parents=True, exist_ok=True)

K = 2.0                       # HD scale
C = (50.0, 51.3)              # rotation centre, original px (100x100 canvas)
TH0 = math.radians(40.0)      # rod angle above +x at frame 0 (screen)
L, RB = 29.3, 9.6             # half rod length, big ball radius (orig px)
D, RS = 12.3, 3.9             # small ball distance from axis, radius
W = H = 200


def mat(name, rgb, rough, metal=0.0, emit=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*rgb, 1)
    b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    if emit:
        b.inputs["Emission Color"].default_value = (*rgb, 1)
        b.inputs["Emission Strength"].default_value = emit
    return m


def sphere(r, m):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=64, ring_count=32, radius=r * K)
    o = bpy.context.object
    bpy.ops.object.shade_smooth()
    o.data.materials.append(m)
    return o


rt.reset_scene()
red = mat("red", (0.75, 0.02, 0.015), 0.22)
white = mat("rod", (0.92, 0.92, 0.95), 0.3, 0.4, 0.6)
pivot = bpy.data.objects.new("pivot", None)
bpy.context.scene.collection.objects.link(pivot)
cx, cy = (C[0] - 50) * K, -(C[1] - 50) * K
pivot.location = (cx, cy, -RB * K)
# rod along local +x; frame-0 angle applied on an inner empty
inner = bpy.data.objects.new("inner", None)
bpy.context.scene.collection.objects.link(inner)
inner.parent = pivot
inner.rotation_euler = (0, 0, TH0)
for s in (1, -1):
    b = sphere(RB, red)
    b.parent = inner
    b.location = (s * L * K, 0, 0)
bpy.ops.mesh.primitive_cylinder_add(vertices=24, radius=0.9 * K, depth=2 * L * K)
rod = bpy.context.object
bpy.ops.object.shade_smooth()
rod.data.materials.append(white)
rod.parent = inner
rod.rotation_euler = (0, math.radians(90), 0)
smalls = [sphere(RS, red), sphere(RS, red)]
for o in smalls:
    o.parent = inner

rt.setup_camera(W, H, 300)
rt.setup_lights()
rt.setup_render(W, H, "eevee", 64)

for i in range(64):
    pivot.rotation_euler = (0, 0, -math.radians(i * 360 / 64))
    ph = math.radians(i * 180 / 32)
    for s, o in zip((1, -1), smalls):
        # perpendicular to the rod: in-plane at frame 0, then spinning
        o.location = (0, s * D * K * math.cos(ph), s * D * K * math.sin(ph))
    bpy.context.scene.render.filepath = str(out / f"b{i:02}.png")
    bpy.ops.render.render(write_still=True)
print(f"done -> {out}")
