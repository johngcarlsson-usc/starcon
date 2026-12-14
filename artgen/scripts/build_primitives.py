"""Build a ship model from exact primitives (spheres, rods, tori, cones)
instead of Hunyuan, for ships whose design really is a few simple shapes
(spael: coloured balls on rods).

    .venv/bin/python scripts/build_primitives.py <code>

Reads artgen/primitives.json[<code>]. Coordinates are pixels of the original
north frame (work/inputs/<code>/north_x1.png): x right, y down, z up out of
the screen, origin at the sprite's top-left corner. Writes
work/models/<code>.glb in the same frame as build_model.py: nose +Y, top +Z,
converted to glTF Y-up.
"""

import json
import sys
from pathlib import Path

import numpy as np
import trimesh

ARTGEN = Path(__file__).resolve().parent.parent
WORK = ARTGEN / "work"


def material(col, metal=0.35, rough=0.45, glow=0.0):
    """glow 0..1: emissive strength in the part's own colour (lit orbs, lamps)."""
    c = [x / 255 for x in col[:3]] + [1.0]
    e = [glow * x for x in c[:3]] if glow else None
    return trimesh.visual.material.PBRMaterial(baseColorFactor=c, metallicFactor=metal,
                                               roughnessFactor=rough, doubleSided=True,
                                               emissiveFactor=e)


def rod(p0, p1, r):
    p0, p1 = np.asarray(p0, float), np.asarray(p1, float)
    return trimesh.creation.cylinder(radius=r, segment=[p0, p1], sections=40)


def main():
    code = sys.argv[1]
    spec = json.loads((ARTGEN / "primitives.json").read_text())[code]
    w, h = spec["size"]

    def P(p):  # sprite px (x right, y down, z up) -> model (x right, y nose, z up)
        return np.array([p[0] - w / 2, h / 2 - p[1], p[2] if len(p) > 2 else 0.0])

    scene = trimesh.Scene()
    for i, s in enumerate(spec["parts"]):
        t = s["type"]
        if t == "sphere":
            m = trimesh.creation.icosphere(subdivisions=4, radius=s["r"])
            if "scale" in s:  # e.g. [1, 1, 0.35]: a disc / lens
                m.apply_scale(s["scale"])
            m.apply_translation(P(s["c"]))
        elif t == "rod":
            m = rod(P(s["a"]), P(s["b"]), s["r"])
        elif t == "torus":
            m = trimesh.creation.torus(major_radius=s["R"], minor_radius=s["r"],
                                       major_sections=96, minor_sections=24)
            m.apply_translation(P(s["c"]))
        elif t == "box":  # c (centre), size [sx, sy, sz] in sprite px, optional bevel-free
            m = trimesh.creation.box(extents=s["size"])
            m.apply_translation(P(s["c"]))
        elif t == "hull":  # convex hull of points [x, y, z] in sprite px: faceted blades, wedges
            m = trimesh.convex.convex_hull(np.array([P(q) for q in s["points"]]))
        elif t == "cone":
            a, b = P(s["base"]), P(s["tip"])
            m = trimesh.creation.cone(radius=s["r"], height=np.linalg.norm(b - a), sections=48)
            m.apply_transform(trimesh.geometry.align_vectors([0, 0, 1], (b - a) / np.linalg.norm(b - a)))
            m.apply_translation(a)
        else:
            raise SystemExit(f"unknown primitive {t}")
        m.visual = trimesh.visual.TextureVisuals(material=material(
            s["color"], s.get("metal", 0.35), s.get("rough", 0.45), s.get("glow", 0.0)))
        # glTF Y-up: Blender (x, y, z) == glTF (x, z, -y)
        m.vertices = np.c_[m.vertices[:, 0], m.vertices[:, 2], -m.vertices[:, 1]]
        scene.add_geometry(m, node_name=f"{t}{i}")
    out = WORK / "models" / f"{code}.glb"
    scene.export(out)
    print(f"{code}: {len(spec['parts'])} primitives -> {out} ({out.stat().st_size / 1e3:.0f} kB)")


if __name__ == "__main__":
    main()
