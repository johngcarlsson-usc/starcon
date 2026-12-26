"""Top-down layouts (nose up) for the helmet-shaped ship, finished by Qwen."""
import sys, shutil
from pathlib import Path
from PIL import Image, ImageDraw
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, COMFY, WORK
D = WORK / "concepts" / "blueroll"; CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
B, C, G, K, W, R = (28, 40, 165), (70, 215, 240), (135, 140, 148), (30, 32, 38), (250, 250, 250), (225, 25, 30)

class L:
    def __init__(s): s.im = Image.new("RGB", (2048, 2048), "white"); s.d = ImageDraw.Draw(s.im)
    def e(s, x, y, rx, ry, c, m=False):
        for q in ((x, 1024 - x) if m else (x,)): s.d.ellipse(((q - rx) * 2, (y - ry) * 2, (q + rx) * 2, (y + ry) * 2), fill=c)
    def r(s, x0, y0, x1, y1, c, rad=0, m=False):
        for a, b in (((x0, x1), (1024 - x1, 1024 - x0)) if m else ((x0, x1),)): s.d.rounded_rectangle((a * 2, y0 * 2, b * 2, y1 * 2), rad * 2, fill=c)
    def p(s, pts, c, m=False):
        s.d.polygon([(x * 2, y * 2) for x, y in pts], fill=c)
        if m: s.d.polygon([((1024 - x) * 2, y * 2) for x, y in pts], fill=c)
    def boot(s, x, y0, y1, w0, w1):  # fat engine boot widening to the tail
        h = y1 - y0
        s.p([(x - w0, y0 + 30), (x + w0, y0 + 30), (x + w1, y0 + h * .55), (x + w1, y1 - 20), (x - w1, y1 - 20), (x - w1, y0 + h * .55)], B, True)
        s.e(x, y0 + 32, w0, 34, B, True); s.r(x - w1, y0 + h * .5, x + w1, y1 - 8, B, 34, True)
        s.r(x - w1, y0 + h * .5, x + w1, y0 + h * .68, C, 10, True)
        s.r(x - w1 * .62, y1 - 12, x + w1 * .62, y1 + 22, G, 6, True)
    def brow(s, y0, y1, gy, w=26):
        s.r(512 - w, y0, 512 + w, y1, B, w * .8); s.r(512 - w + 8, y0 + 8, 512 + w - 8, y1 - 8, (52, 68, 205), w * .6)
        s.r(490, gy, 534, gy + 44, R, 5)
    def ear(s, x, y, r):
        s.e(x, y, r, r, C, True); s.e(x, y, r * .72, r * .72, B, True); s.e(x, y, r * .4, r * .4, G, True)
    def gun(s, x, y0, y1, w):
        s.r(x - w * .86, y0 + 20, x + w * .86, y1, G, 10); s.r(x - w, y0, x + w, y0 + 62, G, 22); s.r(x - w * .66, y0 - 6, x + w * .66, y0 + 14, K, 8)

def A():
    l = L(); l.boot(330, 600, 920, 62, 96); l.gun(512, 90, 330, 76); l.r(420, 640, 604, 860, C, 40); l.ear(262, 480, 84)
    l.e(512, 500, 236, 262, C); l.e(512, 478, 206, 232, B); l.brow(270, 640, 330); return l
def Bs():
    l = L(); l.boot(372, 640, 930, 58, 88); l.r(640, 470, 800, 640, B, 40); l.r(200, 430, 330, 660, B, 60); l.r(200, 500, 330, 570, C); l.e(265, 430, 40, 40, G)
    l.gun(760, 100, 260, 74); l.r(672, 210, 848, 560, B, 74); l.r(672, 300, 848, 372, C); l.e(760, 560, 74, 60, B)
    l.ear(300, 420, 60); l.e(490, 460, 208, 290, C); l.e(490, 436, 180, 256, B)
    l.r(466, 200, 514, 610, (52, 68, 205), 22); l.r(468, 250, 512, 294, R, 5); return l
def Cw():
    l = L(); l.r(250, 440, 774, 600, C, 60); l.boot(228, 450, 900, 84, 124); l.gun(512, 120, 330, 66); l.r(430, 600, 594, 800, B, 40); l.r(430, 690, 594, 740, C)
    l.ear(250, 400, 104); l.e(512, 470, 186, 230, C); l.e(512, 450, 158, 202, B); l.r(418, 262, 606, 330, K, 34); l.brow(330, 610, 344, 24); return l
def Ds():
    l = L(); l.p([(352, 620), (420, 560), (420, 800), (300, 880), (276, 800)], B, True); l.p([(290, 760), (418, 700), (420, 800), (300, 880), (276, 820)], C, True)
    l.r(290, 846, 396, 900, G, 10, True); l.gun(512, 84, 300, 88); l.p([(420, 260), (604, 260), (660, 460), (640, 700), (560, 900), (464, 900), (384, 700), (364, 460)], B)
    l.e(512, 460, 150, 210, B); l.r(420, 262, 604, 318, C, 24); l.ear(352, 500, 78); l.r(490, 340, 534, 900, C, 20); l.r(488, 356, 536, 404, R, 5); return l

P = ("Turn this simple flat layout drawing into a high-end 3D render of an original toy-like spaceship, a vehicle and not a character, viewed from directly above in a strict top-down orthographic view, nose pointing straight up, "
 "isolated on a plain pure white background, soft even studio lighting, no cast shadow, no text. Keep exactly the same outline, and every part in the same place, size and colour. "
 "Rounded, chunky, glossy volumes with clean smooth panels and a few crisp panel lines, in the spirit of 8-bit era Japanese robot video game box art. {v} "
 "Exactly two paint colours in large separate areas with crisp borders: dark cobalt blue and light cyan. Everything else is neutral: gunmetal grey, dark glass. No face, no eyes, no humanoid, no logo.")
V = {"A": (A, "The big round centre is a smooth helmet-like dome with a cyan rim, a raised centre ridge and a small square red gem. The grey part at the top is a huge round cannon barrel pointing forward. The round discs at the sides are thrusters. The two fat shapes at the bottom are boot-like engine pods with grey nozzles."),
     "B": (Bs, "The big oval is a smooth helmet-like dome with a cyan rim, a raised centre ridge and a small square red gem. On the right is one oversized round blue arm-cannon with a cyan band and a grey barrel pointing forward. On the left is a stubby rounded pod with a cyan band. The two fat shapes at the bottom are boot-like engine pods with grey nozzles."),
     "C": (Cw, "The centre is a smooth helmet-like dome with a cyan rim, a dark glass visor window, a raised centre ridge and a small square red gem. The grey part at the top is a round cannon barrel pointing forward. The big round discs are intakes. The two very fat long shapes at the sides are boot-like engine pods with cyan bands and grey nozzles."),
     "D": (Ds, "The long body is a smooth teardrop dome with a raised cyan fin ridge from nose to tail and a small square red gem. The grey part at the top is a huge round cannon barrel forming the nose. The round discs at the sides are thrusters. The two flared shapes at the bottom are bell-bottom engine pods in blue and cyan with grey nozzles.")}
if __name__ == "__main__":
    S = Image.new("RGB", (4 * 520, 4 * 520), "white")
    for i, (k, (f, v)) in enumerate(V.items()):
        im = f().im.resize((1024, 1024), Image.LANCZOS); im.save(D / f"lay_{k}.png"); im.save(COMFY / "input" / f"blueroll_{k}.png")
        S.paste(im.resize((520, 520)), (i * 520, 0))
        for s in (1, 2, 3):
            o = D / f"top_{k}_{s}.png"; shutil.copy(run(graph(f"blueroll_{k}.png", P.format(v=v), CK, s)), o)
            S.paste(Image.open(o).convert("RGB").resize((520, 520)), (i * 520, s * 520))
    S.save(D / "sheet2.png")
