# Fixes for the game (found by artgen; artgen does not touch src/ or assets/ships)

## Wrong single-sprite hulls (2026-12-13)

These ships are listed in `single_sprite_ship` and load
`assets/ships/<code>/sprites/ship_base.png`. For 5 of the 19, the staged file
is not the hull but another object from the ship's `.dat` file. The real hull
is `SHIP_S01` in `assets/legacy-dat/timewarp-2006/ships/shp<code>.dat`. It
has been extracted (with `artgen/tools/read_dat.py`) to
`artgen/sources/<code>/ship_base.png`. Copy each one over the staged file.

| ship  | staged ship_base.png is            | real hull (SHIP_S01)                        |
|-------|------------------------------------|---------------------------------------------|
| iceco | SHIP_P01, a 55x30 captain panel    | 64x64 five-petal flower                     |
| lyrwa | SHOT_C00, a red ring               | 84x84 white and silver ship with side wings |
| vezba | SHOT_E01, a cyan U-shaped shot     | 96x96 yellow hull with blue engines         |
| rogsq | SHOT_A01, a magenta missile        | 32x32 red arrow                             |
| kolfl | SHOT_A0x, a flame                  | 112x112 red sphere, ring, two cones         |

The collision outline comes from the sprite, so these ships' hitboxes
change too.
