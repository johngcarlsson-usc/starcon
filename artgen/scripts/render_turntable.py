"""Blender (4.x) headless: render a ship model to the 64 HD rotation frames
described in SPEC.md.

    blender -b -P scripts/render_turntable.py -- --model work/models/aktgu.glb --code aktgu
        [--out ../assets/ships_hd/aktgu] [--yaw 0] [--no-fit] [--engine eevee|cycles]
        [--samples 64] [--frames 0,16,32] [--source "notes for meta.json"]

Conventions: the model's nose points along +Y and its top faces +Z. Use
--yaw DEG to correct a model whose nose points elsewhere (degrees CCW,
seen from above). Run `python scripts/export_inputs.py <code>` first: the
script reads work/inputs/<code>/info.json for the original canvas size and
hull bounding box.

1 Blender unit = 1 output pixel. Unless --no-fit is given, the model is
scaled and placed so its top-down bounding box matches the original north
frame's hull bounding box (x info.json "scale"), keeping the original pivot (the canvas
centre). An orthographic camera looks straight down. The lights are fixed
in the scene while the ship turns, so the lighting is consistent across
frames and ships.
"""

import argparse
import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector

ARTGEN = Path(__file__).resolve().parent.parent
REPO = ARTGEN.parent


def parse():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--code", required=True)
    ap.add_argument("--out")
    ap.add_argument("--yaw", type=float, default=0.0)
    ap.add_argument("--no-fit", action="store_true")
    ap.add_argument("--px", action="store_true",
                    help="model is in original sprite pixels around the canvas centre "
                         "(build_primitives.py): scale by the HD factor, no bbox fit")
    ap.add_argument("--engine", default="eevee", choices=["eevee", "cycles"])
    ap.add_argument("--samples", type=int, default=64)
    ap.add_argument("--frames", default="")
    ap.add_argument("--source", default="")
    ap.add_argument("--tilt", type=float, default=0.0,
                    help="camera tilt from straight down, degrees, looking from the south")
    ap.add_argument("--axis", default="z", choices=["z", "y", "zroll"],
                    help="z: turn on screen (normal ships); y: spin about the nose axis "
                         "(chmav satellite: body stays put, panels roll); zroll: turn on screen "
                         "while doing one barrel roll per full turn (strsc: the original's frames "
                         "mirror the ship at the half turn)")
    return ap.parse_args(argv)


def reset_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def import_model(path: str):
    ext = Path(path).suffix.lower()
    if ext in (".glb", ".gltf"):
        bpy.ops.import_scene.gltf(filepath=path)
    elif ext == ".obj":
        bpy.ops.wm.obj_import(filepath=path)
    elif ext == ".fbx":
        bpy.ops.import_scene.fbx(filepath=path)
    elif ext == ".ply":
        bpy.ops.wm.ply_import(filepath=path)
    else:
        raise SystemExit(f"unsupported model format {ext}")
    meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
    if not meshes:
        raise SystemExit("no mesh in model")
    for o in meshes:  # see-through canopies (materials named bubble*) must not shade what is inside
        if any(m and m.name.startswith("bubble") for m in o.data.materials):
            o.visible_shadow = False
    # Parent everything under one empty that we scale/rotate.
    root = bpy.data.objects.new("ship_root", None)
    bpy.context.scene.collection.objects.link(root)
    for o in bpy.context.scene.objects:
        if o.parent is None and o is not root and o.type in ("MESH", "EMPTY"):
            o.parent = root
    return root, meshes


def world_bbox(meshes):
    bpy.context.view_layer.update()
    pts = [o.matrix_world @ Vector(c) for o in meshes for c in o.bound_box]
    lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
    hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
    return lo, hi


def setup_camera(w: int, h: int, height: float, tilt: float = 0.0):
    cam_data = bpy.data.cameras.new("cam")
    cam_data.type = "ORTHO"
    cam_data.ortho_scale = max(w, h)
    cam_data.clip_start = 0.1
    cam_data.clip_end = height * 4
    cam = bpy.data.objects.new("cam", cam_data)
    cam.location = (0, 0, height * 2)
    cam.rotation_euler = (0, 0, 0)  # looks down -Z, image up = +Y
    if tilt:  # oblique view from the south (strsc's original was rendered like this)
        t = math.radians(tilt)
        cam.location = (0, -height * 2 * math.sin(t), height * 2 * math.cos(t))
        cam.rotation_euler = (t, 0, 0)
    bpy.context.scene.collection.objects.link(cam)
    bpy.context.scene.camera = cam


def add_sun(name, energy, rot_deg, color=(1, 1, 1)):
    d = bpy.data.lights.new(name, "SUN")
    d.energy = energy
    d.color = color
    d.angle = math.radians(8)
    o = bpy.data.objects.new(name, d)
    o.rotation_euler = tuple(math.radians(a) for a in rot_deg)
    bpy.context.scene.collection.objects.link(o)


def setup_lights():
    # Key from the upper left of the screen, fill from the lower right, plus
    # a cool rim from behind. Tune once, keep for every ship.
    add_sun("key", 4.0, (40, 0, 135))
    add_sun("fill", 1.2, (55, 0, -45), (0.85, 0.9, 1.0))
    add_sun("rim", 1.5, (110, 0, 90), (0.7, 0.8, 1.0))
    world = bpy.data.worlds.new("world")
    world.use_nodes = True
    bg = world.node_tree.nodes.get("Background")
    bg.inputs[0].default_value = (0.05, 0.06, 0.08, 1)
    bg.inputs[1].default_value = 0.6
    bpy.context.scene.world = world


def setup_render(w, h, engine, samples):
    sc = bpy.context.scene
    if engine == "cycles":
        sc.render.engine = "CYCLES"
        sc.cycles.samples = samples
        try:
            prefs = bpy.context.preferences.addons["cycles"].preferences
            prefs.compute_device_type = "CUDA"
            prefs.get_devices()
            for d in prefs.devices:
                d.use = True
            sc.cycles.device = "GPU"
        except Exception:
            pass
    else:
        engines = {e.identifier for e in bpy.types.RenderSettings.bl_rna.properties["engine"].enum_items}
        sc.render.engine = "BLENDER_EEVEE_NEXT" if "BLENDER_EEVEE_NEXT" in engines else "BLENDER_EEVEE"
        try:
            sc.eevee.taa_render_samples = samples
        except AttributeError:
            pass
    sc.render.resolution_x = w
    sc.render.resolution_y = h
    sc.render.resolution_percentage = 100
    sc.render.film_transparent = True
    sc.render.image_settings.file_format = "PNG"
    sc.render.image_settings.color_mode = "RGBA"
    sc.render.image_settings.color_depth = "8"
    sc.view_settings.view_transform = "Standard"
    sc.render.filter_size = 1.2


def main():
    a = parse()
    info_path = ARTGEN / "work" / "inputs" / a.code / "info.json"
    if not info_path.exists():
        raise SystemExit(f"run `python scripts/export_inputs.py {a.code}` first ({info_path} missing)")
    info = json.loads(info_path.read_text())
    W, H = info["hd_w"], info["hd_h"]
    out = Path(a.out) if a.out else REPO / "assets" / "ships_hd" / a.code
    out.mkdir(parents=True, exist_ok=True)

    reset_scene()
    root, meshes = import_model(a.model)
    root.rotation_euler = (0, 0, math.radians(a.yaw))
    bpy.context.view_layer.update()

    if a.px:
        k = info["scale"]
        root.scale = (k, k, k)
        bpy.context.view_layer.update()
        lo, hi = world_bbox(meshes)
        root.location = (0, 0, -hi.z)
    elif not a.no_fit:
        lo, hi = world_bbox(meshes)
        x0, y0, x1, y1 = info["orig_bbox"]  # pixels, image coords (y down), 1x
        k = info["scale"]
        tw, th = (x1 - x0) * k, (y1 - y0) * k
        mw, mh = hi.x - lo.x, hi.y - lo.y
        s = ((tw / mw) + (th / mh)) / 2 if mw > 0 and mh > 0 else 1.0
        root.scale = (s, s, s)
        bpy.context.view_layer.update()
        lo, hi = world_bbox(meshes)
        # Target hull centre relative to the canvas centre (image y is down).
        cx = ((x0 + x1) / 2 - info["orig_w"] / 2) * k
        cy = -((y0 + y1) / 2 - info["orig_h"] / 2) * k
        mc = (lo + hi) / 2
        root.location = (cx - mc.x, cy - mc.y, -hi.z)  # top of hull at z=0
        if a.axis in ("y", "zroll"):  # spin about the body's own centre line
            root.location = (cx - mc.x, cy - mc.y, -mc.z)

    lo, hi = world_bbox(meshes)
    setup_camera(W, H, max(W, H, hi.z - lo.z) + 10, a.tilt)
    setup_lights()
    setup_render(W, H, a.engine, a.samples)

    # The ship turns around the pivot (world origin); keep a pivot empty so
    # the fit transform above is preserved.
    pivot = bpy.data.objects.new("pivot", None)
    bpy.context.scene.collection.objects.link(pivot)
    root.parent = pivot
    base_yaw = 0.0

    frames = [int(f) for f in a.frames.split(",") if f.strip()] or list(range(64))
    for i in frames:
        if a.axis == "y":
            pivot.rotation_euler = (0, math.radians(i * 360 / 64), 0)
        elif a.axis == "zroll":  # roll about the nose axis, then turn clockwise
            pivot.rotation_euler = (0, -math.radians(i * 360 / 64), math.radians(base_yaw - i * 360 / 64))
        else:
            pivot.rotation_euler = (0, 0, math.radians(base_yaw - i * 360 / 64))  # clockwise on screen, like the game's frames
        bpy.context.scene.render.filepath = str(out / f"r{i:02}.png")
        bpy.ops.render.render(write_still=True)
        print(f"rendered r{i:02}")

    meta = {
        "code": a.code,
        "frames": 64,
        "scale": info["scale"],
        "orig_w": info["orig_w"],
        "orig_h": info["orig_h"],
        "hd_w": W,
        "hd_h": H,
        "source": a.source or f"render: Blender {bpy.app.version_string} {bpy.context.scene.render.engine}",
    }
    mp = Path(a.model)
    try:
        meta["model"] = str(mp.resolve().relative_to(REPO))
    except ValueError:
        pass
    old = out / "meta.json"
    if old.exists():
        try:
            prev = json.loads(old.read_text())
            prev.update(meta)
            meta = prev
        except ValueError:
            pass
    old.write_text(json.dumps(meta, indent=2) + "\n")
    print(f"done -> {out}")


if __name__ == "__main__":
    main()
