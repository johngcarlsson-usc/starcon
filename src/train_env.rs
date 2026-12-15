//! Headless reinforcement-learning environment (`train_env` binary).
//!
//! Build with `cargo build --release --features train --bin train_env`.
//! The binary runs the real game App (every gameplay plugin, the same
//! per-slot input path as a human player) with no window and no GPU, and
//! is driven step by step over stdin/stdout with one JSON object per
//! line. See `docs/AI_TRAINING.md` for the protocol, the observation /
//! action / reward spec and the Python wrapper in `tools/train/`.
//!
//! How it runs the simulation: Bevy's own fixed-step loop is parked (huge
//! timestep, like the rollback session driver in `rollnet`), and each
//! simulation tick is run directly with [`crate::rollback::run_sim_tick`],
//! as fast as the CPU allows. The frame-level `Update` schedule (HUD,
//! sprites, audio, asset bookkeeping) only runs while setting a match up
//! and, optionally, every `update_every` steps to let render-side
//! entities expire; none of it feeds the simulation.
//!
//! Requests (stdin):
//!   {"cmd":"info"}
//!   {"cmd":"reset","ship_a":"kzedr","ship_b":"spael","seed":1,
//!    "opponent":"builtin_ai"|"external","ticks_per_step":4,
//!    "max_ticks":19200,"difficulty":"easy"|"medium"|"hard",
//!    "draw_penalty":0.8,"shaping":0.0,"step_penalty":0.0,"update_every":0,
//!    "arena_half":0 (training-only smaller arena; 0 = normal)}
//!   {"cmd":"step","a":[l,r,thrust,fire,special],"b":[...]}
//!   {"cmd":"close"}
//! Responses (stdout), one line each:
//!   reset -> {"obs":[[..slot0..],[..slot1..]],"info":{..}}
//!   step  -> {"obs":[..],"reward":[r0,r1],"done":bool,"truncated":bool,"info":{..}}
//! Reward per slot: +1 win / -1 loss / -draw_penalty on a timeout or
//! double kill, plus `shaping` x (enemy crew lost / enemy max crew) each
//! step, minus `step_penalty`. With draw_penalty 0 a timeout is reported
//! as `truncated` instead of `done`.
//! `info` = {"tick","crew":[a,b],"crew_max":[a,b],"battery":[a,b],"winner":0|1|null,"timeout"}.
//! Errors -> {"error":"..."}.

use std::io::{BufRead, Write};

use avian2d::prelude::{AngularVelocity, CollisionLayers, LinearVelocity, Position, Rotation};
use bevy::prelude::*;
use serde_json::{json, Value};

use crate::input::{PlayerInput, SlotInputs, INPUT_FIRE, INPUT_LEFT, INPUT_RIGHT, INPUT_SPECIAL, INPUT_THRUST};
use crate::ship::{Battery, Crew, MatchConfig, PlayerKind, Projectile, Ship, ShipClass, SlotConfig, ALL_CLASSES};
use crate::AppState;

/// Hostile projectiles reported per observation (nearest first).
pub const K_PROJ: usize = 8;
/// Floats per projectile slot: rel pos (2), rel vel (2), present, damage.
const PROJ_F: usize = 6;
/// Length of the observation vector (the last two entries are the own
/// and enemy ship class indices into `ALL_CLASSES`, for an embedding).
pub const OBS_DIM: usize = 30 + K_PROJ * PROJ_F + 2;
/// World-unit scale for positions and velocities in the observation.
const POS_SCALE: f32 = 1000.0;
const VEL_SCALE: f32 = 1000.0;
/// Reference crew/battery for the absolute (unnormalised) features.
const REF_POOL: f32 = 42.0;

/// True when this process should run as the training environment: the
/// `train_env` binary itself, or the game binary with `--train-env`.
pub fn requested() -> bool {
    let mut args = std::env::args();
    let exe = args.next().unwrap_or_default();
    let stem = std::path::Path::new(&exe)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    stem == "train_env" || args.any(|a| a == "--train-env")
}

/// Buttons for slots driven from the protocol. Applied by
/// [`train_inputs`], which runs in the input producer set right after the
/// keyboard producer, so every gameplay system sees them exactly like a
/// human player's keys (and the builtin AI, which writes its own slot
/// after the producer set, is untouched).
#[derive(Resource, Default)]
struct TrainInputs {
    external: [bool; 2],
    buttons: [u8; 2],
    last: [u8; 2],
}

fn train_inputs(mut ti: ResMut<TrainInputs>, mut inputs: ResMut<SlotInputs>) {
    for slot in 0..2 {
        if !ti.external[slot] {
            continue;
        }
        let cur = ti.buttons[slot];
        let prev = ti.last[slot];
        // Keyboard steering is bang-bang with LEFT winning a LEFT+RIGHT
        // chord, as in `input::read_local_input`.
        let turn = if cur & INPUT_LEFT != 0 {
            100
        } else if cur & INPUT_RIGHT != 0 {
            -100
        } else {
            0
        };
        inputs.held[slot] = PlayerInput { buttons: cur, turn, ..default() };
        inputs.just_pressed[slot] = PlayerInput { buttons: cur & !prev, ..default() };
        inputs.just_released[slot] = PlayerInput { buttons: !cur & prev, ..default() };
        ti.last[slot] = cur;
    }
}

/// Episode settings from the last `reset`.
struct Episode {
    classes: [ShipClass; 2],
    ticks_per_step: u32,
    max_ticks: u64,
    step_penalty: f32,
    /// Penalty for a timeout or a double kill, applied to both sides.
    draw_penalty: f32,
    /// Coefficient of the enemy-crew-lost shaping reward.
    shaping: f32,
    update_every: u32,
    steps: u64,
    /// Crew at the end of the previous step (for the damage reward).
    prev_crew: [i32; 2],
    crew_max: [i32; 2],
    done: bool,
}

pub fn run() {
    let mut app = App::new();
    let asset_root = std::env::var("STARCON_ASSETS")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/assets").to_string());
    app.add_plugins(
        DefaultPlugins
            .set(bevy::window::WindowPlugin {
                primary_window: None,
                exit_condition: bevy::window::ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            })
            .set(bevy::render::RenderPlugin {
                render_creation: bevy::render::settings::WgpuSettings {
                    backends: None,
                    ..default()
                }
                .into(),
                ..default()
            })
            .set(AssetPlugin {
                file_path: asset_root,
                meta_check: bevy::asset::AssetMetaCheck::Never,
                ..default()
            })
            .set(ImagePlugin::default_nearest())
            .set(bevy::log::LogPlugin {
                level: bevy::log::Level::WARN,
                filter: std::env::var("STARCON_TRAIN_LOG").unwrap_or_else(|_| "error,bevy_asset=off,bevy_render=off".into()),
                ..default()
            })
            .disable::<bevy::winit::WinitPlugin>()
            .disable::<bevy::audio::AudioPlugin>(),
    );
    // No audio device: keep the asset type so sound handles still work.
    app.init_asset::<bevy::audio::AudioSource>();
    crate::add_game(&mut app);
    app.init_resource::<TrainInputs>()
        .insert_resource(crate::splash::SplashDone)
        .add_systems(
            FixedUpdate,
            train_inputs
                .in_set(crate::input::SlotInputProducerSet)
                .after(crate::input::gather_slot_inputs)
                .run_if(in_state(AppState::InMatch)),
        );
    app.finish();
    app.cleanup();
    // One simulation per process, one core each: the single-threaded
    // executor skips the multi-threaded one's per-system dispatch cost
    // (the sim is many small systems), and many env processes then run
    // side by side. `STARCON_TRAIN_MT=1` keeps the multi-threaded one.
    if std::env::var("STARCON_TRAIN_MT").is_err() {
        for (_, schedule) in app.world_mut().resource_mut::<Schedules>().iter_mut() {
            schedule.set_executor_kind(bevy::ecs::schedule::ExecutorKind::SingleThreaded);
        }
    }
    // Park Bevy's fixed loop: ticks only run through `run_sim_tick`.
    app.world_mut()
        .resource_mut::<Time<Fixed>>()
        .set_timestep(std::time::Duration::from_secs(3600));

    // Reach the main menu (catalog loaded) before taking requests.
    for _ in 0..10_000 {
        app.update();
        if *app.world().resource::<State<AppState>>().get() == AppState::MainMenu {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let mut ep: Option<Episode> = None;
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(req) => match req["cmd"].as_str().unwrap_or("") {
                "info" => Ok(info_reply()),
                "reset" => reset(&mut app, &req).map(|(e, v)| {
                    ep = Some(e);
                    v
                }),
                "step" => match ep.as_mut() {
                    Some(e) => step(&mut app, e, &req),
                    None => Err("step before reset".into()),
                },
                "close" => break,
                other => Err(format!("unknown cmd {other:?}")),
            },
            Err(e) => Err(format!("bad json: {e}")),
        };
        let v = reply.unwrap_or_else(|e| json!({ "error": e }));
        let _ = serde_json::to_writer(&mut out, &v);
        let _ = out.write_all(b"\n");
        let _ = out.flush();
    }
}

fn info_reply() -> Value {
    let codes: Vec<&str> = ALL_CLASSES.iter().map(|c| c.code()).collect();
    json!({
        "obs_dim": OBS_DIM,
        "k_proj": K_PROJ,
        "n_classes": ALL_CLASSES.len(),
        "classes": codes,
        "tick_hz": 64,
        "buttons": ["left", "right", "thrust", "fire", "special"],
    })
}

fn class_from_code(code: &str) -> Option<ShipClass> {
    ALL_CLASSES.iter().copied().find(|c| c.code().eq_ignore_ascii_case(code))
}

fn buttons_from(v: &Value) -> u8 {
    let Some(a) = v.as_array() else { return 0 };
    let bits = [INPUT_LEFT, INPUT_RIGHT, INPUT_THRUST, INPUT_FIRE, INPUT_SPECIAL];
    a.iter()
        .zip(bits)
        .filter(|(x, _)| x.as_f64().is_some_and(|f| f > 0.5) || x.as_bool() == Some(true))
        .fold(0u8, |m, (_, b)| m | b)
}

fn reset(app: &mut App, req: &Value) -> Result<(Episode, Value), String> {
    let code = |k: &str, d: &str| -> Result<ShipClass, String> {
        let c = req[k].as_str().unwrap_or(d);
        class_from_code(c).ok_or_else(|| format!("unknown ship {c:?}"))
    };
    let a = code("ship_a", "kzedr")?;
    let b = code("ship_b", "spael")?;
    let builtin = req["opponent"].as_str().unwrap_or("builtin_ai") != "external";
    let seed = req["seed"].as_u64().unwrap_or(0);
    let difficulty = match req["difficulty"].as_str().unwrap_or("medium") {
        "easy" => crate::ai::AiDifficulty::Easy,
        "hard" => crate::ai::AiDifficulty::Hard,
        _ => crate::ai::AiDifficulty::Medium,
    };

    // Ship collider polygons come from the sprites; wait for both so the
    // match uses the same hulls as the real game (not the circle fallback).
    for _ in 0..20_000 {
        let polys = &app.world().resource::<crate::collider::ShipColliders>().polys;
        if polys.contains_key(&a) && polys.contains_key(&b) {
            break;
        }
        app.update();
        std::thread::sleep(std::time::Duration::from_micros(200));
    }

    {
        let world = app.world_mut();
        *world.resource_mut::<MatchConfig>() = MatchConfig {
            slots: vec![
                SlotConfig::human(a),
                SlotConfig { fleet: vec![b], kind: if builtin { PlayerKind::Ai } else { PlayerKind::Human } },
            ],
            melee: false,
            boss: false,
            invuln: false,
            heist: false,
        };
        world.resource_mut::<crate::rng::MatchSeed>().0 = seed;
        world.insert_resource(difficulty);
        world.insert_resource(crate::netcode::NetRole::Solo);
        world.insert_resource(crate::netcode::LocalHandle(0));
        *world.resource_mut::<TrainInputs>() = TrainInputs { external: [true, !builtin], ..default() };
        // Optional smaller arena (canon layout, wraps at ±arena_half); 0 = normal.
        crate::physics::set_train_arena_half(req["arena_half"].as_f64().unwrap_or(0.0) as f32);
        let in_match = *world.resource::<State<AppState>>().get() == AppState::InMatch;
        world
            .resource_mut::<NextState<AppState>>()
            .set(if in_match { AppState::Resetting } else { AppState::InMatch });
    }
    // Resetting -> (next frame) InMatch, whose OnEnter spawns the ships.
    for _ in 0..10 {
        app.update();
        let world = app.world_mut();
        if *world.resource::<State<AppState>>().get() == AppState::InMatch
            && world.query::<&Ship>().iter(world).count() >= 2
        {
            break;
        }
    }
    let world = app.world_mut();
    if world.query::<&Ship>().iter(world).count() < 2 {
        return Err("match did not start".into());
    }
    let snap = ships(world);
    let crew_max = [snap[0].map_or(1, |s| s.crew_max), snap[1].map_or(1, |s| s.crew_max)];
    let ep = Episode {
        classes: [a, b],
        ticks_per_step: req["ticks_per_step"].as_u64().unwrap_or(4).max(1) as u32,
        max_ticks: req["max_ticks"].as_u64().unwrap_or(64 * 300),
        step_penalty: req["step_penalty"].as_f64().unwrap_or(0.0) as f32,
        draw_penalty: req["draw_penalty"].as_f64().unwrap_or(0.8) as f32,
        shaping: req["shaping"].as_f64().unwrap_or(0.0) as f32,
        update_every: req["update_every"].as_u64().unwrap_or(0) as u32,
        steps: 0,
        prev_crew: [snap[0].map_or(0, |s| s.crew), snap[1].map_or(0, |s| s.crew)],
        crew_max,
        done: false,
    };
    let v = json!({ "obs": [observe(world, &ep, 0), observe(world, &ep, 1)], "info": info(world, &ep) });
    Ok((ep, v))
}

fn step(app: &mut App, ep: &mut Episode, req: &Value) -> Result<Value, String> {
    if ep.done {
        return Err("episode is over; reset".into());
    }
    {
        let mut ti = app.world_mut().resource_mut::<TrainInputs>();
        ti.buttons = [buttons_from(&req["a"]), buttons_from(&req["b"])];
    }
    let world = app.world_mut();
    let mut finished = false;
    for _ in 0..ep.ticks_per_step {
        crate::rollback::run_sim_tick(world);
        if *world.resource::<crate::hud::MatchPhase>() == crate::hud::MatchPhase::PostMatch {
            finished = true;
            break;
        }
    }
    crate::rollback::restore_virtual_time(world);
    ep.steps += 1;
    if ep.update_every > 0 && ep.steps % ep.update_every as u64 == 0 {
        app.update();
    }
    let world = app.world_mut();
    let tick = world.resource::<crate::rollback::SimTick>().0;
    let snap = ships(world);
    let crew = [snap[0].map_or(0, |s| s.crew), snap[1].map_or(0, |s| s.crew)];
    let timeout = !finished && tick >= ep.max_ticks;
    // A penalised timeout is a real outcome (terminal); with no draw
    // penalty it is just the episode cap (truncation, bootstrap).
    let timeout_terminal = timeout && ep.draw_penalty != 0.0;
    let winner = if finished { world.resource::<crate::hud::MatchOutcome>().winner } else { None };
    let mut reward = [0.0f32; 2];
    for s in 0..2 {
        let o = 1 - s;
        // Shaping: enemy crew lost (never own crew spent, and healing
        // doesn't count against us), as a fraction of its max.
        let dealt = (ep.prev_crew[o] - crew[o]).max(0) as f32 / ep.crew_max[o].max(1) as f32;
        reward[s] = ep.shaping * dealt - ep.step_penalty;
        if finished {
            reward[s] += match winner {
                Some(w) if w == s => 1.0,
                Some(_) => -1.0,
                None => -ep.draw_penalty,
            };
        } else if timeout_terminal {
            reward[s] -= ep.draw_penalty;
        }
    }
    ep.prev_crew = crew;
    ep.done = finished || timeout;
    let mut inf = info(world, ep);
    inf["timeout"] = json!(timeout);
    Ok(json!({
        "obs": [observe(world, ep, 0), observe(world, ep, 1)],
        "reward": reward,
        "done": finished || timeout_terminal,
        "truncated": timeout && !timeout_terminal,
        "info": inf,
    }))
}

#[derive(Clone, Copy)]
struct ShipSnap {
    entity: Entity,
    pos: Vec2,
    vel: Vec2,
    sin: f32,
    cos: f32,
    angvel: f32,
    crew: i32,
    crew_max: i32,
    batt: i32,
    batt_max: i32,
}

/// The ship of each slot (lowest entity id if a slot has several).
fn ships(world: &mut World) -> [Option<ShipSnap>; 2] {
    let mut out: [Option<ShipSnap>; 2] = [None, None];
    let mut q = world.query::<(
        Entity,
        &Ship,
        &Position,
        &Rotation,
        &LinearVelocity,
        &AngularVelocity,
        &Crew,
        &Battery,
    )>();
    for (e, ship, p, r, v, w, c, b) in q.iter(world) {
        let s = ship.player_slot;
        if s >= 2 || out[s].is_some_and(|o| o.entity < e) {
            continue;
        }
        out[s] = Some(ShipSnap {
            entity: e,
            pos: p.0,
            vel: v.0,
            sin: r.sin,
            cos: r.cos,
            angvel: w.0,
            crew: c.current.max(0),
            crew_max: c.max.max(1),
            batt: b.current.max(0),
            batt_max: b.max.max(1),
        });
    }
    out
}

fn info(world: &mut World, ep: &Episode) -> Value {
    let snap = ships(world);
    let tick = world.resource::<crate::rollback::SimTick>().0;
    let winner = if *world.resource::<crate::hud::MatchPhase>() == crate::hud::MatchPhase::PostMatch {
        world.resource::<crate::hud::MatchOutcome>().winner
    } else {
        None
    };
    json!({
        "tick": tick,
        "crew": [snap[0].map_or(0, |s| s.crew), snap[1].map_or(0, |s| s.crew)],
        "crew_max": ep.crew_max,
        "battery": [snap[0].map_or(0, |s| s.batt), snap[1].map_or(0, |s| s.batt)],
        "winner": winner,
        "ships": [ep.classes[0].code(), ep.classes[1].code()],
    })
}

/// Observation for `slot` (layout documented in docs/AI_TRAINING.md).
/// Directions are in the ship's own frame: +y = nose, +x = starboard.
fn observe(world: &mut World, ep: &Episode, slot: usize) -> Vec<f32> {
    let snap = ships(world);
    let mut o = Vec::with_capacity(OBS_DIM);
    let me = snap[slot];
    let en = snap[1 - slot];
    // Body frame of our ship (or world frame if we're dead).
    let (sin, cos) = me.map_or((0.0, 1.0), |m| (m.sin, m.cos));
    let fwd = Vec2::new(-sin, cos);
    let right = Vec2::new(cos, sin);
    let body = |v: Vec2| Vec2::new(v.dot(right), v.dot(fwd));
    let my_pos = me.map_or(Vec2::ZERO, |m| m.pos);
    let my_vel = me.map_or(Vec2::ZERO, |m| m.vel);

    // 0..5: own heading (world), angular velocity, velocity (body).
    o.extend([sin, cos, me.map_or(0.0, |m| m.angvel) / 5.0]);
    let v = body(my_vel) / VEL_SCALE;
    o.extend([v.x, v.y]);
    // 5..15: enemy relative state.
    match en {
        Some(e) => {
            let d = crate::physics::min_image(e.pos - my_pos);
            let dist = d.length();
            let rp = body(d) / POS_SCALE;
            let rv = body(e.vel - my_vel) / VEL_SCALE;
            let dir = if dist > 1e-3 { body(d) / dist } else { Vec2::ZERO };
            // Enemy heading relative to ours.
            let rel_sin = e.sin * cos - e.cos * sin;
            let rel_cos = e.cos * cos + e.sin * sin;
            o.extend([rp.x, rp.y, dist / POS_SCALE, rv.x, rv.y, rel_sin, rel_cos, e.angvel / 5.0, dir.x, dir.y]);
        }
        None => o.extend([0.0; 10]),
    }
    // 15..24: pools (fraction of max, and absolute / 42), enemy alive.
    for s in [me, en] {
        match s {
            Some(s) => o.extend([
                s.crew as f32 / s.crew_max as f32,
                s.crew as f32 / REF_POOL,
                s.batt as f32 / s.batt_max as f32,
                s.batt_max as f32 / REF_POOL,
            ]),
            None => o.extend([0.0; 4]),
        }
    }
    o.push(if en.is_some() { 1.0 } else { 0.0 });
    // 24..27: planet relative position (body) and distance.
    let mut pq = world.query_filtered::<&Position, With<crate::ship::Planet>>();
    match pq.iter(world).next() {
        Some(p) => {
            let d = crate::physics::min_image(p.0 - my_pos);
            let rp = body(d) / POS_SCALE;
            o.extend([rp.x, rp.y, d.length() / POS_SCALE]);
        }
        None => o.extend([0.0, 0.0, 10.0]),
    }
    // 27..30: episode time fraction, own speed, enemy speed.
    let tick = world.resource::<crate::rollback::SimTick>().0;
    o.push(tick as f32 / ep.max_ticks.max(1) as f32);
    o.push(my_vel.length() / VEL_SCALE);
    o.push(en.map_or(0.0, |e| e.vel.length()) / VEL_SCALE);
    // 30..30+K*6: nearest hostile projectiles (any projectile not on our
    // slot's projectile collision layer).
    let own_bit = 1u32 << (5 + slot.min(3));
    let mut shots: Vec<(f32, [f32; PROJ_F])> = Vec::new();
    let mut q = world.query::<(&Projectile, &Position, Option<&LinearVelocity>, Option<&CollisionLayers>)>();
    for (proj, p, v, layers) in q.iter(world) {
        if layers.is_some_and(|l| l.memberships.0 & own_bit != 0) {
            continue;
        }
        if me.is_some_and(|m| m.entity == proj.owner) {
            continue;
        }
        let d = crate::physics::min_image(p.0 - my_pos);
        let rp = body(d) / POS_SCALE;
        let rv = body(v.map_or(Vec2::ZERO, |v| v.0) - my_vel) / VEL_SCALE;
        shots.push((d.length_squared(), [rp.x, rp.y, rv.x, rv.y, 1.0, proj.damage as f32 / 10.0]));
    }
    shots.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for i in 0..K_PROJ {
        match shots.get(i) {
            Some((_, f)) => o.extend(f),
            None => o.extend([0.0; PROJ_F]),
        }
    }
    // Class indices (for an embedding on the Python side).
    o.push(crate::ship::class_to_index(ep.classes[slot]) as f32);
    o.push(crate::ship::class_to_index(ep.classes[1 - slot]) as f32);
    debug_assert_eq!(o.len(), OBS_DIM);
    o
}
