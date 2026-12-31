# Mmrnmhrm hyper combo: the hammerhead mega ship

This replaces the placeholder `ultimate/mmrxf_unleashed.png`. The owner
calls it an ugly placeholder: get rid of it.

When the hyper combo starts, 15 separate pieces fly in over **1.2 s**. Each
piece tumbles in 3D, slams onto the Mmrnmhrm, and builds a mega ship about
3× its size. The core pieces cover the hull completely in either form (T or
Y), so the assembly does not depend on the ship's state. Every piece is a
separate component with its own hit radius and HP, so the opponent can
shoot pieces off during the unleash, including the weapons.

- **Preview:** `artgen/videos/mmrxf_mega_assemble.mp4`. The game view is the
  top-down section.
- **Source:** `artgen/scripts/mega_mmrxf.py` builds the pieces (variant
  `b`). `artgen/scripts/mega_assemble.py --export` writes this folder.

## Files

```
mega/manifest.json          everything below, in numbers
mega/<piece>/r00-r63.png    the landed piece: 64 rotation frames, like the hull sets
mega/<piece>/fly/fNN.png    its fly-in tumble, one frame per 1/60 s
mega/flash/f0-f5.png        impact flash (100 ms)
```

**Units** are original sprite px (the Mmrnmhrm hull is 80 × 80). HD images
are 2 px per unit, the same as every other HD set. All positions are
ship-local: +x right, +y forward (nose), origin at the ship's pivot.

## Playing it

For each piece in `manifest.pieces`:

1. **Fly-in, from `t_start` to `t_impact`:**
   - Draw `fly/fNN.png`, where NN = (t − t_start) × 60.
   - Its position is `fly[NN]` = [t, x, y, z] in ship-local coordinates,
     rotated with the ship's heading and added to the ship's position.
   - The frames are drawn ship-local, north-up, so rotate the image with the
     ship's heading.
   - `z` is height above the ship. Drawing at scale `1 + z / 500` gives a
     sense of depth.
   - Draw flying pieces above landed ones.
2. **Impact, at `t_impact`:**
   - Switch the piece to its rotation frames `r00-r63`. Pick the frame from
     the ship's heading, exactly like a hull, and place it at
     ship_pos + R(heading) · `attach`.
   - Play `flash/` centred at `flash_at` (x, y) for 100 ms.
3. **Landed:**
   - Draw pieces in ascending `layer` order, above the ship's own sprite.
   - Pieces with the same layer don't overlap.

**Recoil.** `manifest.recoil` = [t, dx, dy, yaw_deg] at 60 Hz. Add it to the
ship and every landed piece: the offset is ship-local and the yaw is added
to the heading. It is the summed momentum of the impacts. It springs back
to zero by about 1.7 s and never makes the ship spin out. It is visual only;
the physics heading does not need to change.

**Shooting pieces off.**
- Each piece has `hit_radius` (units, centred on `attach`) and a suggested
  `hp`.
- `weapon` names the guns that piece carries. While the piece is attached,
  that weapon fires during the unleash; when the piece is shot off, the
  weapon is gone:

  | `weapon` | Pieces | Fires |
  |---|---|---|
  | `bow_guns` | `prow` | 3 forward barrels |
  | `forward_guns` | `hammer_l`, `hammer_r` | 3 forward barrels each |
  | `broadside` | `battery_l`, `battery_r` | 4 barrels each, pointing outward |
  | `missile_vls` | `vls_l`, `vls_r` | 8 vertical missile cells each |
  | `main_battery` | `turret_f` | triple-barrel turret |
  | `laser_turret` | `turret_a` | twin laser |

  The armour pieces (`wing_*`, `core_*`, `stern`, `bridge`) carry no
  weapon.
- **Suggested detach effect:** fling the piece outward from the ship with
  spin, keep drawing its current rotation frame, and fade it out over about
  1 s. This is my suggestion; the preview does not show it yet.
- **The core pieces cover the hull.** Once a core piece is shot off, the
  Mmrnmhrm underneath is visible again.

When the unleash ends, the reverse (pieces flying off) or a simple burst
outward both work.
