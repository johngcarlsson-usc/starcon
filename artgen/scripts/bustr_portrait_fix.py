"""Cover the stray bare hand under the gauntlet in portrait_bustr_A.png.
Edits only the lower-left crop; everything else stays untouched."""
import sys, shutil
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, WORK, COMFY
D = WORK / "concepts" / "bustr"; CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
BOX = (0, 936, 512, 1448)
P = ("Replace the bare skin hand below the round metal gauntlet with the thick royal blue jacket sleeve: folded blue cloth "
     "running up into the metal cuff, same illustration style, same dark shadows and highlights. No skin, no hand, no fingers. "
     "Keep the metal gauntlet, the cuff and everything else exactly the same.")
im = Image.open(D / "portrait_bustr_A.png").convert("RGB")
crop = im.crop(BOX).resize((1024, 1024), 3); crop.save(COMFY / "input" / "bustr_fix.png")
m = Image.new("L", im.size, 0)
ImageDraw.Draw(m).polygon([(52,1190),(75,1215),(130,1262),(200,1290),(270,1288),(330,1262),(345,1300),(300,1360),(230,1400),(120,1410),(60,1360),(45,1260)], fill=255)
m = m.filter(ImageFilter.GaussianBlur(5))
S = Image.new("RGB", (4 * 512, 512)); S.paste(im.crop(BOX), (0, 0))
for s in (1, 2, 3):
    g = graph("bustr_fix.png", P, CK, s)
    e = Image.open(run(g)).convert("RGB"); print(e.size)
    full = im.copy(); full.paste(e.resize((512, 512), 3), BOX[:2])
    out = Image.composite(full, im, m); out.save(D / f"portrait_bustr_A_fix{s}.png")
    S.paste(out.crop(BOX), (s * 512, 0))
S.save(D / "fix_sheet.png")
