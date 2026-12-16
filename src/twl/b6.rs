//! TW-Light ports, batch b6: quasi, quawr, raame, radfi, rekas, samat, sefn2, sefna, staba, strsc, taubo.
//! Ported from `reference/tw-light/src/ships/shp<code>.cpp` + `.ini`.
//!
//! Quai Silentrunner (quasi), Quar-Kath Wraith (quawr), Raalrith Menacer
//! (raame), Radean Firestorm (radfi), Re-Koj Assassin (rekas), Sa-Matra
//! (samat), Sefy Nautilus 2.0 (sefn2), Sefy Nautilus (sefna), Starbase
//! (staba), Strivanar Scrutinizer (strsc) and Tau Bomber (taubo).
//!
//! Unit conversions follow `mhelpers.cpp`: velocity ×9.6, range ×40,
//! rates (f+1)·50 ms; one TW pixel is one world unit, so a TW velocity in
//! px/ms is ×1000 u/s. TW angles grow clockwise on screen and ours grow
//! counter-clockwise; every formula below is written with world `atan2`
//! angles, which keeps the mirror-symmetric TW formulas valid verbatim.
//! Mechanics that TW evaluates once per 25 ms game frame with a random
//! draw run on a 25 ms accumulator so their rates match.
//!
//! Netplay: all state lives in rollback-registered components; random
//! draws use `SimRand` keyed on entity state; damage and kicks to other
//! ships are queued as commutative world commands (crew loss, velocity
//! deltas), and objects that interact are processed in an order derived
//! from their positions, never from query order or entity ids.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use avian2d::prelude::*;
use bevy::prelude::*;

use crate::ability::ShipAbilities;
use crate::input;
use crate::rng::{pos_key, salt, ship_key, SimRand};
use crate::rollback::SimDespawnExt;
use crate::ship::{
    sc2_turning, Asteroid, Battery, ControlJam, Crew, Homing, Invisible, OverspeedAllowance, Projectile, RechargeTimer,
    ShieldActive, Ship, ShipClass, ShipPhysicsDerived, SC2_RANGE_SCALE, SC2_VEL_SCALE,
};

pub const CLASSES: &[ShipClass] = &[
    ShipClass::Quasi,
    ShipClass::Quawr,
    ShipClass::Raame,
    ShipClass::Radfi,
    ShipClass::Rekas,
    ShipClass::Samat,
    ShipClass::Sefn2,
    ShipClass::Sefna,
    ShipClass::Staba,
    ShipClass::Strsc,
    ShipClass::Taubo,
];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW `MAX_SPEED` = 1 px/ms.
const MAX_SPEED: f32 = 1000.0;
/// TW game frame (TicRate 40).
const TW_FRAME: f32 = 0.025;

fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    let r = match class {
        ShipClass::Quasi => 18.0,
        ShipClass::Quawr => 30.0,
        ShipClass::Raame => 34.0,
        ShipClass::Radfi => 30.0,
        ShipClass::Rekas => 22.0,
        ShipClass::Samat => 130.0,
        ShipClass::Sefn2 => 28.0,
        ShipClass::Sefna => 28.0,
        ShipClass::Staba => 45.0,
        ShipClass::Strsc => 34.0,
        ShipClass::Taubo => 22.0,
        _ => return None,
    };
    Some(r)
}

pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    // Every ship here is driven by this module's own systems.
    None
}

/// taubo: 64 frames `ship_s0_NNNN_bmp.png`, 0 = north, clockwise (the
/// shared numbering). raame / sefn2 / strsc use the default
/// `ship_sNN.png`; the single-image ships are handled by the shared
/// single-sprite support.
pub fn rotation_frame_filename(class: ShipClass, frame: usize) -> Option<String> {
    match class {
        ShipClass::Taubo => Some(format!("ship_s0_{:04}_bmp.png", frame % 64)),
        _ => None,
    }
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    let mut st = B6State::default();
    let look = |alt: Vec<Handle<Image>>| B6Look { alt, on: false, alpha: 1.0, tint: [1.0, 1.0, 1.0] };
    match class {
        ShipClass::Quasi => {
            ec.insert(look(vec![assets.load(sprite_path("quasi", "ship_s02"))]));
        }
        ShipClass::Quawr => {
            ec.insert(look(Vec::new()));
        }
        ShipClass::Raame => {
            st.phase = 100;
            st.timer_c = 0.125;
            let frames = (1..=64).map(|i| assets.load(sprite_path("raame", &format!("shot_a{i:02}")))).collect();
            ec.insert(look(frames));
        }
        ShipClass::Radfi => {
            // Starts with 4 of 36 battery.
            ec.insert(Battery { current: 4, max: 36 });
            ec.insert(look(vec![assets.load(sprite_path("radfi", "ship_s02"))]));
            ec.with_children(|c| {
                c.spawn((
                    B6Part(0),
                    Sprite {
                        image: assets.load(sprite_path("radfi", "shot_s01")),
                        custom_size: Some(Vec2::splat(25.0)),
                        ..default()
                    },
                    Transform::from_xyz(0.0, 40.0, 0.01),
                ));
            });
        }
        // 30 crew × 30 armour points: a 900-point hull, one crew per 30.
        ShipClass::Samat => {
            ec.insert(Crew { current: 900, max: 900 });
        }
        ShipClass::Sefn2 => {
            ec.with_children(|c| {
                for (i, letter) in [(1u8, 'x'), (2u8, 'y')] {
                    c.spawn((
                        B6Part(i),
                        Sprite {
                            image: assets.load(sprite_path("sefn2", &format!("ship_{letter}01"))),
                            custom_size: Some(Vec2::splat(96.0)),
                            ..default()
                        },
                        Transform::from_xyz(0.0, 0.0, 0.01),
                    ));
                }
            });
        }
        ShipClass::Taubo => {
            st.side = -1.0;
        }
        _ => {}
    }
    ec.insert(st);
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// A short-lived line drawn by `draw_b6` (lasers, beams).
#[derive(Debug, Clone)]
pub struct LineFx {
    pub a: Vec2,
    pub b: Vec2,
    pub life: f32,
    pub color: [f32; 3],
}

/// Per-ship state for every class in this batch. Slots are documented at
/// the systems that use them.
#[derive(Component, Debug, Default, Clone)]
pub struct B6State {
    pub weapon_cd: f32,
    /// `weapon_cd` as last seen by `ship::recharge_reset_on_fire`; a rise
    /// since then means the weapon fired.
    pub cd_seen: f32,
    pub special_cd: f32,
    /// 25 ms TW-frame accumulator.
    pub acc: f32,
    pub init: bool,
    pub last_crew: i32,
    pub flag: bool,
    pub flag2: bool,
    pub linked: Option<Entity>,
    pub timer_a: f32,
    pub timer_b: f32,
    pub timer_c: f32,
    pub phase: i32,
    pub phase_in: bool,
    pub lock: i32,
    pub lock_timer: f32,
    pub grab_angle: f32,
    pub grab_dist: f32,
    pub grab_ship_angle: f32,
    pub arm_time: f32,
    pub arm_last: f32,
    pub arm_angle: f32,
    pub side: f32,
    pub count: u32,
    pub anchor: Option<Vec2>,
    /// Strivanar tags: (ship, seconds left).
    pub tags: Vec<(Entity, f32)>,
    /// (entity, rehit timer)
    pub hits: Vec<(Entity, f32)>,
    pub hits2: Vec<(Entity, f32)>,
    pub fx: Vec<LineFx>,
}

/// Alternate hull art / colour applied after the rotation frame is set.
#[derive(Component, Debug, Clone)]
pub struct B6Look {
    pub alt: Vec<Handle<Image>>,
    pub on: bool,
    pub alpha: f32,
    pub tint: [f32; 3],
}

/// Visual child sprite: 0 Radean nose spark, 1/2 Nautilus 2.0 left/right arm.
#[derive(Component, Debug, Clone)]
pub struct B6Part(pub u8);

/// Quai shot: hangs invisible in front of the ship, then flies.
#[derive(Component, Debug, Clone)]
pub struct QuaiShot {
    pub wait: f32,
    pub dir: Vec2,
    pub speed: f32,
}

/// Quai detached engine: coasts, rams enemy ships, lures their missiles.
#[derive(Component, Debug, Clone)]
pub struct QuaiEngine {
    pub owner: Entity,
    pub slot: usize,
    pub armour: f32,
}

/// An enemy homing shot steered at a decoy instead of its ship.
#[derive(Component, Debug, Clone)]
pub struct B6Lure {
    pub target: Entity,
    pub turn: f32,
    pub remaining: f32,
}

#[derive(Debug, Clone)]
pub struct BoltSeg {
    pub angle: f32,
    pub base: f32,
    pub clip: f32,
    pub hit: bool,
    pub color: [f32; 3],
}

/// Quar-Kath chained lightning (5 segments over 300 ms).
#[derive(Component, Debug, Clone)]
pub struct QuawrBolt {
    pub owner: Entity,
    pub slot: usize,
    pub target: Option<Entity>,
    pub age: f32,
    pub segs: Vec<BoltSeg>,
    pub pts: Vec<(Vec2, Vec2)>,
}

/// Quar-Kath illusion: a non-colliding homing ship image.
#[derive(Component, Debug, Clone)]
pub struct QuawrIllusion {
    pub owner: Entity,
    pub target: Entity,
    pub life: f32,
    pub cloak_t: f32,
    pub cloak: bool,
}

/// Raalrith poison on a victim ship.
#[derive(Component, Debug, Clone)]
pub struct RaamePoison {
    pub owner: Entity,
    pub duration: f32,
    pub acc: f32,
}

/// Sa-Matra boxer (homing rammer).
#[derive(Component, Debug, Clone)]
pub struct SamBoxer {
    pub owner: Entity,
    pub slot: usize,
    pub armour: f32,
    pub angle: f32,
    pub age: f32,
}

/// Sa-Matra flame (homing comet with a trail).
#[derive(Component, Debug, Clone)]
pub struct SamFlame {
    pub owner: Entity,
    pub slot: usize,
    pub armour: f32,
    pub angle: f32,
    pub dmg_cd: f32,
    pub trail: Vec<Vec2>,
}

#[derive(Debug, Clone)]
pub struct RopeNode {
    pub pos: Vec2,
    pub vel: Vec2,
    pub dl: f32,
}

/// Sefy harpoon and its elastic rope.
#[derive(Component, Debug, Clone)]
pub struct SefHook {
    pub owner: Entity,
    pub slot: usize,
    pub mk2: bool,
    pub nodes: Vec<RopeNode>,
    pub node_acc: f32,
    pub locked: bool,
    pub target: Option<Entity>,
    pub target_ship: bool,
    pub fix_dist: f32,
    pub fix_orient: f32,
    pub fix_angle: f32,
    pub angle: f32,
    pub roll_time: f32,
    pub exist: f32,
    pub armour: f32,
    pub dealt: bool,
}

/// A laser that follows its ship for its lifetime and hits once.
#[derive(Component, Debug, Clone)]
pub struct B6Laser {
    pub owner: Entity,
    pub slot: usize,
    pub off: Vec2,
    pub rel: f32,
    pub range: f32,
    pub damage: i32,
    pub life: f32,
    pub hit: bool,
    pub a: Vec2,
    pub b: Vec2,
    pub color: [f32; 3],
}

/// Strivanar marker: tags the enemy ship it touches.
#[derive(Component, Debug, Clone)]
pub struct StrMarker {
    pub owner: Entity,
    pub age: f32,
}

/// Strivanar missile: faces its velocity.
#[derive(Component, Debug, Clone)]
pub struct StrMissile;

/// Tau bomb.
#[derive(Component, Debug, Clone)]
pub struct TauBomb {
    pub owner: Option<Entity>,
    pub slot: usize,
    pub active: bool,
    pub life: f32,
    pub tgt: Option<Entity>,
    pub old_range: f32,
    pub angle: f32,
    pub spin: f32,
    pub armour: f32,
}

/// Tau decoy flare.
#[derive(Component, Debug, Clone)]
pub struct TauDecoy {
    pub life: f32,
    pub max: f32,
}

/// Frame animation spawned by the simulation (explosions).
#[derive(Component, Debug, Clone)]
pub struct B6Fx {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub age: f32,
}

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

fn sprite_path(code: &str, name: &str) -> String {
    format!("ships/{code}/sprites/{name}.png")
}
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
/// Heading as a math angle (0 = +x).
fn heading(rot: &Rotation) -> f32 {
    angle_of(rot) + FRAC_PI_2
}
fn unit(a: f32) -> Vec2 {
    Vec2::from_angle(a)
}
fn atan(v: Vec2) -> f32 {
    v.y.atan2(v.x)
}
fn wrap_pi(mut a: f32) -> f32 {
    a = a.rem_euclid(TAU);
    if a > PI {
        a -= TAU;
    }
    a
}
fn md(a: Vec2, b: Vec2) -> Vec2 {
    crate::physics::min_image(b - a)
}
fn bits(p: Vec2) -> (u32, u32) {
    (p.x.to_bits(), p.y.to_bits())
}
fn rgb(c: [f32; 3]) -> Color {
    Color::srgb(c[0], c[1], c[2])
}

/// `SpaceLocation::_accelerate`: add `dv` but never push the speed past
/// `max` (a body already faster keeps its speed).
fn tw_accel(vel: Vec2, dv: Vec2, max: f32) -> Vec2 {
    let ovm = vel.length_squared();
    let nv = vel + dv;
    let nvm = nv.length_squared();
    if nvm <= max * max || nvm <= ovm {
        nv
    } else {
        let o = if ovm <= max * max { max } else { ovm.sqrt() };
        nv * o / (o + dv.length())
    }
}

/// Let a ship keep a speed above its cap.
fn allow_overspeed(commands: &mut Commands, e: Entity, allow: Option<Mut<OverspeedAllowance>>, speed: f32, cap: f32) {
    if speed <= cap {
        return;
    }
    match allow {
        Some(mut a) => a.0 = a.0.max(speed),
        None => {
            commands.entity(e).try_insert(OverspeedAllowance(speed));
        }
    }
}

/// Distance along the ray to a circle, if it's hit within `range`.
fn ray_circle(origin: Vec2, dir: Vec2, range: f32, center: Vec2, radius: f32) -> Option<f32> {
    let to = md(origin, center);
    let t = to.dot(dir);
    if t < -radius || t > range + radius {
        return None;
    }
    let perp2 = (to - dir * t).length_squared();
    if perp2 > radius * radius {
        return None;
    }
    let d = (t - (radius * radius - perp2).sqrt()).max(0.0);
    (d <= range).then_some(d)
}

/// Segment (a→a+ab) against a circle.
fn seg_circle(a: Vec2, ab: Vec2, c: Vec2, r: f32) -> bool {
    let ac = md(a, c);
    let t = (ac.dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    (ac - ab * t).length_squared() < r * r
}

/// Queue crew damage (normal part scaled by an active shield). Crew loss
/// is commutative, so the order these land in doesn't matter.
fn q_hurt(commands: &mut Commands, e: Entity, normal: i32, direct: i32) {
    if normal <= 0 && direct <= 0 {
        return;
    }
    commands.queue(move |w: &mut World| {
        let f = w.get::<ShieldActive>(e).map_or(1.0, |s| s.damage_factor);
        if let Some(mut c) = w.get_mut::<Crew>(e) {
            let d = ((normal.max(0) as f32) * f).round() as i32 + direct.max(0);
            if d > 0 {
                c.current = (c.current - d).max(0);
            }
        }
    });
}

fn q_heal(commands: &mut Commands, e: Entity, amount: i32) {
    commands.queue(move |w: &mut World| {
        if let Some(mut c) = w.get_mut::<Crew>(e) {
            c.current = (c.current + amount).min(c.max);
        }
    });
}

/// Queue a velocity change (optionally TW-capped) on a ship or body, and
/// let a ship keep the resulting overspeed.
fn q_kick(commands: &mut Commands, e: Entity, dv: Vec2, cap: Option<f32>) {
    commands.queue(move |w: &mut World| {
        let sm = w.get::<ShipPhysicsDerived>(e).map(|d| d.speed_max);
        let sp = {
            let Some(mut v) = w.get_mut::<LinearVelocity>(e) else { return };
            v.0 = match cap {
                Some(c) => tw_accel(v.0, dv, c),
                None => v.0 + dv,
            };
            v.0.length()
        };
        if let Some(sm) = sm {
            if sp > sm {
                if let Some(mut a) = w.get_mut::<OverspeedAllowance>(e) {
                    a.0 = a.0.max(sp);
                } else if let Ok(mut em) = w.get_entity_mut(e) {
                    em.insert(OverspeedAllowance(sp));
                }
            }
        }
    });
}

fn q_shift(commands: &mut Commands, e: Entity, d: Vec2) {
    commands.queue(move |w: &mut World| {
        if let Some(mut p) = w.get_mut::<Position>(e) {
            p.0 += d;
        }
    });
}

/// Keep a set of control bits jammed while a mode lasts.
fn jam(commands: &mut Commands, e: Entity, current: Option<&ControlJam>, mask: u8) {
    match current {
        Some(j) if j.mask & mask == mask && j.remaining >= 0.04 => {}
        Some(j) => {
            commands.entity(e).try_insert(ControlJam { mask: j.mask | mask, remaining: j.remaining.max(0.05) });
        }
        None => {
            commands.entity(e).try_insert(ControlJam { mask, remaining: 0.05 });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn shot(
    commands: &mut Commands,
    assets: &AssetServer,
    owner: Entity,
    at: Vec2,
    dir: Vec2,
    inherit: Vec2,
    speed: f32,
    damage: i32,
    life: f32,
    sprite: String,
    size: f32,
) -> Entity {
    let dir = dir.normalize_or_zero();
    commands
        .spawn((
            Projectile { owner, damage, lifetime: life },
            Sprite { image: assets.load(sprite), custom_size: Some(Vec2::splat(size)), ..default() },
            Transform::from_translation(at.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle((size * 0.35).max(3.0)),
            Sensor,
            Mass(0.3),
            Position(at),
            rotation_for(dir),
            LinearVelocity(inherit + dir * speed),
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ))
        .id()
}

/// A non-colliding kinematic simulation body (contacts are checked by
/// hand).
fn body(commands: &mut Commands, assets: &AssetServer, path: String, size: f32, at: Vec2, vel: Vec2, rot: Rotation) -> Entity {
    commands
        .spawn((
            Sprite { image: assets.load(path), custom_size: Some(Vec2::splat(size)), ..default() },
            Transform::from_translation(at.extend(0.55)),
            RigidBody::Kinematic,
            SleepingDisabled,
            Position(at),
            rot,
            LinearVelocity(vel),
        ))
        .id()
}

fn spawn_fx(commands: &mut Commands, assets: &AssetServer, at: Vec2, vel: Vec2, paths: Vec<String>, frame_s: f32, size: f32) {
    let frames: Vec<Handle<Image>> = paths.into_iter().map(|p| assets.load(p)).collect();
    commands.spawn((
        Sprite { image: frames.first().cloned().unwrap_or_default(), custom_size: Some(Vec2::splat(size)), ..default() },
        B6Fx { frames, frame_s, age: 0.0 },
        Transform::from_translation(at.extend(0.7)),
        RigidBody::Kinematic,
        SleepingDisabled,
        Position(at),
        Rotation::default(),
        LinearVelocity(vel),
    ));
}

#[derive(Clone, Copy)]
struct ShipInfo {
    e: Entity,
    slot: usize,
    pos: Vec2,
    vel: Vec2,
    angle: f32,
    radius: f32,
    mass: f32,
    invisible: bool,
    crew: i32,
    crew_max: i32,
    rot: Rotation,
}

type ShipInfoQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Ship, &'static Position, &'static LinearVelocity, &'static Rotation, &'static ShipClass, Has<Invisible>, &'static Crew),
>;

fn gather(q: &ShipInfoQuery) -> Vec<ShipInfo> {
    let mut v: Vec<ShipInfo> = q
        .iter()
        .map(|(e, s, p, v, r, c, inv, crew)| ShipInfo {
            e,
            slot: s.player_slot,
            pos: p.0,
            vel: v.0,
            angle: angle_of(r),
            radius: crate::ship::physics_spec(*c).collider_radius,
            mass: s.stats.mass,
            invisible: inv,
            crew: crew.current,
            crew_max: crew.max,
            rot: *r,
        })
        .collect();
    v.sort_by_key(|s| (s.slot, pos_key(s.pos)));
    v
}

fn pick_target(ships: &[ShipInfo], me: &Ship, my_pos: Vec2) -> Option<ShipInfo> {
    if let Some(t) = me.target {
        if let Some(s) = ships.iter().find(|s| s.e == t && !s.invisible && crate::ship::hostile(s.slot, me.player_slot)) {
            return Some(*s);
        }
    }
    nearest_enemy(ships, me.player_slot, my_pos, f32::INFINITY, false)
}

fn nearest_enemy(ships: &[ShipInfo], slot: usize, from: Vec2, within: f32, include_invisible: bool) -> Option<ShipInfo> {
    let mut best: Option<(ShipInfo, f32)> = None;
    for s in ships {
        if !crate::ship::hostile(s.slot, slot) || (s.invisible && !include_invisible) {
            continue;
        }
        let d = md(from, s.pos).length();
        if d < within && best.map_or(true, |(_, bd)| d < bd) {
            best = Some((*s, d));
        }
    }
    best.map(|(s, _)| s)
}

fn gate(held: bool, cd: f32, batt: &Battery, drain: i32) -> bool {
    held && cd <= 0.0 && batt.current >= drain
}

fn tick_cds(st: &mut B6State, dt: f32) {
    if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
    if st.special_cd > 0.0 { st.special_cd -= dt; }
}

/// Enemy (or every, with `slot == usize::MAX`) projectiles, sorted by
/// position: (entity, firer slot, pos, damage).
type ShotQuery<'w, 's> = Query<'w, 's, (Entity, &'static Projectile, &'static Position), Without<Ship>>;

fn shot_list(shots: &ShotQuery, owners: &Query<&Ship>) -> Vec<(Entity, usize, Vec2, i32)> {
    let mut v: Vec<(Entity, usize, Vec2, i32)> = shots
        .iter()
        .map(|(e, p, sp)| (e, owners.get(p.owner).map(|o| o.player_slot).unwrap_or(usize::MAX), sp.0, p.damage))
        .collect();
    v.sort_by_key(|s| bits(s.2));
    v
}

type RockQuery<'w, 's> = Query<'w, 's, (Entity, &'static Asteroid, &'static Position), (Without<Ship>, Without<Projectile>)>;

fn rock_list(rocks: &RockQuery) -> Vec<(Entity, Vec2, f32)> {
    let mut v: Vec<(Entity, Vec2, f32)> = rocks.iter().map(|(e, a, p)| (e, p.0, a.radius)).collect();
    v.sort_by_key(|r| bits(r.1));
    v
}

fn blow_rock(commands: &mut Commands, assets: &AssetServer, e: Entity, at: Vec2) {
    crate::ship::spawn_asteroid_explosion(commands, assets, at, 24.0);
    commands.entity(e).sim_despawn();
}

// ---------------------------------------------------------------------
// Quai Silentrunner
// ---------------------------------------------------------------------

/// Fire leaves a shot hanging invisibly 30 px ahead for 0.6 s before it
/// flies off along the nose. Special drops the engine: the hull glides
/// on, invisible and unable to thrust, with a small push, while the
/// engine coasts on as a decoy that rams enemy ships for 5 and draws the
/// homing missiles that were aimed at the ship. Special again reattaches.
#[allow(clippy::type_complexity)]
fn tick_quasi(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    engines: Query<&QuaiEngine>,
    homers: Query<(Entity, &Projectile, &Homing), Without<Ship>>,
    owners: Query<&Ship>,
    mut q: Query<(
        Entity,
        &Ship,
        &ShipClass,
        &Position,
        &Rotation,
        &mut LinearVelocity,
        &mut B6State,
        &mut Battery,
        &mut B6Look,
        Option<&mut OverspeedAllowance>,
        &ShipPhysicsDerived,
        Has<Invisible>,
        Option<&ControlJam>,
    )>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt, mut look, allow, derived, inv, cj) in &mut q {
        if *class != ShipClass::Quasi {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if let Some(en) = st.linked {
            if engines.get(en).is_err() {
                st.linked = None;
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 85.0 * VEL;
            let life = 0.6 + 26.0 * RANGE / speed;
            let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 30.0)), fwd(rot), Vec2::ZERO, 0.0, 2, life, sprite_path("quasi", "shot_a01"), 20.0);
            // A body at rest falls asleep and would ignore the launch velocity
            // (and wake differently after a rollback), so keep it awake.
            commands.entity(m).insert((QuaiShot { wait: 0.6, dir: fwd(rot), speed }, Visibility::Hidden, SleepingDisabled));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        let mut allow = allow;
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
            if !st.flag {
                let en = body(&mut commands, &assets, sprite_path("quasi", "shot_s01"), 50.0, pos.0, vel.0, *rot);
                commands.entity(en).insert(QuaiEngine { owner: e, slot, armour: 6.0 });
                st.flag = true;
                st.linked = Some(en);
                vel.0 += 0.2 * derived.speed_max * fwd(rot);
                let sp = vel.0.length();
                allow_overspeed(&mut commands, e, allow.take(), sp, derived.speed_max);
                commands.entity(e).try_insert(Invisible);
                // Whatever was aimed at the ship now chases the engine.
                for (he, p, h) in &homers {
                    if h.target == Some(e) && owners.get(p.owner).map_or(true, |o| crate::ship::hostile(o.player_slot, slot)) {
                        commands.entity(he).try_remove::<Homing>().try_insert(B6Lure { target: en, turn: h.turn_rate, remaining: f32::MAX });
                    }
                }
            } else {
                st.flag = false;
                if let Some(en) = st.linked.take() {
                    commands.entity(en).sim_despawn();
                }
                commands.entity(e).try_remove::<Invisible>();
            }
        }
        if st.flag {
            jam(&mut commands, e, cj, input::INPUT_THRUST);
            if !inv {
                commands.entity(e).try_insert(Invisible);
            }
        }
        look.on = st.flag;
        look.alpha = if st.flag { 0.35 } else { 1.0 };
    }
}

#[allow(clippy::type_complexity)]
fn tick_quasi_objects(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    states: Query<&B6State>,
    owners: Query<&Ship>,
    all_shots: ShotQuery,
    mut shots: Query<(Entity, &mut QuaiShot, &Projectile, &mut LinearVelocity), (Without<Ship>, Without<QuaiEngine>)>,
    mut engines: Query<(Entity, &mut QuaiEngine, &Position), Without<Ship>>,
) {
    let dt = time.delta_secs();
    for (e, mut qs, p, mut v) in &mut shots {
        if owners.get(p.owner).is_err() {
            commands.entity(e).sim_despawn();
            continue;
        }
        if qs.wait > 0.0 {
            qs.wait -= dt;
            if qs.wait <= 0.0 {
                v.0 = qs.dir * qs.speed;
            }
        }
    }
    if engines.is_empty() {
        return;
    }
    let ships = gather(&info);
    let list = shot_list(&all_shots, &owners);
    let mut order: Vec<(Entity, (u32, u32))> = engines.iter().map(|(e, _, p)| (e, bits(p.0))).collect();
    order.sort_by_key(|o| o.1);
    let mut used: Vec<Entity> = Vec::new();
    for (ee, _) in order {
        let Ok((_, mut eng, ep)) = engines.get_mut(ee) else { continue };
        let alive = states.get(eng.owner).map_or(false, |s| s.flag && s.linked == Some(ee));
        if !alive {
            commands.entity(ee).sim_despawn();
            continue;
        }
        if let Some(t) = ships.iter().find(|t| crate::ship::hostile(t.slot, eng.slot) && md(ep.0, t.pos).length() < t.radius + 18.0) {
            q_hurt(&mut commands, t.e, 5, 0);
            commands.entity(ee).sim_despawn();
            continue;
        }
        for (se, sl, sp, dmg) in &list {
            if !crate::ship::hostile(*sl, eng.slot) || used.contains(se) || md(ep.0, *sp).length() >= 22.0 {
                continue;
            }
            used.push(*se);
            commands.entity(*se).sim_despawn();
            eng.armour -= *dmg as f32;
            if eng.armour < 0.0 {
                commands.entity(ee).sim_despawn();
                break;
            }
        }
    }
}

/// Lured homing shots (Quai engine, Tau decoy) steer at their decoy and
/// go back to normal homing when it's gone.
fn tick_lures(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    targets: Query<&Position, Without<B6Lure>>,
    mut q: Query<(Entity, &mut B6Lure, &Position, &mut LinearVelocity)>,
) {
    let dt = time.delta_secs();
    for (e, mut l, pos, mut vel) in &mut q {
        l.remaining -= dt;
        let Ok(tp) = targets.get(l.target) else {
            commands.entity(e).try_remove::<B6Lure>().try_insert(Homing { target: None, turn_rate: l.turn });
            continue;
        };
        if l.remaining <= 0.0 {
            commands.entity(e).try_remove::<B6Lure>().try_insert(Homing { target: None, turn_rate: l.turn });
            continue;
        }
        if vel.0.length_squared() <= 0.0 {
            continue;
        }
        let da = wrap_pi(atan(md(pos.0, tp.0)) - atan(vel.0)).clamp(-l.turn * dt, l.turn * dt);
        vel.0 = turn(vel.0, da);
    }
}

// ---------------------------------------------------------------------
// Quar-Kath Wraith
// ---------------------------------------------------------------------

const QUAWR_COLORS: [[f32; 3]; 3] = [[1.0, 1.0, 1.0], [0.33, 1.0, 0.33], [0.0, 0.67, 0.0]];

/// Cloaks by itself while the battery is full (white → green → black
/// over 0.3 s). Fire throws a 5-segment lightning chain at the nearest
/// enemy that grows and shrinks over 0.3 s, each segment steering toward
/// the target and hitting once for 1. Special, only while cloaked, sends
/// a harmless homing image of the ship at the target.
#[allow(clippy::type_complexity)]
fn tick_quawr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B6State, &mut Battery, &mut B6Look)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, ship, class, pos, rot, mut st, mut batt, mut look) in &mut q {
        if *class != ShipClass::Quawr {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let cloak = batt.current >= batt.max;
        st.timer_a = if cloak { (st.timer_a + dt).min(0.3) } else { (st.timer_a - dt).max(0.0) };
        let invisible = st.timer_a >= 0.3 - 1e-4;
        let was = ships.iter().any(|t| t.e == e && t.invisible);
        if invisible && !was {
            commands.entity(e).try_insert(Invisible);
        } else if !invisible && was {
            commands.entity(e).try_remove::<Invisible>();
        }
        look.tint = if invisible {
            [0.0, 0.0, 0.0]
        } else if st.timer_a > 0.0 {
            QUAWR_COLORS[((st.timer_a / 0.1) as usize).min(2)]
        } else {
            [1.0, 1.0, 1.0]
        };
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
            let target = nearest_enemy(&ships, slot, pos.0, f32::INFINITY, false);
            let mut rng = rand.keyed(salt("quawr"), ship_key(slot, pos.0));
            let mut segs = Vec::new();
            for level in (0..=4).rev() {
                let base = (rng.i32(0..=200) - 100) as f32 + 150.0;
                let mut a = match target {
                    Some(t) => atan(md(pos.0, t.pos)),
                    None => rng.f32() * TAU,
                };
                // `random(r_angle*2+1) - r_angle` with r_angle = iround(30°) = 1 rad.
                a += (rng.i32(0..=2) - 1) as f32;
                let shade = (level * 2 + rng.i32(0..=7)) as f32 / 16.0;
                segs.push(BoltSeg { angle: a, base, clip: f32::MAX, hit: false, color: [0.55 - 0.3 * shade, 0.6 - 0.2 * shade, 1.0] });
            }
            commands.spawn((QuawrBolt { owner: e, slot, target: target.map(|t| t.e), age: 0.0, segs, pts: Vec::new() }, Transform::default()));
        }
        if cloak && gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            if let Some(t) = pick_target(&ships, ship, pos.0) {
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
                let speed = 80.0 * VEL;
                let il = body(&mut commands, &assets, sprite_path("quawr", "shot_b01"), 100.0, local(pos.0, rot, Vec2::new(0.0, 100.0)), fwd(rot) * speed, *rot);
                commands.entity(il).insert(QuawrIllusion { owner: e, target: t.e, life: 60.0 * RANGE / speed, cloak_t: 0.0, cloak: true });
            }
        }
    }
}

#[allow(clippy::type_complexity)]
fn tick_quawr_objects(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    mut lw: ResMut<super::LaserWorld>,
    info: ShipInfoQuery,
    mut bolts: Query<(Entity, &mut QuawrBolt)>,
    mut illusions: Query<(Entity, &mut QuawrIllusion, &Position, &mut LinearVelocity, &mut Rotation), Without<Ship>>,
) {
    let dt = time.delta_secs();
    if bolts.is_empty() && illusions.is_empty() {
        return;
    }
    let ships = gather(&info);
    let aim = 200f32.to_radians();
    for (be, mut b) in &mut bolts {
        b.age += dt;
        let Some(owner) = ships.iter().find(|s| s.e == b.owner) else {
            commands.entity(be).sim_despawn();
            continue;
        };
        if b.age >= 0.3 {
            commands.entity(be).sim_despawn();
            continue;
        }
        let frame = b.age / 0.3;
        let target = b.target.and_then(|t| ships.iter().find(|s| s.e == t).copied());
        if target.is_none() {
            b.target = None;
        }
        let slot = b.slot;
        let mut start = owner.pos;
        let mut pts = Vec::new();
        for seg in b.segs.iter_mut() {
            let len = if frame < 0.5 { seg.base * frame } else { seg.base * (1.0 - frame) };
            let len = len.max(0.0).min(seg.clip);
            if let Some(t) = target {
                let d = wrap_pi(atan(md(start, t.pos)) - seg.angle);
                seg.angle += if d > 0.0 { aim * dt } else { -aim * dt };
            }
            let dir = unit(seg.angle);
            let mut end_len = len;
            if !seg.hit && len > 0.0 {
                let mut best: Option<(f32, Entity)> = None;
                for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                    if let Some(d) = ray_circle(start, dir, len, t.pos, t.radius) {
                        if best.map_or(true, |(bd, _)| d < bd) {
                            best = Some((d, t.e));
                        }
                    }
                }
                // Enemy shots / asteroids / planets nearer than the ship
                // stop the segment first.
                let (d, ship_hit) = lw.trace(&mut commands, &assets, start, dir, len, slot, best.map(|b| b.0), 1);
                if ship_hit || d < len {
                    seg.hit = true;
                    seg.clip = d;
                    end_len = d;
                    if let (true, Some((_, te))) = (ship_hit, best) {
                        q_hurt(&mut commands, te, 1, 0);
                    }
                }
            }
            let end = start + dir * end_len;
            pts.push((start, end));
            start = end;
        }
        b.pts = pts;
    }
    let turn_rate = sc2_turning(3.0);
    for (ie, mut il, pos, mut vel, mut rot) in &mut illusions {
        il.life -= dt;
        let owner_ok = ships.iter().any(|s| s.e == il.owner);
        let Some(t) = ships.iter().find(|s| s.e == il.target) else {
            commands.entity(ie).sim_despawn();
            continue;
        };
        if il.life <= 0.0 || !owner_ok {
            commands.entity(ie).sim_despawn();
            continue;
        }
        let to = md(pos.0, t.pos);
        il.cloak = to.length() >= 60.0 * RANGE * 0.05;
        il.cloak_t = if il.cloak { (il.cloak_t + dt).min(0.3) } else { (il.cloak_t - dt).max(0.0) };
        if !t.invisible {
            let da = wrap_pi(atan(to) - atan(vel.0)).clamp(-turn_rate * dt, turn_rate * dt);
            vel.0 = turn(vel.0, da);
        }
        *rot = rotation_for(vel.0);
    }
}

// ---------------------------------------------------------------------
// Raalrith Menacer
// ---------------------------------------------------------------------

/// The hull phases in and out on its own (100 → 0 → 100, one step per
/// 125 ms); incoming damage is scaled by phase/50 and at phase ≤ 10 it
/// passes through everything. Fire spins the drill for 0.5 s; ramming an
/// enemy while drilling latches on, riding the victim, sucking crew
/// (each 25 ms: 1 crew if rand(120) ≤ victim crew) and poisoning it.
/// Fire again (after 0.4 s) kicks off for 3 damage. Special freezes the
/// phase for 1 s.
#[allow(clippy::type_complexity)]
fn tick_raame(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    hulls: Query<&Collider, With<Ship>>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(
            Entity,
            &Ship,
            &ShipClass,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut AngularVelocity,
            &mut B6State,
            &mut Battery,
            &mut Crew,
            &mut B6Look,
            Has<ColliderDisabled>,
            Option<&ControlJam>,
            Option<&mut OverspeedAllowance>,
        )>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    for (e, ship, class, mut pos, mut rot, mut vel, mut angvel, mut st, mut batt, mut crew, mut look, phased, cj, allow) in &mut set.p1() {
        if *class != ShipClass::Raame {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        // Incoming damage since last tick × phase/50.
        if st.init && crew.current < st.last_crew {
            let loss = st.last_crew - crew.current;
            let scaled = ((loss as f32) * (st.phase as f32) / 50.0).round() as i32;
            crew.current = (st.last_crew - scaled).clamp(0, crew.max);
        }
        st.init = true;
        if st.timer_a > 0.0 {
            st.timer_a -= dt;
        }
        // Phase oscillation.
        st.timer_c -= dt;
        while st.timer_c <= 0.0 {
            st.phase += if st.phase_in { 1 } else { -1 };
            st.timer_c += 0.125;
        }
        if st.phase <= 0 {
            st.phase = 0;
            st.phase_in = true;
        }
        if st.phase >= 100 {
            st.phase = 100;
            st.phase_in = false;
        }
        // Victim gone?
        let victim = st.linked.and_then(|g| ships.iter().find(|t| t.e == g).copied());
        if st.linked.is_some() && victim.is_none() {
            st.flag = false;
            st.timer_b = -0.05;
            st.linked = None;
        }
        // Latch on when the drill touches an enemy hull.
        if st.timer_a > 0.0 && !st.flag {
            let me_r = crate::ship::physics_spec(*class).collider_radius;
            // Test the real hulls: ships bounce on their sprite polygons,
            // which reach past the nominal radius.
            let mine = hulls.get(e).ok();
            let touch = |t: &&ShipInfo| {
                let g = mine.zip(hulls.get(t.e).ok()).and_then(|(m, h)| crate::physics::hull_gap(m, pos.0, *rot, h, t.pos, t.rot));
                g.map_or(md(pos.0, t.pos).length() < me_r + t.radius + 4.0, |g| g <= 4.0)
            };
            if let Some(t) = ships.iter().find(|t| crate::ship::hostile(t.slot, slot) && touch(t)) {
                let to = md(pos.0, t.pos);
                st.flag = true;
                st.flag2 = true;
                st.linked = Some(t.e);
                st.grab_angle = atan(to);
                st.grab_dist = to.length() * 1.1;
                st.grab_ship_angle = t.angle;
            }
        }
        let victim = st.linked.and_then(|g| ships.iter().find(|t| t.e == g).copied());
        if st.flag {
            if let Some(v) = victim {
                if st.flag2 {
                    st.flag2 = false;
                    st.timer_b = 0.4;
                    commands.entity(v.e).try_insert(RaamePoison { owner: e, duration: 3.0, acc: 0.0 });
                }
                if st.timer_b > 0.0 {
                    st.timer_b -= dt;
                }
                st.acc += dt;
                let mut k = 0u64;
                let mut vcrew = v.crew;
                while st.acc >= TW_FRAME {
                    st.acc -= TW_FRAME;
                    k += 1;
                    let mut rng = rand.keyed(salt("raame"), ship_key(slot, pos.0) ^ k.wrapping_mul(0x9e37_79b9));
                    if rng.i32(0..=119) <= vcrew && vcrew > 0 {
                        crew.current = (crew.current + 1).min(crew.max);
                        vcrew -= 1;
                        q_hurt(&mut commands, v.e, 0, 1);
                    }
                }
                st.grab_angle += v.angle - st.grab_ship_angle;
                st.grab_ship_angle = v.angle;
                *rot = rotation_for(unit(st.grab_angle));
                pos.0 = v.pos - unit(st.grab_angle) * st.grab_dist;
                vel.0 = v.vel;
                angvel.0 = 0.0;
                jam(&mut commands, e, cj, input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST);
            }
        } else {
            st.acc = 0.0;
        }
        // Weapon (drain 0): drill, or kick off a latched victim.
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            if st.timer_a <= 0.0 && !st.flag {
                st.timer_a = 0.5;
                st.weapon_cd += frames_s(s.weapon_rate as f32);
            } else if st.flag && st.timer_b <= 0.0 {
                if let Some(v) = victim {
                    let f = fwd(&rot);
                    q_hurt(&mut commands, v.e, 3, 0);
                    st.flag = false;
                    st.flag2 = true;
                    vel.0 = tw_accel(vel.0, -f * 40.0 * VEL, MAX_SPEED);
                    let sp = vel.0.length();
                    allow_overspeed(&mut commands, e, allow, sp, ship.stats.speed_max * 0.48 / 0.05);
                    q_kick(&mut commands, v.e, f * 20.0 * VEL, Some(MAX_SPEED));
                    st.weapon_cd += frames_s(s.weapon_rate as f32);
                }
            }
        }
        // Special: lock the phase for 1 s.
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) && st.lock_timer <= 0.0 {
            st.lock_timer = 1.0;
            st.lock = st.phase;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.lock_timer > 0.0 {
            st.lock_timer -= dt;
            st.phase = st.lock;
        }
        if st.phase <= 10 && !phased {
            commands.entity(e).try_insert(ColliderDisabled);
        } else if st.phase > 10 && phased {
            commands.entity(e).try_remove::<ColliderDisabled>();
        }
        look.on = st.timer_a > 0.0 || st.flag;
        look.alpha = 1.0 - (150.0 * (100 - st.phase) as f32 / 100.0) / 255.0;
        st.last_crew = crew.current;
    }
}

/// Raalrith poison: 3 s (refreshed while latched), 25/2000 chance per
/// 25 ms of 1 direct damage.
fn tick_raame_poison(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    rand: SimRand,
    owners: Query<&B6State>,
    mut q: Query<(Entity, &mut RaamePoison, &Ship, &Position, &mut Crew)>,
) {
    let dt = time.delta_secs();
    for (e, mut p, ship, pos, mut crew) in &mut q {
        p.duration -= dt;
        if p.duration < 0.0 {
            commands.entity(e).try_remove::<RaamePoison>();
            continue;
        }
        if owners.get(p.owner).map_or(false, |o| o.flag && o.linked == Some(e)) {
            p.duration = 3.0;
        }
        p.acc += dt;
        let mut k = 0u64;
        while p.acc >= TW_FRAME {
            p.acc -= TW_FRAME;
            k += 1;
            let mut rng = rand.keyed(salt("raame_poison"), ship_key(ship.player_slot, pos.0) ^ k.wrapping_mul(0x51_7cc1));
            if rng.i32(0..=1999) < 25 {
                crew.current = (crew.current - 1).max(0);
            }
        }
    }
}

// ---------------------------------------------------------------------
// Radean Firestorm
// ---------------------------------------------------------------------

/// Attack mode: fire launches a 4-damage missile from the nose. Special
/// toggles defense mode (no firing; every crew point lost adds 4 to the
/// battery). Starts with 4 of 36 battery and recharges very slowly.
#[allow(clippy::type_complexity)]
fn tick_radfi(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B6State, &mut Battery, &Crew, &mut B6Look)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut st, mut batt, crew, mut look) in &mut q {
        if *class != ShipClass::Radfi {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if st.init && st.flag && crew.current < st.last_crew {
            let loss = st.last_crew - crew.current;
            batt.current = (batt.current + 4 * loss).min(batt.max);
        }
        st.init = true;
        st.last_crew = crew.current;
        if !st.flag && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 70.0 * VEL;
            shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 40.0)), fwd(rot), Vec2::ZERO, speed, 4, 40.0 * RANGE / speed, sprite_path("radfi", "shot_a01"), 42.0);
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            st.flag = !st.flag;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        look.on = st.flag;
    }
}

// ---------------------------------------------------------------------
// Re-Koj Assassin
// ---------------------------------------------------------------------

/// Fire: short-range dart at ship speed + 720. Special toggles speed
/// matching: the ship copies its target's velocity (no thrust, no
/// recharge) until the target is out of dart range or the battery is
/// empty. A cloaked target is pinged by a harmless laser every 1.25 s.
#[allow(clippy::type_complexity)]
fn tick_rekas(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut B6State, &mut Battery, &mut RechargeTimer, Option<&ControlJam>)>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let range = 12.0 * RANGE;
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt, mut recharge, cj) in &mut set.p1() {
        if *class != ShipClass::Rekas {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = vel.0.length() + 75.0 * VEL;
            shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 30.0)), fwd(rot), Vec2::ZERO, speed, 1, range / speed, sprite_path("rekas", "shot_w01"), 10.0);
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            st.flag = !st.flag;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        let target = ship
            .target
            .and_then(|t| ships.iter().find(|x| x.e == t && crate::ship::hostile(x.slot, slot)).copied())
            .or_else(|| nearest_enemy(&ships, slot, pos.0, f32::INFINITY, true));
        match target {
            Some(t) => {
                if md(pos.0, t.pos).length() > range {
                    st.flag = false;
                }
                if st.flag {
                    jam(&mut commands, e, cj, input::INPUT_THRUST);
                    recharge.remaining_s = recharge.remaining_s.max(frames_s(s.recharge_rate));
                    vel.0 = t.vel;
                }
            }
            None => st.flag = false,
        }
        if batt.current == 0 {
            st.flag = false;
        }
        // Laser finder.
        if let Some(t) = target.filter(|t| t.invisible) {
            st.acc += dt;
            while st.acc >= TW_FRAME {
                st.acc -= TW_FRAME;
                st.count += 1;
                if st.count >= 50 {
                    st.count = 0;
                    let o = local(pos.0, rot, Vec2::new(5.5, 29.0));
                    let dir = md(o, t.pos).normalize_or_zero();
                    st.fx.push(LineFx { a: o, b: o + dir * 15.0 * RANGE, life: 0.1, color: [0.0, 0.0, 0.67] });
                }
            }
        } else {
            st.acc = 0.0;
        }
    }
}

// ---------------------------------------------------------------------
// Sa-Matra
// ---------------------------------------------------------------------

/// An immobile fortress (900-point hull: 30 crew × 30 armour) that
/// smashes asteroids touching it. Fire releases a homing boxer (max 4)
/// that rams for 1 and bounces ships away; special a homing flame
/// (max 3) that burns for 2 every 25 ms while it overlaps a ship.
#[allow(clippy::type_complexity)]
fn tick_samat(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    boxers: Query<&SamBoxer>,
    flames: Query<&SamFlame>,
    rocks: RockQuery,
    mut q: Query<
        (
            Entity,
            &Ship,
            &ShipClass,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut AngularVelocity,
            &mut B6State,
            &mut Battery,
            Option<&ControlJam>,
        ),
        Without<Asteroid>,
    >,
) {
    let dt = time.delta_secs();
    for (e, ship, class, mut pos, mut rot, mut vel, mut angvel, mut st, mut batt, cj) in &mut q {
        if *class != ShipClass::Samat {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let anchor = *st.anchor.get_or_insert(pos.0);
        pos.0 = anchor;
        vel.0 = Vec2::ZERO;
        angvel.0 = 0.0;
        *rot = Rotation::IDENTITY;
        jam(&mut commands, e, cj, input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST);
        let mut rng = rand.keyed(salt("samat"), ship_key(slot, anchor));
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) && boxers.iter().filter(|b| b.owner == e).count() < 4 {
            let a = rng.f32() * TAU;
            let b = body(&mut commands, &assets, sprite_path("samat", "shot_a_01_bmp"), 35.0, anchor, unit(a) * 50.0 * VEL, Rotation::IDENTITY);
            commands.entity(b).insert(SamBoxer { owner: e, slot, armour: 8.0, angle: a, age: 0.0 });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) && flames.iter().filter(|f| f.owner == e).count() < 3 {
            let a = rng.f32() * TAU;
            let f = body(&mut commands, &assets, sprite_path("samat", "shot_s_01_bmp"), 30.0, anchor, unit(a) * 55.0 * VEL, Rotation::IDENTITY);
            commands.entity(f).insert(SamFlame { owner: e, slot, armour: 12.0, angle: a, dmg_cd: 0.0, trail: vec![anchor] });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        for (re, rp, rr) in rock_list(&rocks) {
            if md(anchor, rp).length() < 130.0 + rr {
                blow_rock(&mut commands, &assets, re, rp);
            }
        }
    }
}

fn home_in(from: Vec2, target: Option<&ShipInfo>, angle: &mut f32, rate: f32, dt: f32) {
    if let Some(t) = target.filter(|t| !t.invisible) {
        let da = wrap_pi(atan(md(from, t.pos)) - *angle);
        let db = rate * dt;
        *angle += da.clamp(-db, db);
    }
}

#[allow(clippy::type_complexity)]
fn tick_samat_objects(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    all_shots: ShotQuery,
    rocks: RockQuery,
    mut boxers: Query<(Entity, &mut SamBoxer, &mut Position, &mut LinearVelocity), (Without<Ship>, Without<Projectile>, Without<Asteroid>, Without<SamFlame>)>,
    mut flames: Query<(Entity, &mut SamFlame, &Position, &mut LinearVelocity), (Without<Ship>, Without<Projectile>, Without<Asteroid>, Without<SamBoxer>)>,
) {
    let dt = time.delta_secs();
    if boxers.is_empty() && flames.is_empty() {
        return;
    }
    let ships = gather(&info);
    let shots = shot_list(&all_shots, &owners);
    let rock_v = rock_list(&rocks);
    let mut used: Vec<Entity> = Vec::new();
    let target_of = |owner: Entity| -> Option<ShipInfo> {
        let o = owners.get(owner).ok()?;
        let me = ships.iter().find(|s| s.e == owner)?;
        pick_target(&ships, o, me.pos)
    };
    let mut order: Vec<(Entity, (u32, u32))> = boxers.iter().map(|(e, _, p, _)| (e, bits(p.0))).collect();
    order.sort_by_key(|o| o.1);
    let speed = 50.0 * VEL;
    for (be, _) in order {
        let Ok((_, mut b, mut bp, mut bv)) = boxers.get_mut(be) else { continue };
        if !ships.iter().any(|s| s.e == b.owner) {
            commands.entity(be).sim_despawn();
            continue;
        }
        b.age += dt;
        let t = target_of(b.owner);
        let mut a = b.angle;
        home_in(bp.0, t.as_ref(), &mut a, 50.0, dt);
        b.angle = a;
        bv.0 = unit(a) * speed;
        let br = 14.0;
        let mut dead = false;
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, b.slot)) {
            let to = md(t.pos, bp.0);
            let d = to.length();
            let rs = t.radius + br;
            if d >= rs {
                continue;
            }
            q_hurt(&mut commands, t.e, 1, 0);
            spawn_fx(&mut commands, &assets, bp.0, Vec2::ZERO, (1..=6).map(|i| sprite_path("samat", &format!("shot_b_{i:02}_bmp"))).collect(), 0.1, 60.0);
            // Elastic bounce (boxer mass 50).
            let dp = if d > 1e-4 { to / d } else { Vec2::Y };
            let m1 = 50.0;
            let m2 = t.mass.max(0.1);
            let tmp = -2.0 * (bv.0 - t.vel).dot(dp) * (m1 * m2) / (m1 + m2);
            if tmp >= 0.0 {
                q_kick(&mut commands, t.e, -dp * tmp / m2, None);
            }
            let overlap = rs - d + 0.5;
            bp.0 += dp * overlap * m2 / (m1 + m2);
            q_shift(&mut commands, t.e, -dp * overlap * m1 / (m1 + m2));
        }
        for (se, sl, sp, dmg) in &shots {
            if !crate::ship::hostile(*sl, b.slot) || used.contains(se) || md(bp.0, *sp).length() >= br + 5.0 {
                continue;
            }
            used.push(*se);
            commands.entity(*se).sim_despawn();
            b.armour -= (*dmg).max(1) as f32;
            if b.armour <= 0.0 {
                dead = true;
                break;
            }
        }
        for (re, rp, rr) in &rock_v {
            if !used.contains(re) && md(bp.0, *rp).length() < br + rr {
                used.push(*re);
                blow_rock(&mut commands, &assets, *re, *rp);
            }
        }
        if dead {
            commands.entity(be).sim_despawn();
        }
    }
    let mut order: Vec<(Entity, (u32, u32))> = flames.iter().map(|(e, _, p, _)| (e, bits(p.0))).collect();
    order.sort_by_key(|o| o.1);
    let speed = 55.0 * VEL;
    for (fe, _) in order {
        let Ok((_, mut f, fp, mut fv)) = flames.get_mut(fe) else { continue };
        if !ships.iter().any(|s| s.e == f.owner) {
            commands.entity(fe).sim_despawn();
            continue;
        }
        let t = target_of(f.owner);
        let mut a = f.angle;
        home_in(fp.0, t.as_ref(), &mut a, 1.5, dt);
        f.angle = a;
        fv.0 = unit(a) * speed;
        f.trail.insert(0, fp.0);
        f.trail.truncate(11);
        if f.dmg_cd > 0.0 {
            f.dmg_cd -= dt;
        }
        let fr = 12.0;
        let mut dead = false;
        let fslot = f.slot;
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, fslot)) {
            if f.dmg_cd <= 0.0 && md(fp.0, t.pos).length() < t.radius + fr {
                q_hurt(&mut commands, t.e, 2, 0);
                f.dmg_cd = TW_FRAME;
            }
        }
        for (se, sl, sp, dmg) in &shots {
            if !crate::ship::hostile(*sl, f.slot) || used.contains(se) || md(fp.0, *sp).length() >= fr + 5.0 {
                continue;
            }
            used.push(*se);
            commands.entity(*se).sim_despawn();
            f.armour -= (*dmg).max(1) as f32;
            if f.armour <= 0.0 {
                dead = true;
                break;
            }
        }
        for (re, rp, rr) in &rock_v {
            if !used.contains(re) && md(fp.0, *rp).length() < fr + rr {
                used.push(*re);
                blow_rock(&mut commands, &assets, *re, *rp);
            }
        }
        if dead {
            commands.entity(fe).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Sefy Nautilus / Nautilus 2.0
// ---------------------------------------------------------------------

const ARM_MAX: f32 = 100.0 * PI / 180.0;
const ARM_OPEN: f32 = 1.0;
const ARM_SNAP: f32 = 0.13;
const ARM_LEN: f32 = 46.0;

/// Arm (left = 0, right = 1) as (mount, vector to the tip).
fn arm_segment(pos: Vec2, rot: &Rotation, side: usize, arm: f32) -> (Vec2, Vec2) {
    let (x, a) = if side == 0 { (-12.0, arm) } else { (12.0, -arm) };
    let mount = local(pos, rot, Vec2::new(x, 21.0));
    (mount, turn(fwd(rot), a) * ARM_LEN)
}

#[allow(clippy::too_many_arguments)]
fn spawn_hook(commands: &mut Commands, assets: &AssetServer, owner: Entity, slot: usize, mk2: bool, pos: Vec2, rot: &Rotation, vel: Vec2, ejvel: f32) -> Entity {
    let h = body(commands, assets, sprite_path(if mk2 { "sefn2" } else { "sefna" }, "ship_t01"), 24.0, pos + fwd(rot) * 100.0, vel + fwd(rot) * ejvel, *rot);
    commands.entity(h).insert(SefHook {
        owner,
        slot,
        mk2,
        nodes: Vec::new(),
        node_acc: 0.0,
        locked: false,
        target: None,
        target_ship: false,
        fix_dist: 0.0,
        fix_orient: 0.0,
        fix_angle: 0.0,
        angle: heading(rot),
        roll_time: 0.0,
        exist: 0.0,
        armour: 5.0,
        dealt: false,
    });
    h
}

/// Nautilus 2.0. Fire held opens the arms (to 100° over 1 s, draining 1
/// battery per 50 ms); releasing (or running dry) snaps them shut and
/// open again in 0.13 s strokes for the time they were opening, each arm
/// hitting what it sweeps for 1. Special shoots a harpoon on an elastic
/// rope that snags ships or asteroids (1 damage, victim turns 20% slower)
/// and tows them; holding special reels in a rope segment every 0.1 s
/// and turns to face the catch. Special before it hits cuts it loose.
#[allow(clippy::type_complexity)]
fn tick_sefn2(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut hooks: Query<&mut SefHook>,
    rock_pos: Query<&Position, (With<Asteroid>, Without<Ship>)>,
    mut set: ParamSet<(ShipInfoQuery, Query<(Entity, &Ship, &ShipClass, &Position, &mut Rotation, &LinearVelocity, &mut B6State, &mut Battery)>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    for (e, ship, class, pos, mut rot, vel, mut st, mut batt) in &mut set.p1() {
        if *class != ShipClass::Sefn2 {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        // activate_weapon: start the arm movement (no drain on the press).
        if gate(fire, st.weapon_cd, &batt, s.weapon_drain) && !st.flag {
            st.flag = true;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if st.flag {
            if fire && batt.current > 0 {
                st.flag2 = false;
                if st.arm_time <= ARM_OPEN {
                    st.arm_time += dt;
                    st.arm_last = st.arm_angle;
                    st.arm_angle = (0.5 - 0.5 * (st.arm_time * PI / ARM_OPEN).cos()) * ARM_MAX;
                }
                if st.weapon_cd <= 0.0 {
                    st.weapon_cd += frames_s(s.weapon_rate as f32);
                    batt.current -= s.weapon_drain;
                }
                if st.weapon_cd > 0.0 {
                    st.weapon_cd -= dt;
                }
            } else if st.arm_time > 0.0 {
                st.flag2 = true;
                st.arm_time -= dt;
                st.arm_angle = (0.5 - 0.5 * (st.arm_time * PI / ARM_SNAP).cos()) * ARM_MAX;
            } else {
                st.flag = false;
                st.flag2 = false;
                st.arm_time = 0.0;
                st.arm_angle = 0.0;
            }
        }
        // Snapping arms hit what they sweep (rehit after one stroke).
        for h in st.hits.iter_mut() {
            h.1 -= dt;
        }
        for h in st.hits2.iter_mut() {
            h.1 -= dt;
        }
        st.hits.retain(|h| h.1 > 0.0);
        st.hits2.retain(|h| h.1 > 0.0);
        if st.flag2 {
            for side in 0..2 {
                let (m, ab) = arm_segment(pos.0, &rot, side, st.arm_angle);
                for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                    let list = if side == 0 { &mut st.hits } else { &mut st.hits2 };
                    if list.iter().any(|h| h.0 == t.e) || !seg_circle(m, ab, t.pos, t.radius + 4.0) {
                        continue;
                    }
                    list.push((t.e, ARM_SNAP));
                    q_hurt(&mut commands, t.e, 1, 0);
                }
            }
        }
        // Harpoon.
        if let Some(h) = st.linked {
            if hooks.get(h).is_err() {
                st.linked = None;
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            st.timer_b += dt;
            match st.linked {
                Some(h) => {
                    if let Ok(mut hk) = hooks.get_mut(h) {
                        match hk.target {
                            None => {
                                commands.entity(h).sim_despawn();
                                st.linked = None;
                            }
                            Some(tg) => {
                                if st.timer_b > 0.1 {
                                    hk.locked = true;
                                    if hk.nodes.len() > 1 {
                                        hk.nodes.pop();
                                    }
                                    st.timer_b -= 0.1;
                                    let tp = ships.iter().find(|x| x.e == tg).map(|x| x.pos).or_else(|| rock_pos.get(tg).ok().map(|p| p.0));
                                    if let Some(tp) = tp {
                                        *rot = rotation_for(md(pos.0, tp));
                                    }
                                }
                            }
                        }
                    }
                }
                None => {
                    let h = spawn_hook(&mut commands, &assets, e, slot, true, pos.0, &rot, vel.0, 1000.0);
                    st.linked = Some(h);
                    batt.current -= s.special_drain;
                    st.special_cd += frames_s(s.special_rate as f32);
                }
            }
        }
    }
}

/// Nautilus. Fire (special not held) shoots two short lasers angled out
/// from the jaws. Special: the same harpoon (ships only, slower, longer
/// rope, reels every 0.25 s without turning); fire + special cuts it.
#[allow(clippy::type_complexity)]
fn tick_sefna(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut hooks: Query<&mut SefHook>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B6State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Sefna {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        if !special && gate(fire, st.weapon_cd, &batt, s.weapon_drain) {
            for (x, a) in [(-10.0f32, 0.1f32), (10.0, -0.1)] {
                let o = local(pos.0, rot, Vec2::new(x, 50.0));
                commands.spawn((
                    B6Laser { owner: e, slot, off: Vec2::new(x, 50.0), rel: a, range: 2.0 * RANGE, damage: 1, life: 0.1, hit: false, a: o, b: o, color: [1.0, 1.0, 1.0] },
                    Transform::default(),
                ));
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if let Some(h) = st.linked {
            if hooks.get(h).is_err() {
                st.linked = None;
            }
        }
        if gate(special, st.special_cd, &batt, s.special_drain) {
            st.timer_b += dt;
            match st.linked {
                Some(h) => {
                    if let Ok(mut hk) = hooks.get_mut(h) {
                        if hk.target.is_none() {
                            commands.entity(h).sim_despawn();
                            st.linked = None;
                        } else if st.timer_b > 0.25 {
                            hk.locked = true;
                            if hk.nodes.len() > 1 {
                                hk.nodes.pop();
                            }
                            st.timer_b -= 0.25;
                        }
                    }
                }
                None => {
                    let h = spawn_hook(&mut commands, &assets, e, slot, false, pos.0, rot, vel.0, 90.0 * VEL);
                    st.linked = Some(h);
                    batt.current -= s.special_drain;
                    st.special_cd += frames_s(s.special_rate as f32);
                }
            }
        }
        if special && fire {
            if let Some(h) = st.linked.take() {
                commands.entity(h).sim_despawn();
            }
        }
    }
}

/// Harpoon flight, snagging and the elastic rope (10 sub-steps per tick,
/// `Hook::calculate` verbatim).
#[allow(clippy::type_complexity)]
fn tick_hooks(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    rand: SimRand,
    owner_ships: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), (Without<Ship>, Without<SefHook>, Without<Asteroid>)>,
    mut hooks: Query<(Entity, &mut SefHook, &mut Position, &mut LinearVelocity, &mut Rotation), (Without<Ship>, Without<Asteroid>, Without<Projectile>)>,
    mut ships: Query<(Entity, &Ship, &ShipClass, &mut Position, &mut LinearVelocity, &mut Rotation, &mut ShipPhysicsDerived), (Without<SefHook>, Without<Asteroid>)>,
    mut rocks: Query<(Entity, &Asteroid, &mut Position, &mut LinearVelocity), (Without<Ship>, Without<SefHook>, Without<Projectile>)>,
) {
    let dt = time.delta_secs();
    if hooks.is_empty() {
        return;
    }
    let mut order: Vec<(usize, (u32, u32), Entity)> = hooks.iter().map(|(e, h, p, _, _)| (h.slot, bits(p.0), e)).collect();
    order.sort_by_key(|o| (o.0, o.1));
    let mut used: Vec<Entity> = Vec::new();
    for (_, _, he) in order {
        let Ok((_, mut h, mut hp, mut hv, mut hr)) = hooks.get_mut(he) else { continue };
        h.exist += dt;
        let owner = ships.get(h.owner).ok().map(|(_, s, _, p, v, r, d)| (s.player_slot, p.0, v.0, heading(r), d.speed_max));
        let Some((_, opos, ovel, oang, ospeed_max)) = owner else {
            commands.entity(he).sim_despawn();
            continue;
        };
        if h.exist > 30.0 || (h.locked && h.nodes.is_empty()) {
            commands.entity(he).sim_despawn();
            continue;
        }
        // Follow the catch.
        if let Some(tg) = h.target {
            let tstate = if let Ok((_, _, _, tp, tv, tr, _)) = ships.get(tg) {
                Some((tp.0, tv.0, heading(tr)))
            } else if let Ok((_, _, tp, tv)) = rocks.get(tg) {
                Some((tp.0, tv.0, 0.0))
            } else {
                None
            };
            match tstate {
                Some((tp, tv, ta)) => {
                    hv.0 = tv;
                    h.angle = ta + h.fix_angle;
                    hp.0 = tp + unit(ta + h.fix_orient) * h.fix_dist;
                }
                None => {
                    commands.entity(he).sim_despawn();
                    continue;
                }
            }
        } else if h.locked {
            commands.entity(he).sim_despawn();
            continue;
        }
        let (ropestart, k, ejvel) = if h.mk2 { (20.0, 650.0, 1000.0) } else { (50.0, 500.0, 90.0 * VEL) };
        let seglen = 0.1;
        if !h.locked {
            h.roll_time += dt;
        } else {
            h.roll_time = 0.0;
        }
        let hookend = hp.0 - unit(h.angle) * 9.0;
        let ejpos = opos + unit(oang) * ropestart + unit(oang + FRAC_PI_2) * 15.0 * (25.0 * h.roll_time).sin();
        if !h.locked {
            h.node_acc += dt;
            let mut dead = false;
            while h.node_acc >= TW_FRAME {
                h.node_acc -= TW_FRAME;
                let from = h.nodes.last().map_or(hookend, |n| n.pos);
                if md(from, ejpos).length() > seglen && h.nodes.len() < 50 {
                    h.nodes.push(RopeNode { pos: ejpos, vel: ovel + unit(oang) * ejvel, dl: seglen });
                    if h.nodes.len() == 50 {
                        dead = true;
                        break;
                    }
                }
            }
            if dead {
                commands.entity(he).sim_despawn();
                continue;
            }
            // Snag: any ship but our own (Mk2 also asteroids).
            let mut snag: Option<(Entity, Vec2, f32, bool)> = None;
            let mut cands: Vec<(Entity, Vec2, f32, bool, f32)> = Vec::new();
            for (se, s, c, sp, _, sr, _) in ships.iter() {
                if se == h.owner {
                    continue;
                }
                let r = crate::ship::physics_spec(*c).collider_radius;
                let d = md(hp.0, sp.0).length();
                if d < r + 9.0 {
                    let _ = s;
                    cands.push((se, sp.0, heading(sr), true, d));
                }
            }
            for (re, ra, rp, _) in rocks.iter() {
                let d = md(hp.0, rp.0).length();
                if d < ra.radius + 9.0 {
                    if h.mk2 {
                        cands.push((re, rp.0, 0.0, false, d));
                    } else if !h.dealt && !used.contains(&re) {
                        // Nautilus hook just smashes the first rock it touches.
                        h.dealt = true;
                        used.push(re);
                        blow_rock(&mut commands, &assets, re, rp.0);
                    }
                }
            }
            cands.sort_by(|a, b| a.4.total_cmp(&b.4).then(bits(a.1).cmp(&bits(b.1))));
            if let Some(c) = cands.first() {
                snag = Some((c.0, c.1, c.2, c.3));
            }
            if let Some((te, tp, ta, is_ship)) = snag {
                let rel = md(tp, hp.0);
                h.target = Some(te);
                h.target_ship = is_ship;
                h.fix_dist = rel.length();
                h.fix_orient = atan(rel) - ta;
                if !h.mk2 {
                    let mut rng = rand.keyed(salt("sefna_hook"), pos_key(hp.0));
                    h.fix_orient += 0.2 * PI * (rng.f32() * 2.0 - 1.0);
                }
                h.fix_angle = h.angle - ta;
                h.locked = true;
                if is_ship {
                    if let Ok((_, _, _, _, _, _, mut d)) = ships.get_mut(te) {
                        d.target_omega *= 0.8;
                    }
                    if h.mk2 || !h.dealt {
                        q_hurt(&mut commands, te, 1, 0);
                    }
                    h.dealt = true;
                }
            } else {
                // Shots wear the free-flying hook down.
                let mut list: Vec<(Entity, Vec2, i32)> = shots
                    .iter()
                    .filter(|(_, p, _)| p.owner != h.owner && owner_ships.get(p.owner).map_or(true, |o| crate::ship::hostile(o.player_slot, h.slot)))
                    .map(|(e, p, sp)| (e, sp.0, p.damage))
                    .collect();
                list.sort_by_key(|s| bits(s.1));
                let mut dead = false;
                for (se, sp, dmg) in list {
                    if used.contains(&se) || md(hp.0, sp).length() >= 14.0 {
                        continue;
                    }
                    used.push(se);
                    commands.entity(se).sim_despawn();
                    h.armour -= dmg.max(1) as f32;
                    if h.armour <= 0.0 {
                        dead = true;
                        break;
                    }
                }
                if dead {
                    commands.entity(he).sim_despawn();
                    continue;
                }
            }
        }
        *hr = rotation_for(unit(h.angle));
        // Elastic rope.
        let n = h.nodes.len();
        if n == 0 {
            continue;
        }
        let sub = 10;
        let sdt = dt / sub as f32;
        let mut tgt_state: Option<(Vec2, Vec2, f32, f32)> = match h.target {
            Some(tg) if h.target_ship => ships.get(tg).ok().map(|(_, _, _, p, v, r, d)| (p.0, v.0, heading(r), d.speed_max)),
            Some(tg) => rocks.get(tg).ok().map(|(_, _, p, v)| (p.0, v.0, 0.0, f32::INFINITY)),
            None => None,
        };
        let mut my_vel = ovel;
        let tship = h.target_ship;
        let nodes = &mut h.nodes;
        for _ in 0..sub {
            let mut acc = vec![Vec2::ZERO; n];
            for i in 0..n {
                if i > 0 {
                    let d = md(nodes[i].pos, nodes[i - 1].pos);
                    let r = d.length();
                    if r != 0.0 {
                        acc[i] += k * (r - nodes[i].dl) * d / r;
                    }
                }
                if i + 1 < n {
                    let d = md(nodes[i].pos, nodes[i + 1].pos);
                    let r = d.length();
                    if r != 0.0 {
                        acc[i] += k * (r - nodes[i + 1].dl) * d / r;
                    }
                }
            }
            let d = md(nodes[0].pos, hookend);
            let r = d.length();
            let hookacc = if r != 0.0 { k * (r - nodes[0].dl) * d / r } else { Vec2::ZERO };
            acc[0] += hookacc;
            let d = md(nodes[n - 1].pos, ejpos);
            let r = d.length();
            if r != 0.0 {
                acc[n - 1] += k * (r - seglen) * d / r;
            }
            for i in 0..n {
                acc[i] -= 10.0 * nodes[i].vel * sdt;
                nodes[i].vel += acc[i] * sdt;
                let v = nodes[i].vel;
                nodes[i].pos += v * sdt;
            }
            if let Some((tp, tv, ta, tmax)) = tgt_state.as_mut() {
                *tv -= 0.1 * hookacc * sdt;
                *tv *= (1.0 - 0.1 * sdt).clamp(0.0, 1.0);
                if tship {
                    let a = atan(md(*tp, hookend));
                    let rotacc = hookacc.length() * (atan(hookacc) - a).sin();
                    *ta -= 0.25e-3 * rotacc * sdt;
                    let da = wrap_pi(atan(md(hookend, nodes[0].pos)) - a);
                    if da.abs() > FRAC_PI_2 {
                        let corr = (da.abs() - FRAC_PI_2).min(5.0 * TAU * sdt);
                        *ta += if da < 0.0 { -corr } else { corr };
                    }
                }
                let v1 = my_vel.length();
                if v1 > 2.0 * ospeed_max {
                    my_vel *= 2.0 * ospeed_max / v1;
                }
                let v2 = tv.length();
                if v2 > 2.0 * *tmax {
                    *tv *= 2.0 * *tmax / v2;
                }
            }
        }
        if let Some((_, tv, ta, tmax)) = tgt_state {
            let tg = h.target.unwrap();
            if h.target_ship {
                if let Ok((_, _, _, _, mut v, mut r, _)) = ships.get_mut(tg) {
                    v.0 = tv;
                    *r = rotation_for(unit(ta));
                    if tv.length() > tmax {
                        q_kick(&mut commands, tg, Vec2::ZERO, None);
                    }
                }
            } else if let Ok((_, _, _, mut v)) = rocks.get_mut(tg) {
                v.0 = tv;
            }
            if my_vel != ovel {
                if let Ok((_, _, _, _, mut v, _, _)) = ships.get_mut(h.owner) {
                    v.0 = my_vel;
                }
            }
            if my_vel.length() > ospeed_max {
                q_kick(&mut commands, h.owner, Vec2::ZERO, None);
            }
        }
    }
}

/// Lasers that follow their ship (Nautilus jaws).
fn tick_lasers(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &mut B6Laser)>,
    mut lw: ResMut<super::LaserWorld>,
) {
    let dt = time.delta_secs();
    if q.is_empty() {
        return;
    }
    let ships = gather(&info);
    for (le, mut l) in &mut q {
        l.life -= dt;
        let Some(o) = ships.iter().find(|s| s.e == l.owner) else {
            commands.entity(le).sim_despawn();
            continue;
        };
        if l.life <= 0.0 {
            commands.entity(le).sim_despawn();
            continue;
        }
        let rot = Rotation::radians(o.angle);
        let origin = local(o.pos, &rot, l.off);
        let dir = turn(fwd(&rot), l.rel);
        let mut best: Option<(f32, Entity)> = None;
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, l.slot)) {
            if let Some(d) = ray_circle(origin, dir, l.range, t.pos, t.radius) {
                if best.map_or(true, |(bd, _)| d < bd) {
                    best = Some((d, t.e));
                }
            }
        }
        // Enemy shots / asteroids / planets nearer than the ship cut it.
        let dmg = if l.hit { 0 } else { l.damage };
        let (len, ship_hit) = lw.trace(&mut commands, &assets, origin, dir, l.range, l.slot, best.map(|b| b.0), dmg);
        if ship_hit || len < l.range {
            if !l.hit {
                l.hit = true;
                if let (true, Some((_, te))) = (ship_hit, best) {
                    q_hurt(&mut commands, te, l.damage, 0);
                }
            }
        }
        l.a = origin;
        l.b = origin + dir * len;
    }
}

// ---------------------------------------------------------------------
// Starbase
// ---------------------------------------------------------------------

/// Immobile. Damage drains the battery before the crew. Fire: three
/// lead-aimed shots from the hull corners. Special: point-defence lasers
/// at every enemy ship, shot and asteroid within 280 (free when nothing
/// is in range). Allied ships nearby are healed for 6 battery a crew.
#[allow(clippy::type_complexity)]
fn tick_staba(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    owners: Query<&Ship>,
    all_shots: ShotQuery,
    rocks: RockQuery,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut B6State, &mut Battery, &mut Crew)>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    for (e, ship, class, pos, rot, mut vel, mut angvel, mut st, mut batt, mut crew) in &mut set.p1() {
        if *class != ShipClass::Staba {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        vel.0 = Vec2::ZERO;
        let _ = &mut angvel;
        if st.init && crew.current < st.last_crew {
            let loss = st.last_crew - crew.current;
            let soak = loss.min(batt.current.max(0));
            batt.current -= soak;
            crew.current += soak;
        }
        st.init = true;
        // Heal allies (1 in 20 per 25 ms each, 6 battery a crew).
        st.acc += dt;
        let mut k = 0u64;
        let heal_from = local(pos.0, rot, Vec2::new(0.0, 10.0));
        while st.acc >= TW_FRAME {
            st.acc -= TW_FRAME;
            k += 1;
            for t in ships.iter().filter(|t| !crate::ship::hostile(t.slot, slot) && t.e != e && !t.invisible) {
                if md(pos.0, t.pos).length() >= 7.0 * RANGE + t.radius {
                    continue;
                }
                let mut rng = rand.keyed(salt("staba_heal"), ship_key(t.slot, t.pos) ^ k);
                if rng.i32(0..=19) != 0 || batt.current < 6 || t.crew >= t.crew_max {
                    continue;
                }
                batt.current -= 6;
                q_heal(&mut commands, t.e, 1);
                st.fx.push(LineFx { a: heal_from, b: heal_from + md(heal_from, t.pos), life: 0.1, color: [0.0, 0.0, 0.67] });
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 80.0 * VEL;
            let dir = match pick_target(&ships, ship, pos.0) {
                Some(t) => {
                    let r = md(pos.0, t.pos).length() / speed;
                    md(pos.0, t.pos + t.vel * r)
                }
                None => fwd(rot),
            };
            for off in [Vec2::new(-24.0, 14.0), Vec2::new(24.0, 14.0), Vec2::new(24.0, -14.0)] {
                shot(&mut commands, &assets, e, local(pos.0, rot, off), dir, Vec2::ZERO, speed, 2, 20.0 * RANGE / speed, sprite_path("staba", "shot_a01"), 10.0);
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let o = heal_from;
            let range = 7.0 * RANGE;
            let color = [1.0, 1.0, 1.0];
            let mut any = false;
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot) && !t.invisible) {
                if md(pos.0, t.pos).length() < range + t.radius {
                    any = true;
                    q_hurt(&mut commands, t.e, 1, 0);
                    st.fx.push(LineFx { a: o, b: o + md(o, t.pos), life: 0.1, color });
                }
            }
            for (se, sl, sp, _) in shot_list(&all_shots, &owners) {
                if crate::ship::hostile(sl, slot) && md(pos.0, sp).length() < range {
                    any = true;
                    commands.entity(se).sim_despawn();
                    st.fx.push(LineFx { a: o, b: o + md(o, sp), life: 0.1, color });
                }
            }
            for (re, rp, rr) in rock_list(&rocks) {
                if md(pos.0, rp).length() < range + rr {
                    any = true;
                    blow_rock(&mut commands, &assets, re, rp);
                    st.fx.push(LineFx { a: o, b: o + md(o, rp), life: 0.1, color });
                }
            }
            if any {
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
            }
        }
        st.last_crew = crew.current;
    }
}

// ---------------------------------------------------------------------
// Strivanar Scrutinizer
// ---------------------------------------------------------------------

/// Special fans out 7 markers; an enemy ship a marker touches is tagged
/// for 15 s (up to 3 tags, oldest replaced). Fire sends one homing
/// missile at every tagged ship, or a single straight one with no tags.
#[allow(clippy::type_complexity)]
fn tick_strsc(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B6State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Strsc {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        for t in st.tags.iter_mut() {
            t.1 -= dt;
        }
        st.tags.retain(|t| t.1 > 0.0 && ships.iter().any(|x| x.e == t.0));
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 100.0 * VEL;
            let life = 30.0 * RANGE / speed;
            let h = heading(rot);
            let at = local(pos.0, rot, Vec2::new(10.0 * (h + 51.42f32.to_radians()).sin(), 75.0));
            let targets: Vec<Option<Entity>> = if st.tags.is_empty() { vec![None] } else { st.tags.iter().map(|t| Some(t.0)).collect() };
            for t in targets {
                let m = shot(&mut commands, &assets, e, at, fwd(rot), Vec2::ZERO, speed, 1, life, sprite_path("strsc", "shot_a01"), 16.0);
                commands.entity(m).insert(StrMissile);
                if t.is_some() {
                    commands.entity(m).insert(Homing { target: t, turn_rate: sc2_turning(2.0) });
                }
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let speed = 85.0 * VEL;
            let step = 60.0 / 7.0;
            for k in 0..7 {
                let a = (30.0 - k as f32 * step).to_radians();
                let m = shot(&mut commands, &assets, e, pos.0, turn(fwd(rot), a), vel.0, speed, 0, 20.0 * RANGE / speed, sprite_path("strsc", "shot_c01"), 16.0);
                commands.entity(m).insert(StrMarker { owner: e, age: 0.0 });
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Marker hits tag ships; collected and applied in marker-position order.
fn strsc_collisions(
    mut reader: MessageReader<CollisionStart>,
    markers: Query<(&StrMarker, &Position)>,
    ships: Query<&Ship>,
    mut states: Query<&mut B6State>,
) {
    let mut tags: Vec<((u32, u32), Entity, Entity)> = Vec::new();
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            let Ok((m, mp)) = markers.get(a) else { continue };
            let (Ok(victim), Ok(owner)) = (ships.get(b), ships.get(m.owner)) else { continue };
            if !crate::ship::hostile(victim.player_slot, owner.player_slot) {
                continue;
            }
            tags.push((bits(mp.0), m.owner, b));
        }
    }
    tags.sort_by_key(|t| t.0);
    for (_, owner, victim) in tags {
        let Ok(mut st) = states.get_mut(owner) else { continue };
        if let Some(t) = st.tags.iter_mut().find(|t| t.0 == victim) {
            t.1 = 15.0;
        } else if st.tags.len() < 3 {
            st.tags.push((victim, 15.0));
        } else if let Some(oldest) = st.tags.iter_mut().min_by(|a, b| a.1.total_cmp(&b.1)) {
            *oldest = (victim, 15.0);
        }
    }
}

fn face_velocity(mut q: Query<(&LinearVelocity, &mut Rotation), With<StrMissile>>, mut markers: Query<&mut StrMarker>, time: Res<Time<Physics>>) {
    for (v, mut r) in &mut q {
        if v.0.length_squared() > 1.0 {
            *r = rotation_for(v.0);
        }
    }
    let dt = time.delta_secs();
    for mut m in &mut markers {
        m.age += dt;
    }
}

// ---------------------------------------------------------------------
// Tau Bomber
// ---------------------------------------------------------------------

/// Fire (one per press) drops a spinning proximity bomb that arms when
/// fire is released and blows when the nearest enemy within 200 starts
/// to pull away (or on contact / after 5 s with a target): up to 12
/// damage and a hard kick to everything within 240, its own ship
/// included. Special throws decoy flares backwards, alternating sides,
/// that pull enemy homing missiles off the bomber half the time.
#[allow(clippy::type_complexity)]
fn tick_taubo(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    homers: Query<(Entity, &Projectile, &Homing, &Position), Without<Ship>>,
    owners: Query<&Ship, Without<Projectile>>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B6State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Taubo {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        if !fire {
            st.flag = true;
        }
        if st.flag && gate(fire, st.weapon_cd, &batt, s.weapon_drain) {
            let b = body(&mut commands, &assets, sprite_path("taubo", "shot_a0_0000_bmp"), 20.0, pos.0, vel.0, Rotation::IDENTITY);
            commands.entity(b).insert(TauBomb {
                owner: Some(e),
                slot,
                active: false,
                life: 5.0,
                tgt: None,
                old_range: f32::MAX,
                angle: heading(rot),
                spin: 0.0,
                armour: 3.0,
            });
            // `TauBomberBomb` is a Missile (armour 3, no contact damage):
            // enemy shots pass through wearing it down, lasers too; when it
            // dies it detonates if armed (`animateExplosion`), else pops.
            commands.entity(b).insert(super::TwlHittable { despawn: false, ..super::TwlHittable::shot(slot, 8.0, 3, 0) });
            st.flag = false;
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let side = if st.side == 0.0 { -1.0 } else { st.side };
            let dir = turn(fwd(rot), -side * 165f32.to_radians());
            let at = local(pos.0, rot, Vec2::new(side * 5.0, -10.0));
            let d = shot(&mut commands, &assets, e, at, dir, vel.0, 17.0 * VEL, 1, 2.0, sprite_path("taubo", "shot_e_00_tga"), 32.0);
            commands.entity(d).insert(TauDecoy { life: 2.0, max: 2.0 });
            // Homing shots chasing the bomber may switch to the flare.
            let mut list: Vec<(Entity, Vec2, f32)> = homers
                .iter()
                .filter(|(_, p, h, hp)| {
                    h.target == Some(e) && owners.get(p.owner).map_or(true, |o| crate::ship::hostile(o.player_slot, slot)) && md(at, hp.0).length() < 50.0 * RANGE
                })
                .map(|(he, _, h, hp)| (he, hp.0, h.turn_rate))
                .collect();
            list.sort_by_key(|l| bits(l.1));
            for (he, hp, tr) in list {
                let mut rng = rand.keyed(salt("taubo_jam"), pos_key(hp));
                if rng.i32(0..=99) < 50 {
                    commands.entity(he).try_remove::<Homing>().try_insert(B6Lure { target: d, turn: tr, remaining: 2.0 });
                }
            }
            st.side = -side;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

#[allow(clippy::type_complexity)]
fn tick_taubo_objects(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    all_shots: ShotQuery,
    rocks: RockQuery,
    mut bombs: Query<(Entity, &mut TauBomb, &Position, &LinearVelocity, Option<&super::TwlHittable>, Has<super::TwlDestroyed>), Without<Ship>>,
) {
    let dt = time.delta_secs();
    if bombs.is_empty() {
        return;
    }
    let ships = gather(&info);
    let shots = shot_list(&all_shots, &owners);
    let rock_v = rock_list(&rocks);
    let mut order: Vec<(Entity, (u32, u32))> = bombs.iter().map(|(e, _, p, ..)| (e, bits(p.0))).collect();
    order.sort_by_key(|o| o.1);
    let mut used: Vec<Entity> = Vec::new();
    let mut blasts: Vec<(Entity, Vec2)> = Vec::new();
    let mut popped: Vec<Entity> = Vec::new();
    for (be, _) in &order {
        let be = *be;
        let Ok((_, mut b, bp, bv, _, shot_down)) = bombs.get_mut(be) else { continue };
        let bp = bp.0;
        if let Some(o) = b.owner {
            if !b.active {
                let firing = ships.iter().find(|s| s.e == o).map_or(false, |s| inputs.pressed(s.slot, input::INPUT_FIRE));
                if !firing {
                    b.owner = None;
                    b.active = true;
                }
            }
        }
        let sp = bv.0.length();
        if sp > 0.0 {
            let d_a = wrap_pi(atan(bv.0) - b.angle) * (1.0 - (-0.004 * sp * dt).exp());
            b.angle = wrap_pi(b.angle + d_a);
        }
        b.life -= dt;
        b.spin = (b.spin + 1.1 * sp * dt * PI / 180.0).rem_euclid(TAU);
        let old = b.tgt;
        let old_alive = old.map_or(false, |o| ships.iter().any(|s| s.e == o));
        let near = ships
            .iter()
            .filter(|t| crate::ship::hostile(t.slot, b.slot) && !t.invisible)
            .map(|t| (t.e, md(bp, t.pos).length()))
            .filter(|t| t.1 < 5.0 * RANGE)
            .min_by(|a, c| a.1.total_cmp(&c.1));
        b.tgt = near.map(|n| n.0);
        let r0 = near.map_or(f32::MAX, |n| n.1);
        if old_alive && (near.is_none() || r0 > b.old_range) && b.active {
            blasts.push((be, bp));
            continue;
        }
        b.old_range = r0;
        if b.life <= 0.0 {
            if old_alive && b.active {
                blasts.push((be, bp));
            } else {
                popped.push(be);
            }
            continue;
        }
        // Contact.
        let touch = ships.iter().any(|t| crate::ship::hostile(t.slot, b.slot) && md(bp, t.pos).length() < t.radius + 8.0)
            || rock_v.iter().any(|(_, rp, rr)| md(bp, *rp).length() < rr + 8.0);
        // Enemy shots / lasers wearing the armour down are resolved by
        // `twl::twl_hittable_contacts` / `LaserWorld` (`TwlDestroyed`).
        let dead = touch || shot_down;
        if dead {
            if b.active {
                blasts.push((be, bp));
            } else {
                popped.push(be);
            }
        }
    }
    for e in popped {
        commands.entity(e).sim_despawn();
    }
    // Detonations (chain through other bombs).
    let blast_r = 6.0 * RANGE;
    let mut gone: Vec<Entity> = Vec::new();
    let mut i = 0;
    while i < blasts.len() {
        let (be, bp) = blasts[i];
        i += 1;
        if gone.contains(&be) {
            continue;
        }
        gone.push(be);
        commands.entity(be).sim_despawn();
        spawn_fx(&mut commands, &assets, bp, Vec2::ZERO, (0..10).map(|k| sprite_path("taubo", &format!("shot_b_{k:02}_tga"))).collect(), 0.05, 120.0);
        for t in &ships {
            let d = md(bp, t.pos).length();
            if d > blast_r {
                continue;
            }
            let r = (blast_r - d) / blast_r;
            let direct = if r > 0.5 { (12.0 * (r - 0.5)).ceil() as i32 } else { 0 };
            let total = (12.0 * r).ceil() as i32;
            q_hurt(&mut commands, t.e, total - direct, direct);
            if t.mass > 0.0 {
                let dir = md(bp, t.pos).normalize_or(Vec2::Y);
                let m = if t.mass > 1.0 { t.mass.sqrt() } else { 1.0 };
                q_kick(&mut commands, t.e, dir * 120.0 * VEL * r / m, Some(MAX_SPEED));
            }
        }
        for (se, _, sp, _) in &shots {
            if !used.contains(se) && md(bp, *sp).length() <= blast_r {
                used.push(*se);
                commands.entity(*se).sim_despawn();
            }
        }
        for (re, rp, _) in &rock_v {
            if !used.contains(re) && md(bp, *rp).length() <= blast_r {
                used.push(*re);
                blow_rock(&mut commands, &assets, *re, *rp);
            }
        }
        for (oe, _) in &order {
            if gone.contains(oe) || blasts.iter().any(|b| b.0 == *oe) {
                continue;
            }
            let Ok((_, ob, op, _, hit, _)) = bombs.get(*oe) else { continue };
            let d = md(bp, op.0).length();
            if d > blast_r {
                continue;
            }
            let dmg = (12.0 * (blast_r - d) / blast_r).ceil();
            if dmg >= hit.map_or(ob.armour, |h| h.armour as f32) {
                if ob.active {
                    blasts.push((*oe, op.0));
                } else {
                    gone.push(*oe);
                    commands.entity(*oe).sim_despawn();
                }
            }
        }
    }
}

/// Tau decoy flares slow down and only burn (1 damage) for the first half
/// of their life.
fn tick_tau_decoys(time: Res<Time<Physics>>, mut decoys: Query<(&mut TauDecoy, &mut LinearVelocity, &mut Projectile), Without<Ship>>) {
    let dt = time.delta_secs();
    for (mut d, mut v, mut p) in &mut decoys {
        d.life -= dt;
        v.0 *= (-0.5 * dt).exp();
        p.damage = if d.life / d.max >= 0.5 { 1 } else { 0 };
    }
}

// ---------------------------------------------------------------------
// Shared upkeep + visuals
// ---------------------------------------------------------------------

fn tick_b6_upkeep(mut commands: Commands, time: Res<Time<Physics>>, mut states: Query<&mut B6State>, mut fx: Query<(Entity, &mut B6Fx)>) {
    let dt = time.delta_secs();
    for mut st in &mut states {
        if !st.fx.is_empty() {
            for f in st.fx.iter_mut() {
                f.life -= dt;
            }
            st.fx.retain(|f| f.life > 0.0);
        }
    }
    for (e, mut f) in &mut fx {
        f.age += dt;
        if f.age >= f.frame_s * f.frames.len() as f32 {
            commands.entity(e).sim_despawn();
        }
    }
}

#[allow(clippy::type_complexity)]
fn draw_b6(
    mut gizmos: Gizmos,
    mut hits: ResMut<crate::vfx::LaserHits>,
    states: Query<(&B6State, &ShipClass)>,
    ship_pos: Query<&Position, With<Ship>>,
    bolts: Query<&QuawrBolt>,
    lasers: Query<&B6Laser>,
    hooks: Query<(&SefHook, &Position)>,
    flames: Query<&SamFlame>,
    poisoned: Query<&Position, With<RaamePoison>>,
) {
    for (st, class) in &states {
        for f in &st.fx {
            hits.line(f.a, f.a + md(f.a, f.b), rgb(f.color));
            gizmos.line_2d(f.a, f.a + md(f.a, f.b), rgb(f.color));
        }
        if *class == ShipClass::Strsc {
            for (t, _) in &st.tags {
                if let Ok(p) = ship_pos.get(*t) {
                    gizmos.circle_2d(p.0, 40.0, Color::srgb(1.0, 0.1, 0.1));
                }
            }
        }
    }
    for b in &bolts {
        for (i, (a, c)) in b.pts.iter().enumerate() {
            let col = b.segs.get(i).map_or([0.6, 0.6, 1.0], |s| s.color);
            gizmos.line_2d(*a, *a + md(*a, *c), rgb(col));
        }
    }
    for l in &lasers {
        hits.line(l.a, l.a + md(l.a, l.b), rgb(l.color));
        gizmos.line_2d(l.a, l.a + md(l.a, l.b), rgb(l.color));
    }
    let rope = [[0.33, 1.0, 1.0], [1.0, 0.33, 0.33], [1.0, 0.33, 1.0]];
    for (h, p) in &hooks {
        let mut prev = p.0 - unit(h.angle) * 9.0;
        for (i, n) in h.nodes.iter().enumerate() {
            let b = prev + md(prev, n.pos);
            let d = b - prev;
            let scale = (d.y.atan2(d.x)).sin().abs().max(0.35);
            let c = rope[(i / 4) % 3];
            gizmos.line_2d(prev, b, Color::srgb(c[0] * scale, c[1] * scale, c[2] * scale));
            prev = n.pos;
        }
    }
    for f in &flames {
        let n = f.trail.len();
        for (i, p) in f.trail.iter().enumerate().skip(1) {
            let t = 1.0 - i as f32 / n.max(1) as f32;
            gizmos.circle_2d(*p, 3.0 + 9.0 * t, Color::srgba(1.0, 0.4 + 0.5 * t, 0.1, t));
        }
    }
    for p in &poisoned {
        gizmos.circle_2d(p.0, 8.0, Color::srgb(0.2, 1.0, 0.2));
    }
}

#[allow(clippy::type_complexity)]
fn animate_b6_sprites(
    assets: Res<AssetServer>,
    mut cache: Local<Option<[Vec<Handle<Image>>; 4]>>,
    mut quai: Query<(&QuaiShot, &mut Visibility)>,
    mut fx: Query<(&B6Fx, &mut Sprite), (Without<QuawrIllusion>, Without<SamBoxer>, Without<TauBomb>, Without<TauDecoy>, Without<StrMarker>)>,
    mut ill: Query<(&QuawrIllusion, &mut Sprite), (Without<B6Fx>, Without<SamBoxer>, Without<TauBomb>, Without<TauDecoy>, Without<StrMarker>)>,
    mut boxers: Query<(&SamBoxer, &mut Sprite), (Without<B6Fx>, Without<QuawrIllusion>, Without<TauBomb>, Without<TauDecoy>, Without<StrMarker>)>,
    mut bombs: Query<(&TauBomb, &mut Sprite), (Without<B6Fx>, Without<QuawrIllusion>, Without<SamBoxer>, Without<TauDecoy>, Without<StrMarker>)>,
    mut decoys: Query<(&TauDecoy, &mut Sprite), (Without<B6Fx>, Without<QuawrIllusion>, Without<SamBoxer>, Without<TauBomb>, Without<StrMarker>)>,
    mut markers: Query<(&StrMarker, &mut Sprite), (Without<B6Fx>, Without<QuawrIllusion>, Without<SamBoxer>, Without<TauBomb>, Without<TauDecoy>)>,
) {
    for (s, mut v) in &mut quai {
        let want = if s.wait > 0.0 { Visibility::Hidden } else { Visibility::Inherited };
        if *v != want {
            *v = want;
        }
    }
    for (f, mut s) in &mut fx {
        let i = ((f.age / f.frame_s) as usize).min(f.frames.len().saturating_sub(1));
        if let Some(h) = f.frames.get(i) {
            s.image = h.clone();
        }
    }
    let c = cache.get_or_insert_with(|| {
        [
            (1..=3).map(|i| assets.load(sprite_path("samat", &format!("shot_a_{i:02}_bmp")))).collect(),
            (0..40).map(|i| assets.load(sprite_path("taubo", &format!("shot_e_{i:02}_tga")))).collect(),
            (1..=11).map(|i| assets.load(sprite_path("strsc", &format!("shot_c{i:02}")))).collect(),
            Vec::new(),
        ]
    });
    for (il, mut s) in &mut ill {
        s.color = if il.cloak {
            Color::BLACK
        } else {
            let k = QUAWR_COLORS[((il.cloak_t / 0.1) as usize).min(2)];
            rgb(k)
        };
    }
    for (b, mut s) in &mut boxers {
        s.image = c[0][((b.age / 0.3) as usize) % 3].clone();
    }
    for (d, mut s) in &mut decoys {
        let i = ((40.0 * (1.0 - d.life / d.max)).floor().max(0.0) as usize).min(39);
        s.image = c[1][i].clone();
    }
    for (m, mut s) in &mut markers {
        s.image = c[2][((m.age / 0.1) as usize) % 11].clone();
    }
    if !bombs.is_empty() && c[3].is_empty() {
        // 16 spin phases × 64 directions: shot_a0..9 then shot_aa..af.
        for spin in 0..16usize {
            let tag = if spin < 10 { spin.to_string() } else { ((b'a' + (spin - 10) as u8) as char).to_string() };
            for dir in 0..64usize {
                c[3].push(assets.load(sprite_path("taubo", &format!("shot_a{tag}_{dir:04}_bmp"))));
            }
        }
    }
    for (b, mut s) in &mut bombs {
        // TW sprite_index = angle/(2π/64) + 16 with clockwise angles.
        let dir = ((((-b.angle) / (TAU / 64.0)).round() as i32 + 16).rem_euclid(64)) as usize;
        let spin = ((b.spin / (TAU / 64.0)).round() as i32 & 15) as usize;
        s.image = c[3][spin * 64 + dir].clone();
    }
}

/// Visual: Radean nose spark and Nautilus 2.0 arms, posed from the ship
/// state. The parent's transform only carries the residual rotation of
/// the chosen frame, so offsets are counter-rotated by it.
#[allow(clippy::type_complexity)]
fn pose_b6_parts(
    assets: Res<AssetServer>,
    mut cache: Local<Option<[Vec<Handle<Image>>; 3]>>,
    ships: Query<(&Rotation, &Transform, &B6State, &Battery), With<Ship>>,
    mut parts: Query<(&B6Part, &ChildOf, &mut Transform, &mut Sprite, &mut Visibility), Without<Ship>>,
) {
    let c = cache.get_or_insert_with(|| {
        [
            (1..=4).map(|i| assets.load(sprite_path("radfi", &format!("shot_s{i:02}")))).collect(),
            (1..=64).map(|i| assets.load(sprite_path("sefn2", &format!("ship_x{i:02}")))).collect(),
            (1..=64).map(|i| assets.load(sprite_path("sefn2", &format!("ship_y{i:02}")))).collect(),
        ]
    });
    for (part, parent, mut tf, mut sprite, mut vis) in &mut parts {
        let Ok((rot, ptf, st, batt)) = ships.get(parent.parent()) else { continue };
        let inv = ptf.rotation.inverse();
        let a = angle_of(rot);
        match part.0 {
            0 => {
                let want = if st.flag { Visibility::Hidden } else { Visibility::Inherited };
                if *vis != want {
                    *vis = want;
                }
                let r = (batt.current as f32 / 2.0).min(0.999);
                sprite.image = c[0][((r * 4.0) as usize).min(3)].clone();
                let off = fwd(rot) * 40.0;
                tf.translation = (inv * off.extend(0.0)).truncate().extend(0.01);
                tf.rotation = inv;
            }
            i => {
                let side = (i - 1) as usize;
                let arm = if side == 0 { st.arm_angle } else { -st.arm_angle };
                let aa = a + arm;
                let raw = ((-aa) / TAU * 64.0).rem_euclid(64.0);
                let idx = (raw.round() as usize) % 64;
                let frame_angle = -(idx as f32) * TAU / 64.0;
                sprite.image = c[side + 1][idx].clone();
                let x = if side == 0 { -12.0 } else { 12.0 };
                let off = right(rot) * x + fwd(rot) * 21.0 + turn(fwd(rot), arm) * 5.0;
                tf.translation = (inv * off.extend(0.0)).truncate().extend(0.01);
                tf.rotation = inv * Quat::from_rotation_z(wrap_pi(aa - frame_angle));
            }
        }
    }
}

/// Alternate hull art and colour (runs after the cloak visual).
fn apply_b6_look(mut q: Query<(&Rotation, &B6Look, &mut Sprite), With<Ship>>) {
    for (rot, look, mut sprite) in &mut q {
        if look.on && !look.alt.is_empty() {
            let idx = if look.alt.len() == 64 {
                let a = angle_of(rot);
                (((-a) / TAU * 64.0).rem_euclid(64.0).round() as usize) % 64
            } else {
                0
            };
            sprite.image = look.alt[idx].clone();
        }
        let want = Color::srgba(look.tint[0], look.tint[1], look.tint[2], look.alpha);
        if sprite.color != want {
            sprite.color = want;
        }
    }
}

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            ((
                (
                    tick_quasi,
                    tick_quasi_objects.after(tick_quasi),
                    tick_lures,
                    tick_quawr,
                    tick_quawr_objects.after(tick_quawr),
                    tick_raame,
                    tick_raame_poison.after(tick_raame),
                    tick_radfi,
                    tick_rekas,
                    tick_samat,
                    tick_samat_objects.after(tick_samat),
                ),
                (
                    tick_sefn2,
                    tick_sefna,
                    tick_hooks.after(tick_sefn2).after(tick_sefna),
                    tick_lasers.after(tick_sefna),
                    tick_staba,
                    tick_strsc,
                    face_velocity.after(tick_strsc),
                    tick_taubo,
                    tick_taubo_objects.after(tick_taubo),
                    tick_tau_decoys,
                    tick_b6_upkeep,
                ),
            )
                .after(crate::ship::apply_player_input)
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(
            FixedUpdate,
            (strsc_collisions.before(crate::ship::handle_projectile_hits).run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(Update, (draw_b6, animate_b6_sprites, pose_b6_parts.after(crate::ship::swap_rotation_frame)))
        .add_systems(PostUpdate, apply_b6_look);
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    // Our bodies carry Avian's `SleepingDisabled`; an entity recreated by a
    // rollback must get it back, or it can fall asleep in the resim only.
    app.rollback_component::<SleepingDisabled>()
        .rollback_component::<B6State>()
        .rollback_component::<B6Look>()
        .rollback_component::<B6Part>()
        .rollback_component::<QuaiShot>()
        .rollback_component::<QuaiEngine>()
        .rollback_component::<B6Lure>()
        .rollback_component::<QuawrBolt>()
        .rollback_component::<QuawrIllusion>()
        .rollback_component::<RaamePoison>()
        .rollback_component::<SamBoxer>()
        .rollback_component::<SamFlame>()
        .rollback_component::<SefHook>()
        .rollback_component::<B6Laser>()
        .rollback_component::<StrMarker>()
        .rollback_component::<StrMissile>()
        .rollback_component::<TauBomb>()
        .rollback_component::<TauDecoy>()
        .rollback_component::<B6Fx>();
}
