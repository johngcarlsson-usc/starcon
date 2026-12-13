"""Old-vs-new contact sheet: original frames (upscaled to the HD size, top row of each
pair) above the HD frames, 16 frames per row (every 4th frame over two
rows). Writes work/sheets/<code>.png.

    python scripts/contact_sheet.py <code> [code ...]
"""

import sys

from PIL import Image, ImageDraw

from shiplib import HD, WORK, hd_canvas, hd_dir, original_frame, rotation_frames


def sheet(code: str):
    frames = rotation_frames(code)
    cw, ch = hd_canvas(code)
    idxs = list(range(0, 64, 4))
    out = Image.new("RGBA", (cw * 8, ch * 4 + 24), (5, 7, 12, 255))
    dr = ImageDraw.Draw(out)
    dr.text((6, 4), f"{code}: original (rows 1,3) vs HD (rows 2,4)", fill=(200, 220, 240, 255))
    for n, i in enumerate(idxs):
        col, pair = n % 8, n // 8
        o = original_frame(code, frames, i).resize((cw, ch), Image.NEAREST)
        out.alpha_composite(o, (col * cw, 24 + pair * 2 * ch))
        p = hd_dir(code) / f"r{i:02}.png"
        if p.exists():
            out.alpha_composite(Image.open(p).convert("RGBA").resize((cw, ch)), (col * cw, 24 + (pair * 2 + 1) * ch))
    dest = WORK / "sheets"
    dest.mkdir(parents=True, exist_ok=True)
    out.save(dest / f"{code}.png")
    print(dest / f"{code}.png")


if __name__ == "__main__":
    for c in sys.argv[1:]:
        sheet(c)
