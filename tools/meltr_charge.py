"""Make assets/ships/meltr/charge.png: the Melnorme's charging ball, blended
smoothly through its four canon colours (sprites shot_a green, shot_b blue,
shot_c magenta, shot_d red; 10 animation frames each).

10x10 cells of 80 px: 90 steps of the charge, then the 10 frames of full charge.
Needs Pillow. Run from the repository root.
"""
from PIL import Image

SRC = "assets/ships/meltr/sprites/shot_{}{:02}.png"
CELL = 80


def frame(phase, i):
    im = Image.open(SRC.format("abcd"[phase], i % 10 + 1)).convert("RGBa")
    return im.resize((CELL, CELL), Image.LANCZOS)


sheet = Image.new("RGBA", (CELL * 10, CELL * 10))
for i in range(100):
    x = min(i / 89, 1.0) * 3
    k = min(int(x), 2)
    cell = Image.blend(frame(k, i), frame(k + 1, i), x - k).convert("RGBA")
    sheet.paste(cell, (i % 10 * CELL, i // 10 * CELL))
sheet.save("assets/ships/meltr/charge.png", optimize=True)
