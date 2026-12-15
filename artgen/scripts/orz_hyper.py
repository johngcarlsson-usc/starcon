"""Orz Nemesis hyper combo: a quick half barrel roll that shows a sleek,
bright silver underside carrying a second copy of the turret, which then
auto-aims and fires as a machine gun (owner's design, 2026-12-14).

The hull is the existing HD model (artgen/models/orzne.glb, fitted exactly
like render_turntable.py does, so roll frame 0 matches the normal frames).
Its underside is rebuilt here: every vertex below the hull's mid-plane is
moved onto a smooth lens (depth grows with the distance from the outline,
read from the HD r00 silhouette), and those faces get a polished silver
material. The turret (models/orzne@shot_d.glb) is mounted on top and, turned
180 degrees about the nose axis, underneath.

    blender -b -P scripts/orz_hyper.py -- --mode still    # quick look (work/orz_hyper/still)
    blender -b -P scripts/orz_hyper.py -- --mode frames   # game frames -> assets/ships_hd/orzne/hyper
    blender -b -P scripts/orz_hyper.py -- --mode video    # cine frames (work/orz_hyper/video)

Game frames (assets/ships_hd/orzne/hyper, 120x120 like the hull):
  roll/fNN.png      ship-local half roll at 60 Hz (0.3 s), both turrets drawn
  under/rNN.png     silver underside, 64 rotations, hull convention
  turret/rNN.png    silver turret, 64 rotations (like orzne/shot_d)
  manifest.json, README.md
"""
import json
import math
import sys
from pathlib import Path

import bpy
import bmesh
import numpy as np
from mathutils import Matrix, Vector

ART = Path(__file__).resolve().parent.parent
REPO = ART.parent
sys.path.insert(0, str(ART / "scripts"))
import render_turntable as rt  # noqa: E402

HD = REPO / "assets" / "ships_hd" / "orzne"
WORK = ART / "work" / "orz_hyper"
ROLL_STEPS = 13  # 0, 15, ..., 180 degrees


# ------------------------------------------------------------- materials
def silver_material(name="hyper_silver", base=(0.93, 0.94, 0.96), env=0.75):
    """Polished silver. A metal only shows what it reflects, and the shared
    lighting rig has a near-black world, so a faked studio environment is
    added as emission keyed on the reflection vector: bright sky, a hot
    horizon band, a darker floor. Reads as chrome from any angle."""
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    for n in list(nt.nodes):
        nt.nodes.remove(n)
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    b = nt.nodes.new("ShaderNodeBsdfPrincipled")
    b.inputs["Base Color"].default_value = (*base, 1)
    b.inputs["Metallic"].default_value = 1.0
    b.inputs["Roughness"].default_value = 0.14
    tc = nt.nodes.new("ShaderNodeTexCoord")
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(tc.outputs["Reflection"], sep.inputs["Vector"])
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    cr = ramp.color_ramp
    cr.elements[0].position = 0.0
    cr.elements[0].color = (0.16, 0.17, 0.19, 1)   # floor
    cr.elements[1].position = 1.0
    cr.elements[1].color = (0.80, 0.83, 0.88, 1)   # zenith
    for pos, c in ((0.42, (0.26, 0.27, 0.30)), (0.50, (1.0, 1.0, 1.0)),
                   (0.56, (0.55, 0.58, 0.63)), (0.75, (0.70, 0.73, 0.78))):
        e = cr.elements.new(pos)
        e.color = (*c, 1)
    remap = nt.nodes.new("ShaderNodeMapRange")  # reflection z in [-1, 1] -> [0, 1]
    remap.inputs["From Min"].default_value = -1.0
    nt.links.new(sep.outputs["Z"], remap.inputs["Value"])
    nt.links.new(remap.outputs["Result"], ramp.inputs["Fac"])
    em = nt.nodes.new("ShaderNodeEmission")
    em.inputs["Strength"].default_value = env
    nt.links.new(ramp.outputs["Color"], em.inputs["Color"])
    add = nt.nodes.new("ShaderNodeAddShader")
    nt.links.new(b.outputs["BSDF"], add.inputs[0])
    nt.links.new(em.outputs["Emission"], add.inputs[1])
    nt.links.new(add.outputs["Shader"], out.inputs["Surface"])
    return m


def emissive(name, rgb, strength):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*rgb, 1)
    b.inputs["Emission Color"].default_value = (*rgb, 1)
    b.inputs["Emission Strength"].default_value = strength
    return m


# ------------------------------------------------------------ the model
def fit(root, meshes, code):
    """Same fit as render_turntable.py: scale to the sprite's bbox, centre on
    the sprite's hull centre, top of the model at z = 0."""
    info = json.loads((ART / "work" / "inputs" / code / "info.json").read_text())
    lo, hi = rt.world_bbox(meshes)
    x0, y0, x1, y1 = info["orig_bbox"]
    k = info["scale"]
    tw, th = (x1 - x0) * k, (y1 - y0) * k
    mw, mh = hi.x - lo.x, hi.y - lo.y
    s = ((tw / mw) + (th / mh)) / 2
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
    """Apply transforms and join into one mesh object in world space."""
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


def inside_distance(path, W, H):
    """Chamfer distance (px) from each pixel inside the silhouette to the
    outline. Pure numpy (Blender's Python has no scipy)."""
    img = bpy.data.images.load(str(path))
    a = np.array(img.pixels[:], dtype=np.float32).reshape(img.size[1], img.size[0], 4)[:, :, 3]
    inside = a > 0.5  # rows bottom-to-top, as Blender stores them
    big = 1e6
    d = np.where(inside, big, 0.0)
    h, w = d.shape
    for y in range(h):  # forward pass
        for x in range(w):
            if d[y, x]:
                v = d[y, x]
                if x > 0: v = min(v, d[y, x - 1] + 1)
                if y > 0: v = min(v, d[y - 1, x] + 1)
                if x > 0 and y > 0: v = min(v, d[y - 1, x - 1] + 1.414)
                if x < w - 1 and y > 0: v = min(v, d[y - 1, x + 1] + 1.414)
                d[y, x] = v
    for y in range(h - 1, -1, -1):  # backward pass
        for x in range(w - 1, -1, -1):
            if d[y, x]:
                v = d[y, x]
                if x < w - 1: v = min(v, d[y, x + 1] + 1)
                if y < h - 1: v = min(v, d[y + 1, x] + 1)
                if x < w - 1 and y < h - 1: v = min(v, d[y + 1, x + 1] + 1.414)
                if x > 0 and y < h - 1: v = min(v, d[y + 1, x - 1] + 1.414)
                d[y, x] = v
    for _ in range(3):
        p = np.pad(d, 1, mode="edge")
        d = sum(p[1 + dy:1 + dy + h, 1 + dx:1 + dx + w] for dy in (-1, 0, 1) for dx in (-1, 0, 1)) / 9.0
    return d


def rebuild_underside(hull, W, H, silver):
    """Move everything below the mid-plane onto a smooth lens and make it
    silver. Returns (zmid, depth at the centre)."""
    me = hull.data
    zs = np.array([v.co.z for v in me.vertices])
    zmid = (zs.min() + zs.max()) / 2
    half = (zs.max() - zs.min()) / 2
    depth = 0.85 * half
    dist = inside_distance(HD / "r00.png", W, H)
    hull.data.materials.append(silver)
    si = len(hull.data.materials) - 1
    bm = bmesh.new()
    bm.from_mesh(me)
    moved = set()
    for v in bm.verts:
        if v.co.z < zmid:
            px = int(round(v.co.x + W / 2 - 0.5))
            py = int(round(v.co.y + H / 2 - 0.5))  # Blender image rows run bottom-up, like world y
            d = dist[min(max(py, 0), H - 1), min(max(px, 0), W - 1)]
            v.co.z = zmid - depth * (1 - math.exp(-d / 5.0))
            moved.add(v.index)
    # The source mesh's underside triangulation is irregular, and the
    # distance map is pixel-quantised: smooth the moved vertices in z only
    # (outline stays exactly where it was) until the lens is glassy.
    mv = [v for v in bm.verts if v.index in moved]
    for _ in range(60):
        bmesh.ops.smooth_vert(bm, verts=mv, factor=0.5,
                              use_axis_x=False, use_axis_y=False, use_axis_z=True)
    for f in bm.faces:
        if all(v.index in moved for v in f.verts):
            f.material_index = si
            f.smooth = True
    bm.to_mesh(me)
    bm.free()
    return zmid, depth


def load_turret():
    before = set(bpy.data.objects)
    root, meshes = rt.import_model(str(ART / "models" / "orzne@shot_d.glb"))
    # import_model parents every parentless object in the scene under its new
    # root, the already-built hull included; give those back (root is still
    # at identity here, so their world transforms don't change).
    for o in before:
        if o.parent == root:
            o.parent = None
    meshes = [m for m in meshes if m not in before]
    fit(root, meshes, "orzne@shot_d")
    return join_baked(meshes, "turret_top")


def build():
    rt.reset_scene()
    info = json.loads((ART / "work" / "inputs" / "orzne" / "info.json").read_text())
    W, H = info["hd_w"], info["hd_h"]
    root, meshes = rt.import_model(str(ART / "models" / "orzne.glb"))
    fit(root, meshes, "orzne")
    hull = join_baked(meshes, "hull")
    silver = silver_material()
    zmid, depth = rebuild_underside(hull, W, H, silver)

    # Height of the top surface at the centre (where the turret sits).
    zs = [v.co.z for v in hull.data.vertices if abs(v.co.x) < 4 and abs(v.co.y) < 4]
    ztop_c = max(zs) if zs else 0.0

    tmesh = load_turret()
    # The turret model is a full ball (34 px tall on a 10 px hull). Squash
    # it to a dome: unchanged from above, much sleeker from the side.
    zc = sum(v.co.z for v in tmesh.data.vertices) / len(tmesh.data.vertices)
    for v in tmesh.data.vertices:
        v.co.z = zc + (v.co.z - zc) * 0.5
    lo, hi = rt.world_bbox([tmesh])
    th = hi.z - lo.z
    # Turret centre sits a quarter of its height above the hull top. The
    # turret turns about the canvas centre (x = y = 0), like the overlay.
    zt = ztop_c + 0.25 * th
    shift = zt - (lo.z + hi.z) / 2
    for v in tmesh.data.vertices:
        v.co.z += shift - zt  # mesh local to its spin empty at z = zt

    pivot = bpy.data.objects.new("pivot", None)  # roll + heading, at the hull's mid-plane
    pivot.location = (0, 0, zmid)
    bpy.context.scene.collection.objects.link(pivot)
    hull.parent = pivot
    hull.location = (0, 0, -zmid)

    spin_top = bpy.data.objects.new("spin_top", None)
    bpy.context.scene.collection.objects.link(spin_top)
    spin_top.parent = pivot
    spin_top.location = (0, 0, zt - zmid)
    tmesh.parent = spin_top
    tmesh.location = (0, 0, 0)

    # Underside: the same turret turned 180 degrees about the nose axis,
    # sitting on the lens (deepest point zmid - depth).
    aim_bot = bpy.data.objects.new("aim_bot", None)
    bpy.context.scene.collection.objects.link(aim_bot)
    aim_bot.parent = pivot
    aim_bot.rotation_euler = (0, math.pi, 0)
    spin_bot = bpy.data.objects.new("spin_bot", None)
    bpy.context.scene.collection.objects.link(spin_bot)
    spin_bot.parent = aim_bot
    spin_bot.location = (0, 0, depth + (zt - ztop_c))
    tbot = tmesh.copy()
    tbot.data = tmesh.data.copy()  # owner: the underside turret is silver too
    tbot.data.materials.clear()
    # a slightly darker, steelier chrome than the hull so it reads against it
    tbot.data.materials.append(silver_material("turret_silver", (0.60, 0.63, 0.69), 0.36))
    tbot.name = "turret_bot"
    bpy.context.scene.collection.objects.link(tbot)
    tbot.parent = spin_bot
    tbot.location = (0, 0, 0)
    # Thin glowing teal ring around the turret's base on the silver side, in
    # the Orz's own colour: outlines the turret against the hull.
    tr = [v.co for v in tmesh.data.vertices]
    r_ring = 0.5 * (max(c.x for c in tr) - min(c.x for c in tr)) + 1.2
    bpy.ops.mesh.primitive_torus_add(major_radius=r_ring, minor_radius=0.9,
                                     major_segments=64, minor_segments=12)
    ring = bpy.context.active_object
    ring.name = "turret_ring"
    ring.data.materials.append(emissive("orz_teal", (0.15, 0.95, 0.85), 4.0))
    ring.parent = pivot
    ring.location = (0, 0, -depth - 0.2)
    bpy.context.view_layer.update()

    # Barrel tip in the turret's own frame (barrel points +y).
    ys = [v.co.y for v in tmesh.data.vertices]
    tip_local = Vector((0, max(ys), 0))
    return dict(W=W, H=H, pivot=pivot, hull=hull, ttop=tmesh, tbot=tbot, ring=ring,
                spin_top=spin_top, spin_bot=spin_bot, zmid=zmid, depth=depth,
                tip_local=tip_local)


def pose(s, heading_deg, roll_deg):
    """heading: clockwise on screen like the hull frames; roll: right wing down."""
    s["pivot"].rotation_euler = (0, math.radians(roll_deg), math.radians(-heading_deg))
    bpy.context.view_layer.update()


def render(path):
    bpy.context.scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)


# ----------------------------------------------------------------- modes
ROLL_S = 0.3   # half roll duration
ROLL_FPS = 60


def mode_frames(s):
    """Game export in the layout the game session asked for (2026-12-14):
    roll/ ship-local 60 Hz frames, under/ and turret/ 64 rotations each."""
    import shutil
    W, H = s["W"], s["H"]
    rt.setup_camera(W, H, 60)
    rt.setup_lights()
    rt.setup_render(W, H, "eevee", 32)
    out = HD / "hyper"
    shutil.rmtree(out, ignore_errors=True)
    n = round(ROLL_S * ROLL_FPS)
    angles = [180 * smoothstep(k / n) for k in range(n + 1)]
    for k, ang in enumerate(angles):  # ship-local: heading 0, both turrets forward
        pose(s, 0, ang)
        render(out / "roll" / f"f{k:02}.png")
    for i in range(64):
        hdg = i * 360 / 64
        pose(s, hdg, 180)
        s["ttop"].hide_render = s["tbot"].hide_render = True
        render(out / "under" / f"r{i:02}.png")
        s["hull"].hide_render = s["ring"].hide_render = True
        s["tbot"].hide_render = False
        render(out / "turret" / f"r{i:02}.png")
        s["hull"].hide_render = s["ring"].hide_render = False
        s["ttop"].hide_render = False
        print(f"heading {i}", flush=True)
    manifest = {
        "ship": "orzne",
        "effect": "hyper combo: half barrel roll to a silver underside; the underside turret auto-aims and fires as a machine gun",
        "units": "ship-local sprite units: 1 unit = 1 px of the original sprite = 2 px in these HD frames; +x right, +y forward (north)",
        "frame_size_px": [W, H], "px_per_unit": 2,
        "roll": {
            "path": "roll/fNN.png", "frames": n + 1, "fps": ROLL_FPS, "duration_s": ROLL_S,
            "orientation": "ship-local: drawn nose-up (heading 0); rotate the sprite to the ship's heading",
            "angles_deg": [round(a, 2) for a in angles],
            "easing": "smoothstep (baked into the frames)",
            "direction": "right wing down (clockwise seen from behind)",
            "turrets": "both turrets are drawn in these frames, aimed straight ahead: hide the turret overlay while the roll plays",
            "roll_back": "play the frames in reverse",
        },
        "under": {"path": "under/rNN.png", "frames": 64,
                  "convention": "same as the HD hull sets: frame 0 = north, clockwise in 5.625 degree steps, 2 px per unit",
                  "contents": "the silver underside, no turret"},
        "turret": {"path": "turret/rNN.png", "frames": 64,
                   "convention": "frame NN = barrel pointing at heading NN (same as orzne/shot_d)",
                   "pivot_ship_local": [0.0, 0.0],
                   "pivot_note": "the turret turns about the centre of its 120x120 canvas, which sits on the ship centre (same as the normal shot_d overlay)",
                   "draw_order": "above under/"},
        "silhouette": "the Orz is left-right symmetric, so the flipped outline (and hitbox) matches the normal one",
    }
    (out / "manifest.json").write_text(json.dumps(manifest, indent=1))
    (out / "README.md").write_text(README)


README = """# Orz Nemesis hyper combo art

Owner's design: the Orz snaps a quick half barrel roll and shows its sleek,
polished silver underside. A silver copy of its turret sits there (a thin
glowing teal ring marks its base), auto-tracks the opponent and fires as a
machine gun while the pilot just flies.

Made by `artgen/scripts/orz_hyper.py` from the HD Orz model
(`artgen/models/orzne.glb`) and turret (`artgen/models/orzne@shot_d.glb`).
Same lighting rig and fit as the normal HD frames, so `roll/f00.png` matches
the normal hull (plus turret aimed forward) at heading 0.

| folder | frames | use |
|---|---|---|
| `roll/fNN.png` | 19 at 60 Hz (0.3 s) | upright to upside-down, ship-local (nose up); rotate to the heading; play backwards to roll back. Both turrets drawn, aimed ahead: hide the turret overlay while it plays |
| `under/rNN.png` | 64 | the silver underside, hull convention (frame 0 north, clockwise) |
| `turret/rNN.png` | 64 | silver turret overlay; frame NN = barrel at heading NN; pivot = canvas centre = ship centre (0, 0) |

`manifest.json` has the exact angles, timing and conventions.
The video preview is `artgen/videos/orzne_hyper.mp4`.
"""


def mode_still(s):
    W, H = s["W"], s["H"]
    out = WORK / "still"
    rt.setup_camera(W, H, 60)
    rt.setup_lights()
    rt.setup_render(W * 4, H * 4, "eevee", 32)
    cam = bpy.context.scene.camera
    cam.data.ortho_scale = W
    for r in (0, 60, 120, 180):
        pose(s, 0, r)
        render(out / f"top_roll{r:03}.png")
    # 3/4 views of the underside
    bpy.context.scene.render.film_transparent = False
    cam.data.type = "PERSP"
    cam.data.lens = 50
    pose(s, 0, 180)
    for name, loc in (("q1", (110, -150, 120)), ("q2", (-130, 60, 90))):
        cam.location = loc
        cam.rotation_euler = (Vector((0, 0, s["zmid"])) - Vector(loc)).to_track_quat("-Z", "Y").to_euler()
        render(out / f"three_quarter_{name}.png")


def smoothstep(u):
    u = min(max(u, 0.0), 1.0)
    return u * u * (3 - 2 * u)


def mode_video(s):
    """Cine: cruise, snap half roll (0.3 s), underside turret swings onto a
    target drone and hoses it with tracers. Then the roll again in 4x
    slow motion (frames f2xxx)."""
    sc = bpy.context.scene
    out = WORK / "video"
    rt.setup_lights()
    rt.setup_render(1280, 720, "eevee", 32)
    sc.render.film_transparent = False
    sc.world.node_tree.nodes["Background"].inputs[0].default_value = (0.105, 0.115, 0.15, 1)
    cam_data = bpy.data.cameras.new("cine")
    cam_data.lens = 45
    cam = bpy.data.objects.new("cine", cam_data)
    sc.collection.objects.link(cam)
    sc.camera = cam

    hot = emissive("tracer", (1.0, 0.75, 0.25), 25.0)
    flash_m = emissive("flash", (1.0, 0.85, 0.5), 40.0)
    red = emissive("drone_glow", (1.0, 0.15, 0.1), 6.0)
    drone_m = bpy.data.materials.new("drone")
    drone_m.use_nodes = True
    drone_m.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (0.2, 0.21, 0.24, 1)
    drone_m.node_tree.nodes["Principled BSDF"].inputs["Metallic"].default_value = 0.8

    bpy.ops.mesh.primitive_uv_sphere_add(radius=7, location=(0, 0, 0))
    drone = bpy.context.active_object
    drone.data.materials.append(drone_m)
    bpy.ops.mesh.primitive_torus_add(major_radius=10, minor_radius=1.2, location=(0, 0, 0))
    ring = bpy.context.active_object
    ring.data.materials.append(red)
    ring.parent = drone

    tracers = []
    for j in range(48):
        bpy.ops.mesh.primitive_uv_sphere_add(radius=1, segments=12, ring_count=6)
        o = bpy.context.active_object
        o.scale = (1.5, 9.0, 1.5)
        o.data.materials.append(hot)
        o.hide_render = True
        tracers.append(o)
    bpy.ops.mesh.primitive_uv_sphere_add(radius=6.5, segments=16, ring_count=8)
    flash = bpy.context.active_object
    flash.data.materials.append(flash_m)
    bpy.ops.mesh.primitive_uv_sphere_add(radius=6, segments=16, ring_count=8)
    spark = bpy.context.active_object
    spark.data.materials.append(flash_m)

    HDG = 90.0  # nose pointing screen-right in world (east)
    T_ROLL, D_ROLL = 0.5, 0.3
    T_AIM, D_AIM = 0.8, 0.22
    T_FIRE, T_END = 1.05, 3.3
    RATE = 15.0
    SPEED = 1100.0

    def drone_pos(t):
        a = math.radians(62 - 28 * t)
        return Vector((175 * math.cos(a), 175 * math.sin(a) + 10, s["zmid"] + 14 + 8 * math.sin(2 * t)))

    def roll_at(t):
        return 180 * smoothstep((t - T_ROLL) / D_ROLL)

    def muzzle(t):
        bpy.context.view_layer.update()
        return s["tbot"].matrix_world @ s["tip_local"]

    def aim_angle(t):
        """World heading of the target from the ship centre, as a turret
        spin relative to the hull (inverted state: local axes = world)."""
        d = drone_pos(t)
        world = math.atan2(-d.x, d.y)
        return world - math.radians(-HDG)

    def set_time(t):
        pose(s, HDG, roll_at(t))
        u = smoothstep((t - T_AIM) / D_AIM)
        s["spin_bot"].rotation_euler = (0, 0, u * aim_angle(t))
        drone.location = drone_pos(t)
        ring.rotation_euler = (0.3, 0.2, 4 * t)
        bpy.context.view_layer.update()
        # tracers alive at t
        shots = [T_FIRE + n / RATE for n in range(int((T_END - T_FIRE) * RATE))]
        live = [ts for ts in shots if ts <= t]
        for o in tracers:
            o.hide_render = True
        flash.hide_render = True
        spark.hide_render = True
        slot = 0
        for ts in live:
            m0 = muzzle(ts)
            tgt = drone_pos(ts + (drone_pos(ts) - m0).length / SPEED)
            dist = (tgt - m0).length
            travel = (t - ts) * SPEED
            if travel > dist:
                if travel - dist < SPEED / 60 * 1.5:  # just hit: spark
                    spark.location = tgt
                    spark.scale = [0.6 + 0.8 * ((ts * 37) % 1)] * 3
                    spark.hide_render = False
                continue
            if slot < len(tracers):
                o = tracers[slot]
                slot += 1
                dirv = (tgt - m0).normalized()
                o.location = m0 + dirv * travel
                o.rotation_euler = dirv.to_track_quat("Y", "Z").to_euler()
                o.hide_render = False
        if live and t - live[-1] < 1.6 / 60:
            flash.location = muzzle(t)
            flash.scale = [0.7 + 0.6 * ((t * 53) % 1)] * 3
            flash.hide_render = False
        # camera: low 3/4 from behind-left, drifting
        # camera: 3/4 from behind-left, framing the ship and the drone
        u = t / T_END
        mid = Vector((0, 0, s["zmid"])).lerp(drone_pos(t), 0.42)
        off = Vector((-150 + 40 * u, -255 + 25 * u, 175 - 30 * u))
        cam.location = mid + off
        cam.rotation_euler = (mid - cam.location).to_track_quat("-Z", "Y").to_euler()

    n = int(T_END * 60)
    for i in range(n + 1):
        t = i / 60
        set_time(t)
        render(out / f"f{i:04}.png")
    for i in range(int(0.6 * 240) + 1):  # 4x slow motion of the roll
        t = T_ROLL - 0.12 + i / 240
        set_time(t)
        render(out / f"s{i:04}.png")


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    import argparse
    ap = argparse.ArgumentParser()
    ap.add_argument("--mode", choices=["still", "frames", "video"], required=True)
    a = ap.parse_args(argv)
    s = build()
    {"still": mode_still, "frames": mode_frames, "video": mode_video}[a.mode](s)


if __name__ == "__main__":
    main()
