# rogsq shot_a01: Rogue Squadron fighter

- Replaces: `assets/ships/rogsq/sprites/shot_a01.png` (SHOT_A01 in shprogsq.dat), the
  sprite the game draws for each of the squadron's 11 fighters. The leader hull is
  invisible in play, so this is the art that shows.
- Frames: `r00.png`-`r63.png`, frame 0 = nose north, then clockwise in 5.625 degree
  steps, 2x the original scale (original 32x32 -> 64x64 canvas), same convention
  as the HD hulls.
- Pivot: the canvas centre, which is the original sprite's centre.
- Built from primitives (`artgen/primitives.json`, key `rogsq@shot_a01`): slim magenta
  body, white canopy, twin side pods, crimson swept tail fins. Silhouette IoU 0.88
  against the original rotated at runtime.
