"""Write reference material for every ship (or the codes given) to
work/inputs/<code>/: N/W/S/E original frames upscaled x4 (nearest), the
original north frame at 1x, info.json, plus work/inputs/index.html, a
gallery of all ships for triage.

    python scripts/export_inputs.py [code ...]
"""

import html
import json
import sys

from PIL import Image

from shiplib import SCALE, WORK, rotation_frames, ship_codes, ship_info

OUT = WORK / "inputs"


def main():
    codes = sys.argv[1:] or ship_codes()
    OUT.mkdir(parents=True, exist_ok=True)
    rows = []
    for code in codes:
        frames = rotation_frames(code)
        if not frames:
            print(f"{code}: no rotation frames found, skipped")
            continue
        d = OUT / code
        d.mkdir(exist_ok=True)
        info = ship_info(code)
        first = Image.open(frames[0]).convert("RGBA")
        bbox = first.getchannel("A").point(lambda v: 255 if v > 127 else 0).getbbox() or (0, 0, first.width, first.height)
        if len(frames) == 1:
            # Rotated at runtime: a square canvas big enough for the hull at
            # any angle (2x the farthest opaque pixel from the pivot).
            import math
            x0, y0, x1, y1 = bbox
            cx, cy = first.width / 2, first.height / 2
            r = max(math.hypot(x - cx, y - cy) for x in (x0, x1) for y in (y0, y1))
            side = 2 * math.ceil(r) + 2
            hd_w = hd_h = side * SCALE
        else:
            hd_w, hd_h = first.width * SCALE, first.height * SCALE
        info.update(
            scale=SCALE,
            hd_w=hd_w,
            hd_h=hd_h,
            orig_bbox=list(bbox),
            orig_w=first.width,
            orig_h=first.height,
            frame_count=len(frames),
            single_sprite=len(frames) == 1,
            original_frames=[str(p.relative_to(frames[0].parents[3])) for p in frames],
        )
        picks = ({"north": 0, "east": 16, "south": 32, "west": 48}  # clockwise, like the game
                 if len(frames) == 64 else {"north": 0})
        for label, idx in picks.items():
            im = Image.open(frames[idx]).convert("RGBA")
            im.resize((im.width * 4, im.height * 4), Image.NEAREST).save(d / f"{label}_x4.png")
        first.save(d / "north_x1.png")
        (d / "info.json").write_text(json.dumps(info, indent=2))
        rows.append(info)
        print(f"{code}: {info['name']} ({first.width}x{first.height}, {len(frames)} frames)")

    cards = "\n".join(
        f'<figure><img src="{r["code"]}/north_x4.png"><figcaption><b>{html.escape(r["code"])}</b> '
        f'{html.escape(r["name"])}<br><small>{html.escape(r["origin"])} · {r["orig_w"]}×{r["orig_h"]}'
        f'{" · single" if r["single_sprite"] else ""}</small></figcaption></figure>'
        for r in rows
    )
    (OUT / "index.html").write_text(
        "<!doctype html><meta charset=utf-8><title>starcon ships</title><style>"
        "body{background:#05070c;color:#cde;font:13px sans-serif;display:flex;flex-wrap:wrap;gap:12px;padding:12px}"
        "figure{margin:0;width:180px;text-align:center}img{max-width:176px;max-height:176px;image-rendering:pixelated}"
        f"</style>{cards}"
    )
    print(f"\n{len(rows)} ships -> {OUT}/index.html")


if __name__ == "__main__":
    main()
