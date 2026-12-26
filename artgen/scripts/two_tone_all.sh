#!/usr/bin/env bash
# Hull, roll and masks of a two-paint ship into a folder:  two_tone_all.sh <code> <outdir>
set -euo pipefail
cd "$(dirname "$0")/.."
for j in "hull colour ." "hull mask mask" "roll colour roll" "roll mask roll_mask"; do set -- "$1" "$2" $j
  blender -b -P scripts/two_tone_render.py -- "$1" "$2/$5" "$3" "$4" 2>&1 | grep -E "Error|Traceback" || true; done
