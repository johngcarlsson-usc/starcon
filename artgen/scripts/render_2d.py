"""2D route (CLAUDE.md allows it): for ships a mesh can't represent (lacy
energy lattices, e.g. slypr), make the 64 frames by rotating the cleaned
top-down concept. No GLB.

    .venv/bin/python scripts/render_2d.py <code>

The concept (work/concepts/<code>/rgba.png) is fitted to the original north
frame's opaque bbox, then rotated clockwise 5.625 deg per frame about the
canvas centre, like the game does.
"""

import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))
from shiplib import SCALE, WORK, hd_canvas, hd_dir, original_frame, rotation_frames  # noqa: E402


def main():
    code = sys.argv[1]
    hw, hh = hd_canvas(code)
    frames = rotation_frames(code)
    o = np.asarray(original_frame(code, frames, 0))[:, :, 3] > 127
    ys, xs = np.nonzero(o)
    x0, x1, y0, y1 = xs.min() * SCALE, (xs.max() + 1) * SCALE, ys.min() * SCALE, (ys.max() + 1) * SCALE
    c = Image.open(WORK / "concepts" / code / "rgba.png").convert("RGBA")
    opt = json.loads((WORK.parent / "ship_build.json").read_text()).get(code, {})
    if opt.get("holes"):
        # enclosed white areas are background too (see-through lattice):
        # the matte only removes white that touches the border
        import cv2
        pick0 = (WORK / "concepts" / code / "pick.txt").read_text().strip()
        rgb = np.asarray(Image.open(WORK / "concepts" / code / f"{pick0}.png").convert("RGB")).astype(np.int16)
        white = (255 - rgb).max(axis=2)          # 0 = pure white
        al = np.clip((white - 14) * 12, 0, 255).astype(np.uint8)
        al = cv2.GaussianBlur(al, (3, 3), 0)
        arr = np.asarray(c).copy()
        arr[:, :, 3] = np.minimum(arr[:, :, 3], al)
        grow = int(opt.get("grow", 0))
        if grow:
            # thicken thin strands by `grow` px (at 1024) to match the
            # original's chunkier pixels: colour from the nearest opaque pixel
            m = arr[:, :, 3] > 127
            _, lab = cv2.distanceTransformWithLabels((~m).astype(np.uint8), cv2.DIST_L2, 5,
                                                     labelType=cv2.DIST_LABEL_PIXEL)
            ys_, xs_ = np.nonzero(m)
            idx = np.zeros(lab.max() + 1, np.int64)
            idx[lab[ys_, xs_]] = np.arange(len(ys_))
            near = idx[lab]
            rgbn = arr[:, :, :3][ys_[near], xs_[near]].reshape(arr.shape[0], arr.shape[1], 3)
            arr[:, :, :3] = np.where(m[:, :, None], arr[:, :, :3], rgbn)
            k = 2 * grow + 1
            arr[:, :, 3] = cv2.dilate(arr[:, :, 3], cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (k, k)))
        c = Image.fromarray(arr, "RGBA")
    c = c.crop(c.getchannel("A").point(lambda v: 255 if v > 127 else 0).getbbox())
    SS = 4  # supersample for clean rotation
    big = Image.new("RGBA", (hw * SS, hh * SS), (0, 0, 0, 0))
    big.alpha_composite(c.resize(((x1 - x0) * SS, (y1 - y0) * SS), Image.LANCZOS), (x0 * SS, y0 * SS))
    out = hd_dir(code)
    out.mkdir(parents=True, exist_ok=True)
    for i in range(64):
        f = big.rotate(-i * 360 / 64, resample=Image.BICUBIC).resize((hw, hh), Image.LANCZOS)
        a = np.asarray(f).copy()
        a[a[:, :, 3] < 8] = 0
        Image.fromarray(a, "RGBA").save(out / f"r{i:02}.png")
    pick = (WORK / "concepts" / code / "pick.txt").read_text().strip()
    info = json.loads((WORK / "inputs" / code / "info.json").read_text())
    meta = {"code": code, "frames": 64, "scale": SCALE, "orig_w": info["orig_w"], "orig_h": info["orig_h"],
            "hd_w": hw, "hd_h": hh,
            "source": f"concept: Qwen-Image-Edit Rapid AIO v23 ({pick}); 2D route: concept rotated, no 3D model",
            "notes": "2D route: the hull is a lacy lattice a mesh cannot represent; lighting rotates with the ship"}
    (out / "meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    print(f"{code}: 64 frames by 2D rotation -> {out}")


if __name__ == "__main__":
    main()
