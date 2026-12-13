# HD ship art: output format (the contract with the game)

For each ship `<code>` (for example `earcr`, `aktgu`; the folder names under
`assets/ships/`):

```
assets/ships_hd/<code>/
  r00.png … r63.png   64 rotation frames
  meta.json
assets/ships_hd/index.json   codes that have HD art, plus their extra sets (build_index.py)
```

## Frames

- **64 frames.** `r00` has the nose pointing straight up (north). Each next
  frame is rotated 5.625° **clockwise**, as seen on screen, so `r16`
  points east (right), `r32` south, `r48` west. This is the order the game
  uses (`swap_rotation_frame` in `src/ship.rs` picks `idx = -angle/TAU*64`)
  and the order of the original `ship_sNN` sprites. (An earlier version of
  this file said counter-clockwise; that contradicted the game.)
- **Size: exactly `hd_w`×`hd_h` from `work/inputs/<code>/info.json`.**
  - For ships with 64 original frames, that is 2× the original canvas
    (W×H becomes 2W×2H). The factor is `scale` in `meta.json` (currently
    2; set once as `SCALE` in `scripts/shiplib.py`).
  - For single-sprite ships (the game used to rotate one image), it is a
    square canvas big enough for the hull at any angle.

  The pivot is always the canvas centre. The game draws HD frames at
  1/`scale` (0.5), so 1 HD pixel = 1/2 original pixel and the ship keeps its
  in-game size and collision shape.
- Frames are palette-quantized PNGs (pngquant, see `artgen/NOTES.md`):
  they decode as normal RGBA with straight alpha.
- RGBA PNG with a transparent background, straight (non-premultiplied)
  alpha, no drop shadow outside the hull. Engine glow is fine, but keep it
  dim: the game composites its own effects.
- The **silhouette** (alpha > 0.5), downscaled to the original size, should
  overlap the original frame's silhouette with IoU ≥ 0.70, measured by
  `check_frames.py`. Small details can change; the overall shape and size
  must not.
- Lighting: a fixed light direction on screen for all frames and all ships
  (light from the upper left by default). The ship rotates; the light does
  not.

## meta.json

```json
{
  "code": "aktgu",
  "frames": 64,
  "scale": 2,
  "orig_w": 64, "orig_h": 100,
  "hd_w": 176, "hd_h": 176,
  "source": "concept: SDXL+ControlNet lineart; mesh: Hunyuan3D-2mini; render: Blender EEVEE",
  "model": "artgen/models/aktgu.glb",
  "notes": "free text"
}
```

`model` is optional (omit it if no GLB was produced).

## Extra sprite sets (turrets, satellites, alternate forms)

Some ships draw more than their hull frames: the Orz turret, the Chmmr
satellites, the Mmrnmhrm Y-wing form and others (see `PARTS` in
`scripts/shiplib.py`). Each such set gets its own folder inside the ship's
folder. The folder is named after the original sprite prefix, so the game can
map an original path to its HD path directly:

```
assets/ships_hd/orzne/shot_d/r00.png … r63.png   HD of ships/orzne/sprites/shot_d_NN_tga.png
assets/ships_hd/orzne/shot_d/meta.json
```

The frames and `meta.json` follow the same rules as the hull frames.
- `r00` is the original's first frame: the frame for which the original
  file has index 0, or index 1 for 1-indexed sets.
- `code` is `<ship>@<set>`, for example `orzne@shot_d`.
- A set drawn from one image rotated at runtime (`alabc@shot_t`, made from
  `shot_t00.png`) still has 64 frames.

`index.json` lists them under `"parts"`, for example
`{"orzne": ["shot_d"]}`. A part has the same scale as its hull, so it lines
up when drawn at the same pivot as the original.
