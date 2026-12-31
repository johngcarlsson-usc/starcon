"""Sheet of north reference frames (x4) for a list of ships, for writing
prompt hints: work/review/inputs_<first>.png. Prints names + descriptions."""
import json, sys
from pathlib import Path
from PIL import Image, ImageDraw
W = Path(__file__).resolve().parent.parent / "work"
codes = sys.argv[1:]
C = 300
out = Image.new("RGB", (C * min(5, len(codes)), (C + 20) * ((len(codes) + 4) // 5)), (40, 42, 50))
d = ImageDraw.Draw(out)
for n, c in enumerate(codes):
    info = json.loads((W / "inputs" / c / "info.json").read_text())
    im = Image.open(W / "inputs" / c / "north_x4.png").convert("RGBA")
    im.thumbnail((C - 10, C - 10), Image.NEAREST)
    x, y = (n % 5) * C, (n // 5) * (C + 20)
    out.paste(im, (x + (C - im.width) // 2, y + (C - im.height) // 2), im)
    d.text((x + 4, y + C + 2), f"{c} {info['name']}", fill=(255, 255, 255))
    print(f"== {c} {info['name']} ({info['origin']}, {info['orig_w']}x{info['orig_h']}, frames {info['frame_count']})")
    print("   " + " ".join(info.get("description", "").split())[:500])
(W / "review").mkdir(exist_ok=True)
out.save(W / "review" / f"inputs_{codes[0]}.png")
print(W / "review" / f"inputs_{codes[0]}.png")
