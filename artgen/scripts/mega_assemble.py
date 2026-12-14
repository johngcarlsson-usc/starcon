"""Theatrical assembly of the Mmrnmhrm mega ship (variant B, hammerhead).

Each piece tumbles in on a curved 3D path about its own random axis, speeds
up instead of slowing down, and slams onto the ship with a flash. Every
impact gives the ship a small recoil and twist (from the piece's momentum
and lever arm) that springs back, so the momentum shows but the ship never
spins out. The total time is 1.2 s.

Renders two views from one simulation sampled at 240 frames/s:
  work/mega_mmrxf/assemble_b/cine/f####.png  3/4 perspective, every sample (slow motion)
  work/mega_mmrxf/assemble_b/game/f####.png  top-down game view, every 4th sample (real time)

    blender -b -P scripts/mega_assemble.py -- [--variant b] [--still]
"""

import argparse
import json
import math
import random
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Quaternion, Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mega_mmrxf as mm  # noqa: E402
from render_turntable import setup_lights, setup_render  # noqa: E402

ART = mm.ART
OUT = ART / "work" / "mega_mmrxf"
TOTAL = 1.2
SIM_FPS = 240

# impact time (s) per piece for the hammerhead; flights end exactly there
IMPACT_B = {
    "wing_l": 0.44, "wing_r": 0.48, "core_l": 0.56, "core_r": 0.60, "stern": 0.65,
    "prow": 0.71, "hammer_l": 0.79, "hammer_r": 0.83, "battery_l": 0.89, "battery_r": 0.92,
    "vls_l": 0.97, "vls_r": 1.00, "bridge": 1.06, "turret_f": 1.12, "turret_a": 1.18,
}


def bezier(p0, p1, p2, p3, s):
    a = 1 - s
    return p0 * a ** 3 + p1 * 3 * a * a * s + p2 * 3 * a * s * s + p3 * s ** 3


class Flight:
    def __init__(self, name, attach, layer, hp, t_hit, rng):
        self.name, self.hp, self.t_hit = name, hp, t_hit
        self.A = Vector((attach[0], attach[1], 0))
        self.dur = rng.uniform(0.40, 0.50)
        self.t0 = max(0.0, t_hit - self.dur)
        self.dur = t_hit - self.t0
        out = Vector((attach[0], attach[1], 0))
        if out.length < 20:  # centred pieces come down from above, from ahead or behind
            out = Vector((0, 1 if rng.random() < 0.5 else -1, 0))
        out.normalize()
        ang = math.radians(rng.uniform(-40, 40))
        d = Matrix.Rotation(ang, 3, "Z") @ out
        dist = rng.uniform(280, 340)
        self.S = d * dist + Vector((0, 0, rng.uniform(-40, 220)))
        # final approach direction: from outside and above (pieces higher in
        # the stack come in steeper, like a helmet slamming down)
        steep = 0.6 + 0.25 * layer
        self.n = (out * 1.0 + Vector((0, 0, steep))).normalized()
        side = Vector((-d.y, d.x, 0)) * (1 if rng.random() < 0.5 else -1)
        self.C1 = self.S + side * rng.uniform(70, 130) + Vector((0, 0, rng.uniform(0, 80)))
        self.C2_off = self.n * 55
        ax = Vector((rng.uniform(-1, 1), rng.uniform(-1, 1), rng.uniform(-1, 1)))
        self.axis = ax.normalized() if ax.length > 0.1 else Vector((1, 0, 0))
        self.spin = math.radians(rng.uniform(480, 820)) * (1 if rng.random() < 0.5 else -1)
        # momentum at impact: along -n, mass ~ hp
        self.mass = hp

    def state(self, t, rig):
        """World (location, quaternion) while flying, or None once landed or
        before it starts."""
        if t < self.t0 or t >= self.t_hit:
            return None
        u = (t - self.t0) / self.dur
        s = u ** 1.7  # accelerate into the slam
        A = rig @ self.A
        C2 = A + self.C2_off
        p = bezier(self.S, self.C1, C2, A, s)
        q = Quaternion(self.axis, self.spin * (1 - u) ** 2.4)
        return p, q


def kick(dt):
    """Damped spring response to one impact (0 at dt=0, rings out in ~0.3 s)."""
    if dt < 0:
        return 0.0
    return math.exp(-dt / 0.085) * math.sin(dt * 2 * math.pi / 0.2)


def rig_matrix(t, flights):
    """Ship recoil: summed translation, yaw and a small tilt from every impact
    so far."""
    off = Vector((0, 0, 0))
    yaw = tilt_x = tilt_y = 0.0
    for f in flights:
        dt = t - f.t_hit
        if dt < 0:
            continue
        k = kick(dt) * f.mass / 6
        v = -f.n  # impact direction
        off += Vector((v.x, v.y, 0)) * 4.0 * k
        r = f.A
        torque = r.x * v.y - r.y * v.x
        yaw += math.radians(2.2) * k * max(-1, min(1, torque / 90))
        tilt_x += math.radians(2.0) * k * (r.y / 100)
        tilt_y += math.radians(2.0) * k * (-r.x / 100)
    R = (Matrix.Rotation(yaw, 4, "Z") @ Matrix.Rotation(tilt_x, 4, "X") @ Matrix.Rotation(tilt_y, 4, "Y"))
    return Matrix.Translation(off) @ R


def flash_material(name):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    nt.nodes.clear()
    em = nt.nodes.new("ShaderNodeEmission")
    em.inputs["Color"].default_value = (1.0, 0.85, 0.6, 1)
    em.inputs["Strength"].default_value = 30
    tr = nt.nodes.new("ShaderNodeBsdfTransparent")
    mix = nt.nodes.new("ShaderNodeMixShader")
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    nt.links.new(tr.outputs[0], mix.inputs[1])
    nt.links.new(em.outputs[0], mix.inputs[2])
    nt.links.new(mix.outputs[0], out.inputs["Surface"])
    m.surface_render_method = "BLENDED"
    return m, mix, em


def import_ship():
    """The Mmrnmhrm T-form 3D model, scaled to its sprite footprint."""
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(ART / "models" / "mmrxf.glb"))
    new = [o for o in bpy.data.objects if o not in before]
    root = bpy.data.objects.new("ship", None)
    bpy.context.scene.collection.objects.link(root)
    for o in new:
        if o.parent is None:
            o.parent = root
    bpy.context.view_layer.update()
    pts = [o.matrix_world @ Vector(c) for o in new if o.type == "MESH" for c in o.bound_box]
    lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
    hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
    sc = 56.0 / max(hi.x - lo.x, hi.y - lo.y)
    root.scale = (sc, sc, sc)
    root.location = (-(lo.x + hi.x) / 2 * sc, -(lo.y + hi.y) / 2 * sc, -lo.z * sc + 1)
    return root


def export(objs, flights, flashes, ship, variant):
    """Game assets in assets/ships_hd/mmrxf/mega/ (see README.md there)."""
    sc = bpy.context.scene
    dest = mm.HD / "mmrxf" / "mega"
    dest.mkdir(parents=True, exist_ok=True)
    ship.hide_render = True
    for o in ship.children_recursive:
        o.hide_render = True
    for fo, _, _ in flashes.values():
        fo.hide_render = True
    cd = bpy.data.cameras.new("exp")
    cd.type = "ORTHO"
    cd.clip_end = 5000
    cam = bpy.data.objects.new("exp", cd)
    cam.location = (0, 0, 1500)
    sc.collection.objects.link(cam)
    sc.camera = cam
    info = {p[0]: p for p in mm.PIECES}
    pieces = []
    for f in flights:
        o = objs[f.name]
        for q in objs.values():
            q.hide_render = q is not o
        o.matrix_world = Matrix.Identity(4)
        bpy.context.view_layer.update()
        r2 = max(math.hypot(v.co.x, v.co.y) for v in o.data.vertices)
        r3 = max(v.co.length for v in o.data.vertices)
        d = dest / f.name
        (d / "fly").mkdir(parents=True, exist_ok=True)
        # 1. landed: 64 rotation frames about the attach point
        units = 2 * math.ceil(r2 + 2)
        setup_render(units * mm.SCALE, units * mm.SCALE, "eevee", 64)
        sc.render.film_transparent = True
        cd.ortho_scale = units
        for i in range(64):
            o.matrix_world = Matrix.Rotation(-math.radians(i * 5.625), 4, "Z")
            sc.render.filepath = str(d / f"r{i:02d}.png")
            bpy.ops.render.render(write_still=True)
        # 2. fly-in: the 3D tumble, one frame per 1/60 s, ship-local and
        # north-up (the game rotates it with the ship), centred on the piece
        funits = 2 * math.ceil(r3 + 2)
        setup_render(funits * mm.SCALE, funits * mm.SCALE, "eevee", 32)
        sc.render.film_transparent = True
        cd.ortho_scale = funits
        track = []
        n = round((f.t_hit - f.t0) * 60)
        for k in range(n):
            t = f.t0 + k / 60
            p, q = f.state(t, Matrix.Identity(4))
            o.matrix_world = q.to_matrix().to_4x4()
            sc.render.filepath = str(d / "fly" / f"f{k:02d}.png")
            bpy.ops.render.render(write_still=True)
            track.append([round(t, 4), round(p.x, 1), round(p.y, 1), round(p.z, 1)])
        name, _, attach, layer, weapon, hit_r, hp = info[f.name]
        pieces.append({
            "name": name, "attach": list(attach), "layer": layer, "weapon": weapon,
            "hit_radius": hit_r, "hp": hp,
            "rot_canvas_px": units * mm.SCALE, "fly_canvas_px": funits * mm.SCALE,
            "t_start": round(f.t0, 4), "t_impact": f.t_hit,
            "impact_dir": [round(-f.n.x, 3), round(-f.n.y, 3), round(-f.n.z, 3)],
            "flash_at": [round(c, 1) for c in (f.A + f.n * 4)],
            "fly": track,
        })
    # 3. ship recoil, sampled at 60 Hz: offset (px) and yaw (deg)
    recoil = []
    for k in range(round((TOTAL + 0.5) * 60) + 1):
        t = k / 60
        R = rig_matrix(t, flights)
        tr = R.to_translation()
        yaw = math.degrees(R.to_euler("ZXY").z)
        recoil.append([round(t, 4), round(tr.x, 2), round(tr.y, 2), round(yaw, 3)])
    mani = {
        "ship": "mmrxf", "variant": "hammerhead", "duration_s": TOTAL,
        "units": "original sprite px (the Mmrnmhrm hull is 80 x 80); HD frames are 2 px per unit",
        "axes": "ship-local: +x right, +y forward (nose), +z up out of the screen; origin = ship pivot",
        "rotation_frames": "r00-r63: landed piece, frame i = heading rotated i * 5.625 deg clockwise, pivot at canvas centre = attach point",
        "fly_frames": "fly/fNN.png at 60 fps from t_start: the tumble, drawn in ship-local orientation (rotate with the ship); fly[k] = [t, x, y, z]; suggested draw scale 1 + z / 500 (height), z-order above landed pieces",
        "draw_order": "layer ascending; the ship's own sprite below layer 1. Pieces fully cover the hull in either form.",
        "impact": "at t_impact the piece switches to its rotation frames; flash/ frames centred at flash_at (100 ms)",
        "recoil": "add [dx, dy] (ship-local) and yaw to the ship and every landed piece; [t, dx, dy, yaw_deg] at 60 Hz",
        "pieces": pieces, "recoil": recoil,
    }
    (dest / "manifest.json").write_text(json.dumps(mani, indent=1) + "\n")


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--variant", default="b")
    ap.add_argument("--still", action="store_true", help="a few cine frames only")
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--export", action="store_true",
                    help="game assets: per-piece rotation sets, fly-in tumble frames, tracks, manifest")
    a = ap.parse_args(argv)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    mm.M = mm.make_materials()
    mm.PIECES = mm.VARIANTS[a.variant]
    objs = mm.build_all()
    setup_lights()
    ship = import_ship()
    bpy.context.view_layer.update()
    ship_base = Matrix.LocRotScale(ship.location, ship.rotation_euler, ship.scale)
    rng = random.Random(a.seed)
    flights = []
    flashes = {}
    for name, _, attach, layer, weapon, hit_r, hp in mm.PIECES:
        f = Flight(name, attach, layer, hp, IMPACT_B[name], rng)
        flights.append(f)
        m, mix, em = flash_material("flash_" + name)
        bpy.ops.mesh.primitive_uv_sphere_add(radius=1, segments=24, ring_count=12)
        fo = bpy.context.active_object
        fo.data.materials.append(m)
        flashes[name] = (fo, mix, em)
        objs[name].rotation_mode = "QUATERNION"

    sc = bpy.context.scene
    world = sc.world
    world.node_tree.nodes["Background"].inputs[0].default_value = (0.012, 0.014, 0.022, 1)

    def pose(t):
        rig = rig_matrix(t, flights)
        ship.matrix_world = rig @ ship_base
        for f in flights:
            o = objs[f.name]
            st = f.state(t, rig)
            fo, mix, em = flashes[f.name]
            if t < f.t0:
                o.hide_render = True
            elif st is not None:
                o.hide_render = False
                p, q = st
                o.matrix_world = Matrix.Translation(p) @ q.to_matrix().to_4x4()
            else:
                o.hide_render = False
                dt = t - f.t_hit
                push = -f.n * 2.5 * math.sin(math.pi * dt / 0.08) if dt < 0.08 else Vector()
                o.matrix_world = rig @ Matrix.Translation(f.A + push)
            dt = t - f.t_hit
            life = 0.10
            if 0 <= dt < life:
                k = dt / life
                fo.hide_render = False
                fo.matrix_world = Matrix.Translation(rig @ (f.A + f.n * 4)) @ Matrix.Scale(4 + 18 * k ** 0.5, 4)
                mix.inputs["Fac"].default_value = (1 - k) ** 1.5
                em.inputs["Strength"].default_value = 40 * (1 - k)
            else:
                fo.hide_render = True

    if a.export:
        export(objs, flights, flashes, ship, a.variant)
        return

    # cameras
    cd = bpy.data.cameras.new("cine")
    cd.lens = 38
    cd.clip_end = 5000
    cine = bpy.data.objects.new("cine", cd)
    sc.collection.objects.link(cine)
    gd = bpy.data.cameras.new("game")
    gd.type = "ORTHO"
    gd.ortho_scale = 440
    gd.clip_end = 5000
    game = bpy.data.objects.new("game", gd)
    game.location = (0, 0, 1200)
    sc.collection.objects.link(game)

    def aim_cine(t):
        # slow push-in and drift around the ship over the sequence
        u = t / TOTAL
        ang = math.radians(-38 + 16 * u)
        r = 430 - 90 * u
        cine.location = (r * math.sin(ang) * -1, -r * math.cos(ang), 300 - 40 * u)
        cine.rotation_euler = (Vector((0, 4, 8)) - cine.location).to_track_quat("-Z", "Y").to_euler()

    tag = f"assemble_{a.variant}"
    dc = OUT / tag / "cine"
    dg = OUT / tag / "game"
    dc.mkdir(parents=True, exist_ok=True)
    dg.mkdir(parents=True, exist_ok=True)
    n = int(TOTAL * SIM_FPS)
    pre = int(0.25 * SIM_FPS)  # ship alone before the first piece arrives on screen
    post = int(0.5 * SIM_FPS)  # let the last recoil ring out
    samples = range(-pre, n + post + 1)
    if a.still:
        samples = [int(x * SIM_FPS) for x in (0.30, 0.62, 0.95, 1.5)]
    for i in samples:
        t = i / SIM_FPS
        pose(t)
        j = i + pre
        setup_render(1280, 720, "eevee", 32)
        sc.render.film_transparent = False
        sc.camera = cine
        aim_cine(min(max(t, 0), TOTAL))
        sc.render.filepath = str(dc / f"f{j:04d}.png")
        bpy.ops.render.render(write_still=True)
        if j % 4 == 0:
            setup_render(720, 720, "eevee", 32)
            sc.render.film_transparent = False
            sc.camera = game
            sc.render.filepath = str(dg / f"f{j // 4:04d}.png")
            bpy.ops.render.render(write_still=True)


if __name__ == "__main__":
    main()
