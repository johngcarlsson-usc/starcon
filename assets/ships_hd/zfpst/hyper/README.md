# Zoq-Fot-Pik Stinger hyper combo art

Owner's design: the Stinger shoots its laser out like a frog's tongue, grabs
the opponent and swallows it. Its body swells up round and bulbous, like an
animal that has swallowed something, and then it spits the opponent out
toward the planet.

Made by `artgen/scripts/zfp_hyper.py` from the HD Stinger model
(`artgen/models/zfpst.glb`), same lighting rig and fit as the normal HD frames.
The frames are on a bigger canvas than the hull (see `manifest.json`), same
scale, ship centre at the canvas centre, so `swell/f00.png` matches the normal
hull at heading 0.

| folder | frames | use |
|---|---|---|
| `swell/fNN.png` | 22 at 60 Hz (0.35 s) | the gulp: normal to swollen with a small overshoot, ship-local (nose up); rotate to the heading. Play backwards (faster) for the spit |
| `wobble/fNN.png` | 24 at 60 Hz, loop | optional squirming belly while the opponent is inside, ship-local |
| `swollen/rNN.png` | 64 | fully swollen, hull convention (frame 0 north, clockwise) |

The tongue itself is the Stinger's existing laser; nothing new is drawn for it.
