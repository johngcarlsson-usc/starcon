# artgen: HD ship art for starcon. Brief for the agent on the GPU machine

You are running on the owner's own computer, which has a 12 GB VRAM NVIDIA
GPU. Your job is open-ended: **make the best-looking, most consistent ship
art you can for the game, using local generative models.** You have broad
latitude on tools and approach. The output format in `SPEC.md` is the one
hard constraint, so the game can load your work without code changes on
your side.

## Context

- starcon is a 2D top-down space melee: a modern remake of Star Control /
  TimeWarp, written in Rust and Bevy, running in the browser. The repo root
  is the parent of this folder; game assets live in `../assets/ships/<code>/`.
- About 160 ships. Each ship is drawn from 64 pre-rendered rotation frames
  (frame 0 = nose pointing up/north, then counter-clockwise in 5.625°
  steps). Most sprites are 1990s pixel art, roughly 30–120 px.
  - Some are decent.
  - Many fan-made TW-Light ships are crude placeholders.
  - About 20 ships have a single hull image that the game rotates at runtime.
- The game builds each ship's **collision shape from the sprite's alpha
  outline**. A new sprite with a very different silhouette changes the
  hitbox and therefore game balance. Keep the silhouette close to the
  original (`check_frames.py` measures this).
- The owner plans to show ships as 3D models eventually: banking into
  turns, rolling when dodging. So a real 3D model per ship (GLB) is a
  valuable by-product. Keep the models.

## Two kinds of ship: treat them differently

Triage puts every ship into one of two modes. Record the mode in
`work/triage.json` and in `meta.json` `notes`.

- **Mode A: faithful (the original art is good).** These are the classic
  Star Control designs and well-drawn fan ships. The goal is a 3D model
  that **reproduces the original look**: same shapes, panel layout,
  colours and proportions, just at higher resolution and with consistent
  lighting. Do not redesign. Use the original frames as the authority:
  - low img2img denoise and strong ControlNet weight, or skip the
    concept-generation step and reconstruct straight from a carefully
    upscaled sprite;
  - compare renders side by side with the original contact sheet;
  - fix the mesh or texture until a viewer would say "same ship, sharper".

  Silhouette IoU should be high (≥ 0.8).
- **Mode B: reinterpret (the original is primitive).** Placeholder-grade
  sprites: blobs, flat colour, a few pixels of detail. Here you may design
  a proper ship. Keep:
  - the silhouette (IoU ≥ 0.70, so the hitbox and balance stay the same);
  - the dominant colours;
  - any clearly intended features (where the guns, engines and wings are);
  - the ship's name and description as the creative brief (for example,
    "Aktun Gunner" should read as a gun platform).

  Use higher denoise and richer prompts, and generate several candidates
  and pick the best. Match the art style of the Mode A ships, so the whole
  roster looks like one game.

Single-sprite ships (one hull image) can be either mode. Their output is
still 64 frames.

## Recommended pipeline (a starting point; improve on it)

1. **Inventory and triage.**
   - `python scripts/export_inputs.py` writes `work/inputs/<code>/` for
     every ship: north/east/south/west reference frames upscaled ×4
     (nearest-neighbour), `info.json` (name, origin game, description,
     crew/mass/speed, original canvas size), and `work/inputs/index.html`,
     a gallery of all ships.
   - Look at the gallery and score each ship's current art 1–5 in
     `work/triage.json`.
   - Start with the worst ships, and with a 3-ship pilot: one ugly, one
     average, one good.
2. **Concept image.** Image-to-3D models want a clean, well-lit object image,
   ideally a 3/4 view, not a tiny top-down pixel sprite.
   - From the reference frames plus the ship's name and description, make a
     clean concept render: top-down and/or 3/4 view, plain background.
   - Suggested tools: SDXL or FLUX (fp8/GGUF fits 12 GB) in ComfyUI or
     diffusers, img2img plus ControlNet (lineart/canny/depth) off the
     upscaled sprite, so the silhouette and colour scheme survive. An
     upscaler (Real-ESRGAN / 4x-UltraSharp) first can help.
   - Keep each ship's identity: same overall shape, colours and
     recognisable features. These are beloved designs; refine them, don't
     replace them.
3. **Image to 3D.** Turn the concept into a textured mesh (GLB). Candidates
   (check current versions and VRAM needs; prefer whatever is best and fits
   in 12 GB):
   - Hunyuan3D-2 mini / 2.x (shape plus texture; use low-VRAM options).
   - TRELLIS (may need low-VRAM tricks).
   - Stable Fast 3D / SPAR3D.
   - TripoSR.

   Fix orientation and scale in Blender if needed: nose along +Y, top
   facing +Z.
4. **Render the 64 frames.**
   - `blender -b -P scripts/render_turntable.py -- --model work/models/<code>.glb --code <code>`
     renders with a fixed orthographic top-down camera and a fixed lighting
     rig. The lights stay fixed while the ship rotates, so lighting is
     consistent across ships and frames. Output is transparent PNGs at the
     exact size `SPEC.md` requires.
   - Tune the lighting rig and materials once, then keep them the same for
     every ship. Consistent style across the roster matters more than any
     single ship looking amazing.
5. **Check.**
   - `python scripts/check_frames.py <code>` checks the format, the
     orientation (frame 0 must match the original's nose direction), and
     silhouette overlap with the original.
   - Then `python scripts/contact_sheet.py <code>` and look at the sheet.
     Iterate until it passes and looks good.
6. **Deliver.** Commit `../assets/ships_hd/<code>/` (frames plus
   `meta.json`) and, optionally, `artgen/models/<code>.glb` (keep each GLB
   under ~5 MB; decimate if necessary). Update `../assets/ships_hd/index.json`
   with `scripts/build_index.py`.

Fully 2D routes are fine too if they beat the 3D route for some ships: for
example, generating a clean top-down hull image and rotating it like the
single-sprite ships do. The output format is what matters.

## Rules

- Work on a git branch named `art/hd-ships` and push it regularly.
  Commit in small batches, a few ships per commit. Never push to other
  branches.
- Don't modify game code (`../src`) or existing assets (`../assets/ships`);
  only add `../assets/ships_hd/` and files under `artgen/`. The owner's other
  Claude session integrates the HD art into the game.
- Keep large intermediate files (model weights, scratch renders) in
  `artgen/work/`, which is gitignored.
- Write down what worked in `artgen/NOTES.md`: model versions, prompts,
  settings, VRAM tricks and failures. This lets later runs stay consistent.
- No copyrighted reference material beyond what is in the repo. Don't
  copy art from the commercial Star Control games' remasters or from the
  internet. Generate from the repo's own sprites and descriptions.
- Order of work:
  1. The pilot ships, then stop and leave a short summary with contact
     sheets in `NOTES.md` so the owner can judge the style.
  2. If the owner told you to keep going, or isn't around, continue with
     the worst-rated ships and work through the roster.
