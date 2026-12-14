#!/usr/bin/env bash
# Unattended roster run: for each code (args, or roster_order.txt minus ships
# already in index.json): concepts -> auto pick -> make_ship (cleanup,
# Hunyuan, build, render, check) -> orbit video -> PartCrafter candidate.
# One line per ship in work/logs/roster.txt.
cd "$(dirname "$0")/.."
codes=("$@")
if [ ${#codes[@]} -eq 0 ]; then
  mapfile -t codes < <(.venv/bin/python - <<'PY'
import json
done = set(json.load(open("../assets/ships_hd/index.json"))["ships"])
parts = json.load(open("../assets/ships_hd/index.json")).get("parts", {})
done |= {f"{s}@{p}" for s, ps in parts.items() for p in ps}
build = json.load(open("ship_build.json"))
for l in open("roster_order.txt"):
    if l.startswith("#") or not l.strip():
        continue
    c = l.split("\t")[0]
    if c not in done and build.get(c, {}).get("route", "hy3d") == "hy3d":
        print(c)
PY
)
fi
for code in "${codes[@]}"; do
  log=work/logs/$code.log
  if ! ls "work/concepts/$code"/s[0-9]*.png >/dev/null 2>&1; then
    ~/miniforge3/envs/comfy/bin/python scripts/concept.py "$code" --seeds 4 --seed 1 > "$log" 2>&1
  fi
  # No concepts means ComfyUI is down or hung (e.g. after a suspend): stop
  # instead of failing every remaining ship in a few seconds each.
  if ! ls "work/concepts/$code"/s[0-9]*.png >/dev/null 2>&1; then
    echo "ROSTER ABORT at $code: no concepts (is ComfyUI up?)" >> work/logs/roster.txt
    exit 1
  fi
  pick=$(.venv/bin/python scripts/auto_pick.py "$code")
  if scripts/make_ship.sh "$code" >> "$log" 2>&1; then res=PASS; else res=FAIL; fi
  scripts/orbit_video.sh "$code" >> "$log" 2>&1
  [ $res = PASS ] && scripts/pc_variant.sh "$code" >> "$log" 2>&1
  echo "$code $res (concept $pick) $(grep -o 'silhouette IoU mean [0-9.]*' "$log" | tail -1)" >> work/logs/roster.txt
done
echo "ROSTER DONE" >> work/logs/roster.txt
