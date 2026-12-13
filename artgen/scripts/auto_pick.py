"""Pick a ship's concept seed automatically: the seed whose silhouette best
matches the prep (the sprite as the model saw it). Writes pick.txt and prints
"<code> <seed> <iou>". Used by roster_run.sh for unattended runs; picks are
reviewed afterwards on the contact sheets and videos.

    .venv/bin/python scripts/auto_pick.py <code>
"""
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from review_concepts import W, iou, mask  # noqa: E402

code = sys.argv[1]
d = W / "concepts" / code
pm = mask(d / "prep.png")
best = max(((iou(pm, mask(p)), p.stem) for p in d.glob("s*.png") if re.fullmatch(r"s\d+", p.stem)))
(d / "pick.txt").write_text(best[1] + "\n")
print(f"{code} {best[1]} {best[0]:.2f}")
