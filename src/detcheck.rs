//! Determinism + rollback probe (test harness only).
//!
//! Launch with `?detcheck=TICKS[&seed=N][&ships=earcr,spael]` (wasm URL)
//! or `STARCON_DETCHECK=TICKS` (native). The game skips the menu, starts
//! a local 1v1 with the given seed, drives both slots from a scripted
//! input pattern that depends only on the tick number, keeps crew topped
//! up (so the match never ends), and logs a hash of the simulation state
//! every `detevery` (default 30) ticks:
//!
//!   `detcheck: tick=N hash=H ships=S rest=R n=COUNT rng=SEED`
//!
//! Two instances with the same params must print identical lines if the
//! simulation is deterministic. It also logs the average/max cost of one
//! fixed tick.
//!
//! `detrollback=K` adds a SyncTest: after every tick the game rolls back
//! K ticks (`crate::rollback`), re-simulates them, and compares each
//! re-simulated tick's state against the original. Mismatches are logged
//! as `synctest: MISMATCH tick=N` followed by the differing bodies.

use std::collections::BTreeMap;

use avian2d::prelude::*;
use bevy::app::{RunFixedMainLoop, RunFixedMainLoopSystems};
use bevy::platform::time::Instant;
use bevy::prelude::*;

use crate::input::{PlayerInput, SlotInputs, INPUT_FIRE, INPUT_LEFT, INPUT_RIGHT, INPUT_SPECIAL, INPUT_THRUST};
use crate::rollback::{self, SimTick, SnapshotRing};
use crate::ship::{Battery, Crew, Ship, ShipClass};
use crate::AppState;

#[derive(Resource, Default)]
pub struct DetCheck {
    /// Number of fixed ticks to run; 0 = disabled.
    pub ticks: u64,
    pub seed: u64,
    pub ships: Option<(ShipClass, ShipClass)>,
    /// With `detai`: more ships (`ships=a,b,c`), on the second one's side.
    pub gang: Vec<ShipClass>,
    /// Hash every N ticks (default 30).
    pub every: u64,
    /// Dump every body from this tick on (0 = never).
    pub dump_from: u64,
    /// SyncTest rollback distance (0 = off).
    pub rollback: u64,
    /// Ship test mode (`shiptest=code[,target]`): slot 0 is placed facing
    /// a passive slot-1 target at close range and runs a fixed weapon
    /// script; `shiptest:` lines report crew/battery/shot counts.
    pub shiptest: bool,
    /// Per-ship scenario tweaks for the ship test (`stopt=` param).
    pub st: ShipTestOpts,
    /// `detheist=1`: run the co-op heist mission instead of a duel.
    pub heist: bool,
    /// `detai=A,B`: both slots are AI pilots at difficulties A and B
    /// (easy/medium/hard/trained), e.g. `trained,hard`; crew isn't topped
    /// up, and `detai:` lines log each slot's held buttons, crew and the
    /// match phase / winner.
    pub ai: Option<[crate::ai::AiDifficulty; 2]>,
    started: bool,
    done: bool,
    tick_start: Option<Instant>,
    cost_sum_ms: f64,
    cost_max_ms: f64,
    cost_n: u32,
    /// SyncTest: recorded (hash, body dump) per tick.
    recorded: BTreeMap<u64, (u64, Vec<String>)>,
    resimulating: bool,
    last_rolled: u64,
    mismatches: u32,
    checked: u64,
    rollback_ms_sum: f64,
    rollback_ms_max: f64,
    rollback_n: u32,
}

impl DetCheck {
    pub fn active(&self) -> bool {
        self.ticks > 0
    }
    pub fn apply(&mut self, key: &str, val: &str) {
        match key {
            "detcheck" => self.ticks = val.parse().unwrap_or(0),
            "seed" => self.seed = val.parse().unwrap_or(0),
            "detevery" => self.every = val.parse().unwrap_or(30),
            "detdump" => self.dump_from = val.parse().unwrap_or(0),
            "detrollback" => self.rollback = val.parse().unwrap_or(0),
            "ships" => {
                let mut it = val.split(',').filter_map(class_from_code);
                if let (Some(a), Some(b)) = (it.next(), it.next()) {
                    self.ships = Some((a, b));
                    self.gang = it.take(2).collect();
                }
            }
            "stopt" => self.st = ShipTestOpts::parse(val),
            "detheist" => self.heist = val == "1",
            "detai" => {
                use crate::ai::AiDifficulty as D;
                let d = |s: &str| match s {
                    "easy" => D::Easy,
                    "medium" => D::Medium,
                    "trained" => D::Trained,
                    _ => D::Hard,
                };
                let mut it = val.split(',');
                let a = d(it.next().unwrap_or("hard"));
                self.ai = Some([a, it.next().map_or(a, d)]);
            }
            "shiptest" => {
                let mut it = val.split(',').filter_map(class_from_code);
                if let Some(a) = it.next() {
                    self.ships = Some((a, it.next().unwrap_or(ShipClass::Earcr)));
                    self.shiptest = true;
                    if self.ticks == 0 {
                        self.ticks = SHIPTEST_TICKS;
                    }
                }
            }
            _ => {}
        }
    }
}

/// Ship-test scenario options, from `stopt=k=v,k,...`:
///   d=N        target distance (default 320)
///   ang=DEG    attacker heading offset, counter-clockwise (180 = tail on)
///   tang=DEG   target heading offset from facing the attacker
///   tfire      target also holds fire in the fire phase
///   thrust=P   hold thrust in phases P (`fire+special+both`, or `all`)
///   turn=P     hold turn-left in phases P
///   turnr=P    hold turn-right in phases P
///   aim=P      touch-style aiming in phases P: a new direction every 50
///              ticks, alternately only facing it, flying there, and going
///              by itself
///   skip=P     never press fire in phases P (keeps e.g. asteroids
///              intact for a special that needs them)
///   dx=N       shift the target sideways by N (for off-axis weapons)
///   ast=N      park N field asteroids between the two ships
///   midplanet  centre the planet between the two ships for visual tests
///   refill     top the battery up at the start of each phase
///   pulse      pulse fire (10 ticks on / 10 off) instead of holding it
///   holdsp     hold special through the special phase instead of pulsing
///   nosp       never press special
///   acts       key presses for the Hasegawa Dervish: every dodge, then every
///              dodge with Fire, then chains
///   mode=N     the Kitamura Variable starts with weapon N (0-8)
///   show       film script: the Kitamura Variable flies around the target,
///              uses every weapon in turn, then its combo; nobody dies.
///              The Sigma Gateway has its own script, with two asteroids
///              Logs every sound (`snd:`) for the soundtrack
///   ult=N      pulse the hyper-combo (ultimate) button from tick N
#[derive(Debug, Clone, Default)]
pub struct ShipTestOpts {
    pub dist: Option<f32>,
    pub ang: f32,
    pub tang: f32,
    pub thrust: u8,
    pub turn: u8,
    pub turnr: u8,
    pub aim: u8,
    pub skip: u8,
    pub dx: f32,
    pub ast: u8,
    pub midplanet: bool,
    pub refill: bool,
    pub pulse: bool,
    pub hold_special: bool,
    pub ult_tick: Option<u64>,
    pub no_special: bool,
    /// The target holds fire during the fire phase (shot-vs-shot tests).
    pub target_fire: bool,
    /// Hold turn through the pulse, then tap to test early recovery.
    pub target_tap: bool,
    /// Target starts thrusting as gameplay resumes after the cinematic.
    pub target_thrust: bool,
    /// `tlive`: the target weaves, thrusts and fires from the start (to
    /// film combos that react to its history, like the Tau Slider's Rewind).
    pub target_live: bool,
    /// `mash`: from the hyper trigger on, hold FIRE and pulse SPECIAL
    /// (to film a hyper combo's weapons whatever the phase).
    pub mash: bool,
    /// `mashd=N`: start mashing N ticks after the trigger.
    pub mash_delay: u64,
    /// `show`: the Kitamura Variable shows off every weapon and its combo.
    pub show: bool,
    /// `acts`: slot 0 plays the Hasegawa Dervish by its keys alone.
    pub acts: bool,
    /// `mode=N`: the Kitamura Variable starts with weapon N.
    pub mode: usize,
}

const PH_FIRE: u8 = 1;
const PH_SPECIAL: u8 = 2;
const PH_BOTH: u8 = 4;

impl ShipTestOpts {
    fn parse(val: &str) -> Self {
        let mask = |v: &str| {
            v.split('+').fold(0u8, |m, p| {
                m | match p {
                    "fire" => PH_FIRE,
                    "special" => PH_SPECIAL,
                    "both" => PH_BOTH,
                    "all" => PH_FIRE | PH_SPECIAL | PH_BOTH,
                    _ => 0,
                }
            })
        };
        let mut o = Self::default();
        for kv in val.split(',').filter(|x| !x.is_empty()) {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            match k {
                "d" => o.dist = v.parse().ok(),
                "ang" => o.ang = v.parse().unwrap_or(0.0),
                "tang" => o.tang = v.parse().unwrap_or(0.0),
                "thrust" => o.thrust = mask(v),
                "turn" => o.turn = mask(v),
                "turnr" => o.turnr = mask(v),
                "aim" => o.aim = mask(v),
                "skip" => o.skip = mask(v),
                "dx" => o.dx = v.parse().unwrap_or(0.0),
                "midplanet" => o.midplanet = true,
                "ast" => o.ast = v.parse().unwrap_or(0),
                "refill" => o.refill = true,
                "pulse" => o.pulse = true,
                "holdsp" => o.hold_special = true,
                "ult" => o.ult_tick = v.parse().ok(),
                "nosp" => o.no_special = true,
                "tfire" => o.target_fire = true,
                "ttap" => o.target_tap = true,
                "tthrust" => o.target_thrust = true,
                "tlive" => o.target_live = true,
                "mash" => o.mash = true,
                "show" => o.show = true,
                "acts" => o.acts = true,
                "mode" => o.mode = v.parse().unwrap_or(0),
                "mashd" => o.mash_delay = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        o
    }
}

fn phase_bit(name: &str) -> u8 {
    match name {
        "fire" => PH_FIRE,
        "special" => PH_SPECIAL,
        "both" => PH_BOTH,
        _ => 0,
    }
}

fn class_from_code(code: &str) -> Option<ShipClass> {
    crate::ship::ALL_CLASSES
        .iter()
        .copied()
        .find(|c| c.code().eq_ignore_ascii_case(code))
}

pub struct DetCheckPlugin;

impl Plugin for DetCheckPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DetCheck>()
            .add_systems(Startup, read_params)
            .add_systems(Update, start_match.run_if(in_state(AppState::MainMenu)))
            .add_systems(FixedFirst, tick_begin.run_if(in_state(AppState::InMatch)))
            .add_systems(
                FixedUpdate,
                // Scripted runs replace the keyboard/network producer
                // (see `not_scripted`), so the scripted inputs are what
                // every `.after(SlotInputProducerSet)` reader sees, and
                // unordered readers never catch a half-written tick.
                scripted_inputs
                    .in_set(crate::input::SlotInputProducerSet)
                    .before(crate::twl::TwlSimSet)
                    .run_if(in_state(AppState::InMatch)),
            )
            .add_systems(
                FixedUpdate,
                showcase
                    .in_set(crate::input::SlotInputProducerSet)
                    .after(scripted_inputs)
                    .before(crate::twl::TwlSimSet)
                    .run_if(in_state(AppState::InMatch)),
            )
            .add_systems(
                FixedUpdate,
                showcase_doors
                    .in_set(crate::input::SlotInputProducerSet)
                    .after(scripted_inputs)
                    .before(crate::twl::TwlSimSet)
                    .run_if(in_state(AppState::InMatch)),
            )
            .add_systems(Last, log_sounds.run_if(in_state(AppState::InMatch)))
            .add_systems(FixedLast, tick_end.run_if(in_state(AppState::InMatch)))
            .add_systems(FixedUpdate, shiptest_place.before(crate::input::SlotInputProducerSet).run_if(in_state(AppState::InMatch)))
            .add_systems(FixedLast, (shiptest_report, untouched).before(tick_end).run_if(in_state(AppState::InMatch)))
            .add_systems(
                RunFixedMainLoop,
                synctest_rollback
                    .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop)
                    .run_if(in_state(AppState::InMatch)),
            );
    }
}

#[cfg(target_arch = "wasm32")]
fn read_params(mut det: ResMut<DetCheck>) {
    let Some(search) = web_sys::window().and_then(|w| w.location().search().ok()) else {
        return;
    };
    for pair in search.trim_start_matches('?').split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            // Harness scripts build the query with URLSearchParams, which
            // encodes ',' '=' '+' as %2C %3D %2B.
            let v = v
                .replace("%2C", ",")
                .replace("%2c", ",")
                .replace("%3D", "=")
                .replace("%3d", "=")
                .replace("%2B", "+")
                .replace("%2b", "+");
            det.apply(k, &v);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_params(mut det: ResMut<DetCheck>) {
    for (var, key) in [
        ("STARCON_DETCHECK", "detcheck"),
        ("STARCON_SEED", "seed"),
        ("STARCON_SHIPS", "ships"),
        ("STARCON_DETEVERY", "detevery"),
        ("STARCON_DETDUMP", "detdump"),
        ("STARCON_DETROLLBACK", "detrollback"),
        ("STARCON_DETAI", "detai"),
    ] {
        if let Ok(v) = std::env::var(var) {
            det.apply(key, &v);
        }
    }
}

fn start_match(
    mut commands: Commands,
    mut det: ResMut<DetCheck>,
    mut config: ResMut<crate::ship::MatchConfig>,
    mut seed: ResMut<crate::rng::MatchSeed>,
    mut next: ResMut<NextState<AppState>>,
) {
    if !det.active() || det.started {
        return;
    }
    det.started = true;
    let (a, b) = det.ships.unwrap_or((ShipClass::Earcr, ShipClass::Spael));
    *config = crate::ship::MatchConfig::local_two(a, b);
    config.heist = det.heist;
    if let Some([da, db]) = det.ai {
        config.slots = vec![crate::ship::SlotConfig::ai(a), crate::ship::SlotConfig::ai(b)];
        config.slots.extend(det.gang.iter().map(|c| crate::ship::SlotConfig::ai(*c)));
        crate::ship::set_gang(!det.gang.is_empty());
        commands.insert_resource(crate::ai::AiSlotDifficulty([Some(da), Some(db), Some(db), Some(db)]));
    }
    seed.0 = det.seed;
    commands.insert_resource(crate::netcode::NetRole::Solo);
    commands.insert_resource(crate::netcode::LocalHandle(0));
    if det.rollback > 0 {
        commands.insert_resource(rollback::RollbackActive);
    }
    info!(
        "detcheck: start ticks={} seed={} ships={:?},{:?} rollback={}",
        det.ticks, det.seed, a, b, det.rollback
    );
    next.set(AppState::InMatch);
}

/// Cheap integer mix (splitmix64 finaliser).
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Input pattern as a pure function of (tick, slot): segments of 40
/// ticks with a random turn direction, mostly thrusting, firing in
/// bursts, occasional specials.
fn script(tick: u64, slot: usize) -> PlayerInput {
    let seg = mix(tick / 40 ^ ((slot as u64) << 32));
    let r = mix(tick ^ ((slot as u64 + 7) << 40));
    let mut buttons = 0u8;
    if seg & 3 != 0 {
        buttons |= INPUT_THRUST;
    }
    match (seg >> 2) % 3 {
        0 => buttons |= INPUT_LEFT,
        1 => buttons |= INPUT_RIGHT,
        _ => {}
    }
    if (tick / 6 + slot as u64) % 3 == 0 {
        buttons |= INPUT_FIRE;
    }
    if r % 97 == 0 {
        buttons |= INPUT_SPECIAL;
    }
    let turn = if buttons & INPUT_LEFT != 0 {
        100
    } else if buttons & INPUT_RIGHT != 0 {
        -100
    } else {
        0
    };
    PlayerInput { buttons, turn, ..default() }
}

/// Ship-test phases (ticks, 64/s): settle, hold fire, pause, pulse
/// special (20 on / 20 off), pause, hold fire+special.
pub const SHIPTEST_TICKS: u64 = 1000;
pub const SHIPTEST_PHASES: [(u64, &str); 6] =
    [(0, "idle"), (40, "fire"), (340, "rest"), (380, "special"), (700, "rest2"), (740, "both")];

fn shiptest_phase(t: u64) -> &'static str {
    SHIPTEST_PHASES.iter().rev().find(|(start, _)| t >= *start).map_or("idle", |p| p.1)
}

/// One dodge every 1.75 s: the keys held with Special, and whether Fire is.
/// A pilot could press all of this.
fn acts_script(t: u64) -> u8 {
    const T: u8 = INPUT_THRUST;
    const B: u8 = crate::input::INPUT_BACKWARD;
    const L: u8 = INPUT_LEFT;
    const R: u8 = INPUT_RIGHT;
    const F: u8 = INPUT_FIRE;
    const ACTS: [&[u8]; 14] = [
        &[L], &[T], &[B], &[T | R], &[B | L], &[0],
        &[T | F], &[R | F], &[B | F], &[T | L | F], &[B | R | F],
        &[L, T | L, B | R], &[T, B, T | L], &[R | F, T | F],
    ];
    let Some(t) = t.checked_sub(60) else { return 0 };
    let (n, k) = ((t / 112) as usize, t % 112);
    let act = ACTS[n % ACTS.len()];
    for (i, keys) in act.iter().enumerate() {
        let from = i as u64 * 26;
        if (from..from + 9).contains(&k) {
            return keys & !F | if k - from >= 3 { INPUT_SPECIAL } else { 0 } | keys & F;
        }
    }
    // A short burst from the guns between dodges.
    if act.len() == 1 && (66..92).contains(&k) { F } else { 0 }
}

fn shiptest_script(o: &ShipTestOpts, t: u64, slot: usize) -> PlayerInput {
    let mut buttons = 0u8;
    if o.acts && slot == 0 && o.ult_tick.is_none_or(|u| t < u) {
        return PlayerInput { buttons: acts_script(t), ..default() };
    }
    if slot == 0 {
        let phase = shiptest_phase(t);
        let fire_on = (!o.pulse || (t / 10) % 2 == 0) && o.skip & phase_bit(phase) == 0;
        match phase {
            "fire" if fire_on => buttons |= INPUT_FIRE,
            "special" if o.hold_special || (t / 20) % 2 == 0 => buttons |= INPUT_SPECIAL,
            "both" => {
                buttons |= INPUT_SPECIAL;
                if fire_on {
                    buttons |= INPUT_FIRE;
                }
            }
            _ => {}
        }
        let bit = phase_bit(phase);
        if o.thrust & bit != 0 {
            buttons |= INPUT_THRUST;
        }
        if o.turn & bit != 0 {
            buttons |= INPUT_LEFT;
        }
        if o.turnr & bit != 0 {
            buttons |= INPUT_RIGHT;
        }
        if o.mash && o.ult_tick.is_some_and(|u| t >= u + o.mash_delay) {
            buttons |= INPUT_FIRE;
            if (t / 40) % 2 == 0 {
                buttons |= INPUT_SPECIAL;
            }
        }
        if o.no_special {
            buttons &= !INPUT_SPECIAL;
        }
        // The trigger is sampled once per rendered frame, which can span
        // several ticks, so pulse it every other tick over a short window.
        if o.ult_tick.is_some_and(|u| t >= u && t < u + 24 && (t - u) % 2 == 0) {
            buttons |= crate::input::INPUT_ULTIMATE;
        }
        if o.aim & bit != 0 {
            let step = t / 50;
            let (aim_x, aim_y) = [(100, 0), (-60, -80), (0, 100), (-100, 0), (70, 70)][(step % 5) as usize];
            buttons |= crate::input::INPUT_ABSOLUTE;
            if step % 3 == 1 {
                buttons |= INPUT_THRUST;
            }
            let flags = if step % 3 < 2 { crate::input::FLAG_AIM_COAST } else { 0 };
            return PlayerInput { buttons, aim_x, aim_y, flags, ..default() };
        }
    } else if slot == 1 && o.target_live {
        buttons |= INPUT_FIRE;
        if t % 80 < 8 {
            buttons |= INPUT_THRUST;
        }
        let turn = match t % 160 {
            20..32 => 100,
            100..112 => -100,
            _ => 0,
        };
        if turn != 0 {
            buttons |= if turn > 0 { crate::input::INPUT_LEFT } else { crate::input::INPUT_RIGHT };
            return PlayerInput { buttons, turn, ..default() };
        }
    } else if slot == 1 && o.target_thrust && t > o.ult_tick.unwrap_or_default() {
        buttons |= INPUT_THRUST;
        if o.target_fire && shiptest_phase(t) == "fire" {
            buttons |= INPUT_FIRE;
        }
    } else if slot == 1 && o.target_tap {
        if t < o.ult_tick.unwrap_or_default() + 176 || t % 8 < 4 {
            buttons |= crate::input::INPUT_LEFT;
        }
    } else if slot == 1 && o.target_fire && shiptest_phase(t) == "fire" {
        buttons |= INPUT_FIRE;
    }
    // Steering reads the analog axis, not the key bits.
    let key = |bit: u8| (buttons & bit != 0) as i8 * 100;
    PlayerInput { buttons, turn: key(INPUT_LEFT) - key(INPUT_RIGHT), ..default() }
}

/// `show`: fly and fire for the camera. Not a test, so it may keep state.
#[allow(clippy::type_complexity)]
fn showcase(
    det: Res<DetCheck>,
    ult: Res<crate::ultimate::UltimateState>,
    mut inputs: ResMut<SlotInputs>,
    mut ships: Query<(&Ship, &Position, &mut LinearVelocity, &mut Crew, &mut Battery, Option<&crate::ultimate::bustr::Bustr>)>,
    mut st: Local<(usize, u64, u64, bool, [PlayerInput; 2])>,
) {
    use crate::ultimate::UltimatePhase as P;
    if !det.shiptest || !det.st.show {
        return;
    }
    let (mode, since, tick, combo_done, prev) = &mut *st;
    let mut at = [Vec2::ZERO; 2];
    let mut leaves = false;
    let mut now = *mode;
    for (s, p, _, mut crew, mut batt, j) in &mut ships {
        if s.player_slot > 1 {
            return;
        }
        at[s.player_slot] = p.0;
        crew.current = crew.max;
        batt.current = batt.max;
        if s.player_slot == 0 && j.is_none() {
            return;
        }
        if let Some(j) = j {
            leaves = j.leaves != 0;
            now = j.mode;
        }
    }
    *tick += 1;
    *since += 1;
    if now != *mode {
        (*mode, *since) = (now, 0);
    }
    let (t, m, all) = (*since, *mode, *tick);
    let to = crate::physics::min_image(at[1] - at[0]);
    let (gap, dir) = (to.length(), to.normalize_or(Vec2::Y));
    let aim = |d: Vec2, go: bool, buttons: u8| PlayerInput {
        buttons: buttons | crate::input::INPUT_ABSOLUTE | if go { INPUT_THRUST } else { 0 },
        aim_x: (d.x * 100.0) as i8,
        aim_y: (d.y * 100.0) as i8,
        flags: crate::input::FLAG_AIM_COAST,
        ..default()
    };
    let fleet = ult.phase == P::BusFleet;
    *combo_done |= fleet;
    // For the camera the two are flown by hand: a slow circle, 340 apart.
    for (s, p, mut v, ..) in &mut ships {
        let want = if s.player_slot == 0 {
            dir.perp() * if (all / 500) % 2 == 0 { 150.0 } else { -150.0 } + dir * (gap - 340.0) * 1.6
        } else {
            dir.perp() * -50.0 - dir * (gap - 340.0) * 0.4 + (Vec2::new(0.0, 300.0) - p.0) * 0.25
        };
        let now = v.0;
        v.0 = now + (want - now) * 0.06;
    }
    let mut me = if fleet {
        let turn = if ult.phase_ticks % 70 < 8 { INPUT_SPECIAL } else { 0 };
        aim(dir, false, INPUT_FIRE | turn)
    } else {
        let (len, fire) = match m {
            0 => (150, true),
            1 => (230, t > 34),
            5 => (260, t > 34 && t < 170),
            6 => (240, t > 40 && t < 225),
            7 => (270, (t > 34 && t < 48) || (t > 62 && t < 100) || (t > 116 && t < 200)),
            8 => (330, (t > 34 && t < 40) || (t > 190 && t < 196) || (t > 230 && t < 236) || (t > 262 && t < 268)),
            _ => (225, t > 34),
        };
        let last = m == 0 && all > 600;
        let mut b = if fire && t > 26 { INPUT_FIRE } else { 0 };
        if t >= len && t % 20 < 4 && !last {
            b = INPUT_SPECIAL;
        }
        if last && !*combo_done && t > 70 && t % 2 == 0 {
            b |= crate::input::INPUT_ULTIMATE;
        }
        if m == 1 && t > 60 && t < 200 {
            // Blades all around.
            let k = ((t - 60) / 13) as f32 * std::f32::consts::FRAC_PI_4;
            aim(Vec2::from_angle(k).rotate(dir), false, INPUT_FIRE)
        } else {
            aim(dir, !leaves && (t < 24 || t % 100 < 30), b)
        }
    };
    me.class = inputs.held[0].class;
    let heavy = matches!(m, 6 | 8) || fleet;
    let foe_fire = if (heavy && all % 90 < 34) || all % 330 < 20 { INPUT_FIRE } else { 0 };
    let foe = aim(-dir, all % 200 < 50, foe_fire);
    for (i, cur) in [me, foe].into_iter().enumerate() {
        inputs.held[i] = cur;
        inputs.just_pressed[i] = PlayerInput { buttons: cur.buttons & !prev[i].buttons, ..default() };
        inputs.just_released[i] = PlayerInput { buttons: !cur.buttons & prev[i].buttons, ..default() };
        prev[i] = cur;
    }
}

/// `show` for the Sigma Gateway: doors on two asteroids, a trip through them
/// to ambush the target and back, a door on the target's hull to shoot
/// through, and the combo.
#[allow(clippy::type_complexity)]
fn showcase_doors(
    det: Res<DetCheck>,
    ult: Res<crate::ultimate::UltimateState>,
    mut inputs: ResMut<SlotInputs>,
    mut ships: Query<(&Ship, &Position, &mut LinearVelocity, &mut Crew, &mut Battery, Option<&crate::ultimate::sigga::Sigga>)>,
    mut rocks: Query<(Entity, &mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity), (With<crate::ship::Asteroid>, Without<Ship>)>,
    // Step, ticks in it, all ticks, the ship's last place, last inputs, rocks.
    mut st: Local<(usize, u32, u32, Vec2, [PlayerInput; 2], Vec<Entity>)>,
) {
    use crate::ultimate::UltimatePhase as P;
    if !det.shiptest || !det.st.show {
        return;
    }
    let mut at = [Vec2::ZERO; 2];
    let mut doors = None;
    for (s, p, _, mut crew, mut batt, j) in &mut ships {
        if s.player_slot > 1 {
            return;
        }
        at[s.player_slot] = p.0;
        crew.current = crew.max;
        batt.current = batt.max;
        doors = doors.or(j.map(|j| j.doors));
    }
    let Some(doors) = doors else { return };
    const HOME: Vec2 = Vec2::new(-300.0, -60.0);
    const FOE: Vec2 = Vec2::new(380.0, 130.0);
    const ROCKS: [Vec2; 2] = [Vec2::new(-400.0, 190.0), Vec2::new(330.0, -190.0)];
    let (step, t, all, was, prev, mine) = &mut *st;
    mine.retain(|e| rocks.contains(*e));
    let mut free: Vec<Entity> = rocks.iter().map(|r| r.0).filter(|e| !mine.contains(e)).collect();
    free.sort();
    while mine.len() < 2 && !free.is_empty() {
        mine.push(free.remove(0));
    }
    for (e, mut p, mut r, mut v, mut w) in &mut rocks {
        if let Some(i) = mine.iter().position(|m| *m == e) {
            // They don't turn, so neither do the doors on them.
            p.0 = ROCKS[i];
            *r = Rotation::IDENTITY;
            v.0 = Vec2::ZERO;
            w.0 = 0.0;
        }
    }
    *t += 1;
    *all += 1;
    let went = at[0].distance(*was) > 150.0;
    *was = at[0];
    let over = match *step {
        0 => *t > 175,
        1 => *t > 115,
        2 | 4 => went || *t > 260,
        3 => *t > 190,
        5 => *t > 115,
        6 => *t > 100,
        7 => *t > 270,
        8 => ult.phase == P::SigSwarm,
        9 => ult.phase != P::SigSwarm,
        _ => false,
    };
    if over {
        (*step, *t) = (*step + 1, 0);
    }
    let t = *t;
    let near_a = ROCKS[0] + Vec2::new(70.0, -190.0);
    let circle = FOE + Vec2::from_angle(*all as f32 * 0.018) * 235.0;
    let press = |k: u32| if (k..k + 5).contains(&t) { INPUT_SPECIAL } else { 0 };
    // In front of door `i`, then into it.
    let enter = |i: usize| {
        let (d, n) = doors[i].map_or((ROCKS[i], Vec2::Y), |d| (d.at, Vec2::from_angle(d.n)));
        if t < 75 { (d + n * 190.0, d) } else { (d - n * 40.0, d) }
    };
    let (a, b) = (enter(0), enter(1));
    // Where to be, how fast to go there, what to face, what to press.
    let (goal, speed, face, buttons) = match *step {
        0 => (HOME, 200.0, ROCKS[0], press(130)),
        1 => (HOME, 200.0, ROCKS[1], press(70)),
        2 => (a.0, 330.0, a.1, INPUT_THRUST),
        3 => (FOE + Vec2::new(-60.0, -185.0), 260.0, FOE, if t > 25 { INPUT_FIRE } else { 0 }),
        4 => (b.0, 330.0, b.1, INPUT_THRUST),
        5 => (HOME, 260.0, FOE, press(75)),
        6 => (near_a, 200.0, ROCKS[0], press(62)),
        7 => (near_a, 200.0, ROCKS[0], INPUT_FIRE),
        8 => (near_a, 200.0, ROCKS[0], if t > 20 && t % 2 == 0 { crate::input::INPUT_ULTIMATE } else { 0 }),
        9 => (circle, 420.0, FOE, INPUT_FIRE | INPUT_THRUST),
        _ => (circle, 300.0, FOE, if t < 40 { INPUT_FIRE } else { 0 }),
    };
    for (s, p, mut v, ..) in &mut ships {
        let (goal, speed) = if s.player_slot == 0 { (goal, speed) } else { (FOE, 120.0) };
        let through = s.player_slot == 0 && matches!(*step, 2 | 4) && t >= 75;
        let d = goal - p.0;
        let want = if through { d.normalize_or_zero() * speed } else { (d * 2.5).clamp_length_max(speed) };
        let now = v.0;
        v.0 = now + (want - now) * 0.1;
    }
    let aim = |d: Vec2, buttons: u8| {
        let d = d.normalize_or(Vec2::Y) * 100.0;
        PlayerInput {
            buttons: buttons | crate::input::INPUT_ABSOLUTE,
            aim_x: d.x as i8,
            aim_y: d.y as i8,
            flags: crate::input::FLAG_AIM_COAST,
            ..default()
        }
    };
    let foe = aim(at[0] - at[1], if *all % 160 < 24 && matches!(*step, 3 | 9 | 10) || (*step == 7 && t > 60) { INPUT_FIRE } else { 0 });
    for (i, cur) in [aim(face - at[0], buttons), foe].into_iter().enumerate() {
        inputs.held[i] = cur;
        inputs.just_pressed[i] = PlayerInput { buttons: cur.buttons & !prev[i].buttons, ..default() };
        inputs.just_released[i] = PlayerInput { buttons: !cur.buttons & prev[i].buttons, ..default() };
        prev[i] = cur;
    }
}

/// `show`: when each sound starts, to put a soundtrack under a film.
fn log_sounds(
    det: Res<DetCheck>,
    time: Res<Time<bevy::time::Real>>,
    sounds: Query<(&AudioPlayer<AudioSource>, Option<&PlaybackSettings>), Added<AudioPlayer<AudioSource>>>,
    mut started: Local<bool>,
) {
    if !det.st.show {
        return;
    }
    if !*started {
        *started = true;
        info!("snd: t={:.4} start", time.elapsed_secs());
    }
    for (a, s) in &sounds {
        let vol = s.map_or(1.0, |s| s.volume.to_linear());
        if let Some(p) = a.0.path() {
            info!("snd: t={:.4} vol={:.3} {}", time.elapsed_secs(), vol, p);
        }
    }
}

/// Ship test: on the first ticks, put slot 0 at the origin facing +Y and
/// the target `d` (default 320) units ahead facing it, both at rest, and
/// park any requested asteroids between them. With `refill`, top the
/// attacker's battery up as each phase starts.
#[allow(clippy::type_complexity)]
fn shiptest_place(
    det: Res<DetCheck>,
    tick: Res<SimTick>,
    mut ships: Query<(&Ship, &mut avian2d::prelude::Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut Crew, &mut Battery)>,
    mut modes: Query<&mut crate::ultimate::bustr::Bustr>,
    mut rocks: Query<(&crate::ship::Asteroid, &mut avian2d::prelude::Position, &mut LinearVelocity), Without<Ship>>,
    mut planets: Query<(&mut avian2d::prelude::Position, &mut Transform), (With<crate::ship::Planet>, Without<Ship>, Without<crate::ship::Asteroid>)>,
) {
    if !det.shiptest {
        return;
    }
    let o = &det.st;
    let t = tick.0.saturating_sub(1);
    if o.refill && SHIPTEST_PHASES.iter().any(|(start, n)| *start == t && phase_bit(n) != 0) {
        for (s, .., mut batt) in &mut ships {
            if s.player_slot == 0 {
                batt.current = batt.max;
            }
        }
    }
    if tick.0 > 2 {
        return;
    }
    for mut j in &mut modes {
        j.mode = o.mode.min(crate::ultimate::bustr::MODES - 1);
    }
    let d = o.dist.unwrap_or(320.0);
    // The canon arena puts the planet at the origin, exactly where the
    // attacker is parked. Move it well off the test lane (behind the
    // attacker, to one side) so it neither swallows the ship nor sits
    // between the pair.
    for (mut p, mut xf) in &mut planets {
        p.0 = if o.midplanet { Vec2::new(o.dx, d) * 0.5 } else { Vec2::new(-1100.0, -900.0) };
        xf.translation.x = p.0.x;
        xf.translation.y = p.0.y;
    }
    for (s, mut p, mut r, mut v, mut w, mut crew, _) in &mut ships {
        if s.player_slot == 1 {
            crew.max = 999;
            crew.current = 999;
        }
        let (pos, ang) = if s.player_slot == 0 {
            (Vec2::ZERO, o.ang.to_radians())
        } else {
            (Vec2::new(o.dx, d), std::f32::consts::PI + o.tang.to_radians())
        };
        p.0 = pos;
        *r = Rotation::radians(ang);
        v.0 = Vec2::ZERO;
        w.0 = 0.0;
    }
    if o.ast > 0 {
        // Field asteroids in a stable order (by radius, frame, then
        // spawn position, never Entity) so every peer parks the same
        // rocks. They sit in a row across the gap, a little off-axis.
        let mut list: Vec<_> = rocks.iter_mut().collect();
        list.sort_by(|a, b| {
            (a.0.radius, a.0.frame_idx, a.1.0.x, a.1.0.y)
                .partial_cmp(&(b.0.radius, b.0.frame_idx, b.1.0.x, b.1.0.y))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let n = o.ast as usize;
        for (i, (_, mut p, mut v)) in list.into_iter().take(n).enumerate() {
            let x = (i as f32 - (n as f32 - 1.0) / 2.0) * 90.0 + 40.0;
            p.0 = Vec2::new(x, d * 0.5);
            v.0 = Vec2::ZERO;
        }
    }
}

/// The Hasegawa Dervish must not lose crew while it tumbles.
fn untouched(det: Res<DetCheck>, tick: Res<SimTick>, ships: Query<(&Ship, &Crew, &crate::ultimate::hadrv::Hadrv)>, mut last: Local<[i32; 4]>) {
    if !det.active() || det.resimulating {
        return;
    }
    for (s, c, j) in &ships {
        let was = std::mem::replace(&mut last[s.player_slot.min(3)], c.current);
        if j.airborne() {
            info!("untouched: tick={} {}", tick.0, if c.current < was { "HIT IN THE AIR" } else { "ok" });
        }
    }
}

fn shiptest_report(
    ult: Res<crate::ultimate::UltimateState>,
    det: Res<DetCheck>,
    tick: Res<SimTick>,
    ships: Query<(&Ship, &Crew, &Battery, &avian2d::prelude::Position)>,
    shots: Query<&crate::ship::Projectile>,
    sims: Query<(), With<rollback::SimEntity>>,
) {
    if !det.shiptest || det.done || tick.0 % 16 != 0 {
        return;
    }
    let mut a = (0, 0, Vec2::ZERO);
    let mut b = (0, 0, Vec2::ZERO);
    for (s, c, bt, p) in &ships {
        let v = (c.current, bt.current, p.0);
        if s.player_slot == 0 { a = v } else { b = v }
    }
    info!(
        "shiptest: tick={} phase={} a_crew={} a_batt={} b_crew={} b_batt={} shots={} sim={} a_pos=({:.0},{:.0}) b_pos=({:.0},{:.0}) jam={} strikes={} broken={} intercepted={} volleys={} shattered={} cuts={} released={} launched={} stopped={} obscured={} turbo={}",
        tick.0,
        shiptest_phase(tick.0.saturating_sub(1)),
        a.0, a.1, b.0, b.1,
        shots.iter().count(),
        sims.iter().count(),
        a.2.x, a.2.y, b.2.x, b.2.y, ult.signal_ticks(1),
        ult.storm_stats().0, ult.storm_stats().1, ult.storm_stats().2,
        ult.mirror_stats().0, ult.mirror_stats().1, ult.metal_cuts(), ult.hell_released(),
        ult.armada_stats().0, ult.armada_stats().1, ult.armada_stats().2, ult.turbo_pass()
    );
}

/// Run condition for the normal input producer: off while a scripted
/// (detcheck / shiptest) run supplies the inputs instead.
pub(crate) fn not_scripted(det: Option<Res<DetCheck>>) -> bool {
    !det.is_some_and(|d| d.active())
}

pub(crate) fn scripted_inputs(det: Res<DetCheck>, tick: Res<SimTick>, mut inputs: ResMut<SlotInputs>) {
    if !det.active() {
        return;
    }
    // Inputs are indexed from 0 for the first tick of the match.
    let t = tick.0.saturating_sub(1);
    let st = &det.st;
    let run = |t: u64, slot: usize| if det.shiptest { shiptest_script(st, t, slot) } else { script(t, slot) };
    for slot in 0..2 {
        let prev = run(t.wrapping_sub(1), slot);
        let cur = run(t, slot);
        inputs.held[slot] = cur;
        inputs.just_pressed[slot] = PlayerInput { buttons: cur.buttons & !prev.buttons, ..default() };
        inputs.just_released[slot] = PlayerInput { buttons: !cur.buttons & prev.buttons, ..default() };
    }
}

fn tick_begin(mut det: ResMut<DetCheck>) {
    if det.active() && !det.resimulating {
        det.tick_start = Some(Instant::now());
    }
}

fn h_f32(h: u64, v: f32) -> u64 {
    mix(h ^ v.to_bits() as u64)
}

/// Hash of the observable simulation state, plus a per-body description
/// (sorted) when `dump` is set.
struct StateHash {
    all: u64,
    ships: u64,
    rest: u64,
    n: usize,
    rng: u64,
    dump: Vec<String>,
}

fn state_hash(world: &mut World, dump: bool) -> StateHash {
    let rng_state = world.resource::<crate::rng::GameRng>().0.clone().get_seed();
    let mut q = world.query::<(
        Entity,
        &Position,
        &Rotation,
        Option<&LinearVelocity>,
        Option<&AngularVelocity>,
        Option<&Ship>,
        Option<&Crew>,
        Option<&Battery>,
    )>();
    let mut ships = Vec::new();
    let mut rest = Vec::new();
    let mut dumps = Vec::new();
    for (e, p, r, lv, av, ship, crew, batt) in q.iter(world) {
        let mut h = 0u64;
        h = h_f32(h, p.0.x);
        h = h_f32(h, p.0.y);
        h = h_f32(h, r.cos);
        h = h_f32(h, r.sin);
        if let Some(v) = lv {
            h = h_f32(h_f32(h, v.0.x), v.0.y);
        }
        if let Some(a) = av {
            h = h_f32(h, a.0);
        }
        if let Some(c) = crew {
            h = mix(h ^ c.current as u64);
        }
        if let Some(b) = batt {
            h = mix(h ^ ((b.current as u64) << 20));
        }
        if dump {
            dumps.push(format!(
                "{:?} p=({:.6},{:.6}) r=({:.6},{:.6}) v={:?} w={:?} crew={:?} batt={:?} h={:016x}",
                e,
                p.0.x,
                p.0.y,
                r.cos,
                r.sin,
                lv.map(|v| v.0),
                av.map(|a| a.0),
                crew.map(|c| c.current),
                batt.map(|b| b.current),
                h
            ));
        }
        if let Some(s) = ship {
            h = mix(h ^ ((s.player_slot as u64) << 50));
            ships.push(h);
        } else {
            rest.push(h);
        }
    }
    dumps.sort();
    ships.sort_unstable();
    rest.sort_unstable();
    let fold = |v: &[u64]| v.iter().fold(0u64, |a, &x| mix(a ^ x));
    let hs = fold(&ships);
    let hr = fold(&rest);
    StateHash {
        all: mix(hs ^ mix(hr ^ mix(rng_state))),
        ships: hs,
        rest: hr,
        n: ships.len() + rest.len(),
        rng: rng_state,
        dump: dumps,
    }
}

/// Cheap checksum of the observable simulation state (desync detection).
pub fn sim_checksum(world: &mut World) -> u64 {
    state_hash(world, false).all
}

fn tick_end(world: &mut World) {
    let tick = world.resource::<SimTick>().0;
    let (active, ticks, every, dump_from, rb, resim) = {
        let d = world.resource::<DetCheck>();
        (d.active(), d.ticks, d.every, d.dump_from, d.rollback, d.resimulating)
    };
    if !active || world.resource::<DetCheck>().done {
        return;
    }
    let want_dump = (dump_from > 0 && tick >= dump_from) || rb > 0;
    let st = state_hash(world, want_dump);

    if rb > 0 {
        // SyncTest bookkeeping + snapshot for later rollbacks.
        let mut det = world.resource_mut::<DetCheck>();
        if resim {
            det.checked += 1;
            if let Some((h, d)) = det.recorded.get(&tick).cloned() {
                if h != st.all {
                    det.mismatches += 1;
                    if det.mismatches <= 5 {
                        error!("synctest: MISMATCH tick={} orig={:016x} resim={:016x}", tick, h, st.all);
                        for line in d.iter().filter(|l| !st.dump.contains(l)) {
                            error!("synctest:   orig  {line}");
                        }
                        for line in st.dump.iter().filter(|l| !d.contains(l)) {
                            error!("synctest:   resim {line}");
                        }
                    }
                }
            }
        } else {
            det.recorded.insert(tick, (st.all, st.dump.clone()));
            while det.recorded.len() as u64 > rb + 4 {
                let first = *det.recorded.keys().next().unwrap();
                det.recorded.remove(&first);
            }
        }
        let snap = rollback::save_snapshot(world);
        let mut ring = world.resource_mut::<SnapshotRing>();
        ring.cap = rb as usize + 2;
        ring.push(snap);
        if resim {
            return;
        }
    }

    let mut det = world.resource_mut::<DetCheck>();
    if let Some(t0) = det.tick_start.take() {
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        det.cost_sum_ms += ms;
        det.cost_max_ms = det.cost_max_ms.max(ms);
        det.cost_n += 1;
    }
    let every = if every == 0 { 30 } else { every };
    if tick % every == 0 || tick == ticks {
        info!(
            "detcheck: tick={} hash={:016x} ships={:016x} rest={:016x} n={} rng={:016x}",
            tick, st.all, st.ships, st.rest, st.n, st.rng
        );
    }
    let ai_on = det.ai.is_some();
    if ai_on && tick % every == 0 {
        let held = world.resource::<SlotInputs>().held;
        let mut crew = [0i32; 4];
        let mut q = world.query::<(&Ship, &Crew)>();
        for (s, c) in q.iter(world) {
            if s.player_slot < 4 {
                crew[s.player_slot] = c.current;
            }
        }
        let phase = *world.resource::<crate::hud::MatchPhase>();
        let winner = world.resource::<crate::hud::MatchOutcome>().winner;
        info!(
            "detai: tick={} held=[{},{}] crew=[{},{}] others={} phase={:?} winner={:?}",
            tick, held[0].buttons, held[1].buttons, crew[0], crew[1], crew[2] + crew[3], phase, winner
        );
    }
    let mut det = world.resource_mut::<DetCheck>();
    if dump_from > 0 && tick >= dump_from {
        for d in &st.dump {
            info!("detdump: tick={} {}", tick, d);
        }
    }
    if tick % 300 == 0 || tick == ticks {
        let n = det.cost_n.max(1) as f64;
        info!(
            "detcheck: cost avg_ms={:.3} max_ms={:.3} over {} ticks",
            det.cost_sum_ms / n,
            det.cost_max_ms,
            det.cost_n
        );
        if det.rollback > 0 {
            let rn = det.rollback_n.max(1) as f64;
            info!(
                "synctest: checked={} mismatches={} rollback_ms avg={:.3} max={:.3}",
                det.checked,
                det.mismatches,
                det.rollback_ms_sum / rn,
                det.rollback_ms_max
            );
            det.rollback_ms_sum = 0.0;
            det.rollback_ms_max = 0.0;
            det.rollback_n = 0;
        }
        det.cost_sum_ms = 0.0;
        det.cost_max_ms = 0.0;
        det.cost_n = 0;
    }
    if tick >= ticks {
        det.done = true;
        info!("detcheck: done");
    }
}

/// SyncTest: once per frame, roll back `K` ticks from the newest tick and
/// re-simulate them (each re-simulated tick is checked in `tick_end`).
fn synctest_rollback(world: &mut World) {
    let (k, last, done) = {
        let d = world.resource::<DetCheck>();
        (d.rollback, d.last_rolled, d.done)
    };
    if k == 0 || done {
        return;
    }
    let now = world.resource::<SimTick>().0;
    if now <= k + 2 || now == last {
        return;
    }
    let target = now - k;
    let t0 = Instant::now();
    let Some(snap) = world.resource_mut::<SnapshotRing>().take(target) else {
        warn!("synctest: no snapshot for tick {target}");
        return;
    };
    let saved_fixed = world.resource::<Time<Fixed>>().clone();
    rollback::load_snapshot(world, &snap);
    world.resource_mut::<SnapshotRing>().push(snap);
    world.resource_mut::<DetCheck>().resimulating = true;
    for _ in 0..k {
        rollback::run_sim_tick(world);
    }
    world.resource_mut::<DetCheck>().resimulating = false;
    *world.resource_mut::<Time<Fixed>>() = saved_fixed;
    rollback::restore_virtual_time(world);
    // Deaths at or before the oldest tick we can still roll back to are final.
    let oldest = world.resource::<SnapshotRing>().oldest_tick().unwrap_or(0);
    rollback::finalize_dead(world, target.min(oldest).saturating_sub(2));
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut det = world.resource_mut::<DetCheck>();
    det.last_rolled = now;
    det.rollback_ms_sum += ms;
    det.rollback_ms_max = det.rollback_ms_max.max(ms);
    det.rollback_n += 1;
}
