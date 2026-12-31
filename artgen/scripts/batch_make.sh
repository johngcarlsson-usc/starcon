#!/usr/bin/env bash
# Build several ships in a row: mesh, render, check, sheet, orbit video.
#   scripts/batch_make.sh code:pick [code:pick ...]
# Logs to work/logs/<code>.log; prints one PASS/FAIL line per ship.
cd "$(dirname "$0")/.."
mkdir -p work/logs
for cp in "$@"; do
  code=${cp%%:*}; pick=${cp#*:}
  if scripts/make_ship.sh "$code" "$pick" > "work/logs/$code.log" 2>&1; then
    scripts/orbit_video.sh "$code" >> "work/logs/$code.log" 2>&1
    echo "$code PASS $(grep -E 'IoU|MB' work/logs/$code.log | tr '\n' ' ')"
  else
    echo "$code FAIL $(grep -E 'IoU|MB|  - ' work/logs/$code.log | head -5 | tr '\n' ' ')"
  fi
done
