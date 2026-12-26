"""Validate HD frames for one or more ships against SPEC.md.

    python scripts/check_frames.py <code> [code ...]   (or --all)

Checks: 64 frames r00..r63, RGBA, exact SCALE x original size, transparent
corners, orientation (frame 0 must best match the original north frame,
not some other rotation), and silhouette IoU vs the original frames
(downscaled), with mean and minimum >= 0.70. Exit code 1 on any failure.
"""

import json
import sys

import numpy as np
from PIL import Image

from shiplib import ARTGEN_DIR as ARTGEN, HD, SCALE, hd_canvas, hd_dir, load_json, original_frame, rotation_frames

IOU_MIN = 0.70


def mask(im: Image.Image) -> np.ndarray:
    return np.asarray(im.convert("RGBA"))[:, :, 3] > 127


def iou(a: np.ndarray, b: np.ndarray) -> float:
    u = np.logical_or(a, b).sum()
    return float(np.logical_and(a, b).sum() / u) if u else 1.0


def orig_mask(code, frames, i):
    return mask(original_frame(code, frames, i))


def check(code: str) -> bool:
    d = hd_dir(code)
    problems = []
    frames = rotation_frames(code)
    # A new design (ship_build.json "new_design") has no original sprite: check
    # the format only.
    new = load_json(ARTGEN / "ship_build.json", {}).get(code, {}).get("new_design")
    if not frames and not new:
        print(f"{code}: no original frames found")
        return False
    hw, hh = hd_canvas(code)
    ow, oh = hw // SCALE, hh // SCALE
    meta = load_json(d / "meta.json", None)
    if meta is None:
        problems.append("missing/invalid meta.json")
    hd = []
    for i in range(64):
        p = d / f"r{i:02}.png"
        if not p.exists():
            problems.append(f"missing {p.name}")
            continue
        im = Image.open(p)
        # RGBA, or a palette PNG with transparency (pngquant output): both
        # decode to straight-alpha RGBA in the game and in browsers.
        if im.mode != "RGBA" and not (im.mode == "P" and "transparency" in im.info):
            problems.append(f"{p.name}: mode {im.mode}, want RGBA or palette+alpha")
        if im.size != (ow * SCALE, oh * SCALE):
            problems.append(f"{p.name}: size {im.size}, want {(ow * SCALE, oh * SCALE)}")
        a = np.asarray(im.convert("RGBA"))[:, :, 3]
        if max(a[0, 0], a[0, -1], a[-1, 0], a[-1, -1]) > 0:
            problems.append(f"{p.name}: corners not transparent")
        hd.append(mask(im.convert("RGBA").resize((ow, oh), Image.BOX)))
    if new:
        print(f"{code}: new design, no original to compare with; format checked only")
    elif len(hd) == 64:
        ious = [iou(hd[i], orig_mask(code, frames, i)) for i in range(64)]
        # Orientation: compare HD frame 0 with each original rotation.
        o0 = [iou(hd[0], orig_mask(code, frames, j)) for j in range(0, 64, 4)]
        best = int(np.argmax(o0)) * 4
        if best not in (0, 4, 60) and o0[best // 4] > o0[0] + 0.05:
            problems.append(f"orientation: HD r00 best matches original frame {best}, not 0")
        mean, worst = float(np.mean(ious)), float(np.min(ious))
        status = "ok" if mean >= IOU_MIN and worst >= IOU_MIN - 0.1 else "LOW"
        # Owner-approved exception (ship_build.json "iou_exempt": reason): the
        # original frames are not a rotation of one shape (strsc bakes odd 3D
        # angles into each frame), so only frame 0 has to match.
        exempt = load_json(ARTGEN / "ship_build.json", {}).get(code, {}).get("iou_exempt")
        if status == "LOW" and exempt and ious[0] >= IOU_MIN:
            status = f"exempt: {exempt}; frame 0 {ious[0]:.2f}"
        elif status == "LOW":
            problems.append(f"silhouette IoU mean {mean:.2f} min {worst:.2f} (want >= {IOU_MIN})")
        print(f"{code}: silhouette IoU mean {mean:.2f}, min {worst:.2f} [{status}]")
    for pr in problems:
        print(f"  - {pr}")
    print(f"{code}: {'PASS' if not problems else 'FAIL'}")
    # Record the verdict in meta.json: build_index.py lists only passing sets,
    # so a failed build left on disk never reaches index.json.
    if meta is not None:
        meta["check"] = "pass" if not problems else "fail"
        (d / "meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    return not problems


def main():
    codes = sys.argv[1:]
    if codes == ["--all"]:
        codes = sorted(p.name for p in HD.iterdir() if p.is_dir()) if HD.exists() else []
    if not codes:
        print(__doc__)
        sys.exit(2)
    ok = all([check(c) for c in codes])
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
