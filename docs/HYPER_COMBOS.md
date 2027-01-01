# Hyper combos

A hyper combo (called "ultimate" in the code) is a ship's cinematic super move. The player
holds the chord **Left + Right + Back** (`INPUT_ULTIMATE_CHORD` in `src/input.rs`; touch
screens have a ULT button). Time freezes, the camera dives onto the ship, a soft-edged captain
portrait fades in with a voice line, the camera pulls back, and then the ship's signature move
plays out. Combos run offline and in rollback netplay (not in the legacy `net=host` mode).

The owner's bar for every combo: **Marvel vs Capcom 2-level spectacle** with copious effects,
**and counterplay for the enemy**: a way to dodge it, escape it or shoot it away.

Code: `src/ultimate.rs` (phase machine, shared rendering, and the original combos) and
`src/ultimate/*.rs` (one file per newer combo; `hypers.rs` holds Kzer-Za, Umgah and Kohr-Ah).
Each file's `//!` header describes its combo in detail, with numbers.

---

## How it works

### State and phases

- **`UltimateState`** (a rolled-back `Resource`) is the whole cinematic's sim state: `phase`,
  `phase_ticks` (sim ticks in the phase; `phase_timer_s` is derived from it), `variant`,
  `player_entity`, `start_tick`, plus per-combo fields (`zfp_*`, `ilw_*`, `mel_*`, ...). It holds
  only deterministic data: no asset handles, no render entities. A new cinematic starts from
  `UltimateState { ..default() }`, so per-combo fields reset by themselves.
- **`UltimatePhase`**: every cinematic starts `DramaticZoomIn` → `DramaticZoomOut` (both frozen;
  Pkunk branches to its own pan), then runs its own phases. `next_phase(phase, variant)` is the
  transition table; returning `None` ends the cinematic (`exit_cinematic` cleans up).
- `phase_total_s(phase)` gives each phase's length (converted to whole ticks).
- **`phase_freezes(phase)`** lists the frozen phases. While one is active the rest of the world
  holds still.
- **`variant_for_class(class)`** maps each `ShipClass` to an `UltimateVariant`. The match is
  exhaustive, so a new ship class must be added here (usually to the Arilou fallback).
- **`needs_lock(variant)`**: whether the pilot is locked during the move (`HyperActive` + a
  forced turn rate). Variants that return false keep normal flight control: Pkunk, Yehat, Slylandro,
  Mmrnmhrm, Thraddash, Orz, Zoq-Fot-Pik, Supox, VUX, Melnorme, Androsynth, Mycon, Tau Bomber, Tau EMP, Tau T-Storm, Tau Leviathan, Tau Fiend and Tau Slider.

### Schedules: how the freeze works

`install_time_freeze` rewrites the fixed schedule order to
`FixedFirst → UltimateSim → GatedGameplay → FixedLast`. `GatedGameplay` runs
`FixedPreUpdate`/`FixedUpdate`/`FixedPostUpdate` (physics and every gameplay system) only when
`UltimateState::freezes_sim()` is false. Ticks keep running during a freeze (`SimTick`
advances and the netplay session keeps exchanging inputs), so the freeze is rollback-safe.

- **`UltimateSim`** runs every tick, frozen or not: `advance_ultimate` (the phase clock) and the
  effects of frozen phases (Earthling charge, Slylandro, Chmmr swarm, Alary grow,
  and the frozen beats of newer combos).
- **`FixedUpdate`** runs the action (unfrozen) phases with the rest of gameplay. `hyper_trigger`
  reads `INPUT_ULTIMATE` from `SlotInputs` here; the bit rides the input channel, so every peer
  starts the same cinematic on the same tick (lowest slot wins a same-tick tie).
- **`Update`** draws everything: camera dolly, portrait, beams, glows, sounds. Render state lives
  in `UltimateFx` and per-module `Local`s/resources, never in rolled-back state. One-shots are
  keyed by `(ship, start_tick)` or `(entity, tick)` so re-simulation doesn't repeat them.

### Sounds, portraits and voices

- `portrait_path(variant)` → `assets/ultimate/portrait_<code>.png` (faded at the edges by
  `shaders/portrait_fade.wgsl`); `voice_path(variant)` → `assets/ultimate/<code>_voi.wav`.
  Both fall back to the Arilou files.
- `phase_sound(variant, phase)` in `ultimate/hypers.rs` maps a phase to a sound that starts with
  it (`assets/ultimate/*.wav`). `play_phase_sounds` dedupes on `(ship, start_tick, phase)`.

### The shared beam shader: `assets/shaders/hyper_beam.wgsl`

`HyperBeamMaterial` (in `hypers.rs`) is an additive quad: local +Y along the beam, colours from a
`BeamSpec` (`core`/`mid`/`edge`), parameters set with `beam_uniform(spec, style, t, intensity,
aspect, seed, flash)`. Styles:

| Style | Look | Used by |
|---|---|---|
| 0 | fusion flame column: white-hot core, churning orange body, flame tongues, heat shimmer | Kzer-Za column; flame tubes of the Ilwrath web |
| 1 | antimatter beam: cyan core, twin helix, energy rings | Umgah (beam variant) |
| 2 | radial flare / muzzle bloom, any colours | almost every combo (flares, halos, blasts) |
| 3 | targeting line with racing dashes | Kohr-Ah blade locks |
| 4 | antimatter cone opening along the quad | Umgah cone |
| 5 | spinning hub ring with sparks | the old Druuge wheel (now unused) |
| 6 | comet teardrop: round white head tapering to a flickering tail | Shofixti comet |
| 7 | prismatic column: white core, rainbow fringes | Utwig discharge |
| 8 | chrysanthemum burst (Tau Bomber) | Tau Bomber |
| 9 | forking lightning bolt | (unused) |
| 10 | five-pointed star drawn in one stroke, with a shield rim | Yehat |
| 11 | crystal cluster that grows and cracks | Chenjesu |
| 12 | phoenix: a loose bird of flame, wings rolling | Pkunk |
| 13 | ring-shaped wall of fire, whole or in part | Thraddash ignition |
| 14 | flower with three whorls of petals | Supox |
| 15 | writhing thorned vine | Supox |
| 16 | ragged flame with flying drops | Thraddash plume |
| 20-26 | saw blade, tornado, bubble, boomerang, leaf, crash bomb, slowed-space field | Kitamura Variable |
| 27 | spinning throwing star | Hasegawa Dervish |
| 19 | light spilling out of a door's front | Sigma Gateway |
| 18 | round boiling fireball | Thraddash fireballs |
| 17 | rim of a door in space (the view through it is `Warp::gate`) | Sigma Gateway |

### Hyper meter (open battle)

In an open battle a combo has to be earned (`hypermeter.rs`); elsewhere it is still free. As in
Marvel vs. Capcom 2 it fills per point of damage: 0.85 % for each crew member killed, 0.21 % for each one
lost, 0.4 % for a shot asteroid. In an evenly fought war of the Alliance against the Hierarchy (about 140
crew a side) that is one full meter two thirds of the way through. Damage dealt during a combo doesn't count. The meter belongs to the player and
survives ship losses and regroups. Test with `?battle=CODE&meter=100`, alone
with "Add AI ship" in the panel (or `&ai=1`).

### Screen warp and staging

- **`warp.rs`** (`warp.wgsl`) bends the finished world image, below the UI. A combo's renderer asks
  for effects each frame through `ResMut<Warp>`: `lens(kind, at, radius, strength, aux)` (lens or
  pinch, heat haze, swirl, crystal facets), `shock(..)` (a refraction ring that runs by itself),
  `grade`, `flash` and `split` (colour fringes). Eight lenses at most, rings first. Render only.
- **`stage.rs`** saves boilerplate: the `Stage` system parameter (time, camera-relative placement,
  shake, lights, embers, warp), a `Pool` of additive quads that vanish when not asked for,
  `Cues` for one-shots, and `HyperTail` for glowing comet tails on combo shots. `spathi.rs`
  and `yehat.rs` are good models for a new combo.

Other materials in `ultimate.rs`: `PortraitMaterial`, `GlowMaterial` (`lightspeed_glow.wgsl`),
`SoftBladeMaterial` (`soft_blade.wgsl`). Particles and explosions come from `fxlab`
(`spawn_ember`, `FxKit`, lights); the Arilou and Earthling smoke from `bladefx` / `wakefx`.

---

## Adding a combo, step by step

1. **Design** the move with its counterplay first (what the enemy sees coming, and how it
   escapes or shoots it away). Keep frozen beats short: the enemy can't react while frozen.
2. **Enum entries** in `src/ultimate.rs`: a new `UltimateVariant` (doc comment, "see `mymod`")
   and its phases in `UltimatePhase` (doc comment per phase: paused or unpaused, what happens).
3. **Wire the phase machine:** map the class in `variant_for_class`; add
   `(P::DramaticZoomOut, V::Mine) => P::MineFirst` and the chain to `next_phase`; add durations
   to `phase_total_s` (constants live in your module); list frozen phases in `phase_freezes`;
   add the variant to `needs_lock` if the pilot keeps control.
4. **State:** add the fields you need to `UltimateState` (plain data, prefixed by the combo).
   Anything with its own lifetime becomes a sim entity with a component.
5. **Module** `src/ultimate/<name>.rs` with a `//!` header (the move, timeline and numbers,
   the counterplay, what is sim and what is render), declared with `mod <name>;` in
   `ultimate.rs`, its `build(app)` called from `UltimatePlugin::build` and its
   `register_rollback(app)` from `ultimate::register_rollback`. Model it on a similar combo
   (`vux.rs` and `thraddash.rs` are short).
   - Sim systems: `FixedUpdate` for action phases (`.after(crate::ship::apply_player_input)`,
     `.run_if(crate::netcode::role_is_authoritative)`, `.run_if(in_state(AppState::InMatch))`),
     or `UltimateSim` for work during frozen phases. Gate each on `state.variant` and
     `state.phase`.
   - Follow the determinism rules in `CLAUDE.md`: `SimRand::keyed`, sorted iteration,
     `sim_despawn`, fixed per-tick damage, no `Changed<>`, everything registered for rollback.
   - Targets and damage go through `ship::hostile()` (no friendly fire in co-op).
   - Release anything held (victims, speed caps, markers) in `exit_cinematic`, which also runs
     when a cinematic is cut short.
   - Render systems: `Update`, `.after(super::sync_ultimate_fx)`, positions through
     `render_pos(p, focus)`, soft round shapes only (no squares or hard polygons).
6. **Assets:** portrait and voice in `assets/ultimate/` + entries in `portrait_path` /
   `voice_path`; phase sounds + entries in `phase_sound`.
7. **Test:**
   - Offline: `F2` (no on-screen button) opens the FX panel, whose "Test combo" button fires slot 0's combo.
   - `node tools/netharness/shiptest.mjs --ships=<code> --opt=ult=60 --rollback=8` (add `mash`
     to keep firing during the combo): `sync=0` is required.
   - `node tools/netharness/run.mjs --ult=6`: both peers must log the same triggers.
   - Film it (see `CLAUDE.md`, "Screenshots and videos") and check it reads as spectacle.
8. Add the combo to the table below.

---

## Implemented combos

| Ship | Combo | What happens | Module | Counterplay |
|---|---|---|---|---|
| Arilou Skiff (`arisk`) | Spinning blade | Spins and slashes with a huge lightsaber while the camera pulls out | `ultimate.rs` | Stay out of the blade's reach |
| Earthling Cruiser (`earcr`) | Light-speed ram | Glows, stretches like a spring, then blasts forward at 4x top speed for 3 s; contact deals massive damage. Its wake bends the picture like water | `ultimate.rs`, `wakefx.rs` | The direction is locked at launch: get off the line |
| Yehat Terminator (`yehte`) | Royal Star | A star is drawn round the Terminator. For 4 s it swallows enemy shots that touch it, then throws back 5 homing bolts plus one per point of damage swallowed (18 at most, 2 damage each) | `yehat.rs` | Hold fire while the star is up, then out-turn or shoot the bolts |
| Spathi Eluder (`spael`) | Panicked Retreat | Flees from the nearest enemy, weaving, and spills two braided ribbons of missiles for 1.7 s; half a second later each missile turns and hunts, aiming ahead of the enemy (1 damage) | `spathi.rs` | Shoot the missiles; turn hard as they arrive |
| Chenjesu Broodhome (`chebr`) | Crystal Resonance | A giant crystal cluster grows, then shatters in five waves of 16 shards. Each wave hangs glinting while light leaps between the shards, then darts at the enemy (2 damage a shard) | `chenjesu.rs` | A wave aims once, when the glint ends: move across it |
| Shofixti Scout (`shosc`) | Glory comet | Overloads, flies into the planet as a comet and shatters it into 50 shards; 42 fan out and curve toward the enemy for a second, raking the space round it. The Scout vanishes but is counted dead only 4 s later, so the shards land first; the planet re-forms 13 s later | `shofixti.rs` | Change course after the shards straighten out; asteroids absorb them |
| Pkunk Fury (`pkufu`) | Phoenix flight | Two clones are reborn on wings of flame and join in a triangle; the player flies all three for a few seconds | `ultimate.rs`, `pkunk.rs` (drawing) | Ordinary fighting: the clones expire |
| Slylandro Probe (`slypr`) | Asteroid storm | The asteroids glow as they gather, then launch with burning tails at the enemy's predicted position | `ultimate.rs`, `slylandro.rs` (drawing) | Change course after launch; shoot asteroids |
| Mmrnmhrm X-Form (`mmrxf`) | Mega ship | Transforms into a hammerhead mega ship with tracers, broadsides, a turret, a twin laser and missile salvos | `ultimate.rs`, `mmrxf_mega.rs` | Shoot pieces off the mega ship |
| Chmmr Avatar (`chmav`) | Satellite swarm | Satellites spread round the enemy and fire laser pulses along a spanning tree, while time is frozen | `ultimate.rs` | None: time is frozen throughout (a gap against the counterplay rule) |
| Druuge Mauler (`druma`) | Furnace Shot | Burns 2 of its own crew, swings onto the enemy and fires one giant shell straight through everything (20 damage, once); huge recoil | `druuge.rs` | Change course: it flies at where you were heading. A near miss only shoves |
| Ur-Quan Kzer-Za (`kzedr`) | Fusion column | A thick sustained column of flame from the nose: heavy damage, burns shots and asteroids, shoves the target down the column | `hypers.rs` | Move out of the column |
| Umgah Drone (`umgdr`) | Antimatter sprinkler | A huge, weaker antimatter cone; the pilot swings it; the Drone only winds up into a spin while a turn key stays down | `hypers.rs` | Keep out of the cone's reach |
| Kohr-Ah Marauder (`kohma`) | Sanctified Slaughter | Every laid blade plus eight from the hull glow, then are flung at the enemy and home in weakly (1 damage each) | `hypers.rs` | Side-step the blades; they turn slowly |
| Orz Nemesis (`orzne`) | Silver gunner | Half barrel roll to a silver underside whose turret auto-tracks and machine-guns; the pilot keeps flying | `orz.rs` | Out-turn the turret (its turn rate is capped) |
| Zoq-Fot-Pik Stinger (`zfpst`) | Frog's tongue | Tongue (600 reach) grabs an enemy, swallows it (7 damage) and spits it at the planet | `zfp.rs` | Stay beyond the tongue's reach |
| Ilwrath Avenger (`ilwav`) | Web of Torment | Six cloaked blink-jumps lay a burning web round the enemy, which then tightens | `ilwrath.rs` | Break out between the strands before it closes |
| Supox Blade (`supbl`) | Strangler Bloom | A giant flower opens and six thorned vines hunt the enemy for 4 s; each one that holds drags it in and drinks crew (22 at most) | `supox.rs` | Outrun their reach, or shoot the vines: any shot cuts one |
| Utwig Jugger (`utwju`) | Ultron Discharge | A giant shield absorbs all shots for 1.2 s, then a beam scaled by what it soaked up (10 to 30 damage); the pilot turns the ship freely and fast throughout, no auto-aim | `utwig.rs` | Don't feed the shield; keep moving across the beam |
| Syreen Penetrator (`syrpe`) | Mass Hysteria | A 700-wide pink wave lures up to 8 enemy crew out; they orbit an eclipsed sun and are hurled back as homing kamikazes when the corona erupts | `syreen.rs`, `syreen/eclipse.rs` | Stay out of the wave; dodge the pods |
| VUX Intruder (`vuxin`) | The Great Infestation | A giant limpet chases the enemy for up to 2.5 s; on contact limpets cover the hull, gnawing crew and slowing it | `vux.rs` | Out-run or out-turn the giant limpet |
| Melnorme Trader (`meltr`) | Cosmic Billiards | A rainbow ball flies through the enemy's surroundings for 4.5 s; every time it passes, it bounces back aimed where the enemy is heading, 3 damage a hit | `melnorme.rs` | Change course after each bounce; keep the planet in between |
| Androsynth Guardian (`andgu`) | Acid Flood | Sprays about 90 bubbles in a wide fan for 2.8 s while the pilot keeps flying; they wander after the enemy, each with its own homing strength from barely to hard (1 damage each) | `androsynth.rs` | Outrun them, or shoot a gap through |
| Mycon Podship (`mycpo`) | Volcanic World | A spore turns the planet volcanic; it erupts about 37 lava blobs at the enemy | `mycon.rs` | Dodge the blobs; use asteroids as cover |
| Thraddash Torch (`thrto`) | Runaway Afterburner | The normal special writ large: for 3 s the pilot steers a ship hurtling on a long tail plume that throws big fireballs far back, where they hang and burn; up to 30 damage | `thraddash.rs` | Stay off its tail; don't fly through the trail |
| Sigma Gateway (`sigga`) | Every Door at Once | Time stops while doors open on the planet and the asteroids near the enemy; then for 4.2 s ten echoes of the ship come out of them, circle the enemy and shoot (1 damage a shot, 24 shots at most). The pilot keeps flying | `sigga.rs` | Any shot destroys an echo; their shots are short-ranged; run from the ring |
| Kitamura Variable (`bustr`) | All Eight | Time stops while the ship splits into its eight weapons; then for 4.5 s it and seven copies fly in formation. Fire fires them all (1 damage a shot, 24 shots at most), Special changes the formation, the flash copy also halves the speed of enemy shots near it | `bustr.rs` | A copy dies to 2 damage and its weapon is then offline for 5 s; the real ship is one of the eight |
| Hasegawa Dervish (`hadrv`) | Too Slow | Time stops for 0.5 s while it revs up; then for 4.6 s it bounces off the enemy, up to seven times for 2 damage each, with a different flip every time. Each hit shoves the enemy and knocks its nose off course; at the end the ship glides off. Enemies fly at 70 % speed and their shots at 50 % | `hadrv.rs` | Every strike goes to a point fixed as the ship leaps, marked by its shadow: turn, brake or speed up; flying straight on isn't enough |
| Alary Battle Cruiser (`alabc`) | Double size | Permanently doubles its size and collider (once per ship) | `ultimate.rs` | A bigger target |
| Tau Archon (`tauar`) | Ice Age | A sweeping beam traps a ship in ice before an eight-crew burst | `tauar.rs` | Dodge the beam or hold Fire for 40 ticks |
| Tau Dagger (`tauda`) | Iaijutsu | Dagger stops and marks a fixed line through the closest visible enemy. After 72 ticks the arena image splits for 44 ticks. The cut deals 12 damage once to enemies within 26 units of the line. | `tauda.rs` | Thrust sideways beyond either red boundary before impact. |
| Tau Gladius (`taugl`) | Duel | Three one-second passes. Each locks a line to the nearest visible enemy, warns for 34 ticks, then lunges for 19 ticks with a 132-unit forward sweep. Each pass can deal 4 damage per enemy. | `taugl.rs` | Fly sideways through the gold ring or deal crew damage to Gladius to interrupt the sequence. |
| Tau EMP (`tauem`) | Signal Lost | A 72-tick CRT warning precedes a single arena-wide pulse. The EMP can fly and shoot throughout. | `tauem.rs` | Release all controls before the pulse. If caught, tap to shorten the 144-tick jam by 16 ticks per new press. |
| Tau Fiend (`taufi`) | Hellmouth | A fixed maw opens 156 units from the nearest enemy toward the Fiend. After 24 ticks two hands begin pulling. At tick 160, the jaws bite the marked ship once within 120 units for 12 damage before shields. The Fiend keeps normal control. | `taufi.rs` | Fire a damaging projectile at either palm or get beyond 345 units to break the grip. Staying outside the bite radius at the snap also works. |
| Tau Hunter (`tauhu`) | Hall of Mirrors | The Hunter holds position with seven reflections. Three volleys each mark a target for 48 ticks before firing. Each volley deals up to 4 crew damage per unshielded ship, even at the intersection. | `tauhu.rs` | Damage the gold-glint Hunter to cancel remaining volleys, or dodge between the beams. Jumpspace and normal fire are unavailable to the Hunter during the hall. |
| Tau Leviathan (`taule`) | The Deep | A fixed bubble ring appears around the nearest enemy. A sea monster rises beneath it (pre-rendered flipbook, `assets/ultimate/taule/`). After 160 ticks the jaws bite once for 10 damage before shields, hitting every enemy whose centre is within 145 units. | `taule.rs` | Fly out of the ring before the timer ends. Both pilots retain full control. |
| Tau Mercury (`taume`) | Liquid Metal | Mercury holds still and pours into an open spiral around the nearest enemy’s starting position. It unfolds for 44 ticks and tightens over 130. First hull contact splashes the river, costing each touching enemy up to 10 crew before shields. | `taume.rs` | Fly out the far side or fire a damaging projectile into the river to cut a permanent gap. Shots count before hull contact on the same tick. |
| Tau Missile Cruiser (`taumc`) | Armada | Eight wings unfold over 64 ticks. Three salvos of eight missiles launch 18 ticks apart. Each targets the position at launch, arriving 68 ticks later for up to four crew per salvo before shields. Normal weapons pause during deployment and launch. | `taumc.rs` | Each salvo needs 20 clear ticks within 840 units. Hide behind a planet or asteroid, shoot incoming missiles to catch others in the blast, or dodge the marked positions. |
| Tau Turbo (`tautu`) | Lightspeed | Up to four passes of 50 ticks each. Turbo marks a fixed lane for 30 ticks, crosses it in 6 and banks after a hit. Each hit deals 3 damage to the marked enemy. | `tautu.rs` | Move sideways beyond the two streaks. A missed pass ends the entire chain. |
| Tau Torrent (`tauto`) | Eye of the Storm | Torrent holds position for 160 ticks while a spiralling current pulls enemies from within 720 units. Lightning strikes once for 12 damage within the marked 275-unit radius, then the storm fades over 36 ticks. | `tauto.rs` | Thrust out of the ring or put an asteroid or planet between you and Torrent to block wind and lightning. |
| Tau T-Storm (`taust`) | Thunderhead | A cloud forms ahead of the ship for five seconds. Each attached missile from either launcher acts as a lightning rod, drawing one shield-aware bolt for 3 extra damage after 14 ticks or when its fuel runs out, whichever comes first. | `taust.rs` | Dodge or shoot the missiles. Deal 3 damage to the gold core to stop all further bolts. |
| Tau Slider (`tausl`) | Rewind | Hostile time slows for 1 s, then runs backwards for 3 s: enemy ships, shots and asteroids retrace up to 4.5 s of history; shots fly back into the guns and are un-launched (battery refunded via the replayed battery). The Slider keeps full control and its hits are kept. The enemy resumes with its old position, velocity, heading and battery but its current crew. History (`TimeTrail`) is recorded only in matches with a Slider | `tausl.rs` | A ghost shows the landing spot; the Slider's battery can't recharge; each crew point the enemy takes off the Slider in the slow-down cuts the rewind by a quarter (half at most); rewinding shots still hurt |
| Tau Bomber (`taubo`) | Requiem | The sky darkens, 78 proximity bombs drift down like snow round the enemy, brightening as they near detonation, then bloom in rings | `taubo.rs` | Keep control, read the glow, fly clear; shooting a bomb pops it harmlessly |

### Ships without their own combo

Every other ship falls back to the **Arilou spinning blade** (`variant_for_class` maps it to
`UltimateVariant::Arilou`, with the Arilou portrait and voice): **113 ships**.

---

## Tau roster

All 14 Tau ships have individual combos and counterplay in the table above.

### Earlier design queue (built)

The owner's earlier queue (`docs/HYPER_COMBO_IDEAS.md`, now folded in here) asked for Syreen
Mass Hysteria, VUX Great Infestation, Melnorme Cosmic Billiards, Androsynth Acid Flood, Mycon
Volcanic World and Thraddash Ring of Fire (since replaced by Runaway Afterburner). All six are implemented (table above).
