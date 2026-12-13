"""Blender (4.x) headless: a short review video of a ship model, to judge its
3D shape. Same light rig as render_turntable.py (lights fixed in the world).

    blender -b -P scripts/render_orbit.py -- --model work/models/earcr.glb --out work/videos/earcr
        [--size 720] [--fps 30] [--elev 30] [--samples 32]

Timeline: 1 s overhead (the game view) -> 1.5 s camera tilts down to --elev
degrees -> 6 s the ship turns one full circle about the vertical axis ->
1 s camera rises back overhead. Writes transparent PNG frames to --out; use
scripts/orbit_video.sh to turn them into an MP4 on a dark background.
"""

import argparse
import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
from render_turntable import import_model, reset_scene, setup_lights, setup_render, world_bbox  # noqa: E402


def parse():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--size", type=int, default=720)
    ap.add_argument("--fps", type=int, default=30)
    ap.add_argument("--elev", type=float, default=30)
    ap.add_argument("--samples", type=int, default=32)
    return ap.parse_args(argv)


def ease(t):
    t = min(1.0, max(0.0, t))
    return t * t * (3 - 2 * t)


def main():
    a = parse()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    reset_scene()
    root, meshes = import_model(a.model)
    bpy.context.view_layer.update()
    lo, hi = world_bbox(meshes)
    s = 2.0 / max(hi.x - lo.x, hi.y - lo.y)
    root.scale = (s, s, s)
    bpy.context.view_layer.update()
    lo, hi = world_bbox(meshes)
    root.location = -(lo + hi) / 2

    pivot = bpy.data.objects.new("pivot", None)
    bpy.context.scene.collection.objects.link(pivot)
    root.parent = pivot

    cam_data = bpy.data.cameras.new("cam")
    cam_data.lens = 50
    cam_data.sensor_width = 36
    cam = bpy.data.objects.new("cam", cam_data)
    bpy.context.scene.collection.objects.link(cam)
    bpy.context.scene.camera = cam
    target = bpy.data.objects.new("target", None)
    bpy.context.scene.collection.objects.link(target)
    tr = cam.constraints.new("TRACK_TO")
    tr.target = target
    tr.track_axis = "TRACK_NEGATIVE_Z"
    tr.up_axis = "UP_Y"
    # distance so a 2.6-unit wide area fills the frame at 50 mm / 36 mm sensor
    dist = 2.6 / 2 / math.tan(math.atan(18 / 50))

    setup_lights()
    setup_render(a.size, a.size, "eevee", a.samples)

    f = a.fps
    hold, tilt, spin, back = int(1 * f), int(1.5 * f), int(6 * f), int(1 * f)
    total = hold + tilt + spin + back
    for i in range(total):
        if i < hold:
            el, yaw = 90.0, 0.0
        elif i < hold + tilt:
            el, yaw = 90 - (90 - a.elev) * ease((i - hold) / tilt), 0.0
        elif i < hold + tilt + spin:
            el, yaw = a.elev, -360.0 * (i - hold - tilt) / spin  # clockwise from above, like the game
        else:
            el, yaw = a.elev + (90 - a.elev) * ease((i - hold - tilt - spin) / back), 0.0
        e = math.radians(min(el, 89.9))
        # camera south of the ship, looking north-ish and down; up = screen north
        cam.location = Vector((0, -dist * math.cos(e), dist * math.sin(e)))
        pivot.rotation_euler = (0, 0, math.radians(yaw))
        bpy.context.scene.render.filepath = str(out / f"f{i:04}.png")
        bpy.ops.render.render(write_still=True)
    print(f"done {total} frames -> {out}")


if __name__ == "__main__":
    main()
