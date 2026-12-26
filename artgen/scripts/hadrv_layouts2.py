"""Shiny-plastic space buggy layouts for hadrv (owner: keep the bustr toy look), finished by Qwen with bustr as style reference."""
import sys, shutil
from pathlib import Path
from PIL import Image
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, COMFY, WORK
from bustr_layouts import L
from hadrv_layouts import line
D = WORK / "concepts" / "hadrv"; CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
G, K, T, GL = (140, 145, 152), (58, 62, 70), (84, 88, 98), (30, 40, 58)
def wheel(l, x, y, w, h, hub, n=5):
    """fat toy tyre: big round knobs, a paint band round the middle, hub cap outside"""
    l.r(x - w - 16, y - 30, x - w + 10, y + 30, hub, 12, True)
    for i in range(n):
        yy = y - h + (i + .5) * 2 * h / n
        l.r(x - w - 8, yy - h / n * .62, x + w + 8, yy + h / n * .62, K, 14, True)
    l.r(x - w, y - h, x + w, y + h, K, w * .8, True)
    for i in range(n):
        yy = y - h + (i + .5) * 2 * h / n; l.r(x - w * .86, yy - 11, x - w * .3, yy + 11, T, 9, True); l.r(x + w * .3, yy - 11, x + w * .86, yy + 11, T, 9, True)
    l.r(x - w * .2, y - h + 4, x + w * .2, y + h - 4, hub, 10, True)
def arm(l, a, b, c, c2, w=24):
    line(l, a, b, w, c); l.e(b[0], b[1], w + 10, w + 10, c2, True)
def guns(l, x, y0, y1): l.r(x - 20, y0, x + 20, y1, G, 10, True); l.r(x - 27, y0, x + 27, y0 + 40, G, 14, True); l.r(x - 14, y0 - 4, x + 14, y0 + 8, K, 4, True)
def engine(l, y, S):
    l.r(404, y, 620, y + 120, K, 44)
    for i in range(3): l.r(388, y + 18 + i * 34, 636, y + 40 + i * 34, G, 11)
    l.r(422, y + 104, 492, y + 168, G, 16, True)
def A(M, S):  # egg pod
    l = L(); arm(l, (420, 380), (262, 290), M, S); arm(l, (420, 640), (262, 730), M, S)
    engine(l, 740, S); guns(l, 452, 120, 290); wheel(l, 206, 280, 70, 118, S); wheel(l, 200, 744, 80, 136, S)
    l.e(512, 500, 170, 304, S); l.e(512, 488, 146, 276, M); l.e(512, 500, 98, 140, GL)
    for a, b in (((424, 380), (424, 620)), ((424, 440), (512, 440)), ((424, 570), (512, 570))): line(l, a, b, 17, S)
    return l
def B(M, S):  # wheels nested in big round pods, saucer body
    l = L(); engine(l, 720, S); guns(l, 420, 150, 330)
    for y in (270, 750): wheel(l, 214, y, 74, 126, S)
    l.p([(300, 210), (420, 330), (420, 690), (300, 810), (300, 640), (370, 560), (370, 460), (300, 380)], M, True)
    l.e(332, 270, 62, 96, M, True); l.e(332, 750, 62, 96, M, True); l.e(332, 270, 34, 60, S, True); l.e(332, 750, 34, 60, S, True)
    l.e(512, 500, 206, 236, S); l.e(512, 500, 180, 210, M); l.e(512, 500, 116, 136, GL)
    for a, b in (((410, 400), (410, 600)), ((410, 400), (512, 370)), ((410, 600), (512, 630)), ((410, 500), (512, 500))): line(l, a, b, 16, S)
    return l
def C(M, S):  # teardrop scarab with a rounded tail wing
    l = L(); arm(l, (430, 400), (256, 250), S, M, 26); arm(l, (430, 640), (256, 770), S, M, 26)
    engine(l, 750, S); wheel(l, 200, 244, 68, 116, M); wheel(l, 200, 776, 76, 130, M); guns(l, 400, 220, 400)
    l.p([(452, 200), (572, 200), (650, 480), (630, 660), (580, 800), (444, 800), (394, 660), (374, 480)], M); l.e(512, 214, 62, 90, M); l.e(512, 520, 142, 200, M)
    l.r(484, 140, 540, 400, S, 26); l.e(512, 520, 92, 124, GL)
    for a, b in (((430, 420), (430, 620)), ((430, 420), (512, 400)), ((430, 620), (512, 644)), ((430, 520), (512, 520))): line(l, a, b, 16, S)
    l.r(320, 716, 704, 776, S, 30); l.e(336, 746, 32, 46, M, True); return l
P = ("Turn the simple flat layout drawing in image 1 into a high-end 3D render of an original toy spaceship that rolls on four fat wheels, viewed from directly above in a strict top-down orthographic view, nose pointing straight up, "
 "isolated on a plain pure white background, soft even studio lighting, no cast shadow, no text. Copy only the material and finish from image 2: shiny glossy smooth injection-moulded plastic, rounded inflated chunky volumes, bright soft highlights, a few crisp panel lines. Do not copy the shapes or the blue colours of image 2. "
 "Keep exactly the same outline as image 1, and every part in the same place, size and colour. {v} "
 "The four wheels are chunky toy wheels of smooth shiny dark grey plastic with big rounded blocky knobs and a coloured band around the middle, not realistic rubber tyres. "
 "The bars over the dark glossy cockpit bubble are a thick rounded plastic roll cage in colour. The ribbed part at the bottom is an exposed engine with fat rounded cooling fins and two round nozzles. The two short grey barrels at the top are round guns. "
 "Exactly two paint colours in large separate areas with crisp borders: {c}. Everything else is neutral grey or dark glass. Not a realistic car. No driver, no logo, no numbers.")
V = {"A": (A, (250, 120, 20), (120, 56, 200), "bright orange and vivid violet", "The body is a smooth egg-shaped pod with a violet rim, on thick rounded orange arms."),
     "B": (B, (0, 165, 155), (255, 240, 205), "bright teal and warm cream", "The body is a round saucer-like dome with a cream rim, and smooth round pods hug the wheels."),
     "C": (C, (255, 200, 20), (225, 40, 135), "bright yellow and hot pink", "The body is a smooth teardrop with a raised pink ridge on the nose and a rounded pink tail wing.")}
if __name__ == "__main__":
    ref = sorted((D.parent / "bustr").glob("top_B_*.png"))[0]; shutil.copy(ref, COMFY / "input" / "bustr_ref.png")
    S = Image.new("RGB", (3 * 520, 4 * 520), "white")
    for i, (k, (f, m, s2, c, v)) in enumerate(V.items()):
        im = f(m, s2).im.resize((1024, 1024), Image.LANCZOS); im.save(D / f"lay2_{k}.png"); im.save(COMFY / "input" / f"hadrv2_{k}.png")
        S.paste(im.resize((520, 520)), (i * 520, 0))
        for s in (1, 2, 3):
            o = D / f"toy_{k}_{s}.png"; shutil.copy(run(graph(f"hadrv2_{k}.png", P.format(v=v, c=c), CK, s, "bustr_ref.png")), o)
            S.paste(Image.open(o).convert("RGB").resize((520, 520)), (i * 520, s * 520))
    S.save(D / "sheet2.png")
