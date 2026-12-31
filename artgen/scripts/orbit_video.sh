#!/usr/bin/env bash
# Review video for one ship: overhead -> tilt -> full turn -> overhead.
#   scripts/orbit_video.sh <code>     -> artgen/videos/<code>.mp4
set -euo pipefail
cd "$(dirname "$0")/.."
code=$1
frames=work/videos/$code
rm -rf "$frames"
blender -b -P scripts/render_orbit.py -- --model "work/models/$code.glb" --out "$frames" 2>&1 | grep -E "^done|Error" || true
mkdir -p videos
ffmpeg -v error -y -f lavfi -i color=c=0x0a0c12:s=720x720:r=30 -framerate 30 -i "$frames/f%04d.png" \
  -filter_complex "[0][1]overlay=shortest=1,format=yuv420p" -c:v libx264 -crf 20 -movflags +faststart \
  "videos/$code.mp4"
echo "videos/$code.mp4"
