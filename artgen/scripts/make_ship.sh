#!/usr/bin/env bash
# Concept pick -> mesh -> textured GLB -> render_ship.sh (frames, check, sheet).
#   scripts/make_ship.sh <code> [concept-pick, e.g. s12]
# work/concepts/<code>/ must exist (scripts/concept.py). Frees ComfyUI VRAM.
set -euo pipefail
cd "$(dirname "$0")/.."
code=$1; pick=${2:-}
[ -n "$pick" ] && echo "$pick" > "work/concepts/$code/pick.txt"
# second Qwen pass: strip the pixel-art outlines from the concept
~/miniforge3/envs/comfy/bin/python scripts/cleanup_concept.py "$code" 2>&1 | tail -1
curl -s -X POST localhost:8188/free -H 'Content-Type: application/json' \
     -d '{"unload_models":true,"free_memory":true}' >/dev/null || true
PYTORCH_CUDA_ALLOC_CONF=expandable_segments:True .venv/bin/python scripts/mesh_hy3d.py "$code" 2>&1 | tail -1
.venv/bin/python scripts/build_model.py "$code" | tail -1
exec scripts/render_ship.sh "$code"
