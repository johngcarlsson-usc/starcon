"""The Deep (Tau Leviathan hyper): video frames -> two flipbook sheets + manifest + preview.

    .venv/bin/python scripts/leviathan_sheets.py [--cell 512]

Input: work/leviathan/f/{rise,bite}_NNN.png, extracted from two MiniMax H3 clips
(first/last keyframes made with Qwen). Output: work/leviathan/out/.
back.png  = whole animal during the dive, drawn behind the ships.
front.png = the closing jaws with the mouth opening cut out (the victim shows
            through), then the shut head sinking away. Drawn over the ships.
Frame times are not uniform: see time_s in the manifest.
"""
import argparse
import json
import subprocess
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from scipy import ndimage as nd

ARTGEN = Path(__file__).resolve().parent.parent
W = ARTGEN / "work" / "leviathan"
DIVE, BITE = 160 / 64, 48 / 64
ANCHOR = (0.5, 0.58)     # cell position of the mouth = deep_center
WORLD = 640.0            # cell size in world units
SNAP = [8, 10, 12, 14, 15, 16, 17, 18]             # bite clip frames; 20 = shut
SNAP_T = [2.17, 2.23, 2.28, 2.33, 2.37, 2.41, 2.44, 2.47]
# mouth opening per snap frame: top, bottom, half-width factor (400 px coordinates)
OPEN = {8: (119, 364, 1), 10: (118, 362, 1), 12: (124, 348, 1), 14: (138, 326, .95),
        15: (152, 296, .8), 16: (170, 268, .68), 17: (182, 252, .6), 18: (188, 242, .56)}
TPL = np.array([(105, 188), (130, 140), (165, 122), (200, 118), (235, 122), (270, 140), (295, 188),
                (264, 215), (256, 300), (235, 350), (200, 362), (165, 350), (146, 300), (136, 215)], float)


def sm(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def load(clip, n, neck=0.0):
    """One video frame -> colour + alpha (the background is black)."""
    rgb = np.asarray(Image.open(W / "f" / f"{clip}_{n:03d}.png").convert("RGB")).astype(np.float32)
    lum = cv2.GaussianBlur(rgb.max(2), (0, 0), 1.5)
    ref = max(np.percentile(lum[lum > 8], 95) if (lum > 8).any() else 30, 30)
    body = nd.binary_fill_holes(nd.binary_closing(lum > 0.16 * ref, iterations=6))
    lab, k = nd.label(body)
    if k > 1:
        body = lab == 1 + np.argmax(nd.sum(body, lab, range(1, k + 1)))
    solid = cv2.GaussianBlur(nd.binary_erosion(body, iterations=4).astype(np.float32), (0, 0), 1.6)
    near = cv2.GaussianBlur(nd.binary_dilation(body, iterations=16).astype(np.float32), (0, 0), 8)
    a = np.maximum(solid, sm(0.14 * ref, 0.4 * ref, lum) * near)
    h = a.shape[0]
    y, x = np.mgrid[:h, :h] / h
    a *= 1 - sm(.92, .99, y)
    # the neck is almost black in the video: give it a body that melts into the dark
    half = .27 - .05 * sm(.6, 1, y)
    body = sm(.45, .6, y) * (1 - sm(.74, .985, y)) * (1 - sm(half - .05, half + .03, np.abs(x - .5)))
    a = np.maximum(a, .93 * neck * body)
    rgb = rgb + (np.array([5, 17, 20], np.float32) * (neck * body)[..., None])
    a *= sm(0, .05, x) * (1 - sm(.95, 1, x)) * sm(0, .02, y)
    return rgb, a


def cut_mouth(rgb, a, n):
    top, bot, wf = OPEN[n]
    p = TPL.copy()
    p[:, 1] = top + (p[:, 1] - 118) / (362 - 118) * (bot - top)
    p[:, 0] = 200 + (p[:, 0] - 200) * wf
    m = np.zeros(a.shape, np.uint8)
    cv2.fillPoly(m, [np.round(p * a.shape[0] / 400).astype(np.int32)], 1)
    m = cv2.GaussianBlur(m.astype(np.float32), (0, 0), 3)
    lum = rgb.mean(2)
    cool = rgb[..., 1] - rgb[..., 0]               # teeth are white-cyan, gums pinkish
    teeth = sm(85, 125, lum) * sm(-8, 6, cool)
    return a * (1 - m * (1 - teeth))


def place(rgb, a, cell, scale, src, dark=1.0, off=(0, 0), fade=1.0):
    """Scale about the mouth (src, 0..1) and put it on the anchor."""
    h = a.shape[0]
    k = cell / h * scale
    M = np.array([[k, 0, (ANCHOR[0] + off[0]) * cell - src[0] * h * k],
                  [0, k, (ANCHOR[1] + off[1]) * cell - src[1] * h * k]], np.float32)
    # bleed colour outwards so filtering never picks up black
    al = np.clip(a, 0, 1)[..., None]
    b = cv2.GaussianBlur(rgb * al, (0, 0), 6) / np.maximum(cv2.GaussianBlur(al, (0, 0), 6)[..., None], 1e-3)
    col = rgb * al + b * (1 - al)
    if k < .8:
        s = .3 / k
        col, a = cv2.GaussianBlur(col, (0, 0), s), cv2.GaussianBlur(a, (0, 0), s)
    col = cv2.warpAffine(col, M, (cell, cell), flags=cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE)
    a = cv2.warpAffine(a, M, (cell, cell), flags=cv2.INTER_LINEAR)
    e = 4 * cell // 512
    a[:e] = a[-e:] = 0
    a[:, :e] = a[:, -e:] = 0
    return np.dstack([np.clip(col * dark, 0, 255), np.clip(a * fade, 0, 1) * 255]).astype(np.uint8)


def frames(cell):
    B = .9
    back, front = [], []
    # more frames where the animal changes fastest, so blended frames ghost less
    g8 = [np.asarray(Image.open(W / "f" / f"rise_{n:03d}.png").convert("L").resize((176, 176))).astype(float)
          for n in range(1, 74)]
    c = np.r_[0, np.cumsum([np.abs(q - p).mean() + .6 for p, q in zip(g8, g8[1:])])]
    for i in range(24):
        n = int(round(np.interp(i / 23 * c[-1], c, np.arange(73))))
        u = n / 72
        g = sm(0, 1, u)
        rgb, a = load("rise", 1 + n, neck=sm(.8, 1, u))
        back.append((2.13 * u, place(rgb, a, cell, B, (.5, .53 + .065 * g), fade=min(1, .25 + u * 4))))
    for j, (n, t) in enumerate(zip(SNAP, SNAP_T)):
        rgb, a = load("bite", n, neck=1)
        s = B * (1 + .06 * (j / 7) ** 2)
        back.append((t, place(rgb, a, cell, s, (.5, .595))))
        front.append((t, place(rgb, cut_mouth(rgb, a, n), cell, s, (.5, .595), fade=min(1, (j + 1) / 3))))
    for j in range(24):
        q = j / 23
        rgb, a = load("bite", min(20 + j // 2, 32), neck=1)
        shake = .012 * np.exp(-q * 9)
        sink = sm(.32, 1, q)
        s = B * (1.06 - .05 * sm(0, .2, q) - .5 * sink)
        front.append((DIVE + BITE * q,
                      place(rgb, a, cell, s, (.5, .595), dark=1 - .75 * sink,
                            off=(shake * np.sin(j * 2.6), shake * np.cos(j * 3.1)), fade=1 - sm(.6, 1, q))))
    return back, front


def sample(fr, t, hold_end):
    ts = [f[0] for f in fr]
    if t < ts[0] or (t > ts[-1] and not hold_end):
        return None
    i = min(np.searchsorted(ts, t, side="right") - 1, len(fr) - 1)
    if i == len(fr) - 1:
        return fr[i][1].astype(np.float32)
    f = (t - ts[i]) / (ts[i + 1] - ts[i])
    p, q = (fr[k][1].astype(np.float32) for k in (i, i + 1))
    return p * (1 - f) + q * f


def over(bg, lay, cx, cy, size):
    lay = cv2.resize(lay, (size, size), interpolation=cv2.INTER_AREA)
    x, y = int(cx - ANCHOR[0] * size), int(cy - ANCHOR[1] * size)
    H, Wd = bg.shape[:2]
    x0, y0, x1, y1 = max(x, 0), max(y, 0), min(x + size, Wd), min(y + size, H)
    lay = lay[y0 - y:y1 - y, x0 - x:x1 - x]
    al = lay[..., 3:] / 255
    bg[y0:y1, x0:x1] = bg[y0:y1, x0:x1] * (1 - al) + lay[..., :3] * al


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cell", type=int, default=512)
    a = ap.parse_args()
    out = W / "out"
    out.mkdir(exist_ok=True)
    back, front = frames(a.cell)
    for name, fr in (("back", back), ("front", front)):
        s = np.zeros((4 * a.cell, 8 * a.cell, 4), np.uint8)
        for i, (_, im) in enumerate(fr):
            r, c = divmod(i, 8)
            s[r * a.cell:(r + 1) * a.cell, c * a.cell:(c + 1) * a.cell] = im
        # flatten colour far from the animal so the PNG compresses
        far = cv2.dilate(s[..., 3], np.ones((17, 17))) == 0
        s[far] = (12, 40, 44, 0)
        Image.fromarray(s, "RGBA").save(out / f"{name}_full.png")
        subprocess.run([str(ARTGEN / ".venv/bin/pngquant"), "256", "--speed", "1", "--force",
                        "--output", str(out / f"{name}.png"), str(out / f"{name}_full.png")], check=True)
    man = {"cell_px": a.cell, "columns": 8, "rows": 4, "cell_world": WORLD, "anchor_uv": ANCHOR,
           "anchor_note": "cell position (u right, v down) that sits on deep_center",
           "alpha": "straight", "dive_s": DIVE, "bite_s": BITE,
           "back": {"file": "back.png", "frames": 32, "time_s": [round(t, 4) for t, _ in back],
                    "note": "behind ships; hide from dive_s on, when front is opaque"},
           "front": {"file": "front.png", "frames": 32, "shut_frame": 8, "time_s": [round(t, 4) for t, _ in front],
                     "note": "over ships; nothing before time_s[0]; frames 0-7 have the mouth cut out"}}
    (out / "manifest.json").write_text(json.dumps(man, indent=1) + "\n")

    # preview at the game's timing with a ship sitting in the ring
    ship = np.asarray(Image.open(ARTGEN.parent / "assets/ships_hd/earcr/r08.png").convert("RGBA")).astype(np.float32)
    S = 720
    cy = int(S * .54)
    yy, xx = np.mgrid[:S, :S]
    ring = np.exp(-np.abs(np.hypot(xx - S / 2, yy - cy) - 145) / 2)[..., None] * np.array([40, 200, 220])
    d = (1 - yy / S) ** 2
    water = np.dstack([4 + 6 * d, 16 + 40 * d, 34 + 50 * d]).astype(np.float32)
    sz = ship.shape[0] // 2
    im = cv2.resize(ship, (sz, sz), interpolation=cv2.INTER_AREA)
    vw = cv2.VideoWriter(str(out / "preview.avi"), cv2.VideoWriter_fourcc(*"MJPG"), 32, (S, S))
    stills = []
    for k in range(int(3.6 * 32)):
        t = k / 32
        bg = water.copy()
        if t < DIVE:
            over(bg, sample(back, t, True), S / 2, cy, int(WORLD))
        x, y = S // 2 - sz // 2, cy - sz // 2
        al = im[..., 3:] / 255
        bg[y:y + sz, x:x + sz] = bg[y:y + sz, x:x + sz] * (1 - al) + im[..., :3] * al
        lay = sample(front, t, False)
        if lay is not None:
            over(bg, lay, S / 2, cy, int(WORLD))
        bg += ring * np.clip(1 - (t - DIVE) / .3, 0, 1)
        bg = np.clip(bg, 0, 255).astype(np.uint8)
        vw.write(bg[..., ::-1])
        if k in (20, 45, 62, 70, 73, 75, 77, 78, 79, 80, 88, 98):
            stills.append(cv2.resize(bg, (480, 480), interpolation=cv2.INTER_AREA))
    vw.release()
    rows = [np.hstack(stills[i:i + 4]) for i in range(0, 12, 4)]
    Image.fromarray(np.vstack(rows)).save(out / "stills.png")


main()
