# Training AI opponents with reinforcement learning

Groundwork for learned opponents: one policy, conditioned on its own ship
and the enemy ship, trained by PPO through self-play, later cut into
difficulty tiers (checkpoints) and used to build a ship-vs-ship win-rate
table.

Pieces:

| Piece | Where |
|---|---|
| Headless environment (Rust) | `src/train_env.rs`, binary `train_env` (cargo feature `train`) |
| Gymnasium wrapper, vector env | `tools/train/starcon_env.py` |
| PPO, plain numpy (CPU smoke runs) | `tools/train/ppo_np.py`, network in `tools/train/policy_np.py` |
| PPO, PyTorch (GPU, self-play league) | `tools/train/ppo_torch.py` |
| Win-rate evaluation | `tools/train/eval.py` |

## 1. The headless environment

`train_env` is the game itself (`src/main.rs` built a second time with
`--features train`), so every gameplay plugin, ship and rule is the real
one. It differs from the game binary in how it runs the app:

* **No window, no GPU.** `DefaultPlugins` with no primary window, winit
  disabled, `RenderPlugin` with `WgpuSettings { backends: None }` (so no
  render sub-app exists), audio disabled. Assets still load from `assets/`
  (`STARCON_ASSETS` overrides the path): the ship catalog is compiled in
  and the hull sprites are decoded on the CPU because the ship colliders
  are traced from them. The only game change this needed: `VfxPlugin`
  skips the bevy_enoki particle render plugins when there is no render
  sub-app (it registers the asset types instead).
* **No menus.** On `reset` it writes `MatchConfig` (slot 0 = the agent,
  slot 1 = builtin AI or a second external player), `MatchSeed`,
  `AiDifficulty`, `NetRole::Solo`, and enters `InMatch` (or goes through
  `Resetting`, the rematch path, when a match is running). It waits until
  both ships' collider polygons have loaded, so hulls match the real game.
* **Ticks as fast as possible.** Bevy's fixed loop is parked (one-hour
  timestep, as the rollback driver in `rollnet` does) and each 64 Hz sim
  tick runs directly through `rollback::run_sim_tick` (the `FixedMain`
  schedule: input, AI, ships, physics, damage, death and winner
  detection). The frame `Update` schedule (HUD, sprites, camera) doesn't
  run during an episode; pass `update_every: N` to run it every N steps
  if you ever need it.
* **Same input path as a human.** A system in `SlotInputProducerSet`,
  right after the keyboard producer, writes the protocol's buttons into
  `SlotInputs` (held / just pressed / just released, bang-bang `turn`
  like the keyboard reader). The builtin AI (`src/ai.rs`) writes its own
  slot after that set, exactly as in a solo game.
* **Not reachable from the agent:** the hyper combo (it needs the BACKWARD
  key, which isn't one of the five actions), touch absolute-aim, melee
  fleets.

Build (the release build is the fast one for training; the dev build is
fine for testing):

```
cargo build --release --features train --bin train_env
```

Tight on disk? A dev build of `train_env` is a 2 GB binary plus ~4 GB of
incremental cache; `CARGO_INCREMENTAL=0 cargo build --features train --bin
train_env && strip target/debug/train_env` leaves ~130 MB.

The normal game build and the wasm build don't see any of this
(`train_env.rs` is behind `cfg(feature = "train")`).

### Protocol

One JSON object per line on stdin, one reply line on stdout (logs go to
stderr; `STARCON_TRAIN_LOG=info` turns them up).

```
{"cmd":"info"}
  -> {"obs_dim":80,"k_proj":8,"n_classes":153,"classes":["earcr",...],"tick_hz":64,"buttons":[...]}
{"cmd":"reset","ship_a":"kzedr","ship_b":"spael","seed":1,"opponent":"builtin_ai",
 "difficulty":"medium","ticks_per_step":4,"max_ticks":19200,
 "draw_penalty":0.8,"shaping":0.5,"step_penalty":0.0}
  -> {"obs":[[...slot 0...],[...slot 1...]],"info":{...}}
{"cmd":"step","a":[0,1,1,1,0],"b":[0,0,1,0,0]}
  -> {"obs":[[..],[..]],"reward":[r0,r1],"done":false,"truncated":false,"info":{...}}
{"cmd":"close"}
```

* `opponent`: `"builtin_ai"` (slot 1 flown by the game AI; `b` is ignored)
  or `"external"` (slot 1 takes `b`; self-play).
* Actions: 5 buttons `[left, right, thrust, fire, special]` (0/1), held
  for `ticks_per_step` sim ticks (default 4 = 62.5 ms, 16 decisions/s).
* Observations and rewards are returned for both slots (symmetric), so
  self-play needs no second call.
* `info`: `tick`, `crew [a,b]`, `crew_max`, `battery`, `winner` (0, 1 or
  null), `ships`, `timeout`.
* Reward options (per episode, at `reset`): `draw_penalty` (default 0.8),
  `shaping` (default 0), `step_penalty` (default 0), `max_ticks` (default
  19200 = 5 minutes of sim). See section 2.
* `done` = the episode is over: a ship died, or the `max_ticks` cap was
  hit with a non-zero `draw_penalty` (a penalised timeout is a real
  outcome). With `draw_penalty: 0` the cap is reported as `truncated`
  instead (trainers then bootstrap). After either, send `reset`.
* Errors come back as `{"error":"..."}`.

### Speed

Measured on this 4-core dev container (other builds running), dev profile
(`opt-level = 1` for the game crate, deps at 3):

| Setup | Sim ticks/s |
|---|---|
| 1 process, pure sim (64 ticks per step) | 1 800 - 2 500 |
| 1 process, 4 ticks per step (protocol + observation included) | 1 650 - 1 900 (~420-480 agent steps/s) |
| 1 process, 1 tick per step | ~950 - 1 500 (per-step overhead ~0.5 ms) |
| 4 processes inside `ppo_np.py` (trainer on the same cores) | 600 - 980 total (150-245 agent steps/s) |

The machine was shared with other compile jobs (load average 5-11 on 4
cores), so these are pessimistic. Reset (between episodes) takes ~40 ms;
process start-up ~0.7 s. The release build should be noticeably faster
(not measured here, to save disk).

Each process runs its schedules on the single-threaded executor (the sim
is hundreds of small systems; the multi-threaded executor's dispatch cost
dominated). `STARCON_TRAIN_MT=1` switches back. Same seed + same actions
give bit-identical episodes across processes (checked by hashing every
reply over two episodes in two separate processes).

The release build is faster still. Throughput scales with processes (one
core each).

## 2. Observation, action, reward

Observation: `float32[80]`, egocentric — directions are in the own ship's
frame (+y = nose, +x = starboard), positions are minimum-image (wrap-aware,
`physics::min_image`) and divided by 1000 world units, velocities by 1000
wu/s.

| idx | feature |
|---|---|
| 0-1 | own heading sin, cos (world frame) |
| 2 | own angular velocity / 5 |
| 3-4 | own velocity (body frame) |
| 5-6 | enemy relative position (body) |
| 7 | enemy distance |
| 8-9 | enemy relative velocity (body) |
| 10-11 | enemy heading relative to ours: sin, cos |
| 12 | enemy angular velocity / 5 |
| 13-14 | unit direction to enemy (body) |
| 15-18 | own crew/max, crew/42, battery/max, battery max/42 |
| 19-22 | enemy crew/max, crew/42, battery/max, battery max/42 |
| 23 | enemy alive |
| 24-26 | planet relative position (body), distance (10 if none) |
| 27 | episode time / max_ticks |
| 28-29 | own speed, enemy speed |
| 30-77 | 8 nearest hostile projectiles x (rel pos 2, rel vel 2, present, damage/10) |
| 78 | own ship class index (into `ALL_CLASSES`) |
| 79 | enemy ship class index |

"Hostile projectile" = any `Projectile` not on the own slot's projectile
collision layer (so it includes the enemy's fighters' shots and neutral
hazards that use `Projectile`). The last two entries are integers meant
for an embedding table; the networks here use 256 rows so ships added
later still fit.

Action: `MultiBinary(5)` — left, right, thrust, fire, special.

Reward (for each slot), designed so the outcome dominates:

```
final step:  +1 win, -1 loss, -draw_penalty on a timeout or a double kill
every step:  + shaping * (enemy crew lost this step / enemy max crew)
             - step_penalty
```

* `draw_penalty` (default 0.8) punishes both sides for running out the
  clock, so neither can farm a draw by kiting; the cap is 5 minutes.
* There is no term for own crew lost: spending crew (Ur-Quan fighters,
  Shofixti glory device, ...) is free, and a win pays for it. Losing
  crew to the enemy still hurts through the higher chance of losing.
* `shaping` is an optional dense bonus for damage dealt (enemy crew
  decreases only; it can't tell our hits from the enemy spending its own
  crew, which is rare among the builtin AI's moves). The trainers anneal
  it linearly from `--shaping` (0.5) to 0 over the first
  `--shaping-until` (0.5) of the run, so the final policy optimises the
  outcome alone.
* `step_penalty` defaults to 0 (the draw penalty already does that job).

## 3. Python side

```
python -m venv venv && . venv/bin/activate     # Windows: venv\Scripts\activate
pip install -r tools/train/requirements.txt
python tools/train/eval.py random -n 8          # sanity check, uses target/*/train_env
```

`starcon_env.StarconEnv` is a `gymnasium.Env` (agent = slot 0; for
self-play pass `opponent="external"` and `opponent_policy=callable`).
`make_vec_env(n, ...)` runs n processes with `AsyncVectorEnv`.
`STARCON_TRAIN_ENV` points at a specific binary.

### Smoke training (CPU, numpy)

```
python tools/train/ppo_np.py --ship-a kzedr --ship-b spael --envs 4 --steps 1000000 \
    --lr 1e-3 --epochs 8 --gamma 0.997 --out runs/smoke
python tools/train/eval.py runs/smoke/latest.npz --ship-a kzedr --ship-b spael -n 100
```

`eval.py` also prints the button duty cycle (how often each button is
held), the mean distance to the enemy, and the crew lost while special is
held (for the Ur-Quan, roughly the crew spent on fighters).

Results with the current reward (Ur-Quan `kzedr` agent vs Spathi `spael`
builtin AI on Medium; 4 envs; dev build; a busy 4-core container, load
average 7-15 from other jobs; `--lr 1e-3 --epochs 8 --gamma 0.997`,
draw penalty 0.8, 5-minute cap, shaping 0.5 annealed to 0 by 500k steps;
stopped at 492k agent steps ≈ 8.5 hours of game time, ~65 min wall
clock at 110-230 agent steps/s):

| update | agent steps | episodes | shaping | win / draw / loss (last 50 episodes) | entropy | special held |
|---|---|---|---|---|---|---|
| 25 | 26k | 7 | 0.48 | 0.57 / 0.00 / 0.43 | 3.14 | 0.46 |
| 50 | 51k | 17 | 0.45 | 0.71 / 0.00 / 0.29 | 2.86 | 0.47 |
| 100 | 102k | 36 | 0.40 | 0.61 / 0.03 / 0.36 | 2.62 | 0.54 |
| 150 | 154k | 53 | 0.35 | 0.62 / 0.06 / 0.32 | 2.51 | 0.46 |
| 200 | 205k | 70 | 0.30 | 0.52 / 0.08 / 0.40 | 2.57 | 0.65 |
| 250 | 256k | 84 | 0.25 | 0.44 / 0.14 / 0.42 | 2.49 | 0.59 |
| 300 | 307k | 100 | 0.19 | 0.46 / 0.14 / 0.40 | 2.53 | 0.63 |
| 400 | 410k | 133 | 0.09 | 0.50 / 0.10 / 0.40 | 2.60 | 0.53 |
| 480 | 492k | 160 | 0.01 | 0.56 / 0.10 / 0.34 | 2.68 | 0.51 |

Evaluation, 100 episodes each (`eval.py`, sampled actions, 5-minute cap,
draw penalty 0.8). "Duty" = fraction of steps each button is held;
"crew spent" = own crew lost on steps with special held (≈ fighters
launched); distance = mean distance to the enemy in world units:

| policy | win | draw | loss | mean return | duty L/R/thrust/fire/special | distance | crew spent |
|---|---|---|---|---|---|---|---|
| idle (no buttons) | 0.07 | 0.56 | 0.37 | -0.75 | 0 / 0 / 0 / 0 / 0 | 1252 | 0 |
| hold thrust + fire | 0.34 | 0.22 | 0.44 | -0.28 | 0 / 0 / 1 / 1 / 0 | 1213 | 0 |
| uniform random | **0.55** | 0.25 | 0.20 | +0.15 | .50 / .50 / .50 / .50 / .50 | 1213 | 18.9 |
| PPO @ 61k | 0.50 | 0.11 | 0.39 | +0.02 | .46 / .49 / .50 / .52 / .49 | 1224 | 21.1 |
| PPO @ 246k | 0.37 | 0.16 | 0.47 | -0.23 | .43 / .46 / .54 / .58 / .61 | 1299 | 28.7 |
| PPO @ 492k | 0.50 | 0.13 | 0.37 | +0.03 | .48 / .50 / .49 / .55 / .53 | 1282 | 23.1 |

What this shows:

* The new reward changes the game a lot: with timeouts penalised and 5
  minutes on the clock, even random button presses win 55% (random
  presses launch Ur-Quan fighters constantly, ~19 crew per episode, and
  the fighters chase the Spathi down). Draws dropped from 65% to 25% for
  the random policy.
* The trained policy has **not** learned to beat random yet. It does use
  fighters (it spends a little more crew on them than random and holds
  special slightly more), and it draws less than random, but it loses
  more, and its button probabilities are still close to 0.5 (entropy
  2.7 of a maximum 3.47). It does not chase: mean distance to the Spathi
  is no smaller than random's. Win rate during training peaked early
  (while the damage shaping was strong) and dipped mid-run, then
  partly recovered as shaping went to 0.
* The limiting factor is samples of the outcome: 492k steps were only
  160 episodes (≈3,100 steps each at 16 decisions/s), so the policy saw
  the terminal reward 160 times. This needs to be one to two orders of
  magnitude larger: tens of millions of steps, i.e. the GPU machine with
  many env processes and the release build.

Things to try on the GPU machine besides more steps: `--gamma 0.999`
(the outcome is thousands of steps away), `ticks_per_step: 8` (halves the
decisions per episode), keeping a small shaping coefficient longer
(e.g. `--shaping-until 0.8`), a larger network, and checking that the
value loss tracks the outcome (log.csv `v`).

#### First smoke run (old reward, kept for comparison)

The first reward was damage dealt minus damage taken (crew deltas), ±1
for win/loss, 0 for a timeout, 1e-4 per-step penalty, 3-minute cap.
Results of that run (Ur-Quan `kzedr`
agent vs Spathi `spael` builtin AI on Medium, 4 envs, dev build on a
busy 4-core container, `--lr 1e-3 --epochs 8 --max-seconds 120`,
stopped at 257k agent steps ≈ 4.5 hours of game time, ~25 min):

| update | agent steps | episodes | mean return (last 50) | win / draw / loss | entropy |
|---|---|---|---|---|---|
| 10 | 10k | 4 | -0.03 | 0.00 / 1.00 / 0.00 | 3.31 |
| 50 | 51k | 27 | +0.01 | 0.19 / 0.74 / 0.07 | 2.97 |
| 100 | 102k | 55 | +0.14 | 0.24 / 0.70 / 0.06 | 2.72 |
| 160 | 164k | 88 | +0.20 | 0.20 / 0.80 / 0.00 | 2.55 |
| 210 | 215k | 119 | -0.07 | 0.16 / 0.76 / 0.08 | 2.59 |
| 251 | 257k | 141 | -0.10 | 0.14 / 0.78 / 0.08 | 2.61 |

Evaluation, 40 episodes each, 3-minute cap (`eval.py`):

| policy | win | draw | loss | mean return |
|---|---|---|---|---|
| idle (no buttons) | 0.00 | 0.90 | 0.10 | -0.33 |
| hold thrust + fire | 0.20 | 0.55 | 0.25 | -0.20 |
| uniform random buttons | 0.25 | 0.65 | 0.10 | +0.04 |
| PPO @ 164k steps (sampled) | 0.30 | 0.50 | 0.20 | -0.08 |
| PPO @ 246k steps (sampled) | 0.17 | 0.70 | 0.12 | -0.17 |

So at this budget the policy is **not yet better than random**: the
pipeline works end to end (rewards flow, entropy falls, KL ~0.015 per
update, losses dropped for a while), but a few hundred thousand steps
is far too little for this matchup. An earlier run at `--lr 3e-4
--epochs 4` (150k steps) barely moved at all (KL ~0.001). Gradients of
the numpy PPO were checked numerically against finite differences.

Why that matchup was hard under the old reward (and why it changed):

* The Spathi AI kites and the Ur-Quan Dreadnought is slow, so most games
  ended in a timeout draw, which cost nothing: the win signal was rare.
* Ur-Quan fighters (the special) cost crew to launch, and own crew loss
  was counted as damage taken, so the reward discouraged the very weapon
  that catches a Spathi.

## 4. Long training on the GPU machine

Note: `ppo_torch.py` could not be run in the container this was built in
(no PyTorch wheels reachable, no disk for the CUDA ones); it mirrors the
numpy trainer, whose gradients were checked, and shares its env pool and
`.npz` format, but treat its first run as a shake-down: start with a few
updates (`--steps 50000 --envs 4`) and check `log.csv` and `eval.py` on
the exported `latest.npz`.

The bottleneck is the simulation, not the network: the GPU makes the PPO
update cheap, but you want as many env processes as you have CPU cores.

1. Install Rust (rustup) and, on Windows, the MSVC build tools; clone the
   repo.
2. Build the env in release:
   `cargo build --release --features train --bin train_env`
   (`target/release/train_env[.exe]`; the Python side finds it).
3. Python 3.11+ venv, then torch for your CUDA version from
   pytorch.org (e.g. `pip install torch --index-url
   https://download.pytorch.org/whl/cu128`), then
   `pip install -r tools/train/requirements-gpu.txt`.
4. Check: `python tools/train/eval.py random -n 8`.
5. One matchup vs the builtin AI (to validate the pipeline at scale):
   ```
   python tools/train/ppo_torch.py --ship-a kzedr --ship-b spael --envs 16 \
       --steps 20000000 --out runs/kzedr_spael
   ```
6. Self-play over all ships (the real run):
   ```
   python tools/train/ppo_torch.py --ship-a all --ship-b all --selfplay \
       --envs 24 --n-steps 512 --steps 1000000000 --anneal-lr --out runs/league
   ```
   Each episode samples both ships. Slot 1 is the current policy (50%),
   a past snapshot from `runs/league/pool/` (40%) or the builtin AI (10%,
   which keeps a fixed yardstick: `win_builtin` in the log). A snapshot is
   added to the pool every 50 updates. Resume with `--resume
   runs/league/latest.pt`.
7. Watch `runs/<name>/log.csv` (win rate vs builtin, self-play win rate
   ≈ 0.5, entropy, KL). Evaluate any checkpoint with `eval.py` (works on
   the exported `.npz`, no torch needed).

Expect the matchup run to need a few million steps, and the all-ships
league hundreds of millions (153 ships x 153 opponents); a bigger network
(`--hidden 256`) is reasonable for the league.

## 4b. Playing a policy in the game ("Trained" AI)

1. Copy the checkpoint to `assets/ai/<ship>_vs_<opp>.npz` (game ship codes,
   e.g. `spael_vs_kzedr` = Spathi trained against the Ur-Quan).
2. `python tools/train/export_policy.py assets/ai/spael_vs_kzedr.npz assets/ai/spael_vs_kzedr.pol`
   (actor only; `ticks_per_step` and the match cap come from the
   checkpoint's training args, or `--ticks-per-step` / `--max-ticks`).
3. Rebuild: `build.rs` embeds every `assets/ai/*.pol` (native and wasm).
   `cargo test embedded_policies_parse` checks they load.

Pick "Trained" in the AI difficulty setting. An AI ship uses the policy
for its class trained against the current enemy class, else any policy
for its class, else the scripted AI on Hard (`src/ai_policy.rs`; the
observation is shared with training in `src/ai_obs.rs`). Harness:
`?detcheck=1500&ships=spael,kzedr&detai=trained,hard&detrollback=8`
(native: `STARCON_DETAI=trained,hard`) logs `detai:` lines with each
slot's held buttons and crew.

## 5. Next steps

* **Self-play league proper:** prioritised opponent sampling (play more
  against snapshots you lose to), main exploiters, per-ship curricula
  (start with a handful of ships, widen).
* **Human-like play:** a reaction delay (act on observations k steps old)
  and an APM cap / minimum button hold time, so the bot is fun rather
  than frame-perfect. Both are wrapper-side changes; the delay can also be
  part of the in-game evaluation.
* **Difficulty tiers:** checkpoints at increasing win rates vs the builtin
  AI (e.g. 30 / 50 / 70 / 90%), plus the delay/APM knobs and sampling
  temperature.
* **Matchup table:** round-robin of the final policy (and tiers) over all
  ship pairs with `eval.py --opponent ckpt.npz`, Elo per checkpoint,
  per-ship win rates to spot over/under-powered ships.
* **In-game policy:** the network is a 2x128 tanh MLP plus an 8-dim class
  embedding (≈30k floats). Evaluate it in Rust directly: read the `.npz`
  arrays (or a converted flat `.bin`) into a `Resource`, build the same
  observation vector from the sim state (port `observe()` from
  `train_env.rs` to a shared module), threshold sigmoid > 0.5, and write
  the buttons into `SlotInputs` from a system next to `tick_ai_pilots`.
  Plain f32 matmuls in a fixed order are deterministic on every platform
  including wasm, so it is rollback-safe. Add it as a new `AiDifficulty`
  tier.
* **Observation extras worth trying:** own projectiles, nearest asteroids,
  weapon cooldown / special readiness, enemy sub-entities (fighters,
  mines), a few frames of history.
