#!/usr/bin/env bash
# Commit and push finished ships: frames, model, video, index.
#   scripts/commit_ship.sh <code> [code ...]
set -euo pipefail
cd "$(dirname "$0")/../.."
artgen/.venv/bin/python artgen/scripts/build_index.py >/dev/null
for c in "$@"; do
  d=$(artgen/.venv/bin/python -c "import sys; sys.path.insert(0,'artgen/scripts'); from shiplib import hd_dir; print(hd_dir('$c'))")
  git add "$d" "artgen/models/$c.glb" "artgen/videos/$c.mp4"
done
git add assets/ships_hd/index.json
git commit -qm "$* (HD ships)

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_01JCHPdEutYYkoMbXSx5PAbN"
git push -q origin art/hd-ships
git log --oneline -1
