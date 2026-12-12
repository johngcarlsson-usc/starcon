# artgen: HD ship art pipeline (runs on a local GPU)

This is a self-contained workspace for generating higher-quality ship art
with local generative models. It's designed to be handed to a Claude Code
session on a machine with an NVIDIA GPU (12 GB VRAM is enough) with
"go nuts on this". That session reads `CLAUDE.md` for the brief and
`SPEC.md` for the exact output format.

## Setup on the GPU machine

```sh
git clone https://github.com/johngcarlsson-usc/starcon.git
cd starcon
git checkout claude/repository-review-u5WAK      # latest game + this folder
git checkout -b art/hd-ships
cd artgen
python -m venv .venv && source .venv/bin/activate   # Windows: .venv\Scripts\activate
pip install -r requirements.txt
```

Also install:
- **Blender** 4.x (for rendering the 64 rotation frames), with `blender`
  on PATH.
- NVIDIA driver plus CUDA-enabled PyTorch for the generative models. The
  agent installs the specific models (ComfyUI, Hunyuan3D, TRELLIS and so
  on) as needed.

Then start Claude Code in `starcon/artgen/` and say something like:

> Read CLAUDE.md and go nuts. Start with the pilot ships.

## What comes back

- `assets/ships_hd/<code>/r00..r63.png` plus `meta.json` for each improved
  ship, plus `assets/ships_hd/index.json`, pushed to the `art/hd-ships`
  branch.
- Optionally a GLB model per ship under `artgen/models/`, for a future 3D
  look.

The cloud Claude session merges that branch and wires the HD frames into
the game, behind a setting so the classic sprites stay available.

## Scripts

| Script | What it does |
|---|---|
| `scripts/export_inputs.py` | Reference frames, ship info and an HTML gallery for every ship, written to `work/inputs/` |
| `scripts/render_turntable.py` | Blender: GLB → 64 transparent frames in the SPEC size and orientation |
| `scripts/check_frames.py` | Validates format, orientation and silhouette IoU against the original |
| `scripts/contact_sheet.py` | Old vs new contact sheet PNG for a quick look |
| `scripts/build_index.py` | Rebuilds `assets/ships_hd/index.json` |
