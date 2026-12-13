#!/usr/bin/env bash
# PartCrafter candidate for a built ship: 4 separate parts from the cleaned
# concept, textured like the Hunyuan model, plus an orbit video for review.
#   scripts/pc_variant.sh <code> [nparts]
# Writes work/models/<code>_pc.glb and work/pc_videos/<code>.mp4; the live
# model is not touched (scripts/use_pc.sh <code> switches a ship over).
set -euo pipefail
cd "$(dirname "$0")/.."
code=$1; n=${2:-4}
curl -s -X POST localhost:8188/free -H 'Content-Type: application/json' \
     -d '{"unload_models":true,"free_memory":true}' >/dev/null || true
work/tools/partcrafter-env/bin/python work/parts_test/run_pc.py "$code" "$n" 2>&1 | grep '^{' || true
.venv/bin/python - "$code" "$n" <<'PY'
import glob, sys, trimesh
code, n = sys.argv[1], sys.argv[2]
d = f"work/parts_test/{code}/np{n}"
ms = []
for p in sorted(glob.glob(f"{d}/part_*.glb")):
    m = trimesh.load(p, force="mesh")
    if len(m.faces) < 50:
        continue
    if len(m.faces) > 60000:
        m = m.simplify_quadric_decimation(face_count=max(8000, int(len(m.faces) * 0.08)))
    ms.append(m)
trimesh.util.concatenate(ms).export(f"{d}/raw.glb")
print(f"{code}: PartCrafter {len(ms)} parts")
PY
.venv/bin/python scripts/build_model.py "$code" --raw "work/parts_test/$code/np$n/raw.glb" \
    --out "work/models/${code}_pc.glb" | tail -1
mkdir -p work/pc_videos
scripts/orbit_video.sh "${code}_pc" >/dev/null 2>&1 && mv "videos/${code}_pc.mp4" "work/pc_videos/$code.mp4"
echo "$code: PartCrafter candidate -> work/pc_videos/$code.mp4"
