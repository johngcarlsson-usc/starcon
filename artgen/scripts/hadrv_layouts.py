"""Top-down layouts (nose up) for the space dune buggy hadrv, finished by Qwen."""
import sys, shutil
from pathlib import Path
from PIL import Image
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, COMFY, WORK
from bustr_layouts import L
D = WORK / "concepts" / "hadrv"; CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
G, K, T, GL = (140, 145, 152), (62, 66, 74), (36, 37, 42), (40, 52, 70)

def line(l, a, b, w, c):
    for m in (0, 1):
        q = [((1024 - x if m else x) * 2, y * 2) for x, y in (a, b)]; l.d.line(q, fill=c, width=w * 2)
        for x, y in q: l.d.ellipse((x - w, y - w, x + w, y + w), fill=c)
def wheel(l, x, y, w, h, hub):
    n = 6
    for i in range(n):  # knobs
        yy = y - h + (i + .5) * 2 * h / n; l.r(x - w - 9, yy - h / n * .55, x + w + 9, yy + h / n * .55, T, 6, True)
    l.r(x - w, y - h, x + w, y + h, K, w * .6, True)
    for i in range(n): yy = y - h + (i + .5) * 2 * h / n; l.r(x - w * .8, yy - 7, x + w * .8, yy + 7, T, 4, True)
    l.r(x + w - 2, y - 26, x + w + 16, y + 26, hub, 6, True)
def guns(l, x, y0, y1):
    l.r(x - 15, y0, x + 15, y1, G, 6, True); l.r(x - 19, y0, x + 19, y0 + 26, K, 6, True)
def engine(l, y, c):
    l.r(420, y, 604, y + 130, K, 18); l.r(452, y + 14, 572, y + 100, G, 12)
    for i in range(3): l.r(384, y + 14 + i * 36, 640, y + 36 + i * 36, G, 8)
    l.r(436, y + 126, 484, y + 172, G, 8, True); l.r(484, y + 30, 540, y + 84, c, 10)

def A(M, S):  # classic sand rail: narrow nose, wide rear tyres
    l = L()
    for a, b in (((440, 330), (250, 270)), ((440, 390), (250, 300)), ((430, 640), (240, 720)), ((430, 720), (240, 750))): line(l, a, b, 9, G)
    engine(l, 730, S); guns(l, 456, 96, 240); wheel(l, 226, 285, 50, 92, S); wheel(l, 208, 735, 70, 124, S)
    l.p([(462, 160), (562, 160), (610, 330), (660, 480), (660, 660), (610, 760), (414, 760), (364, 660), (364, 480), (414, 330)], M)
    l.p([(478, 180), (546, 180), (572, 360), (452, 360)], S)
    l.r(408, 410, 616, 660, GL, 40)
    for a, b in (((412, 410), (412, 670)), ((412, 420), (512, 420)), ((412, 660), (512, 660)), ((412, 420), (512, 540)), ((412, 660), (512, 540))): line(l, a, b, 11, S)
    return l
def B(M, S):  # round beach buggy with fat fenders
    l = L()
    for a, b in (((400, 300), (240, 300)), ((400, 700), (240, 720))): line(l, a, b, 13, G)
    engine(l, 740, S); guns(l, 420, 110, 260); wheel(l, 210, 300, 66, 108, M); wheel(l, 210, 724, 66, 108, M)
    l.r(360, 170, 664, 780, M, 130); l.e(372, 320, 70, 110, S, True); l.e(372, 700, 70, 110, S, True)
    l.e(512, 270, 74, 60, S); l.r(400, 400, 624, 640, GL, 60)
    for a, b in (((404, 430), (404, 620)), ((420, 404), (512, 396)), ((420, 640), (512, 648)), ((404, 520), (512, 520))): line(l, a, b, 14, S)
    l.e(440, 206, 22, 22, (250, 245, 210), True); return l
def C(M, S):  # wedge desert racer, X stance, long arms
    l = L()
    for a, b in (((450, 380), (230, 230)), ((450, 440), (230, 270)), ((450, 600), (220, 770)), ((450, 660), (220, 800))): line(l, a, b, 9, G)
    for a, b in (((450, 410), (270, 280)), ((450, 630), (270, 750))): line(l, a, b, 13, S)
    engine(l, 700, S); wheel(l, 206, 240, 58, 104, S); wheel(l, 206, 784, 64, 114, S)
    guns(l, 400, 190, 350)
    l.p([(512, 120), (590, 250), (630, 420), (600, 600), (640, 740), (384, 740), (424, 600), (394, 420), (434, 250)], M)
    l.p([(512, 140), (548, 230), (540, 380), (484, 380), (476, 230)], S)
    l.p([(450, 400), (574, 400), (590, 470), (570, 620), (454, 620), (434, 470)], GL)
    for a, b in (((446, 404), (454, 630)), ((450, 400), (512, 400)), ((454, 625), (512, 625)), ((446, 520), (512, 470))): line(l, a, b, 11, S)
    l.r(330, 712, 694, 752, M, 14); return l
P = ("Turn this simple flat layout drawing into a high-end 3D render of an original toy-like space dune buggy, a small nimble flying off-road vehicle, viewed from directly above in a strict top-down orthographic view, nose pointing straight up, "
 "isolated on a plain pure white background, soft even studio lighting, no cast shadow, no text. Keep exactly the same outline, and every part in the same place, size and colour. "
 "Rounded, chunky, glossy volumes with clean smooth panels and a few crisp panel lines, toy-like finish. {v} The four big black wheels at the corners are fat off-road tyres with deep chunky knobbly tread blocks, seen from above, held by thin steel suspension arms. "
 "The bars over the dark cockpit are a tubular roll cage. The grey ribbed part at the bottom is an exposed engine block with cooling fins and exhaust pipes. The two thin grey barrels at the top are small guns. "
 "Exactly two paint colours in large separate areas with crisp borders: {c}. Everything else is neutral: gunmetal grey, black rubber, dark glass. No driver, no logo, no numbers.")
V = {"A": (A, (238, 122, 30), (112, 58, 176), "burnt orange and deep violet", "The body is a slim classic sand rail with a narrow nose and wider rear tyres."),
     "B": (B, (0, 142, 140), (246, 232, 200), "deep teal and warm cream", "The body is a rounded beach buggy with four bulbous cream fenders and two round headlights."),
     "C": (C, (250, 196, 30), (196, 36, 120), "sunflower yellow and hot magenta", "The body is a sharp wedge desert racer with long spidery suspension arms, coil springs and a small rear wing.")}
if __name__ == "__main__":
    S = Image.new("RGB", (3 * 520, 4 * 520), "white")
    for i, (k, (f, m, s2, c, v)) in enumerate(V.items()):
        im = f(m, s2).im.resize((1024, 1024), Image.LANCZOS); im.save(D / f"lay_{k}.png"); im.save(COMFY / "input" / f"hadrv_{k}.png")
        S.paste(im.resize((520, 520)), (i * 520, 0))
        for s in (1, 2, 3):
            o = D / f"top_{k}_{s}.png"; shutil.copy(run(graph(f"hadrv_{k}.png", P.format(v=v, c=c), CK, s)), o)
            S.paste(Image.open(o).convert("RGB").resize((520, 520)), (i * 520, s * 520))
    S.save(D / "sheet.png")
