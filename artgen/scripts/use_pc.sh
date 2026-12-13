#!/usr/bin/env bash
# Make the PartCrafter candidate a ship's live model: render, check, video.
#   scripts/use_pc.sh <code>
set -euo pipefail
cd "$(dirname "$0")/.."
code=$1
cp "work/models/$code.glb" "work/models/${code}_hy3d.glb"
cp "work/models/${code}_pc.glb" "work/models/$code.glb"
scripts/render_ship.sh "$code" | tail -1
cp "work/pc_videos/$code.mp4" "videos/$code.mp4"
.venv/bin/python - "$code" <<'PY'
import json, sys, pathlib
sys.path.insert(0, "scripts")
from shiplib import hd_dir
p = hd_dir(sys.argv[1]) / "meta.json"
m = json.loads(p.read_text())
m["source"] = m["source"].replace("mesh: Hunyuan3D-2.1 shape", "mesh: PartCrafter (4 parts)")
p.write_text(json.dumps(m, indent=2) + "\n")
PY
