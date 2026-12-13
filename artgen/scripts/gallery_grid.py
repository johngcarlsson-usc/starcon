"""Compose every ship's north reference frame into labelled grid PNGs for
visual triage: work/triage/grid_<n>.png (40 ships per sheet)."""
import json, sys
from pathlib import Path
from PIL import Image, ImageDraw
W = Path(__file__).resolve().parent.parent / "work"
codes = sorted(p.name for p in (W / "inputs").iterdir() if p.is_dir())
CELL, PER, COLS = 200, 40, 8
for s in range(0, len(codes), PER):
    chunk = codes[s:s + PER]
    rows = (len(chunk) + COLS - 1) // COLS
    out = Image.new("RGB", (COLS * CELL, rows * (CELL + 28)), (12, 14, 20))
    d = ImageDraw.Draw(out)
    for n, c in enumerate(chunk):
        info = json.loads((W / "inputs" / c / "info.json").read_text())
        ims = sorted((W / "inputs" / c).glob("*.png"))
        im = Image.open(next((p for p in ims if "north" in p.name or "r00" in p.name), ims[0])).convert("RGBA")
        im.thumbnail((CELL - 8, CELL - 8), Image.NEAREST)
        x, y = (n % COLS) * CELL, (n // COLS) * (CELL + 28)
        out.paste(im, (x + (CELL - im.width) // 2, y + (CELL - im.height) // 2), im)
        d.text((x + 4, y + CELL), f"{c} {info.get('name','')[:24]}", fill=(220, 220, 220))
        d.text((x + 4, y + CELL + 12), f"{info['orig_w']}x{info['orig_h']} f{info.get('frames','?')}", fill=(140, 150, 170))
    out.save(W / "triage" / f"grid_{s // PER}.png")
    print(W / "triage" / f"grid_{s // PER}.png")
