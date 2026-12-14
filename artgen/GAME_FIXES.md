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

## Alary BattleCruiser (alabc): 128-frame sets (2026-12-13)

- **Hull:** the hull has 128 rotation frames (`ship_s_000` to `ship_s_127`,
  2.8125° steps). `ship.rs` loads `ship_s_{frame:03}` for frames 0–63, so
  the ship only shows half a turn: at a 180° heading it still faces 90°. Use
  `ship_s_{2 * frame:03}`, or switch to the HD set, which has 64 frames for a
  full turn.
- **Turrets:** the three corner turrets have their own 128-frame sets:
  `shot_t0_NNN` (idle) and `shot_t1_NNN` (firing, with an orange glow).
  `tick_alary_turrets` draws its homing bolt with `shot_t00.png`, which is a
  copy of the idle turret, not a projectile. HD turret sets will be in
  `assets/ships_hd/alabc/shot_t0/` and `shot_t1/` (64 frames each).

## Tau Mercury (taume): unused wing-tilt sets
`ship_sl_04..06` and `ship_sr_14..16` (64 frames each) are left/right wing-tilt
poses that the game doesn't load. The HD GLB (`artgen/models/taume.glb`) can
render banked poses directly if banking is added.
