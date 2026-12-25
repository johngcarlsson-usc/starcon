//! TW-Light ports, batch b7: Tau Dagger (tauda), Tau Fiend (taufi), Tau
//! Hunter (tauhu), Tau Mercury (taume), Tau Slider (tausl), Tau Torrent
//! (tauto), Tau Turbo (tautu), Telluri Nova (telno), To'Ul Rockblaster
//! (tougr), Tridemin Gemini (trige) and Tulkon Ram (tulra). Ported from
//! `reference/tw-light/src/ships/shp<code>.cpp` + `.ini`.
//!
//! Unit conversions follow `mhelpers.cpp` (see `crate::sc3`): velocity
//! ×9.6, range ×40, `scale_frames(f)` = (f+1)·50 ms, accelerations ×192
//! (`0.48 / 0.05²`). A TW local offset `(x, y)` is `x` across the hull
//! (+ = starboard), `y` along the nose. TW angles grow clockwise on screen,
//! so a TW `angle + a` is `turn(v, -a)` here. TW ran its per-frame logic in
//! 25 ms frames; per-frame effects are converted to per-second rates or
//! driven by a 25 ms accumulator.
//!
//! Netplay: everything that affects the game lives in rollback-registered
//! components; randomness comes from `SimRand` keyed on entity state, and
//! cross-entity effects are either order-independent (integer damage,
//! idempotent despawns / inserts, summed velocity kicks) or applied in an
//! order sorted by entity state (never query order). Visual-only state
//! (`B7Look`, `B7Anim`, afterimages) is never read by the simulation.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use avian2d::prelude::*;
use bevy::platform::collections::HashSet;
use bevy::prelude::*;

use crate::ability::ShipAbilities;
use crate::input;
use crate::rng::{pos_key, salt, ship_key};
use crate::rollback::SimDespawnExt;
use crate::ship::{
    sc2_turning, Asteroid, Battery, ControlJam, Crew, Invisible, OverspeedAllowance, Planet, Projectile,
    RechargeTimer, ShieldActive, Ship, ShipClass, ShipPhysicsDerived, SC2_RANGE_SCALE, SC2_VEL_SCALE,
};

pub const CLASSES: &[ShipClass] = &[
    ShipClass::Tauda,
    ShipClass::Taufi,
    ShipClass::Tauhu,
    ShipClass::Taume,
    ShipClass::Tausl,
    ShipClass::Tauto,
    ShipClass::Tautu,
    ShipClass::Telno,
    ShipClass::Tougr,
    ShipClass::Trige,
    ShipClass::Tulra,
];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW `scale_acceleration`: 0.48 px / (50 ms)².
const ACC: f32 = 0.48 / (0.05 * 0.05);
/// TW-Light's game frame (TicRate 40).
const TW_FRAME: f32 = 0.025;

/// TW `scale_frames` / weapon & special rates: (frames + 1) × 50 ms.
fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    Some(match class {
        ShipClass::Tauda => 20.0,
        ShipClass::Taufi => 24.0,
        ShipClass::Tauhu => 30.0,
        ShipClass::Taume => 24.0,
        ShipClass::Tausl => 20.0,
        ShipClass::Tauto => 24.0,
        ShipClass::Tautu => 16.0,
        ShipClass::Telno => 18.0,
        ShipClass::Tougr => 32.0,
        ShipClass::Trige => 26.0,
        ShipClass::Tulra => 26.0,
        _ => return None,
    })
}

/// Every b7 ship reads its own input in this module.
pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    None
}

/// The Tau ships' 64 rotation frames were extracted under their `.dat`
/// object names (0-indexed, frame 0 = north, clockwise like the default
/// set). trige / tulra use the default 1-indexed `ship_sNN.png`; telno /
/// tougr are single-sprite ships (see `twl::single_sprite_file`).
pub fn rotation_frame_filename(class: ShipClass, frame: usize) -> Option<String> {
    match class {
        ShipClass::Tauda => Some(format!("ship_s_{frame:02}_tga.png")),
        ShipClass::Taufi | ShipClass::Tauto | ShipClass::Tausl => Some(format!("ship_s{frame:02}_bmp.png")),
        ShipClass::Tauhu | ShipClass::Taume | ShipClass::Tautu => Some(format!("ship_s0_{frame:04}_bmp.png")),
        _ => None,
    }
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// Per-ship runtime state shared by every b7 class (fields are named for
/// the ships that use them; unused ones stay at their defaults).
#[derive(Component, Debug, Default, Clone)]
pub struct B7State {
    pub weapon_cd: f32,
    /// `weapon_cd` as last seen by `ship::recharge_reset_on_fire`; a rise
    /// since then means the weapon fired.
    pub cd_seen: f32,
    pub special_cd: f32,
    /// Fractional battery drain carried between ticks.
    pub residual: f32,
    /// 25 ms frame accumulator.
    pub acc: f32,
    /// taufi: special charge (s, < 0 = idle). tauto: transition left (s).
    /// tauhu: jump time left. tausl: jump distance left.
    pub charge: f32,
    /// taufi: cooling. tautu: drain step. telno: shield damage step.
    /// tulra: battery recharge step. tougr: laser phase (s).
    pub timer: f32,
    /// tautu: firing-look timer. taufi: engine step timer.
    pub timer2: f32,
    /// taufi: engine stage. tausl: special charge. telno: shield power.
    /// tauhu: weapon side. tulra: bomb counter.
    pub count: i32,
    /// tauhu: weapon angle index.
    pub count2: i32,
    /// tauhu / tausl: in jump. tauto: torrent mode. tautu: shield up.
    pub mode: bool,
    /// tauhu: prevent_more_special. tausl: holding special. tauto:
    /// can_switch. trige: special held last tick.
    pub latch: bool,
    /// tauhu / tausl: jump velocity vector.
    pub jump: Vec2,
    /// tausl: jump speed.
    pub jump_v: f32,
    /// taume: bank position (TW sign: + = banking right). trige: turret
    /// angle (+ = port / counter-clockwise).
    pub bank: f32,
    /// trige: turret angular speed (rad per TW frame).
    pub ang_speed: f32,
    /// tulra: ram distance.
    pub dist: f32,
    /// trige turret / tulra ram / telno shield / taufi charge lamp.
    pub linked: Option<Entity>,
    /// tougr: laser clock.
    pub clock: f32,
}

/// Visual-only alternate hull frame sets (taume banking, tautu fire /
/// shield, tauto torrent). The set shown is picked from `B7State`.
#[derive(Component, Clone, Default)]
pub struct B7Look {
    pub sets: Vec<Vec<Handle<Image>>>,
}

/// Visual-only looping / one-shot animation (not rolled back).
#[derive(Component, Clone)]
pub struct B7Anim {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub t: f32,
}

/// A sim-side effect animation with a fixed lifetime; optionally glued to
/// another entity. (Rolled back so the lifetime is deterministic.)
#[derive(Component, Clone)]
pub struct B7Fx {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub age: f32,
    pub follow: Option<Entity>,
}

/// A ship-mounted line (`SpaceLine`/`Laser`): Tau Dagger beams, To'Ul
/// side lasers. `once` lines hit one thing and then stay inert.
#[derive(Component, Debug, Clone)]
pub struct B7Beam {
    pub owner: Entity,
    pub off: Vec2,
    /// Angle relative to the nose (+ = counter-clockwise).
    pub rel: f32,
    pub base: f32,
    pub len: f32,
    pub life: f32,
    pub total: f32,
    /// Total damage over `total` (continuous) or per hit (`once`).
    pub damage: f32,
    pub acc: f32,
    pub once: bool,
    pub spent: bool,
    /// 0 = Dagger blue, 1 = To'Ul green.
    pub tint: u8,
}

/// Short moving laser dash (Tau Hunter / Tau Slider), coloured by age.
#[derive(Component, Debug, Clone)]
pub struct LineShot {
    pub life0: f32,
    /// 0 = Hunter (white → red), 1 = Slider (white → blue).
    pub kind: u8,
}

/// Tau Fiend pulse wave: touches only enemy ships, saps their battery.
#[derive(Component, Debug, Clone)]
pub struct FiendWave {
    pub owner: Entity,
    pub slot: usize,
    pub life: f32,
}

/// `TauFiendPEffect`: 1 battery every 30 ms for 64 steps.
#[derive(Component, Debug, Clone)]
pub struct FiendSap {
    pub target: Entity,
    pub index: i32,
    pub step: f32,
}

/// Tau Turbo homing missile (`TauTurboMissile`).
#[derive(Component, Debug, Clone)]
pub struct TurboMissile {
    pub heading: f32,
    pub v: f32,
    pub d: f32,
    pub range: f32,
    pub target: Option<Entity>,
    /// Shoulder-apart drift currently folded into the velocity.
    pub push: Vec2,
}

/// Telluri Nova missile: indestructible, hits one thing for 10.
#[derive(Component, Debug, Clone)]
pub struct NovaMissile {
    pub slot: usize,
    pub used: bool,
}

/// Telluri Nova shield bubble (follows its ship; power lives in B7State).
#[derive(Component, Debug, Clone)]
pub struct NovaShield {
    pub owner: Entity,
}

/// Tau Fiend charge lamp (follows its ship's nose).
#[derive(Component, Debug, Clone)]
pub struct FiendLamp {
    pub owner: Entity,
}

/// Tridemin turret module (damage it takes goes to the ship).
#[derive(Component, Debug, Clone)]
pub struct GeminiTurret {
    pub owner: Entity,
}

/// Tulkon ramming device.
#[derive(Component, Debug, Clone)]
pub struct TulkonDevice {
    pub owner: Entity,
}

/// Tulkon bomb: drifts, blows up when anything hostile comes near.
#[derive(Component, Debug, Clone)]
pub struct TulkonBomb {
    pub owner: Entity,
    pub slot: usize,
    pub hp: i32,
    pub seq: i32,
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    let mut st = B7State { charge: -0.001, dist: TULKON_MAX, ..default() };
    if class == ShipClass::Tauhu {
        // `prevent_more_special = true` until the key is first released.
        st.latch = true;
    }
    if class == ShipClass::Tauto {
        st.latch = true;
    }
    if class == ShipClass::Trige {
        st.ang_speed = TRIGE_SPEED_MIN;
    }
    ec.insert(st);
    let load = |code: &str, names: Vec<String>| -> Vec<Handle<Image>> {
        names.into_iter().map(|n| assets.load(path(code, &n))).collect()
    };
    match class {
        ShipClass::Taume => {
            let mut sets = vec![Vec::new()];
            for p in ["sl_04", "sl_05", "sl_06", "sl_14", "sl_15", "sl_16", "sr_01", "sr_02", "sr_03", "sr_11", "sr_12", "sr_13"] {
                sets.push(load("taume", (0..64).map(|i| format!("ship_{p}{i:02}_bmp.png")).collect()));
            }
            ec.insert(B7Look { sets });
        }
        ShipClass::Tautu => {
            let fire = load("tautu", (0..64).map(|i| format!("ship_s1_{i:04}_bmp.png")).collect());
            let shield = load("tautu", (0..64).map(|i| format!("shot_c2_{i:04}_bmp.png")).collect());
            ec.insert(B7Look { sets: vec![Vec::new(), fire, shield] });
        }
        ShipClass::Tauto => {
            let torrent = load("tauto", (0..64).map(|i| format!("shot_f{i:02}_bmp.png")).collect());
            ec.insert(B7Look { sets: vec![Vec::new(), torrent] });
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------
// Geometry + shared helpers (adapted from `crate::sc3` / `b4`)
// ---------------------------------------------------------------------

fn fwd(rot: &Rotation) -> Vec2 {
    Vec2::new(-rot.sin, rot.cos)
}
fn right(rot: &Rotation) -> Vec2 {
    Vec2::new(rot.cos, rot.sin)
}
fn local(pos: Vec2, rot: &Rotation, off: Vec2) -> Vec2 {
    pos + right(rot) * off.x + fwd(rot) * off.y
}
fn turn(v: Vec2, rad: f32) -> Vec2 {
    let (s, c) = rad.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}
fn rotation_for(dir: Vec2) -> Rotation {
    Rotation::radians(dir.y.atan2(dir.x) - FRAC_PI_2)
}
fn angle_of(rot: &Rotation) -> f32 {
    rot.sin.atan2(rot.cos)
}
fn dir_angle(v: Vec2) -> f32 {
    v.y.atan2(v.x)
}
fn wrap_pi(a: f32) -> f32 {
    let mut a = a.rem_euclid(TAU);
    if a > PI {
        a -= TAU;
    }
    a
}
/// TW heading (clockwise on screen, 0 = east) of a rotation.
fn tw_angle(rot: &Rotation) -> f32 {
    -(angle_of(rot) + FRAC_PI_2)
}
fn md(a: Vec2, b: Vec2) -> Vec2 {
    crate::physics::min_image(b - a)
}
fn path(code: &str, file: &str) -> String {
    format!("ships/{code}/sprites/{file}")
}
fn frames(assets: &AssetServer, code: &str, names: impl Iterator<Item = String>) -> Vec<Handle<Image>> {
    names.map(|n| assets.load(path(code, &n))).collect()
}

fn hurt(crew: &mut Crew, shield: Option<&ShieldActive>, dmg: i32) {
    let f = shield.map_or(1.0, |s| s.damage_factor);
    let d = ((dmg as f32) * f).round() as i32;
    crew.current = (crew.current - d.max(0)).max(0);
}

fn gate(held: bool, cd: f32, batt: &Battery, drain: i32) -> bool {
    held && cd <= 0.0 && batt.current >= drain
}

fn cool(st: &mut B7State, dt: f32) {
    if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
    if st.special_cd > 0.0 { st.special_cd -= dt; }
}

/// Keep the generic battery recharge from ticking this frame.
fn hold_recharge(ship: &Ship, timer: &mut RechargeTimer) {
    timer.remaining_s = timer.remaining_s.max(crate::ship::frames_s(ship.stats.recharge_rate));
}

/// A sensor rigid body without `Projectile` (moved by physics).
fn body(commands: &mut Commands, at: Vec2, vel: Vec2, rot: Rotation, sprite: Sprite, radius: f32) -> Entity {
    commands
        .spawn((
            sprite,
            Transform::from_translation(at.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle(radius),
            Sensor,
            Mass(0.3),
            Position(at),
            rot,
            LinearVelocity(vel),
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ))
        .id()
}

fn sprite_of(assets: &AssetServer, code: &str, file: &str, size: f32) -> Sprite {
    Sprite { image: assets.load(path(code, file)), custom_size: Some(Vec2::splat(size)), ..default() }
}

/// Spawn a sprite projectile (sc3 `shot`, with an explicit hit radius).
#[allow(clippy::too_many_arguments)]
fn shot(
    commands: &mut Commands,
    owner: Entity,
    at: Vec2,
    dir: Vec2,
    inherit: Vec2,
    speed: f32,
    damage: i32,
    life: f32,
    sprite: Sprite,
    radius: f32,
) -> Entity {
    let dir = dir.normalize_or_zero();
    let e = body(commands, at, inherit + dir * speed, rotation_for(dir), sprite, radius);
    commands.entity(e).insert(Projectile { owner, damage, lifetime: life });
    // `Collider` already brought in default `CollisionLayers`, so the
    // generic `Projectile` hook leaves them alone: stamp the firer's
    // projectile layers here, so own shots pass through the firer's
    // attachments (Gemini turret, Tulkon ram) just as through its hull.
    commands.queue(move |world: &mut World| {
        let Some(slot) = world.get::<Ship>(owner).map(|s| s.player_slot) else { return };
        if let Ok(mut em) = world.get_entity_mut(e) {
            em.insert(crate::ship::projectile_layers(slot));
        }
    });
    e
}

/// A non-physics sim entity (moved by its own system).
fn marker(commands: &mut Commands, at: Vec2, sprite: Sprite, z: f32) -> Entity {
    commands.spawn((sprite, Transform::from_translation(at.extend(z)), Position(at))).id()
}

fn fx(commands: &mut Commands, at: Vec2, frames: Vec<Handle<Image>>, frame_s: f32, size: f32, follow: Option<Entity>) {
    let first = frames.first().cloned().unwrap_or_default();
    let m = marker(commands, at, Sprite { image: first, custom_size: Some(Vec2::splat(size)), ..default() }, 0.6);
    commands.entity(m).insert(B7Fx { frames, frame_s, age: 0.0, follow });
}

#[derive(Clone, Copy)]
struct ShipInfo {
    e: Entity,
    slot: usize,
    pos: Vec2,
    vel: Vec2,
    angle: f32,
    radius: f32,
    invisible: bool,
}

type ShipInfoQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Ship, &'static Position, &'static LinearVelocity, &'static Rotation, &'static ShipClass, Has<Invisible>),
>;
type ShotQuery<'w, 's> = Query<'w, 's, (Entity, &'static Projectile, &'static Position), Without<Ship>>;
type RockQuery<'w, 's> = Query<'w, 's, (Entity, &'static Position, &'static Asteroid), Without<Ship>>;
type CrewQuery<'w, 's> = Query<'w, 's, (&'static mut Crew, Option<&'static ShieldActive>)>;

fn gather(q: &ShipInfoQuery) -> Vec<ShipInfo> {
    q.iter()
        .map(|(e, s, p, v, r, c, inv)| ShipInfo {
            e,
            slot: s.player_slot,
            pos: p.0,
            vel: v.0,
            angle: angle_of(r),
            radius: crate::ship::physics_spec(*c).collider_radius,
            invisible: inv,
        })
        .collect()
}

/// (shot, owner slot, position, damage). Shots of non-ship owners count as enemy to all.
fn gather_shots(shots: &ShotQuery, owners: &Query<&Ship>) -> Vec<(Entity, usize, Vec2, i32)> {
    shots
        .iter()
        .map(|(e, p, sp)| (e, owners.get(p.owner).map(|s| s.player_slot).unwrap_or(usize::MAX), sp.0, p.damage))
        .collect()
}

fn gather_rocks(rocks: &RockQuery) -> Vec<(Entity, Vec2, f32)> {
    rocks.iter().map(|(e, p, a)| (e, p.0, a.radius)).collect()
}

/// The ship's chosen target (manual lock) or else the nearest visible enemy.
fn pick_target(ships: &[ShipInfo], me: &Ship, my_pos: Vec2) -> Option<ShipInfo> {
    if let Some(t) = me.target {
        if let Some(s) = ships.iter().find(|s| s.e == t && !s.invisible) {
            return Some(*s);
        }
    }
    let mut best: Option<(ShipInfo, f32)> = None;
    for s in ships {
        if !crate::ship::hostile(s.slot, me.player_slot) || s.invisible {
            continue;
        }
        let d = md(my_pos, s.pos).length();
        if best.map_or(true, |(_, bd)| d < bd) {
            best = Some((*s, d));
        }
    }
    best.map(|(s, _)| s)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Ship(Entity),
    /// A shared laser obstacle (enemy shot / asteroid / planet) and the
    /// impact point.
    Obj(super::LaserHit, Vec2),
}

/// Distance along the ray at which it enters circle (c, r), if within `len`.
fn ray_circle(origin: Vec2, dir: Vec2, len: f32, c: Vec2, r: f32) -> Option<f32> {
    let to = md(origin, c);
    let t = to.dot(dir);
    let d2 = to.length_squared() - t * t;
    if d2 > r * r {
        return None;
    }
    let h = (r * r - d2).max(0.0).sqrt();
    if t + h < 0.0 || t - h > len {
        return None;
    }
    Some((t - h).max(0.0))
}

struct World3 {
    ships: Vec<ShipInfo>,
}

/// Nearest enemy ship / enemy shot / asteroid / planet along a ray (TW
/// `SpaceLine`): ships from the batch snapshot, everything else from the
/// shared `LaserWorld`.
fn ray_hit(origin: Vec2, dir: Vec2, len: f32, slot: usize, w: &World3, lw: &super::LaserWorld) -> Option<(f32, Hit)> {
    let mut best: Option<(f32, u64, Hit)> = None;
    for s in &w.ships {
        if crate::ship::hostile(s.slot, slot) {
            if let Some(d) = ray_circle(origin, dir, len, s.pos, s.radius) {
                let key = pos_key(s.pos);
                if best.map_or(true, |(bd, bk, _)| d < bd || (d == bd && key < bk)) {
                    best = Some((d, key, Hit::Ship(s.e)));
                }
            }
        }
    }
    if let Some(h) = lw.cast(origin, dir, best.map_or(len, |b| b.0), slot) {
        if best.is_none_or(|b| h.t < b.0) {
            return Some((h.t, Hit::Obj(h, origin + dir * h.t)));
        }
    }
    best.map(|(d, _, h)| (d, h))
}

fn apply_hit(commands: &mut Commands, assets: &AssetServer, hit: Hit, dmg: i32, crews: &mut CrewQuery, lw: &mut super::LaserWorld) {
    match hit {
        Hit::Ship(e) => {
            if let Ok((mut c, sh)) = crews.get_mut(e) {
                hurt(&mut c, sh, dmg);
            }
        }
        Hit::Obj(h, at) => lw.strike(commands, assets, &h, at, dmg),
    }
}

/// Collision layers for a ship-attached body (turret / ram): it belongs to
/// the ship's layer and ignores its own side's shots.
fn attached_layers(slot: usize) -> CollisionLayers {
    crate::ship::ship_layers(slot)
}

/// Lead aim (TW `intercept_angle2`): direction to fire a shot of `speed`
/// from `from` so it meets a target at `tp` moving with `tv`.
fn intercept(from: Vec2, speed: f32, tp: Vec2, tv: Vec2) -> Vec2 {
    let d = md(from, tp);
    let a = tv.length_squared() - speed * speed;
    let b = 2.0 * d.dot(tv);
    let c = d.length_squared();
    let t = if a.abs() < 1e-6 {
        if b.abs() > 1e-6 { -c / b } else { -1.0 }
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc < 0.0 {
            -1.0
        } else {
            let s = disc.sqrt();
            let t1 = (-b - s) / (2.0 * a);
            let t2 = (-b + s) / (2.0 * a);
            let lo = t1.min(t2);
            let hi = t1.max(t2);
            if lo > 0.0 { lo } else { hi }
        }
    };
    let aim = if t > 0.0 { d + tv * t } else { d };
    aim.normalize_or(Vec2::Y)
}

// ---------------------------------------------------------------------
// Tau Dagger
// ---------------------------------------------------------------------

/// Tau Dagger: fire projects a 180-unit cutting beam from the nose for
/// 400 ms (6 damage over its life to whatever it touches). Special: a fast
/// missile (4 damage) with a muzzle flash, and the launch kicks the ship
/// backwards.
#[allow(clippy::type_complexity)]
fn tick_tauda(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut B7State, &mut Battery), Without<crate::ultimate::HyperActive>>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Tauda {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            commands.spawn((
                B7Beam {
                    owner: e,
                    off: Vec2::new(0.0, 30.0),
                    rel: 0.0,
                    base: 4.5 * RANGE,
                    len: 4.5 * RANGE,
                    life: 0.4,
                    total: 0.4,
                    damage: 6.0,
                    acc: 0.0,
                    once: false,
                    spent: false,
                    tint: 0,
                },
                Transform::from_translation(pos.0.extend(0.3)),
            ));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let speed = 90.0 * VEL;
            let at = local(pos.0, rot, Vec2::new(0.0, 55.0));
            let m = shot(&mut commands, e, at, fwd(rot), vel.0, speed, 4, 13.0 * RANGE / speed, sprite_of(&assets, "tauda", "shot_c0_00_tga.png", 32.0), 6.0);
            fx(&mut commands, at, frames(&assets, "tauda", (0..10).map(|i| format!("shot_e_{i:02}_tga.png"))), 0.025, 48.0, Some(m));
            // Two harmless 50 ms flash beams off the bow.
            for side in [1.0_f32, -1.0] {
                commands.spawn((
                    B7Beam {
                        owner: e,
                        off: Vec2::new(15.0 * side, 9.0),
                        rel: side * 19.5_f32.to_radians(),
                        base: 43.5,
                        len: 43.5,
                        life: 0.05,
                        total: 0.05,
                        damage: 0.0,
                        acc: 0.0,
                        once: false,
                        spent: true,
                        tint: 0,
                    },
                    Transform::from_translation(pos.0.extend(0.3)),
                ));
            }
            // Recoil (uncapped TW `accelerate`).
            vel.0 -= fwd(rot) * 60.0 * VEL;
            commands.entity(e).try_insert(OverspeedAllowance(vel.0.length()));
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Ship-mounted lines: follow the hull, stop at the first thing they hit.
fn tick_beams(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    mut beams: Query<(Entity, &mut B7Beam)>,
    mut crews: CrewQuery,
    mut lw: ResMut<super::LaserWorld>,
) {
    let dt = time.delta_secs();
    let w = World3 { ships: gather(&info) };
    for (be, mut b) in &mut beams {
        let Some(o) = w.ships.iter().find(|s| s.e == b.owner).copied() else {
            commands.entity(be).sim_despawn();
            continue;
        };
        let rot = Rotation::radians(o.angle);
        let origin = local(o.pos, &rot, b.off);
        let dir = turn(fwd(&rot), b.rel);
        if !b.spent {
            b.len = b.base;
            if let Some((d, hit)) = ray_hit(origin, dir, b.base, o.slot, &w, &lw) {
                b.len = d;
                if b.once {
                    b.spent = true;
                    apply_hit(&mut commands, &assets, hit, b.damage.round() as i32, &mut crews, &mut lw);
                } else {
                    b.acc += b.damage * dt / b.total;
                    let n = b.acc.floor();
                    if n >= 1.0 {
                        b.acc -= n;
                        apply_hit(&mut commands, &assets, hit, n as i32, &mut crews, &mut lw);
                    }
                }
            }
        }
        b.life -= dt;
        if b.life <= 0.0 {
            commands.entity(be).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Tau Fiend
// ---------------------------------------------------------------------

const FIEND_CHARGE: f32 = 0.3;
const FIEND_COOL: f32 = 0.4;

/// Tau Fiend: twin fast shots. Hold special to charge for 300 ms (the
/// 10 battery drains while charging; let go early and it is lost), then a
/// pulse wave flies off that passes through everything but enemy ships and
/// drains a struck ship's battery by one every 30 ms for ~2 s. The engine
/// spools up (and down) over ~0.5 s.
#[allow(clippy::type_complexity)]
fn tick_taufi(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut B7State, &mut Battery, &mut ShipPhysicsDerived)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt, mut derived) in &mut q {
        if *class != ShipClass::Taufi {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if st.linked.is_none() {
            let lamp = marker(&mut commands, pos.0, sprite_of(&assets, "taufi", "shot_e00_bmp.png", 20.0), 0.55);
            commands.entity(lamp).insert((FiendLamp { owner: e }, Visibility::Hidden));
            st.linked = Some(lamp);
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 90.0 * VEL;
            let life = 11.0 * RANGE / speed;
            for x in [14.0, -14.0] {
                let b = shot(&mut commands, e, local(pos.0, rot, Vec2::new(x, 16.0)), fwd(rot), vel.0, speed, 2, life, sprite_of(&assets, "taufi", "shot_a00_bmp.png", 6.0), 4.0);
                commands.entity(b).insert(B7Anim {
                    frames: frames(&assets, "taufi", (0..20).map(|i| format!("shot_a{i:02}_bmp.png"))),
                    frame_s: life / 20.0,
                    t: 0.0,
                });
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        // `calculate_fire_special`.
        if st.timer > 0.0 {
            st.timer -= dt;
        }
        let held = inputs.pressed(slot, input::INPUT_SPECIAL);
        if !held || batt.current == 0 {
            if st.charge >= 0.0 {
                st.charge -= dt;
                if st.charge < 0.0 {
                    st.charge = -0.001;
                }
            }
        } else if st.timer <= 0.0 {
            if st.charge < FIEND_CHARGE {
                st.charge += dt;
                st.residual += dt * s.special_drain as f32 / FIEND_CHARGE;
            } else {
                st.timer = FIEND_COOL;
                st.charge = -0.001;
                let speed = 100.0 * VEL;
                let at = local(pos.0, rot, Vec2::new(0.0, 30.0));
                let w = marker(&mut commands, at, sprite_of(&assets, "taufi", "shot_d00_bmp.png", 32.0), 0.5);
                commands.entity(w).insert((
                    FiendWave { owner: e, slot, life: 30.0 * RANGE / speed },
                    LinearVelocity(vel.0 + fwd(rot) * speed),
                    *rot,
                ));
            }
        }
        let a = st.residual.floor();
        if a >= 1.0 {
            batt.current = (batt.current - a as i32).max(0);
            st.residual -= a;
        }
        // `calculate_thrust`: the engine stage climbs/falls every 66 ms and
        // keeps pushing while it spools down.
        let thrust = inputs.pressed(slot, input::INPUT_THRUST);
        st.timer2 -= dt;
        while st.timer2 <= 0.0 {
            st.timer2 += 0.066;
            if thrust {
                st.count = (st.count + 1).min(7);
            } else if st.count > 0 {
                st.count -= 1;
            }
        }
        let base = ShipPhysicsDerived::from_stats(&ship.stats, crate::ship::physics_spec(*class).collider_radius);
        let k = st.count as f32 / 7.0;
        derived.thrust_force = base.thrust_force * k;
        if !thrust && st.count > 0 {
            let accel = crate::ship::sc2_accel(s.accel_rate, s.hotspot_rate) * k;
            let nv = vel.0 + fwd(rot) * accel * dt;
            if nv.length() <= derived.speed_max || nv.length() <= vel.0.length() {
                vel.0 = nv;
            }
        }
    }
}

fn tick_fiend_waves(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &mut FiendWave, &mut Position, &LinearVelocity), Without<Ship>>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (we, mut w, mut pos, vel) in &mut q {
        pos.0 += vel.0 * dt;
        w.life -= dt;
        if w.life <= 0.0 || !ships.iter().any(|s| s.e == w.owner) {
            commands.entity(we).sim_despawn();
            continue;
        }
        let hit = ships
            .iter()
            .filter(|s| crate::ship::hostile(s.slot, w.slot) && md(pos.0, s.pos).length() < s.radius + 10.0)
            .min_by_key(|s| pos_key(s.pos));
        if let Some(t) = hit {
            commands.entity(we).sim_despawn();
            let sap = marker(&mut commands, t.pos, sprite_of(&assets, "taufi", "shot_b00_bmp.png", 80.0), 0.6);
            commands.entity(sap).insert(FiendSap { target: t.e, index: 0, step: 0.0 });
            fx(&mut commands, t.pos, frames(&assets, "taufi", (0..10).map(|i| format!("shot_b{i:02}_bmp.png"))), 0.03, 80.0, Some(t.e));
        }
    }
}

/// `TauFiendPEffect`: saps one battery on creation and on every 30 ms
/// step while the 64-frame animation plays.
fn tick_fiend_saps(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut q: Query<(Entity, &mut FiendSap, &mut Position), Without<Ship>>,
    mut targets: Query<(&Position, &ShipClass, &mut Battery), With<Ship>>,
) {
    let dt = time.delta_secs();
    for (se, mut s, mut pos) in &mut q {
        let Ok((tp, class, mut batt)) = targets.get_mut(s.target) else {
            commands.entity(se).sim_despawn();
            continue;
        };
        pos.0 = tp.0;
        let mut saps = 0;
        if s.index == 0 && s.step == 0.0 {
            saps += 1;
        }
        s.step -= dt;
        while s.step < 0.0 {
            s.step += 0.03;
            s.index += 1;
            if s.index < 64 {
                saps += 1;
            }
        }
        // The Tulkon Ram is immune to fuel sap.
        if *class != ShipClass::Tulra {
            batt.current = (batt.current - saps).max(0);
        }
        if s.index >= 64 {
            commands.entity(se).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Tau Hunter
// ---------------------------------------------------------------------

/// Tau Hunter: a volley of three laser darts from a rotating drum of
/// barrels. Special (press): drop into jumpspace — invisible, untouchable,
/// sliding along the travel direction at 672 u/s for up to 1 s or until
/// the key is released, then re-enter at 60% top speed. Re-entering on top
/// of a planet is fatal; the battery doesn't recharge in jumpspace.
#[allow(clippy::type_complexity)]
fn tick_tauhu(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    planets: Query<(&Position, &Planet), Without<Ship>>,
    mut q: Query<(
        Entity,
        &Ship,
        &ShipClass,
        &mut Position,
        &Rotation,
        &mut LinearVelocity,
        &mut B7State,
        &mut Battery,
        &mut RechargeTimer,
        &mut Crew,
        Has<Invisible>,
        Has<crate::ultimate::HyperActive>,
    )>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, mut pos, rot, mut vel, mut st, mut batt, mut recharge, mut crew, invisible, mirrors) in &mut q {
        if *class != ShipClass::Tauhu {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        // The hall replaces the launchers and must leave the glint
        // shootable. An active jump takes its normal release path.
        let held = !mirrors && inputs.pressed(slot, input::INPUT_SPECIAL);
        if !mirrors && !st.mode && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 130.0 * VEL;
            let range = 16.0 * RANGE * 0.8;
            let a = tw_angle(rot);
            for _ in 0..3 {
                let wx = 27.5 * (a + st.count as f32 * TAU / 3.0).cos() - 5.0 * (st.count2 as f32 * PI / 3.0).sin();
                let at = local(pos.0, rot, Vec2::new(wx, 10.0));
                // `vel = unit_vector(angle)`: the dash itself crawls at
                // 1 px/ms while its range is counted at the full speed.
                let b = shot(&mut commands, e, at, fwd(rot), Vec2::ZERO, 1000.0, 1, range / speed, Sprite::from_color(Color::WHITE, Vec2::new(2.0, 10.0)), 3.0);
                commands.entity(b).insert(LineShot { life0: range / speed, kind: 0 });
                st.count += 1;
                if st.count == 3 {
                    st.count = 0;
                    st.count2 = (st.count2 + 1) % 6;
                }
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if !held {
            st.latch = false;
        } else if st.special_cd <= 0.0 && !st.latch && !st.mode && batt.current >= s.special_drain {
            st.latch = true;
            batt.current -= s.special_drain;
            fx(&mut commands, pos.0, frames(&assets, "tauhu", (0..40).map(|i| format!("shot_c0_{i:04}_bmp.png"))), 0.05, 118.0, None);
            st.charge = 1.0;
            st.jump = if vel.0.length_squared() > 0.0 { vel.0.normalize() } else { fwd(rot) };
            st.mode = true;
        }
        if st.mode {
            st.charge -= dt;
            if !held || st.charge < 0.0 {
                st.charge = 0.0;
                st.mode = false;
                st.latch = false;
                recharge.remaining_s = 0.0;
                st.special_cd += frames_s(s.special_rate as f32);
                vel.0 = st.jump * s.speed_max * VEL * 0.6;
                let me_r = crate::ship::physics_spec(*class).collider_radius;
                if planets.iter().any(|(pp, pl)| md(pos.0, pp.0).length() < pl.radius + me_r) {
                    crew.current = 0;
                }
            } else {
                hold_recharge(ship, &mut recharge);
                pos.0 += st.jump * 70.0 * VEL * dt;
                vel.0 = Vec2::ZERO;
                commands.entity(e).try_insert(ControlJam { mask: input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST, remaining: 0.05 });
            }
        } else if st.latch {
            hold_recharge(ship, &mut recharge);
        }
        if st.mode && !invisible {
            commands.entity(e).try_insert((Invisible, ColliderDisabled));
        } else if !st.mode && invisible {
            commands.entity(e).try_remove::<(Invisible, ColliderDisabled)>();
        }
    }
}

// ---------------------------------------------------------------------
// Tau Mercury
// ---------------------------------------------------------------------

const MERC_BANK_MAX: f32 = 6.0;

/// Tau Mercury: a spray of fast shells with random spread and range. It
/// steers by banking (turn rate builds with the bank) and runs "on rails":
/// sideways drift is braked away and, once gone, the velocity follows the
/// nose. Holding special frees the drift and sheds damaging sparks from
/// both nacelles.
#[allow(clippy::type_complexity)]
fn tick_taume(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut B7State, &mut Battery, &ShipPhysicsDerived, Has<crate::ultimate::HyperActive>)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut vel, mut w, mut st, mut batt, derived, flowing) in &mut q {
        if *class != ShipClass::Taume {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if flowing {
            vel.0 = Vec2::ZERO;
            w.0 = 0.;
            continue;
        }
        let mut rng = rand.keyed(salt("taume"), ship_key(slot, pos.0));
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let mut da = 1.0 - 0.002 * rng.i32(0..=1000) as f32;
            da *= da.abs();
            let speed = 87.0 * VEL;
            let range = 19.0 * RANGE * (1.0 - 0.3 * rng.i32(0..=1000) as f32 / 1000.0);
            let dir = turn(fwd(rot), -5.0_f32.to_radians() * da);
            let b = shot(&mut commands, e, local(pos.0, rot, Vec2::new(0.0, 8.0)), dir, vel.0, speed, 2, range / speed, sprite_of(&assets, "taume", "shot_a_0000_bmp.png", 16.0), 5.0);
            commands.entity(b).insert(B7Anim {
                frames: frames(&assets, "taume", (0..10).map(|i| format!("shot_a_{i:04}_bmp.png"))),
                frame_s: 0.05,
                t: 0.0,
            });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        // Banking (TW sign: + = right). Turn rate follows bank·|bank|.
        let left = inputs.pressed(slot, input::INPUT_LEFT);
        let rgt = inputs.pressed(slot, input::INPUT_RIGHT);
        if rgt {
            st.bank += MERC_BANK_MAX * dt / 0.150;
        }
        if left {
            st.bank -= MERC_BANK_MAX * dt / 0.150;
        }
        if !left && !rgt {
            let relax = MERC_BANK_MAX * dt / 0.350;
            st.bank = if st.bank > 0.0 { (st.bank - relax).max(0.0) } else { (st.bank + relax).min(0.0) };
        }
        st.bank = st.bank.clamp(-MERC_BANK_MAX, MERC_BANK_MAX);
        let t = st.bank / MERC_BANK_MAX;
        w.0 = -derived.target_omega * t * t.abs();
        // Rails: brake the sideways drift unless special is held.
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        if !special {
            let tt = fwd(rot);
            let vl = vel.0.dot(tt);
            let vt = vel.0 - tt * vl;
            let mut vts = vt.length();
            let lin = 0.7 * ACC;
            let unit = if vts > 0.0 { vt / vts } else { Vec2::ZERO };
            vts *= (-2.5 * dt).exp();
            vts -= lin * dt;
            vel.0 = if vts <= 0.0 { tt * vl } else { tt * vl + unit * vts };
        } else {
            // `calculate_fire_special`: two sparks every 25 ms.
            st.acc += dt;
            while st.acc >= 0.025 {
                st.acc -= 0.025;
                for x in [-26.0, 26.0] {
                    let dir = Vec2::from_angle(TAU * rng.i32(0..=999) as f32 / 1000.0);
                    let v = 2.0 * VEL * rng.i32(0..=100) as f32 / 100.0;
                    let life = 0.8 * (1.0 - 0.5 * rng.i32(0..=100) as f32 / 100.0);
                    let c = Color::srgb((190 + rng.i32(0..=49)) as f32 / 255.0, (190 + rng.i32(0..=49)) as f32 / 255.0, (200 + rng.i32(0..=54)) as f32 / 255.0);
                    shot(&mut commands, e, local(pos.0, rot, Vec2::new(x, -3.5)), dir, vel.0, v, 1, life, Sprite::from_color(c, Vec2::splat(2.0)), 2.0);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Tau Slider
// ---------------------------------------------------------------------

/// Tau Slider: four crossing laser darts. Hold special to charge (3
/// battery per 250 ms, up to 20 steps); on release (or at max / out of
/// battery) a charge of 3+ makes the ship slide forward through space —
/// untouchable — faster and further the longer it was charged.
#[allow(clippy::type_complexity)]
fn tick_tausl(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &mut Position, &Rotation, &LinearVelocity, &mut B7State, &mut Battery, Has<ColliderDisabled>)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, mut pos, rot, vel, mut st, mut batt, phased) in &mut q {
        if *class != ShipClass::Tausl {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if !st.mode && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 110.0 * VEL;
            let life = 15.0 * RANGE / speed;
            for (x, deg) in [(21.0_f32, 15.0_f32), (7.0, 5.0), (-21.0, -15.0), (-7.0, -5.0)] {
                // TW `angle - 15°` turns toward port: the darts cross ahead.
                let b = shot(&mut commands, e, local(pos.0, rot, Vec2::new(x, 15.0)), turn(fwd(rot), deg.to_radians()), vel.0, speed, 1, life, Sprite::from_color(Color::WHITE, Vec2::new(2.0, 10.0)), 3.0);
                commands.entity(b).insert(LineShot { life0: life, kind: 1 });
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        let mut activate = false;
        if inputs.pressed(slot, input::INPUT_SPECIAL) {
            if !st.mode {
                st.latch = true;
                if st.special_cd <= 0.0 {
                    if batt.current < s.special_drain {
                        activate = true;
                    } else {
                        st.count += 1;
                        batt.current -= s.special_drain;
                        st.special_cd += frames_s(s.special_rate as f32);
                        if st.count >= 20 {
                            activate = true;
                        }
                    }
                }
            }
        } else {
            if st.latch && !st.mode {
                activate = true;
            }
            st.latch = false;
        }
        if activate {
            if st.count >= 3 {
                st.mode = true;
                let a = (st.count - 2) as f32;
                st.jump_v = a * (60.0 * VEL + a * 1.2 * VEL);
                st.jump = fwd(rot) * st.jump_v;
                st.charge = a * (10.0 * RANGE + a * 0.4 * RANGE);
            }
            st.count = 0;
        }
        if st.mode {
            pos.0 += st.jump * dt;
            st.charge -= st.jump_v * dt;
            if st.charge <= 0.0 {
                st.mode = false;
            }
            commands.entity(e).try_insert(ControlJam { mask: input::INPUT_THRUST, remaining: 0.05 });
        }
        let _ = vel;
        if st.mode && !phased {
            commands.entity(e).try_insert(ColliderDisabled);
        } else if !st.mode && phased {
            commands.entity(e).try_remove::<ColliderDisabled>();
        }
    }
}

// ---------------------------------------------------------------------
// Tau Torrent
// ---------------------------------------------------------------------

/// Tau Torrent: in cruise mode fire is a slow-firing, very long-range
/// twister (6 damage, can't be shot down). Special toggles torrent mode:
/// a 1.4 s transformation costing 6 battery, then rapid twin plasma bolts
/// (1 battery each), ×6 thrust and ×1.5 top speed — but the battery no
/// longer recharges and the engine burns 1 per second. Empty battery drops
/// it back to cruise.
#[allow(clippy::type_complexity)]
fn tick_tauto(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(
        Entity,
        &Ship,
        &ShipClass,
        &Position,
        &Rotation,
        &LinearVelocity,
        &mut B7State,
        &mut Battery,
        &mut ShipPhysicsDerived,
        &mut RechargeTimer,
    ), Without<crate::ultimate::HyperActive>>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut derived, mut recharge) in &mut q {
        if *class != ShipClass::Tauto {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        let thrust = inputs.pressed(slot, input::INPUT_THRUST);
        let mut leave = false;
        // `calculate_fire_special` (st.latch = can_switch).
        if special && st.latch && st.charge <= 0.0 {
            st.latch = false;
            if st.mode {
                leave = true;
            } else if batt.current > 6 {
                st.charge = 1.4;
                st.residual = 0.0;
            }
        }
        // `calculate`: transition, residual drain, empty-battery fallback.
        if st.charge > 0.0 {
            st.charge -= dt;
            if st.charge <= 0.0 {
                st.mode = true;
            }
            st.residual += 6.0 * dt / 1.4;
        }
        if st.mode && thrust && batt.current > 0 {
            st.residual += dt;
        }
        let a = st.residual.floor();
        if a >= 1.0 {
            batt.current = (batt.current - a as i32).max(0);
            st.residual -= a;
        }
        if st.mode && batt.current == 0 {
            leave = true;
        }
        if leave {
            st.mode = false;
            st.residual = 0.0;
            if vel.0.length() > s.speed_max * VEL {
                commands.entity(e).try_insert(OverspeedAllowance(vel.0.length()));
            }
        }
        if !special {
            st.latch = true;
        }
        let transforming = st.charge > 0.0;
        if st.mode || transforming {
            hold_recharge(ship, &mut recharge);
        }
        let base = ShipPhysicsDerived::from_stats(&ship.stats, crate::ship::physics_spec(*class).collider_radius);
        if transforming {
            derived.thrust_force = 0.0;
            derived.speed_max = base.speed_max;
        } else if st.mode && batt.current > 0 {
            derived.thrust_force = base.thrust_force * 6.0;
            derived.speed_max = base.speed_max * 1.5;
        } else {
            derived.thrust_force = base.thrust_force;
            derived.speed_max = base.speed_max;
        }
        // Weapon (blocked while transforming).
        let (drain, rate) = if st.mode || transforming { (s.special_drain, s.special_rate) } else { (s.weapon_drain, s.weapon_rate) };
        if !transforming && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, drain) {
            if st.mode {
                let speed = vel.0.length() + 80.0 * VEL;
                for x in [14.0, -14.0] {
                    let b = shot(&mut commands, e, local(pos.0, rot, Vec2::new(x, 24.0)), fwd(rot), Vec2::ZERO, speed, 2, 14.0 * RANGE / speed, sprite_of(&assets, "tauto", "shot_c00_bmp.png", 12.0), 4.0);
                    commands.entity(b).insert(B7Anim { frames: frames(&assets, "tauto", (0..6).map(|i| format!("shot_c{i:02}_bmp.png"))), frame_s: 0.05, t: 0.0 });
                }
            } else {
                let speed = 130.0 * VEL;
                let b = shot(&mut commands, e, local(pos.0, rot, Vec2::new(0.0, 24.0)), fwd(rot), Vec2::ZERO, speed, 6, 50.0 * RANGE / speed, sprite_of(&assets, "tauto", "shot_a00_bmp.png", 14.0), 6.0);
                commands.entity(b).insert(B7Anim { frames: frames(&assets, "tauto", (0..6).map(|i| format!("shot_a{i:02}_bmp.png"))), frame_s: 0.05, t: 0.0 });
            }
            batt.current -= drain;
            st.weapon_cd += frames_s(rate as f32);
        }
    }
}

// ---------------------------------------------------------------------
// Tau Turbo
// ---------------------------------------------------------------------

/// Tau Turbo: twin homing missiles that steer harder the further they
/// fly. Thrusting brakes sideways drift, and near top speed the engine
/// boosts up to ×8 thrust and ×2 top speed. The shield raises itself when
/// the ship is hit (6 battery, absorbs everything, burns 1 battery per
/// 450 ms, no recharge, no firing); special drops it.
#[allow(clippy::type_complexity)]
fn tick_tautu(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(
            Entity,
            &Ship,
            &ShipClass,
            &Position,
            &Rotation,
            &mut LinearVelocity,
            &mut B7State,
            &mut Battery,
            &mut ShipPhysicsDerived,
            &mut RechargeTimer,
            Has<ShieldActive>,
            Has<crate::ultimate::HyperActive>,
        )>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt, mut derived, mut recharge, shielded, hyper) in &mut set.p1() {
        if *class != ShipClass::Tautu {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if !hyper && !st.mode && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 74.0 * VEL;
            let target = pick_target(&ships, ship, pos.0).map(|t| t.e);
            for x in [6.0, -6.0] {
                let m = shot(&mut commands, e, local(pos.0, rot, Vec2::new(x, 0.0)), fwd(rot), vel.0, speed, 1, 25.0 * RANGE / speed, sprite_of(&assets, "tautu", "shot_a0000_bmp.png", 14.0), 4.0);
                commands.entity(m).insert(TurboMissile { heading: dir_angle(fwd(rot)), v: speed, d: 0.0, range: 25.0 * RANGE, target, push: Vec2::ZERO });
            }
            st.timer2 = 0.051;
            st.timer = 0.0;
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if st.timer2 > 0.0 {
            st.timer2 -= dt;
        }
        if st.mode && inputs.pressed(slot, input::INPUT_SPECIAL) {
            st.mode = false;
        }
        if st.mode {
            hold_recharge(ship, &mut recharge);
            if st.timer > 0.0 {
                st.timer -= dt;
            }
            while st.timer <= 0.0 {
                st.timer += frames_s(s.special_rate as f32);
                batt.current -= 1;
            }
            if batt.current <= 0 {
                batt.current = 0;
                st.mode = false;
            }
        }
        if st.mode && !shielded {
            commands.entity(e).try_insert(ShieldActive { remaining: 1e6, damage_factor: 0.0 });
        } else if !st.mode && shielded {
            commands.entity(e).try_remove::<ShieldActive>();
        }
        // `calculate_thrust`: brake drift, boost near top speed.
        let base = ShipPhysicsDerived::from_stats(&ship.stats, crate::ship::physics_spec(*class).collider_radius);
        let tt = fwd(rot);
        let mut vc = vel.0.dot(tt);
        let thrust = !hyper && inputs.pressed(slot, input::INPUT_THRUST);
        if thrust {
            let sp = vel.0.length();
            let mut vv = if vc.abs() > 1e-20 && sp > 0.0 { vc / sp } else { 1.0 };
            vv = if vv < 0.0 { 1.0 } else { 1.0 - vv };
            vv = vv.abs().sqrt();
            vel.0 *= (-vv * 2.0 * dt).exp();
        }
        vc /= 0.99 * base.speed_max;
        let boost = if st.mode { 0.0 } else { vc.clamp(0.0, 1.0).powi(2) };
        derived.speed_max = base.speed_max * (1.0 + boost);
        derived.thrust_force = base.thrust_force * (2.0 + 7.0 * boost);
        if !thrust && vel.0.length() > derived.speed_max {
            commands.entity(e).try_insert(OverspeedAllowance(vel.0.length()));
        }
    }
}

/// Raise the Turbo's shield when something hostile touches it (TW
/// `handle_damage` / `inflict_damage`). Runs before the generic hit
/// handler so the triggering hit is already absorbed.
fn handle_tautu_hits(
    mut commands: Commands,
    mut reader: MessageReader<CollisionStart>,
    projectiles: Query<&Projectile>,
    others: Query<&Ship>,
    mut turbos: Query<(Entity, &Ship, &ShipClass, &mut B7State, &mut Battery)>,
) {
    let mut struck: Vec<Entity> = Vec::new();
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            let Ok((_, me, class, ..)) = turbos.get(a) else { continue };
            if *class != ShipClass::Tautu {
                continue;
            }
            let hostile = if let Ok(p) = projectiles.get(b) {
                p.owner != a && others.get(p.owner).map_or(true, |o| crate::ship::hostile(o.player_slot, me.player_slot))
            } else {
                others.get(b).is_ok_and(|o| crate::ship::hostile(o.player_slot, me.player_slot))
            };
            if hostile && !struck.contains(&a) {
                struck.push(a);
            }
        }
    }
    for a in struck {
        let Ok((e, ship, _, mut st, mut batt)) = turbos.get_mut(a) else { continue };
        if !st.mode && batt.current > ship.stats.special_drain {
            batt.current -= ship.stats.special_drain;
            st.mode = true;
            st.timer = 0.0;
            commands.entity(e).try_insert(ShieldActive { remaining: 1e6, damage_factor: 0.0 });
        }
    }
}

/// `TauTurboMissile::calculate`: turn rate grows with distance flown,
/// thrust keeps it at speed, and missiles shoulder each other apart.
fn tick_turbo_missiles(
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    mut q: Query<(&mut TurboMissile, &Position, &mut LinearVelocity, &mut Rotation), Without<Ship>>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    // Sorted so the float sums below don't depend on query order.
    let mut all: Vec<Vec2> = q.iter().map(|(_, p, ..)| p.0).collect();
    all.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let turn_max = sc2_turning(1.0);
    let accel = 20.0 * ACC;
    for (mut m, pos, mut vel, mut rot) in &mut q {
        if let Some(t) = m.target.and_then(|t| ships.iter().find(|s| s.e == t && !s.invisible)) {
            let rate = if m.d < m.range { turn_max * m.d / m.range } else { turn_max };
            let want = dir_angle(md(pos.0, t.pos));
            let da = wrap_pi(want - m.heading);
            m.heading += da.clamp(-rate * dt, rate * dt);
        }
        let h = Vec2::from_angle(m.heading);
        // Take last tick's shoulder drift back out before steering.
        vel.0 -= m.push;
        let old = vel.0.length();
        let nv = vel.0 + h * accel * dt;
        let cap = old.max(m.v);
        vel.0 = if nv.length() > cap { nv * (cap / nv.length()) } else { nv };
        *rot = rotation_for(h);
        m.d += m.v * dt;
        // TW nudges `pos` 10 px/s away from each nearby missile; carried
        // here as a velocity offset so Position is only moved by physics.
        let me = pos.0;
        let mut push = Vec2::ZERO;
        for o in &all {
            let d = md(*o, me);
            if d.length_squared() > 0.0 && d.length() < 30.0 {
                push += d.normalize() * 10.0;
            }
        }
        vel.0 += push;
        m.push = push;
    }
}

// ---------------------------------------------------------------------
// Telluri Nova
// ---------------------------------------------------------------------

const NOVA_RADII: [f32; 6] = [5.0, 30.0, 37.5, 45.0, 52.5, 60.0];

/// Telluri Nova: special charges a shield bubble one level at a time (up to
/// five); it grows with each level, swallows enemy shots (losing a level per
/// point of damage) and scorches enemy ships inside it for 2 every second.
/// Fire spends a level to launch an indestructible lead-aimed missile that
/// hits the first thing it touches for 10 and flies on.
#[allow(clippy::type_complexity)]
fn tick_telno(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    (info, owners, shots): (ShipInfoQuery, Query<&Ship>, ShotQuery),
    mut shields: Query<&mut Position, (With<NovaShield>, Without<Ship>, Without<Projectile>)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &mut B7State, &mut Battery)>,
    mut crews: CrewQuery,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shot_list = gather_shots(&shots, &owners);
    let mut eaten: HashSet<Entity> = HashSet::default();
    for (e, ship, class, mut st, mut batt) in &mut q {
        if *class != ShipClass::Telno {
            continue;
        }
        cool(&mut st, dt);
        let Some(me) = ships.iter().find(|s| s.e == e).copied() else { continue };
        let slot = ship.player_slot;
        let s = &ship.stats;
        let rot = Rotation::radians(me.angle);
        if st.linked.is_none_or(|l| shields.get(l).is_err()) {
            let sh = marker(&mut commands, me.pos, sprite_of(&assets, "telno", "spec_00.png", 10.0), 0.45);
            commands.entity(sh).insert(NovaShield { owner: e });
            st.linked = Some(sh);
        } else if let Some(Ok(mut p)) = st.linked.map(|l| shields.get_mut(l)) {
            p.0 = me.pos;
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) && st.count >= 1 {
            if let Some(t) = pick_target(&ships, ship, me.pos) {
                let speed = 60.0 * VEL;
                let dir = intercept(me.pos, speed, t.pos, t.vel);
                let m = body(&mut commands, me.pos, dir * speed, rotation_for(dir), sprite_of(&assets, "telno", "shot_a01.png", 40.0), 10.0);
                let own = 1u32 << (5 + slot.min(3) as u32);
                commands.entity(m).insert((
                    NovaMissile { slot, used: false },
                    CollisionLayers::from_bits(own, 0xffff_ffff & !own),
                    B7Life(25.0 * RANGE / speed),
                ));
                st.count -= 1;
                batt.current -= s.weapon_drain;
                st.weapon_cd += frames_s(s.weapon_rate as f32);
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) && st.count < 5 {
            st.count += 1;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        let _ = rot;
        // The bubble: swallow enemy shots, scorch enemy ships.
        if st.count >= 1 {
            let r = NOVA_RADII[st.count.clamp(0, 5) as usize];
            let mut inside: Vec<&(Entity, usize, Vec2, i32)> =
                shot_list.iter().filter(|(se, sl, sp, _)| crate::ship::hostile(*sl, slot) && !eaten.contains(se) && md(me.pos, *sp).length() < r + 3.0).collect();
            inside.sort_by_key(|(_, _, p, _)| pos_key(*p));
            for (se, _, _, dmg) in inside {
                if st.count <= 0 {
                    break;
                }
                eaten.insert(*se);
                commands.entity(*se).sim_despawn();
                st.count = (st.count - (*dmg).max(1)).max(0);
            }
        }
        if st.timer > 0.0 {
            st.timer -= dt;
        }
        if st.count >= 1 && st.timer <= 0.0 {
            let r = NOVA_RADII[st.count.clamp(0, 5) as usize];
            let mut hit = false;
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot) && md(me.pos, t.pos).length() < r + t.radius) {
                if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                    hurt(&mut c, sh, 2);
                    hit = true;
                }
            }
            if hit {
                st.timer = 1.0;
            }
        }
    }
}

/// Generic sim lifetime for non-`Projectile` bodies.
#[derive(Component, Debug, Clone)]
pub struct B7Life(pub f32);

fn tick_lifetimes(mut commands: Commands, time: Res<Time<Physics>>, mut q: Query<(Entity, &mut B7Life)>) {
    let dt = time.delta_secs();
    for (e, mut l) in &mut q {
        l.0 -= dt;
        if l.0 <= 0.0 {
            commands.entity(e).sim_despawn();
        }
    }
}

fn tick_nova_missiles(
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: ShotQuery,
    mut q: Query<(&mut NovaMissile, &Position), Without<Ship>>,
    mut crews: CrewQuery,
) {
    let ships = gather(&info);
    let shot_list = gather_shots(&shots, &owners);
    for (mut m, pos) in &mut q {
        if m.used {
            continue;
        }
        let ship_hit = ships
            .iter()
            .filter(|s| crate::ship::hostile(s.slot, m.slot) && md(pos.0, s.pos).length() < s.radius + 10.0)
            .min_by_key(|s| pos_key(s.pos));
        if let Some(t) = ship_hit {
            m.used = true;
            if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                hurt(&mut c, sh, 10);
            }
        } else if shot_list.iter().any(|(_, sl, sp, _)| crate::ship::hostile(*sl, m.slot) && md(pos.0, *sp).length() < 14.0) {
            // An enemy shot soaked up the strike (it dies on the missile).
            m.used = true;
        }
    }
}

// ---------------------------------------------------------------------
// To'Ul Rockblaster
// ---------------------------------------------------------------------

/// To'Ul Rockblaster: a slow V of seven rock missiles. Special: port and
/// starboard lasers whose length swells and shrinks over a 2 s cycle (at
/// the bottom of the cycle they flip and reach back across the hull).
fn tick_tougr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B7State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Tougr {
            continue;
        }
        cool(&mut st, dt);
        st.clock = (st.clock + dt).rem_euclid(2.0);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            for i in -3_i32..=3 {
                let v = 26.0 * VEL * (0.8 + 0.2 * i.abs() as f32 / 3.0);
                let at = local(pos.0, rot, Vec2::new(i as f32 * 10.0, 50.0 + i.abs() as f32 * 10.0));
                shot(&mut commands, e, at, fwd(rot), Vec2::ZERO, v, 1, 20.0 * RANGE / v, sprite_of(&assets, "tougr", "shot_a01.png", 10.0), 4.0);
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let l = 5.0 * RANGE * (0.1 + 0.9 * (TAU * st.clock / 2.0).sin());
            let life = frames_s(s.special_rate as f32);
            for side in [1.0_f32, -1.0] {
                // Starboard laser points starboard (TW `angle + PI/2`).
                let rel = -side * FRAC_PI_2 + if l < 0.0 { PI } else { 0.0 };
                commands.spawn((
                    B7Beam {
                        owner: e,
                        off: Vec2::new(30.0 * side, 0.0),
                        rel,
                        base: l.abs(),
                        len: l.abs(),
                        life,
                        total: life,
                        damage: 1.0,
                        acc: 0.0,
                        once: true,
                        spent: false,
                        tint: 1,
                    },
                    Transform::from_translation(pos.0.extend(0.3)),
                ));
            }
            batt.current -= s.special_drain;
            st.special_cd = life;
        }
    }
}

// ---------------------------------------------------------------------
// Tridemin Gemini
// ---------------------------------------------------------------------

const GEMINI_ARM: f32 = 45.0;
const TRIGE_SPEED_MIN: f32 = 1.0 * PI / 180.0;
const TRIGE_SPEED_MAX: f32 = 11.25 * PI / 180.0;
const TRIGE_TURRET_MAX: f32 = 2.35619;

/// Tridemin Gemini: a twin hull — the turret module rides 45 units off the
/// port side and fires rapid long-range missiles where it points. Holding
/// special turns the turret (±135°, accelerating) with the turn keys
/// instead of the ship. Hits on the turret are taken by the ship.
#[allow(clippy::type_complexity)]
fn tick_trige(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut turrets: Query<(&mut Position, &mut Rotation, &mut LinearVelocity), (With<GeminiTurret>, Without<Ship>)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut AngularVelocity, &mut B7State, &mut Battery), Without<GeminiTurret>>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut w, mut st, mut batt) in &mut q {
        if *class != ShipClass::Trige {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let tpos = local(pos.0, rot, Vec2::new(-GEMINI_ARM, 0.0));
        let tdir = turn(fwd(rot), st.bank);
        if st.linked.is_none_or(|l| turrets.get(l).is_err()) {
            let t = body(&mut commands, tpos, vel.0, rotation_for(tdir), sprite_of(&assets, "trige", "shot_b01.png", 52.0), 18.0);
            commands.entity(t).insert((GeminiTurret { owner: e }, attached_layers(slot)));
            st.linked = Some(t);
        }
        // `activate_special` runs every TW frame while held.
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        if special {
            w.0 = 0.0;
            st.acc += dt;
            while st.acc >= TW_FRAME {
                st.acc -= TW_FRAME;
                let left = inputs.pressed(slot, input::INPUT_LEFT);
                let rgt = inputs.pressed(slot, input::INPUT_RIGHT);
                if let Some(to) = crate::ship::aim_turret(&inputs.held[slot.min(3)], rot, st.bank, st.ang_speed, TRIGE_TURRET_MAX) {
                    // Touch stick: turn to where it points, same ramp-up.
                    st.ang_speed = if to == st.bank { TRIGE_SPEED_MIN } else { (st.ang_speed * 4.0 + TRIGE_SPEED_MAX) / 5.0 };
                    st.bank = to;
                } else if left && st.bank < TRIGE_TURRET_MAX {
                    st.bank += st.ang_speed;
                    st.ang_speed = (st.ang_speed * 4.0 + TRIGE_SPEED_MAX) / 5.0;
                } else if rgt && st.bank > -TRIGE_TURRET_MAX {
                    st.bank -= st.ang_speed;
                    st.ang_speed = (st.ang_speed * 4.0 + TRIGE_SPEED_MAX) / 5.0;
                } else {
                    st.ang_speed = TRIGE_SPEED_MIN;
                }
            }
        } else {
            st.acc = 0.0;
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 140.0 * VEL;
            let dir = turn(fwd(rot), st.bank);
            shot(&mut commands, e, tpos + dir * (GEMINI_ARM / 32.0), dir, Vec2::ZERO, speed, 1, 50.0 * RANGE / speed, sprite_of(&assets, "trige", "shot_a01.png", 15.0), 4.0);
            st.ang_speed = TRIGE_SPEED_MIN;
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if let Some(Ok((mut p, mut r, mut v))) = st.linked.map(|l| turrets.get_mut(l)) {
            p.0 = tpos;
            *r = rotation_for(turn(fwd(rot), st.bank));
            v.0 = vel.0;
        }
    }
}

/// Damage to the Gemini turret goes to the ship (TW `TrideminTurret::
/// handle_damage`); the generic hit handler then pops the shot.
fn handle_turret_hits(
    mut reader: MessageReader<CollisionStart>,
    projectiles: Query<&Projectile>,
    turrets: Query<&GeminiTurret>,
    ships: Query<&Ship>,
    mut crews: CrewQuery,
) {
    let mut seen: HashSet<Entity> = HashSet::default();
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            let (Ok(t), Ok(p)) = (turrets.get(a), projectiles.get(b)) else { continue };
            let (Ok(me), firer) = (ships.get(t.owner), ships.get(p.owner)) else { continue };
            if firer.is_ok_and(|f| !crate::ship::hostile(f.player_slot, me.player_slot)) || p.owner == t.owner {
                continue;
            }
            if seen.insert(b) {
                if let Ok((mut c, sh)) = crews.get_mut(t.owner) {
                    hurt(&mut c, sh, p.damage);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Tulkon Ram
// ---------------------------------------------------------------------

const TULKON_MIN: f32 = 26.0;
const TULKON_MAX: f32 = 50.0;
const TULKON_PULL: f32 = 2.0;
const TULKON_R: f32 = 20.0;
const TULKON_FORCE: f32 = 27.0;

/// Tulkon Ram: the ramming plate in front of the hull soaks enemy shots.
/// Holding fire winds it back (2 units and 2 battery per 100 ms, down to
/// 26 from 50); letting go — or bumping something while wound — slams it
/// out: 2 damage and a hard knockback to whatever it strikes, and own
/// bombs it hits are batted forward. Special drops a bomb astern (up to
/// ten) that blows up (2 damage within 120) when anything hostile comes
/// within 80. Battery recharges faster as crew dwindles; immune to fuel
/// sap.
#[allow(clippy::type_complexity)]
fn tick_tulra(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rocks: RockQuery,
    mut devices: Query<(&mut Position, &mut Rotation, &mut LinearVelocity), (With<TulkonDevice>, Without<Ship>, Without<TulkonBomb>, Without<Asteroid>)>,
    mut bombs: Query<(Entity, &TulkonBomb, &Position, &mut LinearVelocity), (Without<Ship>, Without<TulkonDevice>, Without<Asteroid>)>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B7State, &mut Battery, &mut RechargeTimer, &Crew)>,
        Query<(&mut LinearVelocity, Option<&ShieldActive>, &mut Crew), (With<Ship>, Without<TulkonDevice>, Without<TulkonBomb>)>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let rock_list = gather_rocks(&rocks);
    let bomb_list: Vec<(Entity, Entity, i32, Vec2, Vec2)> =
        bombs.iter().map(|(be, b, p, v)| (be, b.owner, b.seq, p.0, v.0)).collect();
    // (target, velocity kick, damage)
    let mut kicks: Vec<(Entity, Vec2, i32)> = Vec::new();
    let mut batted: Vec<(Entity, Vec2)> = Vec::new();
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut recharge, crew) in &mut set.p1() {
        if *class != ShipClass::Tulra {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        // `recharge_rate = scale_frames(11 - crew / 2)`.
        hold_recharge(ship, &mut recharge);
        st.timer -= dt;
        if st.timer <= 0.0 {
            batt.current = (batt.current + s.recharge_amount).min(batt.max);
            st.timer += frames_s((11.0 - crew.current as f32 / 2.0).max(0.0));
        }
        if st.linked.is_none_or(|l| devices.get(l).is_err()) {
            let at = local(pos.0, rot, Vec2::new(0.0, st.dist));
            let d = body(&mut commands, at, vel.0, *rot, sprite_of(&assets, "tulra", "shot_a01.png", 60.0), TULKON_R);
            commands.entity(d).insert((TulkonDevice { owner: e }, attached_layers(slot)));
            st.linked = Some(d);
        }
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        if gate(fire, st.weapon_cd, &batt, s.weapon_drain) && st.dist > TULKON_MIN {
            st.dist -= TULKON_PULL;
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        st.dist = st.dist.clamp(TULKON_MIN, TULKON_MAX);
        let f = fwd(rot);
        let touching = |at: Vec2| -> bool {
            ships.iter().any(|t| crate::ship::hostile(t.slot, slot) && md(at, t.pos).length() < TULKON_R + t.radius)
                || rock_list.iter().any(|(_, rp, rr)| md(at, *rp).length() < TULKON_R + rr)
                || bomb_list.iter().any(|(_, o, _, bp, _)| *o == e && md(at, *bp).length() < TULKON_R + 10.0)
        };
        let mut ram = 0.0;
        let mut at = local(pos.0, rot, Vec2::new(0.0, st.dist));
        if !fire && st.dist < TULKON_MAX {
            ram = TULKON_MAX - st.dist;
            st.dist = TULKON_MAX;
            at = local(pos.0, rot, Vec2::new(0.0, st.dist));
        } else if st.dist < TULKON_MAX - TULKON_PULL && touching(at) {
            ram = TULKON_MAX - st.dist;
            st.dist = TULKON_MAX;
        }
        if ram > 0.0 {
            let dev_vel = vel.0 + f * ram * TULKON_FORCE;
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                let d = md(at, t.pos);
                if d.length() < TULKON_R + t.radius {
                    let n = d.normalize_or(f);
                    let k = (dev_vel - t.vel).dot(n);
                    kicks.push((t.e, if k > 0.0 { n * 2.0 * k } else { Vec2::ZERO }, 2));
                }
            }
            for (re, rp, rr) in &rock_list {
                if md(at, *rp).length() < TULKON_R + rr {
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, *rp, 24.0);
                    commands.entity(*re).sim_despawn();
                }
            }
            for (be, o, _, bp, bv) in &bomb_list {
                let d = md(at, *bp);
                if *o == e && d.length() < TULKON_R + 10.0 {
                    let n = d.normalize_or(f);
                    let k = (dev_vel - *bv).dot(n);
                    let nv = *bv + if k > 0.0 { n * 2.0 * k } else { Vec2::ZERO };
                    batted.push((*be, f * nv.length()));
                }
            }
        }
        if let Some(Ok((mut p, mut r, mut v))) = st.linked.map(|l| devices.get_mut(l)) {
            p.0 = local(pos.0, rot, Vec2::new(0.0, st.dist));
            *r = *rot;
            v.0 = vel.0;
        }
        // Special: drop a bomb astern (oldest removed past ten).
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let mine: Vec<&(Entity, Entity, i32, Vec2, Vec2)> = bomb_list.iter().filter(|b| b.1 == e).collect();
            if mine.len() >= 10 {
                if let Some(old) = mine.iter().min_by_key(|b| b.2) {
                    commands.entity(old.0).sim_despawn();
                }
            }
            let drop = local(pos.0, rot, Vec2::new(0.0, -0.45 * 80.0 - 16.0));
            let b = marker(&mut commands, drop, sprite_of(&assets, "tulra", "shot_b01.png", 28.0), 0.45);
            st.count += 1;
            commands.entity(b).insert((
                TulkonBomb { owner: e, slot, hp: 4, seq: st.count },
                LinearVelocity(vel.0),
                B7Anim { frames: frames(&assets, "tulra", (1..=64).map(|i| format!("shot_b{i:02}.png"))), frame_s: 0.05, t: (st.count % 64) as f32 * 0.05 },
            ));
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
    for (be, v) in batted {
        if let Ok((_, _, _, mut bv)) = bombs.get_mut(be) {
            bv.0 = v;
        }
    }
    let mut targets = set.p2();
    for (t, kick, dmg) in kicks {
        if let Ok((mut v, sh, mut c)) = targets.get_mut(t) {
            hurt(&mut c, sh, dmg);
            if kick != Vec2::ZERO {
                v.0 += kick;
                commands.entity(t).try_insert(OverspeedAllowance(v.0.length()));
            }
        }
    }
}

/// Bombs: drift; anything hostile within 80 sets one off; the blast deals
/// 2 to everything within 120 (except the Tulkon and its ram), chaining
/// into other bombs (armour 4).
#[allow(clippy::type_complexity)]
fn tick_tulkon_bombs(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    (info, owners, shots, rocks): (ShipInfoQuery, Query<&Ship>, ShotQuery, RockQuery),
    mut bombs: Query<(Entity, &mut TulkonBomb, &mut Position, &LinearVelocity), (Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut crews: CrewQuery,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shot_list = gather_shots(&shots, &owners);
    let rock_list = gather_rocks(&rocks);
    // Move, despawn orphans, collect (key, entity, owner, slot, pos, hp).
    let mut list: Vec<(u64, Entity, Entity, usize, Vec2, i32)> = Vec::new();
    for (be, b, mut pos, vel) in &mut bombs {
        if !ships.iter().any(|s| s.e == b.owner) {
            commands.entity(be).sim_despawn();
            continue;
        }
        pos.0 += vel.0 * dt;
        list.push((pos_key(pos.0) ^ (b.seq as u64).rotate_left(17) ^ (b.slot as u64), be, b.owner, b.slot, pos.0, b.hp));
    }
    list.sort_by_key(|b| b.0);
    let sense = 2.0 * RANGE;
    let blast = 3.0 * RANGE;
    let mut queue: Vec<usize> = Vec::new();
    for (i, (_, _, _, slot, p, _)) in list.iter().enumerate() {
        let near = ships.iter().any(|s| crate::ship::hostile(s.slot, *slot) && md(*p, s.pos).length() < sense)
            || shot_list.iter().any(|(_, sl, sp, _)| crate::ship::hostile(*sl, *slot) && md(*p, *sp).length() < sense)
            || rock_list.iter().any(|(_, rp, _)| md(*p, *rp).length() < sense);
        if near {
            queue.push(i);
        }
    }
    let mut dead: HashSet<usize> = HashSet::default();
    let mut ship_dmg: Vec<(Entity, i32)> = Vec::new();
    let mut gone: HashSet<Entity> = HashSet::default();
    while let Some(i) = queue.pop() {
        if !dead.insert(i) {
            continue;
        }
        let (_, be, owner, _, p, _) = list[i];
        commands.entity(be).sim_despawn();
        fx(&mut commands, p, frames(&assets, "tulra", (1..=12).map(|k| format!("shot_be{k:02}.png"))), 0.05, 100.0, None);
        for s in ships.iter().filter(|s| s.e != owner && md(p, s.pos).length() < blast) {
            ship_dmg.push((s.e, 2));
        }
        for (se, _, sp, _) in &shot_list {
            if md(p, *sp).length() < blast && gone.insert(*se) {
                commands.entity(*se).sim_despawn();
            }
        }
        for (re, rp, _) in &rock_list {
            if md(p, *rp).length() < blast && gone.insert(*re) {
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, *rp, 24.0);
                commands.entity(*re).sim_despawn();
            }
        }
        for j in 0..list.len() {
            if j != i && !dead.contains(&j) && md(p, list[j].4).length() < blast {
                list[j].5 -= 2;
                if list[j].5 <= 0 {
                    queue.push(j);
                }
            }
        }
    }
    for (t, d) in ship_dmg {
        if let Ok((mut c, sh)) = crews.get_mut(t) {
            hurt(&mut c, sh, d);
        }
    }
    for (_, be, _, _, _, hp) in &list {
        if let Ok((_, mut b, ..)) = bombs.get_mut(*be) {
            b.hp = *hp;
        }
    }
}

/// Orphaned attachments (turret, ram, shield, lamp) go with their ship.
#[allow(clippy::type_complexity)]
fn tick_attachments(
    mut commands: Commands,
    ships: Query<(), With<Ship>>,
    q: Query<(Entity, Option<&GeminiTurret>, Option<&TulkonDevice>, Option<&NovaShield>, Option<&FiendLamp>)>,
    mut lamps: Query<&mut Position, (With<FiendLamp>, Without<Ship>)>,
    owners: Query<(&Position, &Rotation), (With<Ship>, Without<FiendLamp>)>,
) {
    for (e, t, d, s, l) in &q {
        let owner = t.map(|x| x.owner).or(d.map(|x| x.owner)).or(s.map(|x| x.owner)).or(l.map(|x| x.owner));
        if let Some(o) = owner {
            if ships.get(o).is_err() {
                commands.entity(e).sim_despawn();
            } else if let Some(l) = l {
                if let (Ok(mut p), Ok((op, or))) = (lamps.get_mut(e), owners.get(l.owner)) {
                    p.0 = op.0 + fwd(or) * (72.0 / 2.8);
                }
            }
        }
    }
}

fn tick_fx(mut commands: Commands, time: Res<Time<Physics>>, positions: Query<&Position, Without<B7Fx>>, mut q: Query<(Entity, &mut B7Fx, &mut Position)>) {
    let dt = time.delta_secs();
    for (e, mut f, mut p) in &mut q {
        f.age += dt;
        if let Some(t) = f.follow {
            if let Ok(tp) = positions.get(t) {
                p.0 = tp.0;
            }
        }
        if f.age >= f.frame_s * f.frames.len() as f32 {
            commands.entity(e).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Visuals (Update / PostUpdate; never read by the simulation)
// ---------------------------------------------------------------------

fn animate_loops(time: Res<Time>, mut q: Query<(&mut B7Anim, &mut Sprite)>) {
    let dt = time.delta_secs();
    for (mut a, mut s) in &mut q {
        if a.frames.is_empty() {
            continue;
        }
        a.t += dt;
        let i = ((a.t / a.frame_s) as usize) % a.frames.len();
        s.image = a.frames[i].clone();
    }
}

fn fx_visuals(mut q: Query<(&B7Fx, &mut Sprite)>) {
    for (f, mut s) in &mut q {
        if f.frames.is_empty() {
            continue;
        }
        let i = ((f.age / f.frame_s) as usize).min(f.frames.len() - 1);
        s.image = f.frames[i].clone();
    }
}

/// Laser dashes fade with age (TW recolours them by distance flown).
fn line_shot_visuals(mut q: Query<(&LineShot, &Projectile, &mut Sprite)>) {
    for (l, p, mut s) in &mut q {
        let r = (1.0 - p.lifetime / l.life0.max(1e-3)).clamp(0.0, 1.0);
        s.color = if l.kind == 0 {
            let r2 = r * r;
            let r3 = r2 * r;
            Color::srgb((235.0 / (0.7 * r + 1.0)) / 255.0, (225.0 * (1.0 - 2.0 * r2 + r3)).max(0.0) / 255.0, (255.0 * (1.0 - 6.0 * r2 + 5.0 * r3)).max(0.0) / 255.0)
        } else {
            Color::srgb((1.0 - r * 400.0 / 255.0).max(0.0), (1.0 - r * 400.0 / 255.0).max(0.0), (1.0 - r * 200.0 / 255.0).max(0.0))
        };
    }
}

fn frame_index(rot: &Rotation, n: usize) -> usize {
    let nf = n as f32;
    ((-angle_of(rot)) / TAU * nf).rem_euclid(nf).round() as usize % n
}

/// Alternate hulls: Mercury bank, Turbo fire / shield, Torrent mode.
fn apply_looks(mut q: Query<(&Rotation, &ShipClass, &B7State, &B7Look, &mut Sprite)>) {
    for (rot, class, st, look, mut sprite) in &mut q {
        let set = match class {
            ShipClass::Taume => {
                let b = st.bank;
                if b.abs() > 0.5 {
                    if b > 0.0 { 6 + (b + 0.5).floor() as usize } else { (-b + 0.5).floor() as usize }
                } else {
                    0
                }
            }
            ShipClass::Tautu if st.mode => 2,
            ShipClass::Tautu if st.timer2 > 0.0 => 1,
            ShipClass::Tauto if st.mode => 1,
            _ => 0,
        };
        if let Some(frames) = look.sets.get(set.min(look.sets.len().saturating_sub(1))) {
            if frames.len() == 64 {
                sprite.image = frames[frame_index(rot, 64)].clone();
            }
        }
    }
}

/// Jumpspace / slide tints. Runs after the generic cloak tint.
fn jump_tints(mut q: Query<(&ShipClass, &B7State, &mut Sprite), With<Ship>>) {
    for (class, st, mut s) in &mut q {
        match class {
            ShipClass::Tauhu if st.mode => s.color = Color::srgba(1.0, 1.0, 1.0, 0.0),
            ShipClass::Tausl if st.mode => s.color = Color::srgba(215.0 / 255.0, 215.0 / 255.0, 1.0, 0.75),
            _ => {}
        }
    }
}

/// Telluri shield bubble size / Fiend charge lamp.
fn overlay_visuals(
    assets: Res<AssetServer>,
    states: Query<&B7State>,
    mut shields: Query<(&NovaShield, &mut Sprite), Without<FiendLamp>>,
    mut lamps: Query<(&FiendLamp, &mut Sprite, &mut Visibility), Without<NovaShield>>,
) {
    for (sh, mut s) in &mut shields {
        let p = states.get(sh.owner).map_or(0, |st| st.count).clamp(0, 5) as usize;
        s.image = assets.load(path("telno", &format!("spec_{p:02}.png")));
        s.custom_size = Some(Vec2::splat(NOVA_RADII[p] * 2.0));
    }
    for (l, mut s, mut vis) in &mut lamps {
        let charge = states.get(l.owner).map_or(-1.0, |st| st.charge);
        let si = (charge * 10.0 / FIEND_CHARGE).floor() as i32;
        if si >= 0 {
            *vis = Visibility::Inherited;
            s.image = assets.load(path("taufi", &format!("shot_e{:02}_bmp.png", si.min(9))));
        } else {
            *vis = Visibility::Hidden;
        }
    }
}

/// Tau Slider afterimages (TW `TauSliderTrace`): a fading copy every
/// 50 ms while sliding. Pure decoration spawned outside the simulation.
#[derive(Component)]
pub struct SliderTrace(f32);

fn slider_traces(
    mut commands: Commands,
    time: Res<Time>,
    mut timer: Local<f32>,
    ships: Query<(&ShipClass, &B7State, &Sprite, &Transform), With<Ship>>,
    mut traces: Query<(Entity, &mut SliderTrace, &mut Sprite), Without<Ship>>,
) {
    let dt = time.delta_secs();
    *timer -= dt;
    let spawn = *timer <= 0.0;
    if spawn {
        *timer = 0.05;
    }
    for (class, st, sprite, xf) in &ships {
        if *class == ShipClass::Tausl && st.mode && spawn {
            let mut s = sprite.clone();
            s.color = Color::srgba(0.75, 0.75, 1.0, 0.6);
            commands.spawn((SliderTrace(0.2), s, Transform { translation: xf.translation - Vec3::Z * 0.05, ..*xf }));
        }
    }
    for (e, mut t, mut s) in &mut traces {
        t.0 -= dt;
        if t.0 <= 0.0 {
            commands.entity(e).despawn();
        } else {
            s.color.set_alpha(t.0 / 0.2 * 0.6);
        }
    }
}

/// Lines: Dagger beams, To'Ul lasers.
fn draw_lines(mut gizmos: Gizmos, ships: Query<(&Transform, &Rotation), With<Ship>>, beams: Query<&B7Beam>) {
    for b in &beams {
        let Ok((t, rot)) = ships.get(b.owner) else { continue };
        let a = local(t.translation.truncate(), rot, b.off);
        let dir = turn(fwd(rot), b.rel);
        let color = if b.tint == 0 { Color::srgb(0.6, 0.7, 1.0) } else { Color::srgb(0.33, 1.0, 0.33) };
        gizmos.line_2d(a, a + dir * b.len, color);
    }
}

// ---------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            ((
                (
                    tick_tauda,
                    tick_beams.after(tick_tauda).after(tick_tougr),
                    tick_taufi,
                    tick_fiend_waves,
                    tick_fiend_saps,
                    tick_tauhu,
                    tick_taume.after(crate::ship::apply_player_input),
                    tick_tausl,
                    tick_tauto,
                    tick_tautu,
                    handle_tautu_hits.before(crate::ship::handle_projectile_hits),
                    tick_turbo_missiles,
                ),
                (
                    tick_telno.before(crate::ship::handle_projectile_hits),
                    tick_nova_missiles,
                    tick_lifetimes,
                    tick_tougr,
                    tick_trige.after(crate::ship::apply_player_input),
                    handle_turret_hits.before(crate::ship::handle_projectile_hits),
                    tick_tulra,
                    tick_tulkon_bombs.after(tick_tulra),
                    tick_attachments,
                    tick_fx,
                ),
            )
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(
            Update,
            (
                animate_loops,
                fx_visuals,
                line_shot_visuals,
                apply_looks.after(crate::ship::swap_rotation_frame),
                overlay_visuals,
                slider_traces,
                draw_lines,
            ),
        )
        .add_systems(PostUpdate, jump_tints);
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B7State>()
        .rollback_component::<B7Fx>()
        .rollback_component::<B7Beam>()
        .rollback_component::<B7Life>()
        .rollback_component::<LineShot>()
        .rollback_component::<FiendWave>()
        .rollback_component::<FiendSap>()
        .rollback_component::<FiendLamp>()
        .rollback_component::<TurboMissile>()
        .rollback_component::<NovaMissile>()
        .rollback_component::<NovaShield>()
        .rollback_component::<GeminiTurret>()
        .rollback_component::<TulkonDevice>()
        .rollback_component::<TulkonBomb>();
}
