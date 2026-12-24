"""Split the rendered heist hull into game tiles (<= 4096 px) and write
assets/heist/hull/hull.json.

    python3 artgen/scripts/heist_hull_split.py
"""
import json
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "artgen" / "work" / "heist" / "hull3d" / "render.png"
OUT = ROOT / "assets" / "heist" / "hull"
X0, X1, Y0, Y1 = -1250, 1250, 170, 1710
S = 2

im = Image.open(SRC).convert("RGBA")
assert im.size == ((X1 - X0) * S, (Y1 - Y0) * S), im.size
OUT.mkdir(parents=True, exist_ok=True)
half = im.width // 2
tiles = []
for name, xa, xb in (("hull_w.png", 0, half), ("hull_e.png", half, im.width)):
    im.crop((xa, 0, xb, im.height)).save(OUT / name, optimize=True)
    tiles.append({"file": f"hull/{name}", "px": [xb - xa, im.height],
                  "world_bounds": {"x_min": X0 + xa / S, "x_max": X0 + xb / S, "y_min": Y0, "y_max": Y1},
                  "anchor": "image top-left = (x_min, y_max); +y is north, image rows go south"})
man = {
    "scale": "2 px per world unit",
    "world_bounds": {"x_min": X0, "x_max": X1, "y_min": Y0, "y_max": Y1},
    "tiles": tiles,
    "transparent": "outside the hull, and the interior notch x -900..900, y < 1100 (the interior walls draw on top)",
    "light": {"from": "north-east", "azimuth_deg_from_north_clockwise": 45, "elevation_deg": 30,
              "note": "shadows fall to the south-west; props use the same light"},
    "z_order": "below the deck/walls layer is not needed: the hull only covers space outside the interior",
    "source": "artgen/scripts/heist_hull3d.py (procedural 3D, Cycles top-down orthographic)",
}
json.dump(man, open(OUT / "hull.json", "w"), indent=1)
im.resize((im.width // 5, im.height // 5), Image.LANCZOS).save(ROOT / "artgen" / "work" / "heist" / "hull3d" / "render_small.png")
print(json.dumps(man, indent=1))
