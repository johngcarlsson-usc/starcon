"""Acrobatics frames with render_turntable.py's camera, light and scale.
    blender -b -P scripts/acro_render.py -- <code> <out>
Writes <out>/{flip,roll,tumble,tumble_l,cork,cork_l,wheel,wheel_l}/r00..r23 (r00 = normal pose), turning about the centre of the body.
flip: nose goes away from the camera first. roll: right side first. tumble: axis front-left to back-right, front-right first.
tumble_l, cork, cork_l, wheel, wheel_l: tilted axes given in the list below (x right, y nose, z to the camera);
the _l sets are the true left-hand mirrors when played backwards."""
import os, sys, math
from pathlib import Path
import bpy
from mathutils import Matrix, Vector
sys.path.insert(0, str(Path(__file__).parent))
import render_turntable as rt
SETS = os.environ.get("SETS", "").split()  # e.g. SETS="cork wheel"
code, out, *only = sys.argv[sys.argv.index("--") + 1:]  # only: frame numbers, for previews
sys.argv = ["x", "--", "--model", str(rt.ARTGEN / f"work/models/{code}.glb"), "--code", code, "--out", str(rt.ARTGEN / "work/acro_tmp"), "--axis", "y", "--frames", "0"]
rt.main()
piv = bpy.data.objects["pivot"]; piv.rotation_mode = "QUATERNION"
for name, ax in (("flip", (-1, 0, 0)), ("roll", (0, 1, 0)), ("tumble", (-1, 1, 0)), ("tumble_l", (1, 1, 0)),
                 ("cork", (.45, .8, .4)), ("cork_l", (-.45, .8, .4)), ("wheel", (.5, .35, .79)), ("wheel_l", (-.5, .35, .79))):
    if SETS and name not in SETS: continue
    d = Path(out) / name; d.mkdir(parents=True, exist_ok=True)
    for i in map(int, only or range(24)):
        piv.rotation_quaternion = Matrix.Rotation(math.radians(15 * i), 3, Vector(ax).normalized()).to_quaternion()
        bpy.context.scene.render.filepath = str(d / f"r{i:02}.png"); bpy.ops.render.render(write_still=True)
