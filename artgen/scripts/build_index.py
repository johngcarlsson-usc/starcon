"""Rebuild assets/ships_hd/index.json from the ship folders that have all 64
frames and a meta.json whose "check" (written by check_frames.py) is "pass".
A failed build left on disk is therefore never listed.

    python scripts/build_index.py
"""

import json

from shiplib import HD


def passed(p):
    return json.loads((p / "meta.json").read_text()).get("check") == "pass"


def complete(p):
    return (p.is_dir() and (p / "meta.json").exists()
            and all((p / f"r{i:02}.png").exists() for i in range(64)) and passed(p))


HD.mkdir(parents=True, exist_ok=True)
codes = sorted(p.name for p in HD.iterdir() if complete(p))
# extra sprite sets (turrets, satellites, alternate forms): <ship>/<set>/
parts = {c: sorted(s.name for s in (HD / c).iterdir() if complete(s)) for c in codes}
parts = {c: v for c, v in parts.items() if v}
(HD / "index.json").write_text(json.dumps({"version": 1, "ships": codes, "parts": parts}, indent=2) + "\n")
print(f"{len(codes)} ships with HD art: {' '.join(codes)}")
