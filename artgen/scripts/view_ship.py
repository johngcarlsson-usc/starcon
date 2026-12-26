"""Stills of a model under the standard rig: blender -b -P scripts/view_ship.py -- model.glb outprefix size az,el [az,el ...]
az: where the camera stands, degrees clockwise from the nose; el: height above the horizon (90 = game view)."""
import sys, math, bpy
from pathlib import Path
from mathutils import Vector
sys.path.insert(0, str(Path(__file__).resolve().parent))
from render_turntable import import_model, reset_scene, setup_lights, setup_render, world_bbox
import inspect
a = sys.argv[sys.argv.index("--") + 1:]; reset_scene(); root, ms = import_model(a[0]); bpy.context.view_layer.update()
lo, hi = world_bbox(ms); s = 2 / max(hi.x - lo.x, hi.y - lo.y); root.scale = (s,) * 3; bpy.context.view_layer.update(); lo, hi = world_bbox(ms); root.location = -(lo + hi) / 2
src = (Path(__file__).resolve().parent / "render_orbit.py").read_text(); print(inspect.signature(setup_lights), inspect.signature(setup_render))
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam")); bpy.context.scene.collection.objects.link(cam); bpy.context.scene.camera = cam; cam.data.type = "ORTHO"; cam.data.ortho_scale = 2.5
from types import SimpleNamespace as NS
for l in src.splitlines():
    if l.strip().startswith(("setup_lights(", "setup_render(")): print("CALL", l.strip()); exec(l.strip(), {**globals(), "a": NS(size=int(a[2]), samples=48), "cam": cam, "cam_data": cam.data, "scene": bpy.context.scene})
for v in a[3:]:
    az, el = map(float, v.split(",")); t, e = math.radians(az), math.radians(el); d = Vector((math.sin(t) * math.cos(e), math.cos(t) * math.cos(e), math.sin(e)))
    cam.location = d * 10; cam.rotation_euler = (-d).to_track_quat("-Z", "Y").to_euler() if el < 89 else (0, 0, 0)
    bpy.context.scene.render.filepath = f"{a[1]}_{v.replace(',', '_')}.png"; bpy.ops.render.render(write_still=True)
