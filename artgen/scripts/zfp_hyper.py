"""Zoq-Fot-Pik Stinger hyper combo art (owner's design, 2026-12-15): the
Stinger shoots its laser out like a frog's tongue, grabs the opponent and
swallows it, its body swells up round and bulbous like an animal that has
swallowed something, then it spits the opponent out toward the planet.

This makes the swelling. The hull is the existing HD model
(artgen/models/zfpst.glb) fitted exactly like render_turntable.py, so swell
frame 0 matches the normal hull frames. The body (dome and the three rear
bulbs) is inflated toward one round, taut balloon (more in height than in
width, glossier, like stretched skin); the front arms are carried outward
with it so they stay attached.

    blender -b -P scripts/zfp_hyper.py -- --mode still    # quick look (work/zfp_hyper/still)
    blender -b -P scripts/zfp_hyper.py -- --mode frames   # game frames -> assets/ships_hd/zfpst/hyper

Game frames (assets/ships_hd/zfpst/hyper), on a bigger canvas than the hull
(the swollen body does not fit 100x100) at the same scale and centre:
  swell/fNN.png    ship-local gulp at 60 Hz: normal -> swollen, with a small overshoot
  swollen/rNN.png  fully swollen, 64 rotations, hull convention
  wobble/fNN.png   ship-local loop while full: the belly squirms
  manifest.json, README.md
"""
import json
import math
import shutil
import sys
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector

ART = Path(__file__).resolve().parent.parent
REPO = ART.parent
sys.path.insert(0, str(ART / "scripts"))
import render_turntable as rt  # noqa: E402

CODE = "zfpst"
HD = REPO / "assets" / "ships_hd" / CODE
WORK = ART / "work" / "zfp_hyper"
CANVAS = 168          # hyper frames: 168x168 px, 2 px per unit, ship centre at canvas centre
SWELL_S = 0.35        # gulp duration
FPS = 60
WOBBLE_N = 24         # wobble loop frames (0.4 s at 60 Hz)
GROW = 0.55           # max radial growth of the body
PUFF = 1.6            # height grows this much faster than width
ROUND = 0.75          # how far the body is pulled toward a sphere (merges the bulbs)


def fit(root, meshes):
    info = json.loads((ART / "work" / "inputs" / CODE / "info.json").read_text())
    lo, hi = rt.world_bbox(meshes)
    x0, y0, x1, y1 = info["orig_bbox"]
    k = info["scale"]
    tw, th = (x1 - x0) * k, (y1 - y0) * k
    s = ((tw / (hi.x - lo.x)) + (th / (hi.y - lo.y))) / 2
    root.scale = (s, s, s)
    bpy.context.view_layer.update()
    lo, hi = rt.world_bbox(meshes)
    cx = ((x0 + x1) / 2 - info["orig_w"] / 2) * k
    cy = -((y0 + y1) / 2 - info["orig_h"] / 2) * k
    mc = (lo + hi) / 2
    root.location = (cx - mc.x, cy - mc.y, -hi.z)
    bpy.context.view_layer.update()
    return info


def join_baked(meshes, name):
    bpy.ops.object.select_all(action="DESELECT")
    for o in meshes:
        o.select_set(True)
    bpy.context.view_layer.objects.active = meshes[0]
    bpy.ops.object.parent_clear(type="CLEAR_KEEP_TRANSFORM")
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    if len(meshes) > 1:
        bpy.ops.object.join()
    o = bpy.context.view_layer.objects.active
    o.name = name
    for e in [x for x in bpy.data.objects if x.type == "EMPTY" and not x.children]:
        bpy.data.objects.remove(e)
    return o


def smoothstep(u):
    u = min(max(u, 0.0), 1.0)
    return u * u * (3 - 2 * u)


def build():
    rt.reset_scene()
    root, meshes = rt.import_model(str(ART / "models" / f"{CODE}.glb"))
    fit(root, meshes)
    hull = join_baked(meshes, "hull")
    base = np.array([v.co[:] for v in hull.data.vertices])
    x, y, z = base[:, 0], base[:, 1], base[:, 2]
    # Body = everything behind the arms. The arms fill the front (+y) and
    # the far sides; the dome and bulbs sit from about the centre backwards.
    ylo, yhi = y.min(), y.max()
    y_cut = ylo + 0.62 * (yhi - ylo)          # in front of this: arms
    r_xy = np.hypot(x, y - (ylo + 0.35 * (yhi - ylo)))
    w_body = np.clip((y_cut - y) / (0.10 * (yhi - ylo)), 0, 1)
    w_body = w_body * w_body * (3 - 2 * w_body)
    w_body *= np.clip(1.25 - r_xy / (0.62 * (yhi - ylo)), 0, 1) ** 0.5
    centre = np.array([0.0, ylo + 0.36 * (yhi - ylo), np.median(z)])
    # Radius of the target sphere: a bit larger than the body's mean reach.
    sel = w_body > 0.6
    d = base[sel] - centre
    r_sphere = float(np.percentile(np.linalg.norm(d[:, :2], axis=1), 80))
    mats = []
    for m in hull.data.materials:
        if m and m.use_nodes:
            bsdf = next((n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
            if bsdf is not None:
                rin = bsdf.inputs["Roughness"]
                mats.append((rin, rin.default_value))
    return dict(hull=hull, base=base, w=w_body, centre=centre, r_sphere=r_sphere, mats=mats)


def set_swell(s, amount, squash=(0.0, 0.0)):
    """amount 0 = normal hull, 1 = fully swollen (values a little over 1 = overshoot).
    squash = (sx, sy): extra wobble scale on the body in x / y."""
    base, w, c = s["base"], s["w"], s["centre"]
    d = base - c
    a = GROW * amount
    # arms (w ~ 0) are carried outward with the body edge instead of scaling
    carry = 1.0 + a * 0.55 * (1 - w)
    grow_xy = 1.0 + a * w
    grow_z = 1.0 + PUFF * a * w
    p = np.empty_like(base)
    p[:, 0] = c[0] + d[:, 0] * grow_xy * carry * (1 + squash[0] * w)
    p[:, 1] = c[1] + d[:, 1] * grow_xy * carry * (1 + squash[1] * w)
    p[:, 2] = c[2] + d[:, 2] * grow_z
    # pull the body toward a sphere: merges dome and bulbs into one belly
    if amount > 0:
        q = p - c
        q[:, 2] *= 1.25
        n = np.linalg.norm(q, axis=1) + 1e-6
        target = c + q / n[:, None] * (s["r_sphere"] * (1 + a))
        target[:, 2] = c[2] + (target[:, 2] - c[2]) / 1.25
        b = (ROUND * min(amount, 1.2) * w)[:, None]
        p = p * (1 - b) + target * b
    # keep the top of the dome from rising through the camera clip
    p[:, 2] = np.minimum(p[:, 2], 40.0)
    s["hull"].data.vertices.foreach_set("co", p.ravel())
    s["hull"].data.update()
    for rin, r0 in s["mats"]:   # stretched skin: glossier as it swells
        rin.default_value = r0 * (1 - 0.55 * min(max(amount, 0), 1))


def pose(s, heading_deg):
    # the glTF importer leaves objects in QUATERNION mode, where rotation_euler
    # is silently ignored (that made all 64 swollen frames identical)
    s["hull"].rotation_mode = "XYZ"
    s["hull"].rotation_euler = (0, 0, math.radians(-heading_deg))
    bpy.context.view_layer.update()


def render(path):
    bpy.context.scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)


def gulp_curve(u):
    """0 -> 1 with a small overshoot (1.08 at ~75%) and settle."""
    if u < 0.75:
        return 1.08 * smoothstep(u / 0.75)
    return 1.08 - 0.08 * smoothstep((u - 0.75) / 0.25)


def setup(W):
    rt.setup_camera(W, W, 60)
    rt.setup_lights()
    rt.setup_render(W, W, "eevee", 32)
    cam = bpy.context.scene.camera
    cam.data.ortho_scale = W
    cam.data.clip_start = 0.1
    cam.data.clip_end = 2000


def mode_still(s):
    out = WORK / "still"
    setup(CANVAS)
    bpy.context.scene.render.resolution_x = bpy.context.scene.render.resolution_y = CANVAS * 3
    for amt in (0.0, 0.5, 1.0):
        set_swell(s, amt)
        pose(s, 0)
        render(out / f"top_{int(amt * 100):03}.png")
    bpy.context.scene.render.film_transparent = False
    cam = bpy.context.scene.camera
    cam.data.type = "PERSP"
    cam.data.lens = 50
    for amt in (0.0, 1.0):
        set_swell(s, amt)
        cam.location = (120, -200, 140)
        cam.rotation_euler = (Vector((0, 0, -10)) - cam.location).to_track_quat("-Z", "Y").to_euler()
        render(out / f"three_quarter_{int(amt * 100):03}.png")


def mode_frames(s):
    out = HD / "hyper"
    shutil.rmtree(out, ignore_errors=True)
    setup(CANVAS)
    n = round(SWELL_S * FPS)
    amounts = [gulp_curve(k / n) for k in range(n + 1)]
    pose(s, 0)
    for k, amt in enumerate(amounts):
        set_swell(s, amt)
        render(out / "swell" / f"f{k:02}.png")
    for k in range(WOBBLE_N):
        ph = 2 * math.pi * k / WOBBLE_N
        set_swell(s, 1.0 + 0.03 * math.sin(2 * ph), (0.05 * math.sin(ph), 0.05 * math.sin(ph + math.pi / 2)))
        render(out / "wobble" / f"f{k:02}.png")
    set_swell(s, 1.0)
    for i in range(64):
        pose(s, i * 360 / 64)
        render(out / "swollen" / f"r{i:02}.png")
        print(f"heading {i}", flush=True)
    manifest = {
        "ship": CODE,
        "effect": "hyper combo: tongue-laser grabs the opponent, the Stinger swallows it and swells up bulbous, then spits it out toward the planet",
        "units": "ship-local sprite units: 1 unit = 1 px of the original sprite = 2 px in these HD frames; +x right, +y forward (north)",
        "frame_size_px": [CANVAS, CANVAS], "px_per_unit": 2,
        "canvas_note": f"bigger than the 100x100 hull frames so the swollen body fits; same scale, ship centre at the canvas centre ({CANVAS // 2}, {CANVAS // 2})",
        "swell": {
            "path": "swell/fNN.png", "frames": n + 1, "fps": FPS, "duration_s": SWELL_S,
            "orientation": "ship-local: drawn nose-up (heading 0); rotate the sprite to the ship's heading",
            "amount": [round(a, 3) for a in amounts],
            "easing": "swells with a small overshoot (1.08) and settles; baked into the frames",
            "spit": "play the frames in reverse, ideally faster (e.g. 2x), when the opponent is spat out",
        },
        "wobble": {"path": "wobble/fNN.png", "frames": WOBBLE_N, "fps": FPS, "loop": True,
                   "orientation": "ship-local, like swell/",
                   "use": "optional: loop while the opponent is inside, so the belly squirms"},
        "swollen": {"path": "swollen/rNN.png", "frames": 64,
                    "convention": "same as the HD hull sets: frame 0 = north, clockwise in 5.625 degree steps, 2 px per unit",
                    "use": "the held swollen ship at the game's heading (instead of rotating swell's last frame)"},
        "hitbox": "visual only: the swollen outline is bigger than the normal hull; keep the normal hitbox unless the game wants a bigger one",
    }
    (out / "manifest.json").write_text(json.dumps(manifest, indent=1))
    (out / "README.md").write_text(README)


def mode_swollen(s):
    """Re-render only swollen/rNN.png (the rest of hyper/ is kept)."""
    out = HD / "hyper" / "swollen"
    setup(CANVAS)
    set_swell(s, 1.0)
    for i in range(64):
        pose(s, i * 360 / 64)
        render(out / f"r{i:02}.png")


README = """# Zoq-Fot-Pik Stinger hyper combo art

Owner's design: the Stinger shoots its laser out like a frog's tongue, grabs
the opponent and swallows it. Its body swells up round and bulbous, like an
animal that has swallowed something, and then it spits the opponent out
toward the planet.

Made by `artgen/scripts/zfp_hyper.py` from the HD Stinger model
(`artgen/models/zfpst.glb`), same lighting rig and fit as the normal HD frames.
The frames are on a bigger canvas than the hull (see `manifest.json`), same
scale, ship centre at the canvas centre, so `swell/f00.png` matches the normal
hull at heading 0.

| folder | frames | use |
|---|---|---|
| `swell/fNN.png` | 22 at 60 Hz (0.35 s) | the gulp: normal to swollen with a small overshoot, ship-local (nose up); rotate to the heading. Play backwards (faster) for the spit |
| `wobble/fNN.png` | 24 at 60 Hz, loop | optional squirming belly while the opponent is inside, ship-local |
| `swollen/rNN.png` | 64 | fully swollen, hull convention (frame 0 north, clockwise) |

The tongue itself is the Stinger's existing laser; nothing new is drawn for it.
"""


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    mode = argv[argv.index("--mode") + 1] if "--mode" in argv else "still"
    s = build()
    {"still": mode_still, "frames": mode_frames, "swollen": mode_swollen}[mode](s)


if __name__ == "__main__":
    main()
