"""Finish the cyborg finalists: redraw C's lights as eight, tidy D's grey light, size to 1086x1448."""
from pathlib import Path
import numpy as np, cv2
from PIL import Image
D = Path(__file__).resolve().parent.parent / "work/concepts/bustr"
def light(a, c, col, r=47, glow=34, core=True):
    yy, xx = np.mgrid[:a.shape[0], :a.shape[1]]
    d = np.hypot(xx - c[0], yy - c[1]); col = np.array(col, float)
    g = np.exp(-(np.clip(d - r, 0, None) / glow) ** 2 * 1.6) * .6
    a[:] = np.maximum(a, g[..., None] * col * (d >= r)[..., None])
    t = np.clip(1 - d / r, 0, 1)[..., None] ** 1.5
    disc = col * (1 - .75 * t) + 255 * .75 * t
    m = np.clip(r - d + .5, 0, 1)[..., None]
    a[:] = a * (1 - m) + disc * m
COL = [(150,154,164),(70,165,250),(50,195,145),(235,50,50),(250,130,40),(165,75,220),(250,210,55),(90,205,75)]
def save(a, n):
    im = Image.fromarray(a.clip(0, 255).astype(np.uint8)); x, y = im.size
    im.crop((1, 4, x - 1, y - 4)).save(D / n)
a = np.array(Image.open(D / "cyb_half2_3.png").convert("RGB")).astype(float)
old = np.array([(90,303),(221,190),(371,113),(542,87),(722,112),(876,190),(998,303)], float)
t = np.linspace(0, 6, 400); f = [np.polyfit(range(7), old[:, i], 6) for i in (0, 1)]
arc = np.stack([np.polyval(f[0], t), np.polyval(f[1], t)], 1)
m = np.zeros(a.shape[:2], np.uint8)
for p in old: cv2.circle(m, (int(p[0]), int(p[1])), 88, 255, -1)
cv2.polylines(m, [arc.astype(np.int32)], False, 255, 12)
s = cv2.GaussianBlur(m, (0, 0), 3)[..., None] / 255
bg = np.median(a[150:260, 330:400].reshape(-1, 3), 0); a = a * (1 - s) + bg * s
wire = a.astype(np.uint8).copy(); cv2.polylines(wire, [arc.astype(np.int32)], False, (62, 60, 80), 4, cv2.LINE_AA)
a = wire.astype(float)
L = np.r_[0, np.cumsum(np.hypot(*np.diff(arc, axis=0).T))]
for q, c in zip(np.linspace(0, L[-1], 8), COL): light(a, (np.interp(q, L, arc[:, 0]), np.interp(q, L, arc[:, 1])), c)
save(a, "portrait_bustr_C.png")
b = np.array(Image.open(D / "cyb_sleek2_3.png").convert("RGB")).astype(float)
light(b, (83, 302), COL[0], r=56, glow=26); save(b, "portrait_bustr_D.png")
S = Image.new("RGB", (2172, 1448))
for i, k in enumerate("CD"): S.paste(Image.open(D / f"portrait_bustr_{k}.png"), (i * 1086, 0))
S.save(D / "cyborg_pair.png"); print(Image.open(D / "portrait_bustr_C.png").size)
