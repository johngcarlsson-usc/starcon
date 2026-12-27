# artgen notes: what worked

## Status

- 2026-12-12: pilot style **approved** by the owner (lighting rig and look
  frozen for the roster). Output scale changed to **2×** and frames are
  palette-quantized. Roster run in progress, worst-rated first.

## Output scale and file size

- `SCALE = 2` in `scripts/shiplib.py` is the one setting for the scale.
  `export_inputs.py` writes it into `info.json` (`scale`, `hd_w`, `hd_h`).
  `render_turntable.py` reads it from there (and writes `meta.json`
  `"scale"`). `check_frames.py` and `contact_sheet.py` use it via shiplib.
  `hd_canvas()` refuses a stale `info.json` made at another scale. The
  `*_x4.png` reference images stay at 4×: they are concept inputs, not
  output.
- **Quantisation** (`scripts/optimize_frames.py`, pngquant 3.0.3 from
  conda-forge in `.venv/bin`):
  - First zero the RGB of alpha-0 pixels.
  - Then run pngquant with Floyd–Steinberg dither, `--speed 1 --strip`.
  - For each ship, keep the **largest palette from 256 / 192 / 128 / 96
    colours whose 64 frames total ≤ 0.5 MB**. The floor is 96 colours: at
    64 the dither grain becomes visible on hull gradients (kahbo blades,
    venke green plates).
  - The chosen palette is written to `meta.json` `"palette"`.
- pngquant's `--quality 80-95` was tried first and dropped. Its max only
  caps the palette, which is always 256 here, so the size didn't change.
  Its min *rejects* frames it can't reach (41 of venke's frames stayed
  lossless). Palette size is the lever that works.
- Results at 2×:

  | Ship | Lossless | Quantised | Palette |
  |---|---|---|---|
  | earcr | 1.53 MB | 0.35 MB | 256 |
  | venke | 3.25 MB | 0.45 MB | 128 |
  | kahbo | 2.98 MB | 0.52 MB | 96 (the floor; slightly over budget) |

- Before/after sheet: `artgen/sheets/quant_compare_kahbo.png` (kahbo is the
  worst case at 96 colours). It shows no visible banding on the domes.
  PSNR is about 27–30 dB against lossless, which is dither noise, not
  banding.
- `check_frames.py` accepts palette PNGs with a tRNS chunk as well as
  RGBA: both decode to straight-alpha RGBA (the `image` crate and browsers
  expand palettes).

## Extra sprite sets / parts (2026-12-12)

The owner pointed out that some ships are made of several pieces. The game
draws these extra 64-frame sets:
- turrets: Orz `shot_d`, Tau MC `shot_e`, and Alary `shot_t` (one image,
  rotated at runtime);
- Chmmr satellites: `shot_b`;
- alternate forms: Mmrnmhrm Y-wing `shot_b`, Androsynth Blazer `shot_c`;
- SC3 alternate looks: Ploxis `shot_b`, Daktaklakpak `shot_a`,
  Harika `shot_b`.

Each runs through the same pipeline under the code `<ship>@<set>` (see
`PARTS` in shiplib.py), and its output goes to
`assets/ships_hd/<ship>/<set>/` (SPEC.md, "Extra sprite sets"). A part
takes its ship's triage mode. The concept prompt says it is one piece, not a
whole ship. Parts follow their ship in roster_order.txt.

## Build order (owner request, 2026-12-12)

After the score-1 ships, follow `artgen/roster_order.txt`: two classic Star
Control ships for every one other ship. The classic ships go SC1 first, then
SC2-only, then SC3:
- **SC1** (UQM files): kzedr, mmrxf, yehte, chebr, arisk, andgu, syrpe,
  ilwav, mycpo, shosc, vuxin, umgdr. earcr and spael are already done.
- **SC2-only** (UQM): chmav, druma, kohma, meltr, orzne, slypr, supbl,
  thrto, utwju, zfpst, worst-rated first. pkufu is already done.
- **SC3**: the 12 ships with origin SC3.

The "other" third is the TW, TWa and TWs ships, worst-rated first. ayrbs is
skipped because it has no sprite.

## Pilot (approved)

Three pilot ships, all passing `check_frames.py`:

| Ship | Triage | Mode | Silhouette IoU (mean / min) | Contact sheet |
|---|---|---|---|---|
| `venke` Ven-Kek Vectora | 1 (flat-colour placeholder) | B | 0.79 / 0.79 | `artgen/sheets/venke.jpg` |
| `kahbo` Kahr Boomerang | 3 (average) | A | 0.85 / 0.73 | `artgen/sheets/kahbo.jpg` |
| `earcr` Earthling Cruiser | 4 (good classic) | A | 0.90 / 0.87 | `artgen/sheets/earcr.jpg` |

Full-size sheets: `artgen/work/sheets/<code>.png` (gitignored). Each sheet
shows the original (rows 1 and 3) above the HD render (rows 2 and 4), every
4th frame.

Review videos (overhead → camera tilts to 30° → one full clockwise turn →
back overhead, 9.5 s, same lights as the frames): `artgen/videos/<code>.mp4`,
made by `scripts/orbit_video.sh <code>` (about 1.7 min per ship).

What the videos show about the 3D:

- **earcr**: convincing. The nacelles are cylinders, the head is domed
  and the spine is round.
- **venke**: a flat delta dart with a spherical tail pod and engine pods
  underneath. Plausible for a Mode B design.
- **kahbo**: the "half-sphere" side pods come out as flattened lenses, not
  domes. Their near-vertical sides show grey streaks because the texture is
  projected from above only. This is invisible in the game's top-down
  frames, but it shows when the model banks. Possible fixes: a 3/4-view
  concept as Hunyuan input, or a Hunyuan paint pass for the sides.

Things for the owner to decide:

1. **Rotation direction.** `SPEC.md` said the frames go counter-clockwise
   (r16 = west). The game (`swap_rotation_frame` in `src/ship.rs`,
   `idx = -angle/TAU*64`) and every original `ship_sNN` sprite go
   **clockwise** (r16 = east, r48 = west). The HD frames follow the game.
   I corrected `SPEC.md`, `CLAUDE.md`, `render_turntable.py` and
   `shiplib.py` (single-sprite reference rotation). Before this fix every
   64-frame ship failed the IoU check (0.17), because the check compares
   against the originals.
2. **Size.** Resolved: 2× plus quantisation (see above).
3. **Style.** Lighting is the stock rig in `render_turntable.py`: key
   light from the upper left, cool fill and rim, EEVEE, material metallic
   0.35 and roughness 0.55. I haven't changed it, so it stays the same
   for every ship.

## Pipeline

```
scripts/concept.py <code> --seeds 4      # Qwen-Image-Edit via ComfyUI -> work/concepts/<code>/sN.png
  (look at the seeds, pick one)
scripts/make_ship.sh <code> <pick>       # mesh -> GLB -> render_ship.sh
scripts/render_ship.sh <code>            # 64 frames -> meta -> quantise -> sheet -> index -> check
scripts/orbit_video.sh <code>            # review video -> artgen/videos/<code>.mp4
```

1. **Concept** (`concept.py`). Qwen-Image-Edit-Rapid-AIO **v23** checkpoint
   in the local ComfyUI (`~/ComfyUI`, commit b0f4eedb). 4 steps, CFG 1,
   euler/simple, 1024² input, about 17 s per image.
   - The sprite is prepared first (`prep()`). Start from the 1× north
     frame, fill transparent pixels with the nearest hull colour, upscale
     the colour bicubically, and rebuild the outline from a blurred,
     re-thresholded alpha (σ = 0.9 source px). Put the result on white.
   - **This step matters.** Fed a nearest-neighbour upscale, Qwen
     faithfully keeps the pixel staircase (the saw-toothed kahbo domes in
     the first try).
   - Prompts are in `concept.py`: `PROMPT_A` for faithful remasters,
     `PROMPT_B` for reinterpretations, and a shared `STYLE` string
     ("top-down orthographic, nose up, hard-surface detail, soft even
     light, no cast shadow, plain white background").
   - The v19 checkpoint on disk is truncated (6.7 GB) and won't load.
2. **Mode B needs ship-specific feature hints.** The generic prompt drops
   small intended features: all 6 venke seeds lost the tail pod. Pass them
   with `--extra`. venke used: "Behind the tail, on the centre line, a thin
   cyan strut connects to a separate round pod: a lavender-blue ring with a
   glowing green core. This tail pod must be present."
3. **Mesh** (`mesh_hy3d.py`). Hunyuan3D-2.1 shape DiT (repo commit 82920d6,
   weights `hunyuan3d-dit-v2-1` + `hunyuan3d-vae-v2-1` fp16 in
   `work/tools/Hunyuan3D-2.1/weights`). 50 steps, guidance 5, octree 384,
   seed 0. **Peak VRAM 7.7 GiB, about 135 s per ship.**
   - Free ComfyUI first (`POST /free`). Run with
     `PYTORCH_CUDA_ALLOC_CONF=expandable_segments:True`.
   - The background is matted by flood fill from the image corners, which
     is exact on the white concepts and keeps white hull details opaque.
   - Feeding the **top-down** concept works well: Hunyuan treats it as the
     front view and builds a plausible thickness behind it.
   - Floater and degenerate-face removal, then reduce to 150k faces.
4. **Model** (`build_model.py`, trimesh).
   - Tries all 24 axis rotations and keeps the one whose top-down
     silhouette best matches the concept alpha (IoU about 0.87–0.93).
   - Decimates to 60k faces and projects the concept straight down as the
     base-colour texture: planar UVs, 1024² texture, background colour
     filled from the nearest hull pixel.
   - **glTF is Y-up**: export as (x, z, −y), or Blender imports the ship
     standing on its tail.
   - GLBs are 1.5–1.8 MB, copied to `artgen/models/`.
5. **Render.** Stock `render_turntable.py`, EEVEE (Blender **4.5.17 LTS**,
   installed to `~/.local/opt`, symlinked into `~/.local/bin`). About 1 min
   for 64 frames.
6. `optimize_frames.py` zeroes the RGB of alpha-0 pixels and re-saves with
   `optimize=True`. Lossless, about 40% smaller.

## 3D shape tweaks (`artgen/model_tweaks.json`)

Owner feedback on the pilot videos: earcr's side pods should read as landing
legs below a suspended spine, and kahbo's half-discs should be domes. Fixed in
the 3D model, not the concept. `build_model.py` applies per-ship ops after
orientation and before decimation:

- **`drop`**: lowers everything away from the centre line (smoothstep from
  `t0` to `t1` of the half-width, behind `v0`..`v1`) by `dz` × width. It only
  changes Z, so the top-down silhouette is untouched. For earcr the struts
  now slope down to the pods.
- **`dome`**: removes the pod's mesh and inserts a closed half-dome. It is a
  UV sphere with radius `r` × width, the upper half scaled to `top`, the
  lower half to `bottom`, sliced at the flat edge and capped. The cap would
  otherwise sample one column of the concept and streak, so its texture is
  taken from one plain spot on the dome.
- Texture registration uses the **untweaked** bounds. Keep `r` within the
  pod's real extent: at 0.31 the kahbo domes stuck out 2% and shifted the
  texture.

General texture fix made along the way: steep faces sample the concept
**inward** along the signed-distance gradient, by up to 2% of the image,
scaled by (1 − |n_z|)². Walls and dome rims now take hull colour instead of
smearing the outline and highlight pixels down the side. This applies to
every ship.

Both pilots still pass after the tweaks: earcr IoU 0.90, kahbo 0.84.

## Picking concept seeds (roster run)

- **Feature hints** for every Mode B ship are in `artgen/ship_prompts.json`
  (`{code: text}`). `concept.py` appends them automatically; `--extra`
  overrides. Each hint is written from the sprite: name every coloured part
  and where it sits, and say "empty space" for holes and gaps (rings,
  arches, forks), or the model fills them in.
- `scripts/review_concepts.py <codes>` shows the prep and every seed,
  labelled with the **concept silhouette IoU** against the prep. It
  predicts the final check:
  - earcr: concept 0.91 → frames 0.90
  - kahbo: 0.99 → 0.85
  - venke: 0.92 → 0.79

  Thin parts lose the most in the mesh stage. Rule of thumb: pick seeds
  with concept IoU **≥ 0.85** (Mode B) or **≥ 0.9** (Mode A), then pick
  on looks.
- The first Mode B prompt let the model redesign outlines: choex seeds 1–3
  grew a pointed nose (IoU 0.33–0.37). `PROMPT_B` now demands the exact
  outline, with every notch, gap and hole, and nothing added or left out.

## Environment

- `artgen/.venv` is a **conda prefix env**, not a stdlib venv: Python 3.12
  plus `cuda-nvcc` 12.8 (no system CUDA toolkit; nvcc is needed if the
  Hunyuan paint rasterizer is ever built).
  - Created with
    `conda create -p .venv -c nvidia/label/cuda-12.8.1 -c conda-forge python=3.12 cuda-nvcc cuda-cudart-dev cuda-libraries-dev`.
  - Then `pip install -r requirements.txt` plus torch, diffusers,
    transformers, trimesh, pymeshlab, rembg, opencv-python-headless,
    scikit-image, xatlas, pygltflib, timm, torchdiffeq, fast_simplification.
- torch is **2.15.0+cu132**. It was installed as cu128, then a later
  unpinned `pip install` upgraded it from PyPI. It works on driver 580 /
  RTX 5070 Ti (Blackwell). Pin it if that ever breaks.
- Versions: diffusers 0.35.2, transformers 4.56.2, trimesh 5.2.5.
- The Hunyuan paint (texture) model isn't used: top-down projection of the
  concept is sharper from the only angle the game shows. For future 3D
  banking, the GLB sides carry stretched projected texture. A paint pass
  is a possible later upgrade.

## Triage

`work/triage.json` (copy committed as `artgen/triage.json`): 153 ships.
- Scores: 15 × 1, 33 × 2, 74 × 3, 30 × 4.
- Modes: score ≥ 3 is Mode A (104 ships), ≤ 2 is Mode B (48).
- `ayrbs` is skipped: there is no sprite in `assets/ships/ayrbs`.
- `work_order` lists the ships worst first.
- `scripts/gallery_grid.py` makes the labelled grids (`work/triage/grid_N.png`)
  that the scores were judged from.

## Failures and gotchas

- `hf download repo a/* b/*` (multiple `--include` globs) silently fetched
  nothing. Name the files explicitly.
- The first renders failed IoU (0.17) because of the rotation-direction
  bug described above.

## Special routes (2026-12-13)

- **mycpo (route inflate):** Hunyuan put a nozzle on the back. `scripts/inflate_mesh.py` builds an ellipsoid fitted to the sprite outline, with a dimple for the mouth (`ship_build.json` inflate). `build_model.py` options:
  - `uv: azimuthal` wraps the concept around the round hull;
  - `cavity_dark` paints the mouth dark;
  - `orient: fixed` skips the orientation search.
- **mycpo front:** from above, a round hull needs a neck to show its front, and an opening must tilt up to be seen. `scripts/mycpo_snout.py a models/mycpo.glb lite` rebuilds the hull from `models/mycpo_round.glb` with the snout. Spread the tilt over the whole front half: a short ramp folds the mesh into a hard crease.
- **slypr (route custom):** the original's 64 frames are a turning dumbbell whose two small balls spin about the rod (half a turn per 32 frames), wrapped in lightning that is redrawn every frame. `scripts/render_slypr.py` renders the spheres and rod in Blender with the standard rig; `scripts/slypr_lightning.py` traces each original frame's lightning as jagged bolts with a glow. IoU 0.77. The static GLB comes from `build_primitives.py` (frame-0 pose).
- **flip** (ship_build.json): rolls the mesh 180° about the nose axis when the orientation search picks the underside of a near-symmetric ship (druma: side gun on the wrong side, IoU 0.59 → 0.80).
- **PartCrafter:** run with 4 parts on the cleaned concept, about 100 s and 7.4 GB. Separate pieces read well on kzedr (IoU 0.89) and conca (0.92 with 4 parts, 0.96 with 6). On arkpi (0.25) it produced a flat bar. `scripts/pc_variant.sh` makes a candidate model for each ship, and `scripts/use_pc.sh` switches a ship to its candidate after review.
- **Unattended roster:** `scripts/roster_run.sh` with `auto_pick.py` picks the concept seed with the best silhouette IoU.
- plopl@shot_b is the reflecting shield: shield_overlay.py draws a translucent oval over the plopl frames (the mesh route made a solid plate).
- **Cleanup colour guard:** the outline-cleanup pass repainted ktacr's dark grey hull pink. `cleanup_concept.py` now rejects a cleanup whose mean Lab (a, b) shift over the hull is above 18. That only catches hue and saturation changes; slight lightening is allowed. An audit of every earlier cleanup found ktacr at 25.4, supbl at 14 and everything else at 13 or below, so only ktacr was rebuilt. `NO_CLEAN=1 scripts/retexture_ship.sh <code>` re-textures without the cleanup step.
- **clampz** (model_tweaks): flattens anything sticking out more than h × width above or below the median height. It replaces clipz for columns that run through a hull: clipz left a hole in ktacr.
- **Index lists only passing sets (2026-12-13):** `build_index.py` used to list every folder with 64 frames, so failed builds left on disk (hubde, kolfl, leimu, vioge, xxxas) were pushed in index.json without their folders. Commit 9ab73079 fixed this. `check_frames.py` now writes `"check": "pass"/"fail"` into meta.json, and build_index lists only `pass`. `render_ship.sh` runs the check before the index.
- **alabc:** the hull has 128 rotation frames (every second is used), and the corner turrets are the `shot_t0` (idle) and `shot_t1` (firing) sets, each with 128 frames. PARTS entries take an optional frame step.

## Inflate route for organic ships Hunyuan can't do (2026-12-15)

deees, samat, raame, artem, estgu, xxxma: `inflate_mesh.py` (exact sprite outline, round height profile) +
the ship's best-matching cleaned concept as texture, IoU 0.95-0.99. Needs `"orient": "fixed"` in
ship_build.json (the mesh is already in the sprite's frame; the orientation search rotated samat and the
tentacles). If the concept was made rotated (`concept_rot`, or drawn upside down), rotate
`work/concepts/<code>/rgba.png` back to the sprite's frame before `build_model.py` (samat -90, xxxma 180).
Fixed a bug: marching cubes ran only inside the mouths loop.
Not fixable with any rigid model (original frames are not rotations of frame 0): yusra, sefn2@ship_x,
sefn2@ship_y; they need an owner-approved `iou_exempt` like strsc.

## Sea monster for "The Deep" (Tau Leviathan hyper)

- Designs: Qwen Rapid AIO v23 text-to-image, 1024 px, 6 steps, black background (`scripts/leviathan_concepts.py`). Picked `eel_2`; the angler's spines leave the frame.
- Keyframes: a Qwen edit gives the jaws-shut version of the same head; the far keyframe is that image at 20% size and 35% brightness.
- Motion: MiniMax H3 (`h3-video -q good --size 704x704 --seed 5`) with first and last keyframes. Rise 2.9 s (far -> open), bite 1.5 s (open -> shut). About 3 minutes for both.
- `scripts/leviathan_sheets.py` turns the frames into back.png and front.png (8x4 cells of 512), manifest.json and a preview. Front frames 0-7 have the mouth cut out, teeth kept, so the victim shows between the jaws. Frame 8 is shut, at 2.5 s.
- Frames are spaced by how much the picture changes, not evenly; the game must use `time_s`.

## New design without an original sprite (sigga, Sigma Gateway)

- `scripts/sigga_model.py` builds the whole model in Blender from measured orthographic views (lofts, rods, bevelled boxes), writes the GLB and `work/inputs/sigga/info.json`. Then run `render_turntable.py` directly. Much more exact than image-to-3D when several views exist.
- The scale makes the ship just fit a 72 px canvas at every angle; the whole ship is about 60x56 original px, its red main hull 40.
- `ship_build.json` `"new_design": true` makes `check_frames.py` check the format only.
- The reference photos are not ours: never commit them.
- `scripts/sigga_concept.py`: the captain portrait (Qwen text-to-image, 1088x1456). Its ship concepts were not used.

## Two-paint ship with recolour masks and a barrel roll (bustr)

- `scripts/bustr_layouts.py`: hand-drawn top-down layouts finished by Qwen. Text-to-image alone kept pointing the ships nose down and in perspective. The owner picked concept B.
- `scripts/bustr_model.py -- bustr` builds the GLB; `scripts/two_tone_all.sh bustr <outdir>` renders hull, mask/, roll/ and roll_mask/ with render_turntable.py's camera.
- Masks come from material names: main* = red, second* = green, the rest black. Keep every paint shade under one of those prefixes.
- Paint roughness 0.42: at 0.28 the highlights were too hot to recolour well.

## Asymmetric scout with a glass bubble and acrobatics (hadrv)

- `scripts/hadrv_scout.py -- hadrv` builds the model from measured reference views (photos not in the repo); `scripts/acro_render.py -- hadrv <outdir>` adds `flip/`, `roll/` and `tumble/` (24 frames each).
- See-through bubble with an opaque sprite: a 13% alpha glass sphere outside, and inside it a second sphere with flipped normals and backface culling, so only its far wall shows. Materials named `bubble*` cast no shadow (render_turntable.py), otherwise the pilot sits in the dark. Highlights are small meshes on the glass.
- Neon paint: about half of the colour is emission, so shade never turns it brick red. The input colour is a little deeper than the target because the key light lifts it.

## Candidate redesigns of hadrv (hadrv_a, hadrv_b, hadrv_c)

- `scripts/trio_ships.py -- hadrv_a|hadrv_b|hadrv_c`: measured from the owner's reference photos (not in the repo). The owner picked hadrv_c, now shipped as `hadrv` (replacing the bubble scout). a, b and c stay out of `index.json` because their meta.json has no "check": "pass".
- A barrel roll reads when the belly is a clearly different colour from the back and the outline narrows edge-on. Test: shrink the roll strip to 60 px a frame.
- Tall fins clip in tilted spins if the canvas is fitted to the top view only: fit to the 3D radius (hadrv_c).
- `scripts/view_ship.py`: stills of a model from any angle.

## Hand-built replacements for primitive TimeWarp ships (lyrwa, koapa, arkpi)

- `scripts/tw_rebuilds.py -- lyrwa|koapa|arkpi|arkpi@shot_a01|arkpi@shot_a02` builds each model in original sprite pixels; render with `render_turntable.py --px`. Owner approved 2026-12-26.
- The Arkanoid's grabbers (`arkpi/shot_a01` left, `shot_a02` right) are separate sprites that the game rotates and moves itself. They had no HD version before.
- The old sprites have a dark 1 px outline that counts towards the silhouette. On thin blades it decides the IoU: moving the outer edge 1.5 px out took the grabbers from 0.66 to 0.81, while widening the blades made it worse.
