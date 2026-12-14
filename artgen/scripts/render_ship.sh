#!/usr/bin/env bash
# Model -> 64 frames -> meta -> shrink -> check -> contact sheet -> index.
#   scripts/render_ship.sh <code>        (needs work/models/<code>.glb)
# Exit code 1 if check_frames.py fails.
set -euo pipefail
cd "$(dirname "$0")/.."
code=$1
out=$(.venv/bin/python -c "import sys; sys.path.insert(0,'scripts'); from shiplib import hd_dir; print(hd_dir('$code'))")
rm -f "$out"/r*.png
axis=$(.venv/bin/python -c "import json; print(json.load(open('ship_build.json')).get('$code', {}).get('axis', 'z'))")
tilt=$(.venv/bin/python -c "import json; print(json.load(open('ship_build.json')).get('$code', {}).get('tilt', 0))")
pick=$(tr -d '\n' < "work/concepts/$code/pick.txt" 2>/dev/null || echo "?")
blender -b -P scripts/render_turntable.py -- --model "work/models/$code.glb" --code "$code" --out "$out" --axis "$axis" --tilt "$tilt" \
    --source "concept: Qwen-Image-Edit Rapid AIO v23 ($pick); mesh: Hunyuan3D-2.1 shape; texture: top-down projection of the concept; render: Blender 4.5 EEVEE" \
    2>&1 | grep -c rendered
mkdir -p models
.venv/bin/python - "$code" "$out" <<'PY'
import json, shutil, sys, pathlib
code, out = sys.argv[1], sys.argv[2]
ships = json.load(open("work/triage.json"))["ships"]
tri = ships.get(code) or ships[code.split("@")[0]]  # a part takes its ship's mode
shutil.copy(f"work/models/{code}.glb", f"models/{code}.glb")
p = pathlib.Path(out) / "meta.json"
m = json.loads(p.read_text())
m["model"] = f"artgen/models/{code}.glb"
m["notes"] = {"A": "Mode A (faithful reconstruction of the original art)",
              "B": "Mode B (reinterpreted from placeholder art; silhouette, colours and features kept)"}[tri["mode"]]
p.write_text(json.dumps(m, indent=2) + "\n")
PY
.venv/bin/python scripts/optimize_frames.py "$code"
.venv/bin/python scripts/contact_sheet.py "$code" >/dev/null
status=0; .venv/bin/python scripts/check_frames.py "$code" || status=$?
.venv/bin/python scripts/build_index.py >/dev/null
exit $status
