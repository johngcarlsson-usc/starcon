"""Starbase Vault fitted outer hull (owner's request via the game session,
2026-12-24). One composition around the heist interior:

  1. layout: an exact shaded mock-up of the hull in world coordinates
     (wedge prow, cut-out interior, spine, towers, trenches, turret pads);
  2. base:   Qwen-Image-Edit repaints the mock-up as a greebled warship hull
     at ~1.6 MP, keeping the layout;
  3. refine: upscale to 2 px per world unit, then re-detail in overlapping
     1024 px tiles (low denoise) and feather them back together;
  4. cut:    alpha from the exact outline (interior and conduit transparent),
     a soft bevel at the edges, split into tiles of 4096 px or less.

    ~/miniforge3/envs/comfy/bin/python artgen/scripts/heist_hull.py layout|base|refine|cut [--seed N]
Work files go to artgen/work/heist/hull_fit/; output to assets/heist/hull/.
"""
import argparse
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

sys.path.insert(0, str(Path(__file__).resolve().parent))
from concept import COMFY, run  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
WORK = ROOT / "artgen" / "work" / "heist" / "hull_fit"
OUT = ROOT / "assets" / "heist" / "hull"
CKPT = "Qwen-Rapid-AIO-NSFW-v23.safetensors"

# world bounds of the hull image (units); 2 px per unit
X0, X1, Y0, Y1 = -1250, 1250, 170, 1710
S = 2
W, H = (X1 - X0) * S, (Y1 - Y0) * S          # 5000 x 3080


def px(x, y, s=S):
    return ((x - X0) * s, (Y1 - y) * s)


# hull outline (world units, +y north): flanks down to the south wall's outer
# face, a long stepped wedge to the north
OUTLINE = [(-1250, 178), (-900, 178), (-900, 1100), (900, 1100), (900, 178), (1250, 178),
           (1250, 760), (1190, 820), (1190, 1040), (1060, 1180), (760, 1420), (420, 1640),
           (150, 1700), (-150, 1700), (-420, 1640), (-760, 1420), (-1060, 1180), (-1190, 1040),
           (-1190, 820), (-1250, 760)]


def outline_mask(s=S, aa=4):
    """Anti-aliased hull mask at scale s (1 inside the hull)."""
    big = Image.new("L", ((X1 - X0) * s * aa, (Y1 - Y0) * s * aa), 0)
    d = ImageDraw.Draw(big)
    d.polygon([px(x, y, s * aa) for x, y in OUTLINE], fill=255)
    return big.resize(((X1 - X0) * s, (Y1 - Y0) * s), Image.LANCZOS)


def layout(s=1, fill=False):
    """Shaded mock-up the model repaints: tones read as height (light = high).
    fill=True paints hull plating everywhere (outside and the interior too):
    the exact outline comes from the cut, not from the model."""
    im = Image.new("RGB", ((X1 - X0) * s, (Y1 - Y0) * s), (112, 114, 118) if fill else (6, 7, 10))
    d = ImageDraw.Draw(im)
    P = lambda pts: [px(x, y, s) for x, y in pts]  # noqa: E731
    d.polygon(P(OUTLINE), fill=(118, 120, 124))
    # interior cut-out: dark (it will be transparent; a dark pit tells the
    # model the hull has an open deck there, and its rim gets a wall)
    if not fill:
        d.rectangle([*px(-900, 1100, s), *px(900, 170, s)], fill=(6, 7, 10))
    # raised central spine running up the prow
    d.polygon(P([(-110, 1100), (110, 1100), (70, 1690), (-70, 1690)]), fill=(158, 160, 164))
    # command tower pair on the spine (original layout: twin offset blocks)
    for cx in (-1, 1):
        d.rounded_rectangle([*px(cx * 40 - 55, 1420, s), *px(cx * 40 + 55, 1300, s)][::1]
                            if cx < 0 else [*px(cx * 40 - 55, 1520, s), *px(cx * 40 + 55, 1420, s)],
                            radius=14 * s, fill=(190, 192, 196))
    # armoured flank plates and deep trenches
    for sx in (-1, 1):
        x_in, x_out = 900 * sx, 1190 * sx
        d.polygon(P([(x_in, 200), (sx * 1240, 200), (sx * 1240, 750), (sx * 1180, 810),
                     (sx * 1180, 1030), (x_in, 1030)]), fill=(132, 134, 138))
        for xt in (1010, 1120):
            d.rectangle([*px(sx * xt - 9, 1000, s), *px(sx * xt + 9, 230, s)][::1]
                        if sx > 0 else [*px(-xt - 9, 1000, s), *px(-xt + 9, 230, s)], fill=(40, 42, 46))
        # diagonal trench along each prow edge
        d.line([px(sx * 980, 1150, s), px(sx * 300, 1600, s)], fill=(40, 42, 46), width=18 * s)
        d.line([px(sx * 760, 1180, s), px(sx * 200, 1560, s)], fill=(150, 152, 156), width=40 * s)
        # turret pads along the flanks and prow
        for (tx, ty) in [(1060, 300), (1060, 520), (1060, 760), (1150, 940), (1000, 1200),
                         (820, 1330), (620, 1460), (420, 1580), (560, 1200), (380, 1320)]:
            cx, cy = px(sx * tx, ty, s)
            r = 20 * s
            d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(176, 178, 182))
            d.ellipse([cx - r // 2, cy - r // 2, cx + r // 2, cy + r // 2], fill=(90, 92, 96))
    # wide armoured band behind the vault's north wall
    d.rectangle([*px(-880, 1180, s), *px(880, 1120, s)], fill=(104, 106, 110))
    return im


def g_base(img, prompt, seed, steps=6):
    neg = "blurry, low quality, text, watermark, perspective, horizon, planet, stars, grey background"
    return {
        "1": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": CKPT}},
        "2": {"class_type": "LoadImage", "inputs": {"image": img}},
        "4": {"class_type": "TextEncodeQwenImageEditPlus",
              "inputs": {"clip": ["1", 1], "prompt": prompt, "vae": ["1", 2], "image1": ["2", 0]}},
        "5": {"class_type": "TextEncodeQwenImageEditPlus",
              "inputs": {"clip": ["1", 1], "prompt": neg, "vae": ["1", 2], "image1": ["2", 0]}},
        "6": {"class_type": "VAEEncode", "inputs": {"pixels": ["2", 0], "vae": ["1", 2]}},
        "7": {"class_type": "KSampler",
              "inputs": {"model": ["1", 0], "positive": ["4", 0], "negative": ["5", 0],
                         "latent_image": ["6", 0], "seed": seed, "steps": steps, "cfg": 1.0,
                         "sampler_name": "euler", "scheduler": "simple", "denoise": 1.0}},
        "8": {"class_type": "VAEDecode", "inputs": {"samples": ["7", 0], "vae": ["1", 2]}},
        "9": {"class_type": "SaveImage", "inputs": {"images": ["8", 0], "filename_prefix": "heist_hull"}},
    }


def g_refine(img, prompt, seed, denoise):
    g = g_base(img, prompt, seed, steps=8)
    g["7"]["inputs"]["denoise"] = denoise
    return g


BASE_PROMPT = (
    "Redraw this layout as one section of the top of an enormous original sci-fi capital warship seen from directly above, "
    "strict top-down orthographic view. Keep every shape, edge and position of the layout exactly: the "
    "light grey area is the hull, lighter tones are raised, the dark stripes are deep trenches, the round "
    "pads are turbolaser turret emplacements with twin barrels, the bright blocks are command towers, the "
    "dark rectangle is an open hangar pit with an armoured rim. Light grey armour plates of many sizes, "
    "dense greebles, panel lines, vents, antenna clusters, tiny white and red running lights, soft ambient "
    "occlusion and soft shadows. Pure black empty space around the hull. High-end game art.")
TEX_PROMPT = (
    "Repaint this as the armoured top surface of an enormous sci-fi capital warship, seen from directly above, "
    "strict top-down orthographic view, filling the whole frame edge to edge. Keep the layout: lighter bands "
    "are raised armour, dark stripes are deep trenches, round pads are turbolaser turret emplacements with "
    "twin barrels, bright blocks are tall command towers. Light grey armour plates of many sizes, dense "
    "greebles, panel lines, vents, antenna clusters, tiny white and red running lights, soft ambient "
    "occlusion and soft shadows. High-end game art.")
REFINE_PROMPT = (
    "Sharpen and add fine detail to this top-down view of a sci-fi capital warship hull: crisp armour "
    "panel lines, small greebles, vents, rivets, tiny white and red running lights, soft shadows. Keep "
    "every shape, colour and position exactly the same. Strict top-down orthographic view.")


# generated sections (world box x0, y0, x1, y1; generation size)
REGIONS = {
    "prow": ((-1250, 1000, 1250, 1710), (1920, 544)),
    "flank": ((-1250, 170, -890, 1180), (480, 1344)),
}


def tiles(n, size, ov):
    step = size - ov
    k = max(1, int(np.ceil((n - ov) / step)))
    return [min(i * step, n - size) for i in range(k)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["layout", "base", "refine", "cut", "prow", "flank", "compose", "surface", "start"])
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--seeds", type=int, default=1)
    ap.add_argument("--denoise", type=float, default=0.38)
    ap.add_argument("--prow", type=int, default=1)
    ap.add_argument("--src", default="start.png")
    ap.add_argument("--only", default="", help="test: comma list of tile x:y")
    ap.add_argument("--flank", type=int, default=1)
    a = ap.parse_args()
    WORK.mkdir(parents=True, exist_ok=True)
    if a.step == "layout":
        layout(1).save(WORK / "layout_1x.png")
        print(WORK / "layout_1x.png")
    elif a.step == "base":
        lay = layout(1).resize((1600, 992), Image.LANCZOS)    # 2500x1540 units -> ~0.64 px/unit
        lay.save(COMFY / "input" / "heist_hull_layout.png")
        for s in range(a.seed, a.seed + a.seeds):
            r = Image.open(run(g_base("heist_hull_layout.png", BASE_PROMPT, s))).convert("RGB")
            r.save(WORK / f"base_s{s}.png")
            print(WORK / f"base_s{s}.png", flush=True)
    elif a.step == "start":
        # layout heights x tiled greeble texture, at full 2x size
        lay = np.asarray(layout(S, fill=True)).astype(np.float32).mean(axis=2)
        tex = Image.open(ROOT / "artgen/work/heist/hull/s2_tile.png").convert("L")
        tex = np.asarray(tex).astype(np.float32)
        tex = (tex - tex.mean()) / tex.std()
        th, tw = tex.shape
        big = np.tile(tex, (H // th + 1, W // tw + 1))[:H, :W]
        lum = lay * (1 + 0.22 * big)
        dark = lay < 60                      # trenches: keep them deep and dark
        lum[dark] = lay[dark] * (1 + 0.1 * big[dark])
        rgb = np.stack([lum * 0.98, lum * 1.0, lum * 1.03], -1).clip(0, 255).astype(np.uint8)
        Image.fromarray(rgb).save(WORK / "start.png")
        print(WORK / "start.png")
    elif a.step == "surface":
        lay = layout(1, fill=True).resize((1600, 992), Image.LANCZOS)
        lay.save(COMFY / "input" / "heist_hull_fill.png")
        for s_ in range(a.seed, a.seed + a.seeds):
            g = g_base("heist_hull_fill.png", TEX_PROMPT, s_, steps=8)
            g["7"]["inputs"]["denoise"] = a.denoise
            r = Image.open(run(g)).convert("RGB")
            r.save(WORK / f"base_s{s_}.png")
            print(WORK / f"base_s{s_}.png", flush=True)
    elif a.step in ("prow", "flank"):
        lay = layout(1)
        box, gen = REGIONS[a.step]
        crop = lay.crop((box[0] - X0, Y1 - box[3], box[2] - X0, Y1 - box[1]))
        crop.resize(gen, Image.LANCZOS).save(COMFY / "input" / f"heist_{a.step}.png")
        crop.save(WORK / f"{a.step}_layout.png")
        for s_ in range(a.seed, a.seed + a.seeds):
            r = Image.open(run(g_base(f"heist_{a.step}.png", BASE_PROMPT, s_))).convert("RGB")
            r.save(WORK / f"{a.step}_s{s_}.png")
            print(WORK / f"{a.step}_s{s_}.png", flush=True)
    elif a.step == "compose":
        canvas = np.zeros((H, W, 3), np.float32)
        (fx0, fy0, fx1, fy1), _ = REGIONS["flank"]
        fl = Image.open(WORK / f"flank_s{a.flank}.png").convert("RGB")
        fl = fl.resize(((fx1 - fx0) * S, (fy1 - fy0) * S), Image.LANCZOS)
        pr = Image.open(WORK / f"prow_s{a.prow}.png").convert("RGB")
        (px0, py0, px1, py1), _ = REGIONS["prow"]
        pr = pr.resize(((px1 - px0) * S, (py1 - py0) * S), Image.LANCZOS)
        # match the flank's tone to the prow (per-channel mean/std inside the hull)
        fa = np.asarray(fl).astype(np.float32)
        pa = np.asarray(pr).astype(np.float32)
        fm, pm = fa.mean(axis=2) > 40, pa.mean(axis=2) > 40
        for c in range(3):
            f, p_ = fa[..., c][fm], pa[..., c][pm]
            fa[..., c] = (fa[..., c] - f.mean()) / (f.std() + 1e-6) * p_.std() + p_.mean()
        fa = fa.clip(0, 255)
        ox, oy = (fx0 - X0) * S, (Y1 - fy1) * S
        canvas[oy:oy + fa.shape[0], ox:ox + fa.shape[1]] = fa
        canvas[oy:oy + fa.shape[0], W - ox - fa.shape[1]:W - ox] = fa[:, ::-1]
        # prow over the flanks, feathered between y 1040 and 1140
        ys = Y1 - (np.arange(pa.shape[0]) / S)
        wy = np.clip((ys - 1040) / 100.0, 0, 1)
        wy = wy * wy * (3 - 2 * wy)
        ox, oy = (px0 - X0) * S, (Y1 - py1) * S
        reg = canvas[oy:oy + pa.shape[0], ox:ox + pa.shape[1]]
        canvas[oy:oy + pa.shape[0], ox:ox + pa.shape[1]] = pa * wy[:, None, None] + reg * (1 - wy[:, None, None])
        Image.fromarray(canvas.clip(0, 255).astype(np.uint8)).save(WORK / "base_s0.png")
        Image.fromarray(canvas.clip(0, 255).astype(np.uint8)).resize((W // 4, H // 4)).save(WORK / "compose_preview.png")
        print(WORK / "base_s0.png")
    elif a.step == "refine":
        base = Image.open(WORK / a.src).convert("RGB").resize((W, H), Image.LANCZOS)
        acc = np.zeros((H, W, 3), np.float32)
        wsum = np.zeros((H, W, 1), np.float32)
        T, OV = 1024, 192
        ramp = np.minimum(np.arange(T), np.arange(T)[::-1]).astype(np.float32)
        ramp = np.clip(ramp / OV, 0.02, 1.0)
        wt = (ramp[:, None] * ramp[None, :])[..., None]
        mask = np.asarray(outline_mask().filter(ImageFilter.MaxFilter(65)))
        for y in tiles(H, T, OV):
            for x in tiles(W, T, OV):
                crop = base.crop((x, y, x + T, y + T))
                if a.only and f"{x}:{y}" not in a.only.split(","):
                    continue
                if mask[y:y + T, x:x + T].max() == 0:      # empty space: keep as is
                    out = np.asarray(crop).astype(np.float32)
                else:
                    crop.save(COMFY / "input" / "heist_hull_tile.png")
                    r = Image.open(run(g_refine("heist_hull_tile.png", TEX_PROMPT, a.seed, a.denoise)))
                    if a.only:
                        r.save(WORK / f"test_{x}_{y}_d{int(a.denoise*100)}.png")
                    out = np.asarray(r.convert("RGB").resize((T, T), Image.LANCZOS)).astype(np.float32)
                acc[y:y + T, x:x + T] += out * wt
                wsum[y:y + T, x:x + T] += wt
                print(f"tile {x},{y}", flush=True)
        Image.fromarray((acc / wsum).clip(0, 255).astype(np.uint8)).save(WORK / f"refined_s{a.seed}.png")
        print(WORK / f"refined_s{a.seed}.png")
    elif a.step == "cut":
        OUT.mkdir(parents=True, exist_ok=True)
        rgb = Image.open(WORK / f"refined_s{a.seed}.png").convert("RGB")
        m = outline_mask()
        # soft dark bevel along every hull edge (outer and the deck cut-out)
        inner = np.asarray(m.filter(ImageFilter.MinFilter(9)).filter(ImageFilter.GaussianBlur(10))) / 255.0
        a_rgb = np.asarray(rgb).astype(np.float32) * (0.55 + 0.45 * inner[..., None])
        rgba = np.dstack([a_rgb.clip(0, 255).astype(np.uint8), np.asarray(m)])
        full = Image.fromarray(rgba, "RGBA")
        man = {"scale": "2 px per world unit", "world_bounds": [X0, Y0, X1, Y1], "tiles": []}
        half = W // 2
        for i, (xa, xb) in enumerate(((0, half), (half, W))):
            name = f"hull_{'w' if i == 0 else 'e'}.png"
            full.crop((xa, 0, xb, H)).save(OUT / name, optimize=True)
            man["tiles"].append({"file": f"hull/{name}", "px": [xb - xa, H],
                                 "world_bounds": [X0 + xa / S, Y0, X0 + xb / S, Y1],
                                 "anchor": "top-left pixel = (min x, max y) of world_bounds"})
        json.dump(man, open(OUT / "hull.json", "w"), indent=1)
        full.resize((W // 4, H // 4), Image.LANCZOS).save(WORK / f"preview_s{a.seed}.png")
        print(OUT, man)


if __name__ == "__main__":
    main()
