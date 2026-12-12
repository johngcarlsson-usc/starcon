#!/usr/bin/env bash
# Concept pick -> mesh -> textured GLB -> 64 frames -> check -> contact sheet.
#   scripts/make_ship.sh <code> [concept-pick, e.g. s12]
# Needs ComfyUI's VRAM freed (done here) and work/concepts/<code>/ already made
# by scripts/concept.py.
set -euo pipefail
cd "$(dirname "$0")/.."
code=$1; pick=${2:-}
[ -n "$pick" ] && echo "$pick" > "work/concepts/$code/pick.txt"
curl -s -X POST localhost:8188/free -H 'Content-Type: application/json' \
     -d '{"unload_models":true,"free_memory":true}' >/dev/null || true
PYTORCH_CUDA_ALLOC_CONF=expandable_segments:True .venv/bin/python scripts/mesh_hy3d.py "$code" 2>&1 | tail -1
.venv/bin/python scripts/build_model.py "$code" | tail -1
mode=$(.venv/bin/python -c "import json;print(json.load(open('work/triage.json'))['ships']['$code']['mode'])")
blender -b -P scripts/render_turntable.py -- --model "work/models/$code.glb" --code "$code" \
    --source "concept: Qwen-Image-Edit Rapid AIO v23 ($(cat work/concepts/$code/pick.txt | tr -d '\n')); mesh: Hunyuan3D-2.1 shape; texture: top-down projection of the concept; render: Blender 4.5 EEVEE" \
    2>&1 | grep -c rendered
.venv/bin/python - "$code" "$mode" <<'PY'
import json, sys, pathlib
code, mode = sys.argv[1:]
p = pathlib.Path("../assets/ships_hd") / code / "meta.json"
m = json.loads(p.read_text())
pathlib.Path("models").mkdir(exist_ok=True)
import shutil; shutil.copy(f"work/models/{code}.glb", f"models/{code}.glb")
m["model"] = f"artgen/models/{code}.glb"
m["notes"] = {"A": "Mode A (faithful reconstruction of the original art)",
              "B": "Mode B (reinterpreted from placeholder art; silhouette, colours and features kept)"}[mode]
p.write_text(json.dumps(m, indent=2) + "\n")
PY
.venv/bin/python scripts/optimize_frames.py "$code"
.venv/bin/python scripts/check_frames.py "$code" || true
.venv/bin/python scripts/contact_sheet.py "$code"
.venv/bin/python scripts/build_index.py >/dev/null
