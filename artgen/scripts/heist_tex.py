"""Starbase Vault heist environment textures (owner's request via the game
session, 2026-12-18): top-down, softly lit, greebled capital-ship metal in an
original design. Generated with the same Qwen-Image-Edit model as the ship
concepts, from a flat grey start image, then made seamless.

    ~/miniforge3/envs/comfy/bin/python scripts/heist_tex.py <name> [--seeds 3]

Names: deck, vault_floor, wall, hull. Candidates go to work/heist/<name>/sN.png
(raw) and sN_tile.png (seamless, final size).
"""
import argparse
import shutil
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

sys.path.insert(0, str(Path(__file__).resolve().parent))
from concept import COMFY, graph, run  # noqa: E402

ART = Path(__file__).resolve().parent.parent
WORK = ART / "work" / "heist"

COMMON = ("strict top-down orthographic view straight down, flat texture that fills the whole frame edge to edge, "
          "even soft diffuse lighting, no perspective, no cast shadows, no horizon, no text, no logos, "
          "high-end game texture, crisp detail, original sci-fi design")
SPECS = {
    # name: (generate size, final size, axes to make seamless, prompt)
    "deck": ((1024, 1024), (512, 512), "xy",
             "Seamless tileable texture of a spaceship interior deck floor: dark gunmetal grey metal floor "
             "plates in a regular grid, fine panel lines, recessed vent grilles, small bolts, worn edges, a few "
             "small round inset lights glowing soft cool blue with a gentle halo. " + COMMON),
    "vault_floor": ((1024, 1024), (512, 512), "xy",
                    "Seamless tileable texture of a high-security vault floor on a space station: heavy dark "
                    "armoured steel plates in a regular square grid, thick bevelled seams, thin recessed warm amber "
                    "light strips running along some seams with a soft glow, small square vents, faint brushed "
                    "metal. Only straight lines and squares, no circles or round shapes. " + COMMON),
    "wall": ((2048, 352), (512, 88), "x",
             "A long horizontal strip of a heavily armoured spaceship bulkhead wall seen from directly above: "
             "thick grey armour plates with bevelled edges, a raised central spine, rivets, cable conduits, "
             "small soft orange warning lights spaced along it, repeating segments along its length. " + COMMON),
    "hull": ((1024, 1024), (1024, 1024), "xy",
             "Seamless tileable texture of the outer hull of an enormous capital warship seen from directly "
             "above: light grey heavily greebled armour plates of many sizes, deep trenches, panel lines, tiny "
             "white and red running lights, small domed gun emplacements, antenna clusters, intricate "
             "industrial surface detail. " + COMMON),
}


def seamless(img: Image.Image, axes: str, feather: float = 0.18) -> Image.Image:
    """Offset-and-blend: the half-offset copy covers the wrap seams, the
    original covers the offset copy's own seam in the middle."""
    a = np.asarray(img.convert("RGB")).astype(np.float32)
    h, w = a.shape[:2]
    o = a.copy()
    wy = np.ones(h)
    wx = np.ones(w)
    if "y" in axes:
        o = np.roll(o, h // 2, axis=0)
        t = np.minimum(np.arange(h), np.arange(h)[::-1]) / (feather * h)
        wy = np.clip(t, 0, 1)
    if "x" in axes:
        o = np.roll(o, w // 2, axis=1)
        t = np.minimum(np.arange(w), np.arange(w)[::-1]) / (feather * w)
        wx = np.clip(t, 0, 1)
    m = (wy[:, None] * wx[None, :])
    m = m * m * (3 - 2 * m)
    out = a * m[..., None] + o * (1 - m[..., None])
    return Image.fromarray(out.clip(0, 255).astype(np.uint8))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("name", choices=sorted(SPECS))
    ap.add_argument("--seeds", type=int, default=3)
    ap.add_argument("--seed", type=int, default=1)
    a = ap.parse_args()
    gen, final, axes, prompt = SPECS[a.name]
    out = WORK / a.name
    out.mkdir(parents=True, exist_ok=True)
    # flat mid-grey start image with faint noise (the edit model needs an input)
    rng = np.random.default_rng(0)
    base = (110 + rng.normal(0, 6, (gen[1], gen[0], 1))).clip(0, 255).repeat(3, 2).astype(np.uint8)
    start = f"heist_start_{gen[0]}x{gen[1]}.png"
    Image.fromarray(base).save(COMFY / "input" / start)
    for s in range(a.seed, a.seed + a.seeds):
        res = run(graph(start, prompt, "Qwen-Rapid-AIO-NSFW-v23.safetensors", s))
        raw = Image.open(res).convert("RGB")
        raw.save(out / f"s{s}.png")
        tile = seamless(raw.resize(gen, Image.LANCZOS), axes).resize(final, Image.LANCZOS)
        tile = tile.filter(ImageFilter.UnsharpMask(radius=1.2, percent=40, threshold=2))
        tile.save(out / f"s{s}_tile.png")
        print(f"{a.name} s{s} -> {out / f's{s}_tile.png'}", flush=True)


if __name__ == "__main__":
    main()
