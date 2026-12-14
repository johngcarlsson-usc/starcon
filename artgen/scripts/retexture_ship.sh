#!/usr/bin/env bash
# Re-texture an already built ship with a cleaned concept, keeping its mesh:
# cleanup pass -> new matte (rgba.png) -> build_model -> render -> video.
#   scripts/retexture_ship.sh <code>
set -euo pipefail
cd "$(dirname "$0")/.."
code=$1
[ -n "${NO_CLEAN:-}" ] || ~/miniforge3/envs/comfy/bin/python scripts/cleanup_concept.py "$code" 2>&1 | tail -1
.venv/bin/python - "$code" <<'PY'
import sys; sys.path.insert(0, "scripts")
from pathlib import Path
from PIL import Image
from mesh_hy3d import matte
d = Path("work/concepts") / sys.argv[1]
pick = (d / "pick.txt").read_text().strip()
import json, cv2, numpy as np
rgba = matte(Image.open(d / f"{pick}.png"))
clamp = json.loads(Path("ship_build.json").read_text()).get(sys.argv[1], {}).get("clamp")
if clamp:  # same trim as mesh_hy3d.py
    pm = (np.asarray(matte(Image.open(d / "prep.png")))[:, :, 3] > 127).astype(np.uint8)
    k = int(clamp) * 2 + 1
    pm = cv2.dilate(pm, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (k, k)))
    arr = np.asarray(rgba).copy()
    arr[:, :, 3] = (arr[:, :, 3] * cv2.GaussianBlur(pm.astype(np.float32), (3, 3), 0)).astype(np.uint8)
    rgba = Image.fromarray(arr, "RGBA")
rgba.save(d / "rgba.png")
PY
.venv/bin/python scripts/build_model.py "$code" | tail -1
scripts/render_ship.sh "$code" | tail -1
scripts/orbit_video.sh "$code" > "work/logs/${code}_orbit.log" 2>&1
