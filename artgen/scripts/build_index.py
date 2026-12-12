"""Rebuild assets/ships_hd/index.json from the ship folders that have all 64
frames and a meta.json.

    python scripts/build_index.py
"""

import json

from shiplib import HD

codes = sorted(
    p.name for p in HD.iterdir()
    if p.is_dir() and (p / "meta.json").exists() and all((p / f"r{i:02}.png").exists() for i in range(64))
) if HD.exists() else []
HD.mkdir(parents=True, exist_ok=True)
(HD / "index.json").write_text(json.dumps({"version": 1, "ships": codes}, indent=2) + "\n")
print(f"{len(codes)} ships with HD art: {' '.join(codes)}")
