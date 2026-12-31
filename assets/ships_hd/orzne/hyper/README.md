# Orz Nemesis hyper combo art

Owner's design: the Orz snaps a quick half barrel roll and shows its sleek,
polished silver underside. A silver copy of its turret sits there (a thin
glowing teal ring marks its base), auto-tracks the opponent and fires as a
machine gun while the pilot just flies.

Made by `artgen/scripts/orz_hyper.py` from the HD Orz model
(`artgen/models/orzne.glb`) and turret (`artgen/models/orzne@shot_d.glb`).
Same lighting rig and fit as the normal HD frames, so `roll/f00.png` matches
the normal hull (plus turret aimed forward) at heading 0.

| folder | frames | use |
|---|---|---|
| `roll/fNN.png` | 19 at 60 Hz (0.3 s) | upright to upside-down, ship-local (nose up); rotate to the heading; play backwards to roll back. Both turrets drawn, aimed ahead: hide the turret overlay while it plays |
| `under/rNN.png` | 64 | the silver underside, hull convention (frame 0 north, clockwise) |
| `turret/rNN.png` | 64 | silver turret overlay; frame NN = barrel at heading NN; pivot = canvas centre = ship centre (0, 0) |

`manifest.json` has the exact angles, timing and conventions.
The video preview is `artgen/videos/orzne_hyper.mp4`.
