"""Concept images: redraw a ship's north reference sprite as a clean HD
top-down render with Qwen-Image-Edit (Rapid AIO) through a running ComfyUI.

    python scripts/concept.py <code> [--mode A|B] [--seeds 4] [--seed 1]
                             [--extra "prompt text"] [--ckpt ...]

Ship-specific feature hints live in artgen/ship_prompts.json ({code: text});
--extra overrides them.

Writes work/concepts/<code>/s<seed>.png (square, 1024 px, plain background)
plus prep.png (the sprite as fed to the model) and prompt.txt.
Mode defaults to the one in work/triage.json.
"""

import argparse
import json
import shutil
import time
import urllib.request
import uuid
from pathlib import Path

from PIL import Image

ARTGEN = Path(__file__).resolve().parent.parent
WORK = ARTGEN / "work"
API = "http://127.0.0.1:8188"
COMFY = Path.home() / "ComfyUI"
SIZE = 1024
BG = (255, 255, 255)

STYLE = ("high-end 3D render of a spaceship model, viewed from directly above, "
         "strict top-down orthographic view with the nose pointing up, "
         "crisp hard-surface detail, fine panel lines, subtle metal wear, "
         "soft even studio lighting from all sides with no cast shadow, "
         "isolated on a plain pure white background, no text, no frame")

PROMPT_A = ("Redraw this low-resolution pixel-art spaceship sprite as a {style}. "
            "This is a faithful remaster: keep exactly the same outline, proportions, "
            "parts and their positions, and exactly the same colours as the sprite. "
            "Do not add or remove parts, only add resolution and fine detail. "
            "The sprite is pixelated: the result must have smooth, clean, straight or "
            "curved edges with no visible pixel stair-steps anywhere. "
            "The ship is the '{name}'.")

PROMPT_B = ("Turn this crude placeholder spaceship sprite into a properly designed "
            "spaceship: a {style}. The outline must match the sprite exactly: the same "
            "width, height and contour, including every notch, gap and hole; add nothing "
            "outside the sprite's outline (no extra nose, wings or fins) and leave nothing "
            "out. Keep the same "
            "colour scheme, and keep every feature where it is (wings, engines, weapons, "
            "pods, struts, antennae, tail modules); every coloured shape in the sprite must "
            "still be visible as a part of the ship, in its own colour. Interpret flat colour areas as real armour plates, hull sections, "
            "cockpits, engines and weapon mounts. The sprite is pixelated: every edge, "
            "including the borders between colour areas, must be smooth and clean with no "
            "pixel stair-steps. The ship is the '{name}'{desc}.")


def prep(code: str, smooth: bool = True, median: bool = False) -> Image.Image:
    """The north sprite on a white square, SIZE px. With smooth (default) the
    pixel staircase is removed before the model sees it: colours are upscaled
    smoothly (after filling transparent pixels with the nearest hull colour,
    so no white bleeds in) and the outline is rebuilt from a blurred,
    re-thresholded alpha. Qwen otherwise copies the stair-steps faithfully."""
    import cv2
    import numpy as np
    name = "north_x1.png" if smooth else "north_x4.png"
    src = Image.open(WORK / "inputs" / code / name).convert("RGBA")
    src = src.crop(src.getbbox())
    # ship_build.json "concept_rot": degrees CCW to turn a sideways sprite
    # nose-up for the concept model (Qwen redraws sideways ships as vertical
    # rockets: samat). build_model's orientation search turns the mesh back.
    build = json.loads((ARTGEN / "ship_build.json").read_text())
    rot = build.get(code, {}).get("concept_rot", 0)
    if rot:
        src = src.rotate(rot, expand=True)
    side = int(max(src.size) * 1.25) + 2
    canvas = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    canvas.alpha_composite(src, ((side - src.width) // 2, (side - src.height) // 2))
    if not smooth:
        k = max(1, SIZE // side)
        big = canvas.resize((side * k, side * k), Image.NEAREST)
        flat = Image.new("RGBA", big.size, BG + (255,))
        flat.alpha_composite(big)
        return flat.resize((SIZE, SIZE), Image.LANCZOS).convert("RGB")
    arr = np.asarray(canvas).copy()
    fg = arr[:, :, 3] > 127
    _, lab = cv2.distanceTransformWithLabels((~fg).astype(np.uint8), cv2.DIST_L2, 5,
                                             labelType=cv2.DIST_LABEL_PIXEL)
    ys, xs = np.nonzero(fg)
    idx = np.zeros(lab.max() + 1, np.int64)
    idx[lab[ys, xs]] = np.arange(len(ys))
    near = idx[lab]
    rgb = arr[:, :, :3][ys[near], xs[near]].reshape(side, side, 3)
    rgb[fg] = arr[:, :, :3][fg]
    rgb_big = cv2.resize(rgb, (SIZE, SIZE), interpolation=cv2.INTER_CUBIC)
    if median:
        # round the staircases between colour areas too (placeholder art only:
        # it would eat fine detail on good Mode A sprites)
        kk = int(1.6 * SIZE / side) | 1
        rgb_big = cv2.medianBlur(cv2.medianBlur(rgb_big, min(kk, 255)), min(kk, 255))
    a = cv2.resize(fg.astype(np.float32), (SIZE, SIZE), interpolation=cv2.INTER_LINEAR)
    k = SIZE / side
    a = cv2.GaussianBlur(a, (0, 0), sigmaX=0.9 * k)
    a = np.clip((a - 0.5) * 6 + 0.5, 0, 1)[:, :, None]  # crisp but smooth edge
    out = rgb_big * a + np.array(BG, np.float32) * (1 - a)
    return Image.fromarray(out.clip(0, 255).astype(np.uint8), "RGB")


def graph(img: str, prompt: str, ckpt: str, seed: int, ref: str = "") -> dict:
    neg = "blurry, low quality, pixelated, jpeg artifacts, text, watermark, perspective view, shadow"
    g = {
        "1": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": ckpt}},
        "2": {"class_type": "LoadImage", "inputs": {"image": img}},
        "4": {"class_type": "TextEncodeQwenImageEditPlus",
              "inputs": {"clip": ["1", 1], "prompt": prompt, "vae": ["1", 2], "image1": ["2", 0]}},
        "5": {"class_type": "TextEncodeQwenImageEditPlus",
              "inputs": {"clip": ["1", 1], "prompt": neg, "vae": ["1", 2], "image1": ["2", 0]}},
        "6": {"class_type": "VAEEncode", "inputs": {"pixels": ["2", 0], "vae": ["1", 2]}},
        "7": {"class_type": "KSampler",
              "inputs": {"model": ["1", 0], "positive": ["4", 0], "negative": ["5", 0],
                         "latent_image": ["6", 0], "seed": seed, "steps": 4, "cfg": 1.0,
                         "sampler_name": "euler", "scheduler": "simple", "denoise": 1.0}},
        "8": {"class_type": "VAEDecode", "inputs": {"samples": ["7", 0], "vae": ["1", 2]}},
        "9": {"class_type": "SaveImage", "inputs": {"images": ["8", 0], "filename_prefix": "artgen_concept"}},
    }
    if ref:  # style reference as image2 (same faction's ship): look, not layout
        g["3"] = {"class_type": "LoadImage", "inputs": {"image": ref}}
        g["4"]["inputs"]["image2"] = ["3", 0]
        g["5"]["inputs"]["image2"] = ["3", 0]
    return g


def run(wf: dict) -> Path:
    body = json.dumps({"prompt": wf, "client_id": str(uuid.uuid4())}).encode()
    pid = json.loads(urllib.request.urlopen(urllib.request.Request(
        f"{API}/prompt", body, {"Content-Type": "application/json"})).read())["prompt_id"]
    while True:
        h = json.loads(urllib.request.urlopen(f"{API}/history/{pid}").read())
        if pid in h:
            st = h[pid].get("status", {})
            if st.get("status_str") == "error":
                raise SystemExit(f"ComfyUI error: {st}")
            for out in h[pid]["outputs"].values():
                for im in out.get("images", []):
                    return COMFY / "output" / im.get("subfolder", "") / im["filename"]
        time.sleep(1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("code")
    ap.add_argument("--mode")
    ap.add_argument("--seeds", type=int, default=4)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--extra", default="")
    ap.add_argument("--ckpt", default="Qwen-Rapid-AIO-NSFW-v23.safetensors")
    a = ap.parse_args()
    info = json.loads((WORK / "inputs" / a.code / "info.json").read_text())
    ships = json.loads((WORK / "triage.json").read_text())["ships"]
    tri = ships.get(a.code) or ships.get(a.code.split("@")[0], {})  # a part takes its ship's mode
    mode = a.mode or tri.get("mode", "A")
    desc = " ".join(info.get("description", "").split())[:300]
    tmpl = PROMPT_A if mode == "A" else PROMPT_B
    prompt = tmpl.format(style=STYLE, name=info["name"], desc=f" ({desc})" if desc else "")
    if info.get("part"):
        prompt += (f" Note: this sprite is not a whole ship but one piece of it, the {info['role']}; "
                   "render just this piece on its own, same outline and colours.")
    hints = json.loads((ARTGEN / "ship_prompts.json").read_text()) if (ARTGEN / "ship_prompts.json").exists() else {}
    extra = a.extra or hints.get(a.code, "")
    if extra:
        prompt += " " + extra
    out = WORK / "concepts" / a.code
    out.mkdir(parents=True, exist_ok=True)
    p = prep(a.code, median=(mode == "B"))
    p.save(out / "prep.png")
    name = f"artgen_{a.code}.png"
    p.save(COMFY / "input" / name)
    (out / "prompt.txt").write_text(f"mode {mode}\nckpt {a.ckpt}\n{prompt}\n")
    # ship_build.json "style_ref": another ship's picked concept, passed as a
    # second image so a variant matches its sibling's look (earc2 is an
    # upgraded earcr). Layout still comes from this ship's own sprite.
    ref = ""
    build = json.loads((ARTGEN / "ship_build.json").read_text()).get(a.code, {})
    if build.get("style_ref"):
        rc = build["style_ref"]
        pick = (WORK / "concepts" / rc / "pick.txt").read_text().split()[0]
        ref = f"artgen_ref_{rc}.png"
        Image.open(WORK / "concepts" / rc / f"{pick}.png").convert("RGB").save(COMFY / "input" / ref)
        prompt += (" Redraw image 1 only: its outline, parts, part sizes and positions are the "
                   "authority and must not change. Image 2 is only a material and finish sample "
                   "from the same faction: copy its paint colour, metal finish and the style of "
                   "its canopy glass and accent bands onto image 1's parts. Do NOT copy image 2's "
                   "shape, layout or parts.")
        (out / "prompt.txt").write_text(f"mode {mode}\nckpt {a.ckpt}\nstyle_ref {rc}\n{prompt}\n")
    for s in range(a.seed, a.seed + a.seeds):
        t = time.time()
        res = run(graph(name, prompt, a.ckpt, s, ref))
        shutil.copy(res, out / f"s{s}.png")
        print(f"{a.code} seed {s}: {out / f's{s}.png'} ({time.time() - t:.0f}s)", flush=True)


if __name__ == "__main__":
    main()
