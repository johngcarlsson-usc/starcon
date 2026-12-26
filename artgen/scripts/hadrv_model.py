"""Acrobat sibling of the Kitamura (bustr): same helmet dome, trim and finish, two gun arms and two jet legs in a
tumbler's pose. No wheels, nothing car-like (owner).
    blender -b -P scripts/hadrv_model.py -- <code>     (code hadrv1 / hadrv2 = concept variants)
Reuses the helpers, dome and export of bustr_model.py. Env PREVIEW=n renders n times larger."""
import os, sys
from pathlib import Path
SRC = (Path(__file__).resolve().parent / "bustr_model.py").read_text()
i0, i1, i2 = SRC.index("# ---- helmet dome"), SRC.index("# ---- ear discs"), SRC.index("dg = bpy.context")
exec(SRC[:i0])
VAR = CODE[-1] if CODE[-1].isdigit() else "1"
CREAM, HOT = (250, 234, 204), (232, 10, 18)  # Japanese sports car: championship cream and bright red
PAINT = {"1": (CREAM, HOT), "2": (HOT, CREAM)}
def paint(m, c, k=1.):
    b = m.node_tree.nodes["Principled BSDF"]; b.inputs["Base Color"].default_value = [min(1, ((v / 255 + .055) / 1.055) ** 2.4 * k) for v in c] + [1]
p, q = PAINT[VAR]; paint(MAIN, p); paint(RIDGE, q if VAR == "1" else p, 1. if VAR == "1" else 1.3); paint(LINE, p, .3); paint(SEC, q); paint(SLINE, q, .35); paint(RED, (255, 176, 20))
for m in (MAIN, RIDGE, SEC): m.node_tree.nodes["Principled BSDF"].inputs["Roughness"].default_value = .3; m.node_tree.nodes["Principled BSDF"].inputs["Coat Weight"].default_value = .5
exec(SRC[i0:i1].replace("X, Y = 490, 452", "X, Y = 512, 450"))
def move(obs, M):
    dg = bpy.context.evaluated_depsgraph_get()
    for o in obs:
        me = bpy.data.meshes.new_from_object(o.evaluated_get(dg)); o.modifiers.clear(); o.data = me; me.transform(M)
def about(x, y, z, M): c = V(x, y, z); return Matrix.Translation(c) @ M.to_4x4() @ Matrix.Translation(-c)
bpy.context.view_layer.update()
move(list(bpy.data.objects), about(X, Y, 0, Matrix.Diagonal((.84, .92, .88))))  # slimmer than Kitamura

def joint(x, y, z, r):  # round disc joint, the Kitamura's ear disc laid flat: seen from above and below
    for k, h, m in ((1, .78, SEC), (.72, .92, MAIN), (.38, 1.04, GREY)): cyl((x, y, z - r * h), (x, y, z + r * h), r * k, m, bev=5)
def arm(x, y, z, L):  # points to the nose, shoulder at (x, y)
    f = L / 290
    lathe(x, z, [(y - 20, 30), (y - 110 * f, 30)], GREY)
    lathe(x, z, [(y - 74 * f, 30), (y - 84 * f, 44), (y - 110 * f, 54), (y - 170 * f, 63), (y - 214 * f, 62), (y - 226 * f, 52)], MAIN, sharp=60)
    lathe(x, z, [(y - 146 * f, 58), (y - 149 * f, 67), (y - 190 * f, 69), (y - 193 * f, 60)], SEC); lathe(x, z, [(y - 120 * f, 54), (y - 121 * f, 58.6), (y - 125 * f, 59.6), (y - 126 * f, 54)], LINE)
    lathe(x, z, [(y - 214 * f, 42), (y - 262 * f, 42)], GREY); lathe(x, z, [(y - 250 * f, 44), (y - 254 * f, 52), (y - 282 * f, 52), (y - 288 * f, 45)], GREY)
    cyl((x, y - 284 * f, z), (x, y - 291 * f, z), 32, BLACK, bev=0); cyl((x, y - 286 * f, z), (x, y - 294 * f, z), 20, LIGHT, bev=0)
def leg(x, y, z, L):  # points to the tail, hip at (x, y)
    f = L / 310
    lathe(x, z, [(y + 10, 34), (y + 90 * f, 34)], GREY)
    lathe(x, z, [(y + 56 * f, 34), (y + 66 * f, 48), (y + 96 * f, 56), (y + 170 * f, 66), (y + 240 * f, 76), (y + 264 * f, 72), (y + 272 * f, 60)], MAIN, sharp=60)
    lathe(x, z, [(y + 150 * f, 62), (y + 153 * f, 70), (y + 206 * f, 77), (y + 209 * f, 68)], SEC); lathe(x, z, [(y + 230 * f, 72), (y + 231 * f, 77), (y + 235 * f, 77), (y + 236 * f, 72)], LINE)
    lathe(x, z, [(y + 266 * f, 52), (y + 270 * f, 56), (y + 302 * f, 49), (y + 306 * f, 44)], GREY); cyl((x, y + 302 * f, z), (x, y + 308 * f, z), 36, BLACK, bev=0); cyl((x, y + 304 * f, z), (x, y + 311 * f, z), 20, LIGHT, bev=0)
    box(x, y + 112 * f, z + 58, 24, 56, 14, GREY, 5, -.12); box(x, y + 112 * f, z - 58, 24, 56, 14, DARK, 5, .12)
def limb(fn, s, x, y, z, L, deg):
    old = set(bpy.data.objects); fn(X + s * x, y, z, L); bpy.context.view_layer.update()
    move([o for o in bpy.data.objects if o not in old], about(X + s * x, y, z, Matrix.Rotation(math.radians(deg * s), 3, "Z")))
# pose: (shoulder x, y, arm length, outward angle), (hip x, y, leg length, outward angle)
(ax, ay, al, aa), (lx, ly, ll, la) = {"1": ((204, 392, 290, 9), (84, 640, 310, 13))}["1"]
for s in (-1, 1):
    limb(arm, s, ax, ay, 4, al, -aa); limb(leg, s, lx, ly, -10, ll, la); joint(X + s * ax, ay, 4, 56); ball(X + s * lx, ly, -10, 48, 48, 48, SEC)
box(X, 700, -6, 84, 70, 62, SEC, 20); box(X, 704, 26, 46, 38, 12, DARK, 5); box(X, 704, -38, 46, 38, 12, DARK, 5)
GX = X + ax
exec(SRC[i2:].replace("math.hypot(p[0] - c[0], p[1] - c[1])", "math.dist(p, c)"))  # must fit at every angle in 3D
f = int(os.environ.get("PREVIEW", 1))
if f > 1:
    p = A / f"work/inputs/{CODE}/info.json"; j = json.loads(p.read_text())
    for q in ("orig_w", "orig_h", "hd_w", "hd_h"): j[q] *= f
    j["orig_bbox"] = [v * f for v in j["orig_bbox"]]; p.write_text(json.dumps(j))
def tip(px, py, L, deg, s, d):  # end of a limb in original px from the canvas centre, y down
    a = math.radians(deg); x, y = px + L * math.sin(a), py + d * L * math.cos(a); v = V(X + s * x, y, 0)
    return round((v.x - c[0]) * k, 2), round(-(v.y - c[1]) * k, 2)
print("MUZZLES", [tip(ax, ay, al, aa, s, -1) for s in (-1, 1)], "NOZZLES", [tip(lx, ly, ll, la, s, 1) for s in (-1, 1)])
