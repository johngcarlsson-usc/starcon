"""Colour masks and barrel roll for a two-paint ship, with render_turntable.py's camera.
    blender -b -P scripts/two_tone_render.py -- <code> <out> <hull|roll> <colour|mask>
Mask: red = materials named main*, green = second*, black = neutral, same alpha.
Roll: 16 frames about the nose axis; frame 0 = r00, right side goes down first."""
import sys, math
from pathlib import Path
import bpy
sys.path.insert(0, str(Path(__file__).parent))
import json
import render_turntable as rt
code, out, kind, what = sys.argv[sys.argv.index("--") + 1:]
sys.argv = ["x", "--", "--model", str(rt.ARTGEN / f"work/models/{code}.glb"), "--code", code, "--out", out]
if kind == "roll": sys.argv += ["--axis", "y", "--frames", ",".join(str(4 * i) for i in range(16))]
if what == "mask":
    load = rt.import_model
    def masked(p):
        root, ms = load(p)
        for m in bpy.data.materials:
            c = (1, 0, 0, 1) if m.name.startswith("main") else (0, 1, 0, 1) if m.name.startswith("second") else (0, 0, 0, 1)
            m.use_nodes = True; t = m.node_tree; t.nodes.clear()
            e = t.nodes.new("ShaderNodeEmission"); e.inputs[0].default_value = c
            t.links.new(e.outputs[0], t.nodes.new("ShaderNodeOutputMaterial").inputs[0])
        return root, ms
    rt.import_model = masked; rt.setup_lights = lambda: None
rt.main()
if kind == "roll":
    o = Path(out)
    for i in range(1, 16): (o / f"r{4 * i:02}.png").replace(o / f"roll_{i:02}.tmp")
    for i in range(1, 16): (o / f"roll_{i:02}.tmp").replace(o / f"r{i:02}.png")
