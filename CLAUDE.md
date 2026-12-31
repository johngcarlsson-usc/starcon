# Contributor guide (read this first)

Starcon is a fan-made Star Control / TimeWarp-style space melee in Rust:
**Bevy 0.18.1** (ECS, rendering), **Avian2d 0.6.1** (physics) and **GGRS** rollback
netcode over WebRTC (matchbox). It ports the TW-Light 0.5 ships (the C++ original
is vendored in `reference/tw-light/`) and adds new modes, HD art and "hyper combo"
cinematics. It builds natively and to wasm; the wasm build is live at
<https://johngcarlsson-usc.github.io/starcon/>.

This file is the onboarding guide for anyone, human or AI, who contributes code.
`AGENTS.md` points here. The player-facing overview is `README.md`; deeper notes
are in `docs/` (index at the end of this file).

---

## 1. Module map (`src/`)

| Module | What it owns |
|---|---|
| `main.rs` | App setup, plugin list, `AppState` (Loading → MainMenu → ShipSelect/TeamSelect/LobbyOnline → InMatch → Resetting) |
| `ship.rs` | **~15k lines.** `ShipClass` enum (156 ships), `ALL_CLASSES`, `code()`, ini stat loading (`ShipCatalog`), `spawn_class` / `spawn_match`, movement and steering, damage and crew, planets and asteroids, the boss fight, power-ups, many original-roster weapon systems, `hostile()`, `register_rollback`. Don't read it whole: grep it. |
| `ability.rs` | Data-driven primary/special layer: `AbilitySpec` / `AbilityKind` + `dispatch_primary` / `dispatch_special`. Ships with bespoke code use `ManagedExternally`. |
| `twl/mod.rs`, `twl/b1.rs` … `b11.rs` | TW-Light fan-ship ports, one batch per file. `mod.rs` only dispatches (`owns`, `abilities_for`, `insert_ship_components`, `collider_radius`, `register_rollback`). Each batch header lists its ships and the canon unit conversions. |
| `sc3.rs` | Star Control 3 ships (dakvi, plopl, ktacr, vyrin, exqen, dooco, clapi, xchex, harra, lk_sa, owavo); the reference style for ports. |
| `rogsq.rs`, `mmrxf_mega.rs`, `alary_fx.rs` | Rogue Squadron port; Mmrnmhrm mega-ship data; Alary turret drawing. |
| `physics.rs` | Avian config, arena size and toroidal wrap (`nearest_image`, `min_image`), `ArenaSetting`, `url_param()` |
| `rollback.rs` | Snapshot/restore of the sim, `SimEntity`, `SimDead`, `sim_despawn`, `RollbackAppExt` (`rollback_component` / `rollback_resource`), `run_sim_tick`, SyncTest |
| `rollnet.rs` | GGRS P2P session driver (the default online mode), rematch on confirmed inputs, disconnects, `OnlineMatch`, `Resimulating` |
| `netlobby.rs` | The online lobby: who is here and who can reach whom, host-picked mode and AI, two-phase start, automatic rejoin of failed links, `NetLog` / "Copy report". Lobby messages use WebRTC channel 1, the match channel 0. |
| `netlobby/battle.rs` | Open battle (`?battle=CODE`): everyone flies at once in their own field, battles merge as links come up; each arrival or departure is a regroup into a new GGRS session from host-sent seats |
| `netplay.rs` | Launch URL params, signaling and TURN, opening the socket, `Handoff::begin` (agreed plan → match) |
| `netcode.rs` | Shared net types (`NetRole`, `LocalHandle`, `role_is_authoritative`) plus the legacy host-authoritative snapshot path |
| `input.rs`, `keyconfig.rs`, `mobile_controls.rs` | `PlayerInput` POD bits, `SlotInputs`, default keymaps, the hyper chord, key rebinding, touch controls (every finger tracked by itself, eight steering schemes, aim help; all of it only produces ordinary inputs) |
| `rng.rs` | `MatchSeed`, `GameRng`, `SimRand::keyed`, `ship_key`, `pos_key` (deterministic randomness) |
| `melee.rs` | Fleet melee: team builder, in-match opening pick, reinforcements, `register_rollback` |
| `heist.rs` | Co-op heist mission "Starbase Vault" (see `docs/coop-missions.md`) |
| boss (in `ship.rs`) | Boss co-op: `BossPart`, `BossHealth`, tuning block "Boss encounter tuning knobs"; `minimap.rs` and `powerhud.rs` are its UI |
| `ultimate.rs` + `ultimate/*.rs` | Hyper combos (see `docs/HYPER_COMBOS.md`). `ultimate.rs` holds the phase machine and some original combos; the others have their own file. `warp.rs` (screen distortion) and `stage.rs` (drawing helpers) are shared. |
| `fxlab.rs`, `vfx.rs`, `bladefx.rs`, `wakefx.rs` | Render-only effects: explosion styles and the `?fxlab=1` lab, bevy_enoki particles, the Arilou blade smoke, the Earthling wake |
| `hypermeter.rs` | Hyper meter of the open battle: earned by dealing (most), taking and asteroids; `hyper_trigger` spends it |
| `iontrail.rs` | The dots a thrusting ship leaves (render only) |
| `starfield.rs` | Background stars, **camera** follow/zoom/manual pan, `apply_toroidal_render_offset`, `PrimaryCamera` |
| `ai.rs`, `ai_obs.rs`, `ai_policy.rs` | Scripted AI (from ini `[AI3_Default]`), difficulty; observation vector shared with training; trained-policy pilots (`assets/ai/*.pol`) |
| `train_env.rs` | Headless RL environment binary (`--features train`), see `docs/AI_TRAINING.md` |
| `detcheck.rs` | Test harness: determinism hashes, SyncTest, the ship test, AI-vs-AI |
| `ship_select.rs`, `menu.rs`, `settings_menu.rs`, `setting_help.rs`, `ui_theme.rs`, `splash.rs`, `lobby.rs`, `tour.rs` | Ship picker (grouped by origin and author), title menu, in-match settings, help text, shared UI look, splash, post-match online lobby, Ship Tour |
| `hud.rs`, `indicator.rs`, `minimap.rs`, `powerhud.rs` | In-match HUD, off-screen markers, boss radar, power-up chips |
| `hdart.rs`, `collider.rs` | Classic vs HD art (visual only); collider polygons from classic sprites |
| `audio.rs`, `timeflow.rs`, `splitscreen.rs` | Music and global SFX; time scale; split screen (work in progress) |

Other folders: `tools/netharness/` (browser test harnesses), `tools/train/` (Python RL),
`tools/extract_dat.rs` (legacy .dat extractor), `artgen/` (HD art pipeline; its own
`CLAUDE.md` is for the GPU art machine), `signal/` (Cloudflare Worker signaling server),
`reference/tw-light/` (canon C++ source), `web/` (index.html template),
`.github/workflows/web.yml` (Pages deploy).

---

## 2. Determinism and rollback rules (critical)

The simulation runs in Bevy's fixed schedule at **64 Hz** (`rollback::SIM_DT` = 15.625 ms).
Online, every peer runs the full sim and GGRS rolls back and re-simulates ticks
when a remote input arrives late. **Anything in the sim that differs between peers,
or between the first run of a tick and its re-simulation, desyncs the match.**
The "sim" is everything in `FixedFirst`/`UltimateSim`/`FixedPreUpdate`/`FixedUpdate`/`FixedPostUpdate`
that touches gameplay state.

1. **No `fastrand::*`, `rand::random` or `thread_rng` in sim code.** Use
   `crate::rng::SimRand::keyed(salt, key)` with a key from the entity's own state
   (`rng::ship_key(slot, pos)`, `rng::pos_key(pos)`). Global `fastrand` is fine only in
   render code. See the policy in the `rng.rs` header.
2. **Query order differs between peers.** Before any order-dependent work (RNG draws,
   "first hit wins", spawning, mutating shared state), sort by `player_slot` or
   `ship_key` / position, never by `Entity` (ids differ between machines). Pick ties
   with `min_by_key((slot, ship_key))` as `hyper_trigger` does.
3. **Despawn sim entities with `commands.entity(e).sim_despawn()`**
   (`rollback::SimDespawnExt`), never `despawn()`. While rollback is active it inserts
   `Disabled` + `SimDead(tick)` so a rewind can revive the same entity. Entities spawned
   inside the sim with a `Transform` are tagged `SimEntity` automatically.
4. **Register every new sim component and resource for rollback** in the module's
   `register_rollback(app)` function (`app.rollback_component::<T>()` /
   `.rollback_resource::<R>()`); `rollback.rs` calls each module's function. Components
   must be `Clone`. Unregistered state shows up as SyncTest mismatches.
5. **Don't use `Changed<>` / `Added<>` filters for sim decisions.** Restoring a snapshot
   writes values without change detection, so they are unreliable across rollback (the
   ship-death desync fixed in `33952e3a` came from `Changed<Crew>`). Compare against
   stored state instead.
6. **No wall-clock time in the sim.** Use fixed `dt`, `SimTick` or tick counters, never
   `Time<Real>`. Use `bevy::platform` collections in a deterministic order; don't iterate
   a `HashMap` for order-dependent work.
7. **Render code lives in `Update`/`PostUpdate`**, reads sim state and never writes it.
   Systems that place visuals by world position run after
   `starfield::apply_toroidal_render_offset` and use the wrapped position (the
   `render_pos(p, focus)` helper in `ultimate.rs`, or the ship's already-offset
   `Transform`), otherwise effects appear in the wrong wrapped copy of the arena.
8. **One-shot sounds and effects must survive re-simulation.** `AudioPlayer`s spawned
   while `rollnet::Resimulating` is set are dropped (`mute_resimulated_audio`).
   Render-side one-shots are keyed, e.g. by `(ship, start_tick, phase)` or
   `(entity, tick)`, so a replayed tick doesn't fire them twice (see
   `play_phase_sounds` in `ultimate/hypers.rs`).
9. Sim systems follow the existing pattern: `FixedUpdate`,
   `.run_if(in_state(AppState::InMatch))`, usually `.run_if(netcode::role_is_authoritative)`,
   and explicit `.after(...)` ordering where order matters.
10. Settings that change the sim (Arena, Steering, AI difficulty) come from the host: they travel in
    `netlobby::Plan` and `netplay::Handoff::begin` applies them for that match only. A new
    sim-affecting setting must be added there too. Different builds never start together
    (`netlobby::BUILD`).

### Canon units

TW-Light data is in its own units; convert with the constants in `ship.rs`:

- `SC2_VEL_SCALE = 9.6`: ini velocity → world units per second.
- `SC2_RANGE_SCALE = 40.0`: ini range → world units. Shot lifetime =
  `range * 40 / (velocity * 9.6)`.
- **One canon SC2 frame is 50 ms** (TW game frame 25 ms, see batch headers). A sim tick is
  15.625 ms, so any quantity the original applies *per frame* (a force, a turn step, a
  per-frame damage) must be scaled by `dt / 0.05` (or run on a frame accumulator).
  The Chmmr tractor applied its per-frame force every 64 Hz tick, 3.2x too strong, until
  `c1a22266` fixed it. Check this whenever you port a per-frame effect.
- Rates: see `docs/PARITY_AUDIT.md` "Owner reversals". The owner chose `x * 50 ms` rates and
  acceleration without HotspotRate in `ship.rs` after playtesting; the older batch modules keep
  their own `(frames + 1) * 50 ms` helpers. Don't "fix" either without asking.

### Co-op

`ship::hostile(a_slot, b_slot)` is the single "is this an enemy" test. In a co-op match
(boss, heist) no two player slots are hostile: no friendly fire. Every weapon target pick,
homing, area damage, laser, sub-entity and hyper-combo target must go through `hostile()`,
and collider weapons use `ship::projectile_layers(slot)` / ship layers so teammates' shots
pass through each other. New weapons must do the same.

---

## 3. Testing and verification

Run what applies before you commit:

```sh
cargo check                       # fast type check (native)
cargo test                        # unit tests (determinism helpers, policy parsing, schedule conflicts, ...)
cargo check --target wasm32-unknown-unknown   # the deploy target
```

Builds are slow (Bevy): a clean build takes many minutes; incremental rebuilds are much faster. Don't run several cargo builds at once in one target dir.

### Wasm build

```sh
tools/netharness/build.sh             # dev profile -> target/netharness-dist/
tools/netharness/build.sh --release   # same flags as the Pages deploy
DIST=/some/dir tools/netharness/build.sh
```

Needs the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` matching `Cargo.lock`
(both installed in the cloud container). The dist links `assets/` instead of copying it, so
asset edits show without a rebuild. Serve the dist folder and open it in a browser to play.

The deployed site doesn't serve `assets/` file by file: `tools/pack/pack.py DIST` bundles it
into about 350 `packs/*.bin` files (one per ship) and injects `web/assetpacks.js`, which answers
Bevy's asset fetches from them. This keeps us under GitHub Pages' rate limit and itch.io's
1,000-file limit. Local harness builds stay unbundled. The naming rule lives in both files
(`packOf` / `pack_of`): change them together.

### Browser harnesses (`tools/netharness/`, Node + Playwright)

Playwright and Chromium are preinstalled (`/opt/pw-browsers`). Every script serves the dist
itself; pass `--dist=DIR` if it isn't the default `target/netharness-dist`.

- **`shiptest.mjs`**: runs the scripted ship test (`?shiptest=`, `detcheck.rs`): the ship
  faces a passive target 320 units away, holds fire, pulses special, then holds both; reports
  battery, damage, crew, shots and movement per phase and saves screenshots.
  ```sh
  node tools/netharness/shiptest.mjs --ships=taubo,earcr --rollback=8
  ```
  - `--ships=a,b` ship codes; `--target=kzedr` target ship (default earcr); `--par=3` parallel pages.
  - `--rollback=8` also runs SyncTest (roll back 8 ticks every tick). **`sync=` must be 0.**
  - `--noscen` skips the per-ship scenario and checks in `scenarios.mjs`.
  - `--opt=k=v,...` appends `stopt` keys: `d=N` distance, `dx=N` sideways shift, `ang=DEG`,
    `tang=DEG`, `thrust=P`, `turn=P`, `turnr=P`, `aim=P` (touch-style aim input), `skip=P` (P = `fire+special+both` or `all`),
    `ast=N` asteroids, `mode=N` Kitamura weapon, `acts` every Hasegawa dodge by keys alone, `refill`, `pulse`, `holdsp`, `nosp`, `tfire`, `ult=TICK` (pulse the hyper
    combo), `mash` (hold fire, pulse special after the combo starts, to film combo weapons).
  - `--throttle=4` CPU-throttles pages so frames run uneven tick counts (harder SyncTest);
    `--fxdt=0.015625` advances a fixed time per frame. `--out=DIR` for results.
  - Exit 0 = all ran and passed; 1 = panic, FAIL or mismatch; 2 = a run didn't finish.
- **`detcheck.mjs`**: runs the same scripted match in two Chromium instances and compares
  per-tick state hashes. `--ticks=1800 --seed=7 --ships=earcr,spael`, plus `--detrollback=8`,
  `--detheist=1 --heisttest=1`, `--arena=canon`, `--steer=classic`, `--detevery`, `--detdump`.
- **`run.mjs`**: two-browser online test over real WebRTC with a local `matchbox_server`
  (installed). `--seconds=20 --netsim=80,15,2` (latency, jitter, loss %), `--humans=2`,
  `--killat=TICK --rematch=1`, `--leaveAt=S --leaveHow=close|escape`, `--ult=6` (both peers
  press the hyper chord; with rollback both must log the same triggers), `--heist=1`. Lobby
  failures with `--humans=3`: `--stagger=S`, `--breakLink=1` (one pair can't connect at first),
  `--lobbyLeave=S` (a player quits while ships are picked).
- **`dropin.mjs`**: open battle with real WebRTC: one player flying alone, two more dropping in, one leaving
  (`--leave=host|guest|none`, `--netsim=80,15,2`, `--mobile=1`, `--sizes=1` lists what the link downloads).
- **`touch.mjs`**: phone controls with real multi-touch: every steering scheme, FIRE under a second finger,
  short taps, sliding between buttons, aim help; saves phone screenshots (`--only=fly,tilt`, `--out=DIR`).
- **`shots.mjs`**: UI screenshots after scripted steps:
  `--steps='[{"wait":9000},{"key":"Enter"},{"shot":"menu"}]' --size=1280x720 --out=DIR`.

### URL parameters (wasm; native reads env var `STARCON_<KEY>`)

| Param | Effect |
|---|---|
| `?detcheck=TICKS&seed=N&ships=a,b` | scripted local duel, logs `detcheck:` hashes; `detrollback=K` SyncTest; `detevery`, `detdump` |
| `?shiptest=code,target&stopt=...` | the ship test (used by `shiptest.mjs`) |
| `?detai=trained,hard` | AI vs AI at those difficulties, with `detai:` logs |
| `?heist=code,code` | jump straight into the heist with those ships; `heisttest=1/2/3` autopilot checks; `detheist=1` |
| `?fxlab=1` | effects lab (`fxlab.rs`); also `boomlab` (`vfx.rs`), `bladefx` (`bladefx.rs`), `fxdt=S` fixed frame step |
| `?aidemo=a+b+c,d+e+f` | AI-vs-AI fleet melee for captures; `demohp=N`, `demotgt=N`, `demozoom=W`, `nohud` |
| `?arena=canon\|classic`, `?steer=classic\|default\|inertial` | override the saved settings |
| `?room=CODE&join=1`, `?name=NAME`, `?melee=1`, `?mission=heist` | online invite links; `humans=N&ai=M` starts by itself once N humans are ready |
| `?battle=CODE` | open battle: straight into a running fight with everyone else on that link (Star Control 1+2 ships, at most 4 players); `meter=100` enters with a full hyper meter, `ai=1` with an AI ship (also a button for the host) |
| `?net=host` | legacy host-authoritative online mode (no hyper combos) |
| `?netsim=LAT,JIT,LOSS`, `?god=1`, `?killat=TICK`, `?ships=a,b\|all` | online test helpers |
| `?touch=fly\|aim\|twostage\|go\|twin\|follow\|tilt\|turn`, `?aimhelp=0` | touch steering scheme and aim help, over the saved ones |
| `?touchtest=ship,ship` | straight into a match against an idle second player, with `touch:` logs (`touch.mjs`) |
| `?signal=wss://...`, `?turn=...&turn_user=...&turn_cred=...` | override signaling / TURN |

### Screenshots and videos

`shiptest.mjs` already saves a screenshot per phase. For a custom capture, write a short
Playwright script modelled on `shots.mjs`: launch Chromium with
`--use-angle=swiftshader --enable-unsafe-swiftshader --ignore-gpu-blocklist --autoplay-policy=no-user-gesture-required`,
serve the dist, open e.g. `/?shiptest=taubo,earcr&detcheck=1000&seed=7&stopt=ult=60,mash`
(add `&nohud=1` for clean footage) and call `page.screenshot()`. For video, create the
context with `recordVideo: { dir, size }` (ffmpeg ships with the Playwright browsers); the
`.webm` is written when the context closes. Software rendering is slow, so keep clips short.

---

## 4. Assets

- `assets/ships/<code>.ini` / `<code>.txt`: TW-Light stat sheets and lore (canon data; don't
  edit stats to tune).
- `assets/ships/<code>/{sprites,sounds,manifest.json}`: classic art and sounds extracted from
  the legacy `.dat` files (`cargo run --bin extract_dat --features tools`).
- `assets/ships_hd/<code>/r00.png … r63.png` + `meta.json`: HD rotation frames (64 headings,
  2x scale), listed in `assets/ships_hd/index.json` (154 ships). Extra parts (turrets, hyper art)
  live in subfolders with their own README/manifest. Made by `artgen/` (see `artgen/SPEC.md`).
  HD art is purely visual: colliders come from the classic sprites.
- `assets/ultimate/`: hyper-combo captain portraits (`portrait_<code>.png`), voices
  (`<code>_voi.wav`) and phase sounds.
- `assets/shaders/*.wgsl`: materials (portrait fade, glows, blade, `hyper_beam.wgsl`, ...).
- `assets/ai/*.pol`: trained AI policies, embedded into the binary by `build.rs`. Export from a
  training checkpoint with `python tools/train/export_policy.py in.npz assets/ai/<ship>_vs_<opp>.pol`.
- `assets/sfx`, `assets/music`, `assets/fonts`, `assets/ui`, `assets/asteroids`.

---

## 5. The owner's design rules

1. **Gameplay matches TW-Light canon** for ship stats and weapons. Port from
   `reference/tw-light/src/ships/shp<code>.cpp` + the ini, cite the canon in comments, and
   check `docs/PARITY_AUDIT.md` for approved exceptions before changing behaviour.
2. **No placeholder squares or polygons in visuals.** Use circles and curvy, elegant shapes;
   glows fade out softly with no square edges (soft-edged shaders, radial falloff).
3. **Hyper combos are MvC2-level spectacle** with copious effects, **and the enemy must have
   counterplay** (dodge it, escape it, or shoot it away). See `docs/HYPER_COMBOS.md`.
4. **Keep reports to the owner short.**

---

## 6. Workflow

- **Pushing `claude/repository-review-u5WAK` deploys the live site** (so do `main` and
  `claude/review-timewarp-legacy-ABWTL`; see `.github/workflows/web.yml`). New contributors
  should work on their own feature branch and let the owner merge.
- Commit messages: a short imperative subject naming the area ("Heist walls: damped bounce
  that never spins the ship"), then a body explaining what and why. Follow any attribution
  lines the session asks for.
- Don't open pull requests unless asked. Don't commit build output (`target/`, `dist/`).
- **No secrets in the repo.** `src/netplay.rs` contains hardcoded metered.ca TURN credentials
  as a fallback only; don't copy them anywhere else or add more. The preferred relay is the
  signaling worker's `/turn` endpoint (`signal/README.md`).
- Other agents may be editing files in the same checkout: `git add` only the files you changed.

---

## 7. Gotchas

- **Steering:** the Steering setting (`AngularControlOverride`, `M` key) defaults to
  **Inertial** (momentum turning, impact spin). Canon 64-step turning and no-spin collisions
  apply only under Classic / per-ship Default. Test turning-sensitive changes under both
  (`?steer=classic`).
- **Arena wrap:** the arena is a torus. Use `physics::min_image` / `nearest_image` for
  distances and directions; a naive `b - a` is wrong near the edges. Bodies are drawn at the
  image nearest the camera by `apply_toroidal_render_offset`. Arena size depends on the Arena
  setting (Original ±1920 by default, or the large ±3000).
- **`ship.rs` is huge:** grep for the system or component name; read its neighbourhood only.
- **Build time:** a native or wasm build takes minutes; batch your edits.
- **Hyper combo time freeze:** while a cinematic freezes time, `FixedUpdate` does not run at
  all; only `UltimateSim` does. Timers that must hold during a freeze should count gameplay
  ticks.
- **Online modes:** rollback is the default; the legacy `net=host` path can't run hyper combos.
  Code that is online-only checks `Option<Res<rollnet::OnlineMatch>>`.
- **Deprecated docs:** `NETCODE_REFACTOR.md` and `AUDIT_FINDINGS.md` describe the
  host-authoritative path, which is no longer the default. Some code comments still point to them.

---

## 8. Docs index

| Doc | Contents |
|---|---|
| `README.md` | Features, controls, build and run |
| `docs/HYPER_COMBOS.md` | Hyper combo system, how to add one, every combo, planned ones |
| `docs/EXTENSIBILITY.md` | How to add a ship, an ability or a mechanic |
| `docs/PARITY_AUDIT.md` | Canon parity audit and owner decisions (current) |
| `docs/SHIP_AUDIT.md` | Older per-ship audit (historical) |
| `docs/AI_TRAINING.md` | RL environment, training, Trained AI |
| `docs/coop-missions.md` | Heist design and status |
| `docs/ROADMAP.md` | Status and what's next |
| `assets/ai/README.md` | The shipped policies and their eval results |
| `artgen/SPEC.md` | HD art output format |
