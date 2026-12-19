//! TW-Light ports, batch b10: yurpa, glacr, lyrwa, vezba, koapa.
//! Ported from the 2006 TimeWarp sources `newships/shp<code>.cpp` + `.ini`.
//!
//! Yuryul Patriot (yurpa), Gla'vria Cruiser (glacr), Lyrmristu War
//! Monger (lyrwa), Vezlagari Battle Barge (vezba) and Koanua Patrol Ship
//! (koapa). These replace earlier stand-ins in `ship.rs`.
//!
//! Unit conversions follow `mhelpers.cpp` (see `crate::sc3`): velocity
//! ×9.6, range ×40, rates `scale_frames` = (f+1)·50 ms. One TW pixel is
//! one world unit. TW angles grow clockwise on screen with y down; ours
//! grow counter-clockwise with y up, so a TW angle `θ` is `-θ` here. A
//! `Shot` offset `(x, y)` is `x` to the right of the hull, `y` along the
//! nose (the Shot constructor mirrors x); offsets the code rotates by hand
//! (`rotate(rel, angle - PI/2)`, the Yuryul rams) put +x on the LEFT.
//! Effects the original evaluates once per TW game frame (25 ms) run on a
//! 25 ms accumulator so their rates match.
//!
//! Netplay: all state lives in rollback-registered components; ships are
//! processed in slot order and every list of other objects is sorted, so
//! the order of side effects never depends on query iteration order.

use std::f32::consts::{FRAC_PI_2, PI};

use avian2d::prelude::*;
use bevy::prelude::*;

use super::{TwlDestroyed, TwlHittable};
use crate::ability::ShipAbilities;
use crate::input;
use crate::rollback::SimDespawnExt;
use crate::ship::{
    Asteroid, Battery, Crew, OverspeedAllowance, Planet, Projectile, ShieldActive, Ship, ShipClass, ShipPhysicsDerived,
    ShotArmour, SC2_RANGE_SCALE, SC2_VEL_SCALE, SHOT_RELATIVITY,
};

pub const CLASSES: &[ShipClass] = &[ShipClass::Yurpa, ShipClass::Glacr, ShipClass::Lyrwa, ShipClass::Vezba, ShipClass::Koapa];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW game frame (TicRate 40), seconds.
const TW_FRAME: f32 = 0.025;
/// TW frame in ms (`frame_time`).
const TW_FRAME_MS: f32 = 25.0;
/// TW `MAX_SPEED` (1 px/ms).
const TW_MAX_SPEED: f32 = 1000.0;
/// TW `scale_acceleration(a, hotspot)` as a per-frame velocity step in
/// world units / s (canon adds it once per frame without `frame_time`).
fn tw_accel_step(a: f32, hotspot: f32) -> f32 {
    a * 0.48 / (1.0 + hotspot) / 2500.0 * 1000.0
}

fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    let r = match class {
        ShipClass::Yurpa => 30.0,
        ShipClass::Glacr => 22.0,
        ShipClass::Lyrwa => 30.0,
        ShipClass::Vezba => 26.0,
        ShipClass::Koapa => 14.0,
        _ => return None,
    };
    Some(r)
}

pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    // Driven by this module's own systems.
    None
}

pub fn rotation_frame_filename(_class: ShipClass, _frame: usize) -> Option<String> {
    // All five carry one `ship_base` hull, named in `ship::rotation_frame_filename`.
    None
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, _assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    ec.insert(B10State::default());
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// Per-ship state for every class in this batch. (All five ships have
/// RechargeAmount 1, so canon's recharge restart on firing never applies.)
#[derive(Component, Debug, Default, Clone)]
pub struct B10State {
    pub weapon_cd: f32,
    pub special_cd: f32,
    /// 25 ms TW-frame accumulator.
    pub acc: f32,
    pub init: bool,
    /// yurpa: `Ram1`, `Ram2`.
    pub rams: [Option<Entity>; 2],
    /// lyrwa: `weaponObject`.
    pub sphere: Option<Entity>,
    /// vezba: `Bulkhead` (None once a planet has destroyed it).
    pub bulkhead: Option<Entity>,
    /// koapa: `turboTimeLeft` (ms) and `turboOn`.
    pub turbo_ms: f32,
    pub turbo: bool,
}

/// Yuryul ram (`YuryulRam`): a `Missile` riding at a fixed offset off the
/// hull, pointing 30° outward, until it hits something or decays (9 s).
#[derive(Component, Debug, Clone)]
pub struct B10Ram {
    pub owner: Entity,
    /// Ship-local centre (x right, y along the nose).
    pub off: Vec2,
    /// Heading relative to the hull (our radians).
    pub turn: f32,
}

/// Vezlagari missile course (`MissileCourse`): four legs of a piecewise
/// linear heading over the fraction of range travelled.
#[derive(Component, Debug, Clone)]
pub struct B10Course {
    /// Launch heading (our radians).
    pub launch: f32,
    pub turn: [f32; 4],
    pub range: [f32; 4],
    pub speed: f32,
    pub d: f32,
    pub max_d: f32,
}

impl B10Course {
    /// `MissileCourse::GetCurrentFacing`.
    fn facing(&self, frac: f32) -> f32 {
        let mut base = self.launch;
        let mut start = 0.0;
        for k in 0..4 {
            let len = self.range[k];
            if frac < start + len {
                return base + self.turn[k] * (frac - start) / len.max(1e-6);
            }
            base += self.turn[k];
            start += len;
        }
        base
    }
}

/// Koanua missile (`KoanuaMissile`): drifts, ignites, burns along the
/// launch facing, coasts, dies.
#[derive(Component, Debug, Clone)]
pub struct B10Koa {
    /// `facingAngle` (our radians).
    pub facing: f32,
    pub ignition_ms: f32,
    pub burn_ms: f32,
    pub coast_ms: f32,
    /// 0 = waiting, 1 = burning, 2 = coasting.
    pub phase: u8,
    pub acc: f32,
}

/// Lyrmristu sphere (`LyrmristuWaSphere`): a ring around the hull.
#[derive(Component, Debug, Clone)]
pub struct B10Sphere {
    pub owner: Entity,
    /// `damage_factor` (= `powerLevel`).
    pub damage: i32,
    pub armour: i32,
    /// The owner's crew as last seen (for the damage soak).
    pub owner_crew: i32,
    /// The `TwlHittable` armour last written (lasers lower it).
    pub hit_seen: i32,
    pub acc: f32,
}

/// Vezlagari bulkhead (`VezlagariBulkhead`): permanent nose armour.
#[derive(Component, Debug, Clone)]
pub struct B10Bulkhead {
    pub owner: Entity,
    pub absorbed: f32,
    pub acc: f32,
}

impl B10Bulkhead {
    /// Damage frame `x = damageAbsorbed / ArmourEfficiency` (0..15).
    fn frame(&self) -> usize {
        ((self.absorbed / VEZBA_ARMOUR_EFF) as i32).clamp(0, 15) as usize
    }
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
fn heading(rot: &Rotation) -> f32 {
    fwd(rot).to_angle()
}
/// World position of a ship-local offset (x to the right, y along the nose).
fn local(pos: Vec2, rot: &Rotation, off: Vec2) -> Vec2 {
    pos + right(rot) * off.x + fwd(rot) * off.y
}
fn rotation_for(dir: Vec2) -> Rotation {
    Rotation::radians(dir.y.atan2(dir.x) - FRAC_PI_2)
}
fn unit(a: f32) -> Vec2 {
    Vec2::new(a.cos(), a.sin())
}
fn md(a: Vec2, b: Vec2) -> Vec2 {
    crate::physics::min_image(b - a)
}

/// `SpaceLocation::_accelerate`: add `dv` but never push the speed past
/// `max` (a body already faster keeps its speed).
fn tw_accel(vel: Vec2, dv: Vec2, max: f32) -> Vec2 {
    crate::ship::canon_accelerate(vel, dv, max)
}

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

fn hurt(crew: &mut Crew, shield: Option<&ShieldActive>, dmg: i32) {
    let f = shield.map_or(1.0, |s| s.damage_factor);
    let d = ((dmg as f32) * f).round() as i32;
    crew.current = (crew.current - d.max(0)).max(0);
}

/// Number of whole TW frames in this tick (advances `acc`).
fn tw_frames(acc: &mut f32, dt: f32) -> u32 {
    *acc += dt;
    let mut n = 0;
    while *acc >= TW_FRAME - 1e-6 {
        *acc -= TW_FRAME;
        n += 1;
    }
    n
}

/// Distance from `p` to the segment `a`→`b` (plain vectors, no wrap).
fn seg_dist(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    (p - a - ab * t).length()
}

#[derive(Clone, Copy)]
struct ShipInfo {
    e: Entity,
    slot: usize,
    pos: Vec2,
    radius: f32,
    mass: f32,
}

type InfoQ<'w, 's> = Query<'w, 's, (Entity, &'static Ship, &'static ShipClass, &'static Position)>;

fn gather(q: &InfoQ) -> Vec<ShipInfo> {
    let mut v: Vec<ShipInfo> = q
        .iter()
        .map(|(e, s, c, p)| ShipInfo {
            e,
            slot: s.player_slot,
            pos: p.0,
            radius: crate::ship::physics_spec(*c).collider_radius,
            mass: s.stats.mass,
        })
        .collect();
    v.sort_by_key(|s| (s.slot, s.e.to_bits()));
    v
}

type CrewQ<'w, 's> = Query<'w, 's, (&'static mut Crew, Option<&'static ShieldActive>)>;

fn ship_dead(crews: &CrewQ, e: Entity) -> bool {
    crews.get(e).map_or(true, |(c, _)| c.current <= 0)
}

/// A sprite projectile (canon `Shot`/`Missile`) with its armour.
#[allow(clippy::too_many_arguments)]
fn shot(
    commands: &mut Commands,
    sprite: Sprite,
    owner: Entity,
    slot: usize,
    at: Vec2,
    dir: Vec2,
    vel: Vec2,
    damage: i32,
    armour: i32,
    life: f32,
    radius: f32,
) -> Entity {
    commands
        .spawn((
            Projectile { owner, damage, lifetime: life },
            ShotArmour(armour),
            sprite,
            Transform::from_translation(at.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle(radius),
            (Sensor, crate::ship::projectile_layers(slot)),
            Mass(0.3),
            Position(at),
            rotation_for(dir),
            LinearVelocity(vel),
            AngularVelocity::ZERO,
            (LinearDamping(0.0), AngularDamping(0.0), CollisionEventsEnabled),
        ))
        .id()
}

fn plain_sprite(assets: &AssetServer, code: &str, name: &str) -> Sprite {
    Sprite { image: assets.load(sprite_path(code, name)), ..default() }
}

/// A kinematic sim body with no collider (contacts are resolved by
/// distance in this module).
fn body(commands: &mut Commands, image: Handle<Image>, at: Vec2, rot: Rotation, vel: Vec2, z: f32) -> Entity {
    commands
        .spawn((
            Sprite { image, ..default() },
            Transform::from_translation(at.extend(z)),
            RigidBody::Kinematic,
            SleepingDisabled,
            Position(at),
            rot,
            LinearVelocity(vel),
            AngularVelocity::ZERO,
        ))
        .id()
}

// ---------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------

// Yuryul Patriot
const YURPA_SHOT_V: f32 = 140.0 * VEL;
const YURPA_SHOT_RANGE: f32 = 24.0 * RANGE;
const YURPA_SHOT_DAMAGE: i32 = 4;
const YURPA_SHOT_ARMOUR: i32 = 2;
const YURPA_RAM_DAMAGE: i32 = 5;
const YURPA_RAM_ARMOUR: i32 = 5;
/// `DecayFrames = 9000` (ms); the ram dies on the first frame past it.
const YURPA_RAM_LIFE: f32 = 9.0 + TW_FRAME;
/// Hull `size.x` = 96; `RamXrel 0.6`, `RamYrel 0.85` (both × size.x).
const YURPA_RAM_X: f32 = 0.6 * 96.0;
const YURPA_RAM_Y: f32 = 0.85 * 96.0;
const YURPA_RAM_ANGLE: f32 = 30.0 * PI / 180.0;
/// Half extents of the opaque ellipse in `shot_f01` (100×100).
const YURPA_RAM_HALF: Vec2 = Vec2::new(22.0, 48.0);

/// The ram's ellipse as a 16-sided convex polygon (an `Ellipse` collider
/// never reports contacts with the polygon hulls).
fn ram_collider() -> Collider {
    let pts: Vec<Vec2> = (0..16)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 16.0;
            Vec2::new(a.cos() * YURPA_RAM_HALF.x, a.sin() * YURPA_RAM_HALF.y)
        })
        .collect();
    Collider::convex_hull(pts).unwrap_or_else(|| Collider::circle(YURPA_RAM_HALF.x))
}

// Gla'vria Cruiser
const GLACR_V: [f32; 5] = [50.0 * VEL, 52.0 * VEL, 52.0 * VEL, 48.0 * VEL, 48.0 * VEL];
/// `Angle1..5` (TW degrees).
const GLACR_ANGLE: [f32; 5] = [0.0, 2.0, -2.0, 2.0, -2.0];
const GLACR_RANGE: f32 = 60.0 * RANGE;
const GLACR_DAMAGE: i32 = 2;
const GLACR_ARMOUR: i32 = 3;
const GLACR_RELATIVITY: f32 = 0.5;
const GLACR_SP_V: f32 = 60.0 * VEL;
const GLACR_SP_RANGE: f32 = 7.0 * RANGE;
/// Hull `size.y` = 64: shots leave from ±0.3·size.y.
const GLACR_MUZZLE: f32 = 0.3 * 64.0;

// Lyrmristu War Monger
/// Hull `size.y` = 84.
const LYRWA_SIZE: f32 = 84.0;
const LYRWA_V1: f32 = 105.0 * VEL;
const LYRWA_R1: f32 = 28.0 * RANGE;
const LYRWA_V2: f32 = 135.0 * VEL;
const LYRWA_R2: f32 = 37.5 * RANGE;
const LYRWA_SPREAD: f32 = 4.0 * PI / 180.0;
const LYRWA_RELATIVITY: f32 = 0.5;
/// `[Special] DamageArmour` (per press) and `MaxDamage`.
const LYRWA_STEP: i32 = 2;
const LYRWA_MAX: i32 = 16;
/// The ring sprites `shot_c00..15` (200×200): inner edge 54.5, outer
/// 61 + 2 per index.
const LYRWA_RING_IN: f32 = 54.5;
fn lyrwa_ring_out(damage: i32) -> f32 {
    61.0 + 2.0 * lyrwa_index(damage) as f32
}
fn lyrwa_index(damage: i32) -> usize {
    (damage - 1).clamp(0, 15) as usize
}

// Vezlagari Barge
const VEZBA_V: f32 = 80.0 * VEL;
const VEZBA_RANGE: f32 = 32.5 * RANGE;
const VEZBA_DAMAGE: i32 = 2;
const VEZBA_ARMOUR: i32 = 2;
const VEZBA_RANDOMNESS: usize = 2;
const VEZBA_SPREAD_DIST: f32 = 5.0;
const VEZBA_SPREAD_ANGLE: f32 = -3.0;
const VEZBA_ARMOUR_EFF: f32 = 3.0;
/// `[Ship] SpecialRegen`.
const VEZBA_REGEN: f32 = 3.0;
/// `[Special] Repulse` (TW px/ms × mass).
const VEZBA_REPULSE: f32 = 5.0;
const VEZBA_CELL_R: f32 = 3.0;

// Koanua Patrol Ship
const KOAPA_V: f32 = 4.0 * VEL;
const KOAPA_RELATIVITY: f32 = 1.0;
const KOAPA_DAMAGE: [i32; 2] = [0, 4];
const KOAPA_ARMOUR: [i32; 2] = [2, 4];
const KOAPA_IGNITION_MS: f32 = 400.0;
const KOAPA_BURN_MS: f32 = 1400.0;
const KOAPA_COAST_MS: f32 = 1250.0;
/// `AccelRate 300` with the weapon's `HotspotRate 4`, `Mass 1`.
fn koapa_accel() -> f32 {
    tw_accel_step(300.0, 4.0) / 1.0
}
const KOAPA_MAX_SPEED: f32 = 250.0 * VEL;
const KOAPA_FRAMES_PER_BATT: f32 = 1800.0;
const KOAPA_TURBO_SPEED: f32 = 60.0;
const KOAPA_TURBO_TURN: f32 = 6.0;
const KOAPA_TURBO_ACCEL: f32 = 24.0;

/// Opaque 6×6 cells of the bulkhead frames `shot_e01..16` (96×96), x
/// right / y towards the nose, relative to the sprite centre (= hull
/// centre). The damaged frames have fewer cells, so a battered bulkhead
/// lets shots through.
#[rustfmt::skip]
const VEZBA_CELLS: [&[(i8, i8)]; 16] = [
    &[(-9, 45), (-3, 45), (3, 45), (9, 45), (-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (21, 39), (-27, 33), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-33, 27), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (33, 27), (-33, 21), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21), (33, 21), (-33, 15), (-27, 15), (27, 15), (33, 15), (-27, 9), (27, 9)],
    &[(-9, 45), (-3, 45), (3, 45), (9, 45), (-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (21, 39), (-27, 33), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(-9, 45), (-3, 45), (3, 45), (9, 45), (-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (21, 39), (-27, 33), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(-9, 45), (-3, 45), (3, 45), (9, 45), (-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (21, 39), (-27, 33), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(3, 45), (9, 45), (-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (21, 39), (-27, 33), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (-27, 33), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (-27, 33), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (-27, 33), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (-27, 33), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-27, 27), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (21, 27), (27, 27), (-27, 21), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (21, 33), (27, 33), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (27, 27), (-21, 21), (-15, 21), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21), (21, 21), (27, 21)],
    &[(-21, 39), (-15, 39), (-9, 39), (-3, 39), (3, 39), (9, 39), (15, 39), (-21, 33), (-15, 33), (-9, 33), (-3, 33), (3, 33), (9, 33), (15, 33), (-21, 27), (-15, 27), (-9, 27), (-3, 27), (3, 27), (9, 27), (15, 27), (-9, 21), (-3, 21), (3, 21), (9, 21), (15, 21)],
    &[(-9, 39), (-3, 39), (-9, 33), (-3, 33), (3, 33), (9, 33), (-9, 27), (-3, 27), (3, 27), (9, 27), (-9, 21), (-3, 21), (3, 21), (9, 21)],
    &[(-9, 27), (-3, 27), (9, 27), (-9, 21), (-3, 21), (3, 21), (9, 21)],
    &[(-9, 27), (-3, 27), (-9, 21), (-3, 21), (3, 21)],
    &[],
];

// ---------------------------------------------------------------------
// Ships: weapons and specials
// ---------------------------------------------------------------------

/// Fire and special for all five ships.
#[allow(clippy::type_complexity)]
fn tick_b10(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    mut q: Query<(
        Entity,
        &Ship,
        &ShipClass,
        &Position,
        &Rotation,
        &LinearVelocity,
        &mut B10State,
        &mut Battery,
        &mut ShipPhysicsDerived,
        &Crew,
    )>,
    mut spheres: Query<&mut B10Sphere, Without<Ship>>,
    mut bulkheads: Query<&mut B10Bulkhead, Without<Ship>>,
    alive: Query<(), Without<TwlDestroyed>>,
) {
    let dt = time.delta_secs();
    let mut order: Vec<(usize, Entity)> =
        q.iter().filter(|(_, _, c, ..)| CLASSES.contains(c)).map(|(e, s, ..)| (s.player_slot, e)).collect();
    order.sort_by_key(|(s, e)| (*s, e.to_bits()));
    for (_, me) in order {
        let Ok((e, ship, class, pos, rot, vel, mut st, mut batt, mut derived, crew)) = q.get_mut(me) else { continue };
        if crew.current <= 0 {
            continue;
        }
        let class = *class;
        let slot = ship.player_slot;
        let s = &ship.stats;
        if st.weapon_cd > 0.0 {
            st.weapon_cd -= dt;
        }
        if st.special_cd > 0.0 {
            st.special_cd -= dt;
        }
        let f = fwd(rot);
        let h = heading(rot);
        let fire = inputs.pressed(slot, input::INPUT_FIRE) && st.weapon_cd <= 0.0 && batt.current >= s.weapon_drain;
        let special = inputs.pressed(slot, input::INPUT_SPECIAL) && st.special_cd <= 0.0 && batt.current >= s.special_drain;
        // Forget objects that are gone.
        for k in 0..2 {
            if st.rams[k].is_some_and(|r| alive.get(r).is_err()) {
                st.rams[k] = None;
            }
        }
        if st.sphere.is_some_and(|x| spheres.get(x).is_err()) {
            st.sphere = None;
        }
        if st.init && st.bulkhead.is_some_and(|x| bulkheads.get(x).is_err()) {
            st.bulkhead = None;
        }
        let mut fired = false;
        let mut specialed = false;
        match class {
            ShipClass::Yurpa => {
                if fire {
                    shot(
                        &mut commands,
                        plain_sprite(&assets, "yurpa", "shot_a01"),
                        e,
                        slot,
                        pos.0,
                        f,
                        f * YURPA_SHOT_V + vel.0 * SHOT_RELATIVITY,
                        YURPA_SHOT_DAMAGE,
                        YURPA_SHOT_ARMOUR,
                        YURPA_SHOT_RANGE / YURPA_SHOT_V,
                        4.0,
                    );
                    fired = true;
                }
                if special {
                    for r in st.rams.iter_mut() {
                        if let Some(old) = r.take() {
                            commands.entity(old).sim_despawn();
                        }
                    }
                    // Ram1: canon +x (left of the hull), turned -30° TW
                    // (outward to the left); Ram2 mirrors it.
                    for (k, sx) in [(0usize, -1.0f32), (1, 1.0)] {
                        let off = Vec2::new(sx * YURPA_RAM_X, YURPA_RAM_Y);
                        let turn = -sx * YURPA_RAM_ANGLE;
                        let at = local(pos.0, rot, off);
                        let dir = unit(h + turn);
                        let re = commands
                            .spawn((
                                Projectile { owner: e, damage: YURPA_RAM_DAMAGE, lifetime: YURPA_RAM_LIFE },
                                ShotArmour(YURPA_RAM_ARMOUR),
                                plain_sprite(&assets, "yurpa", "shot_f01"),
                                Transform::from_translation(at.extend(0.45)),
                                RigidBody::Dynamic,
                                ram_collider(),
                                (Sensor, crate::ship::projectile_layers(slot)),
                                Mass(0.3),
                                Position(at),
                                rotation_for(dir),
                                LinearVelocity(vel.0),
                                AngularVelocity::ZERO,
                                (LinearDamping(0.0), AngularDamping(0.0), CollisionEventsEnabled),
                                B10Ram { owner: e, off, turn },
                            ))
                            .id();
                        st.rams[k] = Some(re);
                    }
                    specialed = true;
                }
            }
            ShipClass::Glacr => {
                if fire {
                    let at = local(pos.0, rot, Vec2::new(0.0, GLACR_MUZZLE));
                    for i in 0..5 {
                        let dir = unit(h - GLACR_ANGLE[i].to_radians());
                        let (sprite, anim) = crate::ship::anim_shot(&assets, "ships/glacr/sprites/shot_a", 1, 16, 0.045, false);
                        let se = shot(
                            &mut commands,
                            sprite,
                            e,
                            slot,
                            at,
                            dir,
                            dir * GLACR_V[i] + vel.0 * GLACR_RELATIVITY,
                            GLACR_DAMAGE,
                            GLACR_ARMOUR,
                            GLACR_RANGE / GLACR_V[i],
                            5.0,
                        );
                        commands.entity(se).insert(anim);
                    }
                    fired = true;
                }
                if special {
                    let at = local(pos.0, rot, Vec2::new(0.0, -GLACR_MUZZLE));
                    let (sprite, anim) = crate::ship::anim_shot(&assets, "ships/glacr/sprites/shot_a", 1, 16, 0.045, false);
                    let se = shot(&mut commands, sprite, e, slot, at, -f, -f * GLACR_SP_V, 1, 1, GLACR_SP_RANGE / GLACR_SP_V, 5.0);
                    commands.entity(se).insert(anim);
                    specialed = true;
                }
            }
            ShipClass::Lyrwa => {
                if fire {
                    let y = LYRWA_SIZE * 0.6;
                    let v = vel.0 * LYRWA_RELATIVITY;
                    shot(
                        &mut commands,
                        plain_sprite(&assets, "lyrwa", "shot_a02"),
                        e,
                        slot,
                        local(pos.0, rot, Vec2::new(0.0, y)),
                        f,
                        f * LYRWA_V2 + v,
                        2,
                        3,
                        LYRWA_R2 / LYRWA_V2,
                        4.0,
                    );
                    for sx in [-1.0f32, 1.0] {
                        // The left bolt veers left (angle - spread, TW).
                        let dir = unit(h - sx * LYRWA_SPREAD);
                        shot(
                            &mut commands,
                            plain_sprite(&assets, "lyrwa", "shot_a01"),
                            e,
                            slot,
                            local(pos.0, rot, Vec2::new(sx * LYRWA_SIZE * 0.4, y)),
                            dir,
                            dir * LYRWA_V1 + v,
                            1,
                            1,
                            LYRWA_R1 / LYRWA_V1,
                            4.0,
                        );
                    }
                    fired = true;
                }
                if special {
                    match st.sphere.and_then(|x| spheres.get_mut(x).ok()) {
                        None => {
                            let se = body(
                                &mut commands,
                                assets.load(sprite_path("lyrwa", &format!("shot_c{:02}", lyrwa_index(LYRWA_STEP)))),
                                pos.0,
                                Rotation::IDENTITY,
                                vel.0,
                                0.4,
                            );
                            commands.entity(se).insert((
                                B10Sphere {
                                    owner: e,
                                    damage: LYRWA_STEP,
                                    armour: LYRWA_STEP,
                                    owner_crew: crew.current,
                                    hit_seen: LYRWA_STEP,
                                    acc: 0.0,
                                },
                                sphere_hittable(slot, LYRWA_STEP),
                            ));
                            st.sphere = Some(se);
                            specialed = true;
                        }
                        Some(mut sp) => {
                            if sp.damage < LYRWA_MAX {
                                sp.damage += LYRWA_STEP;
                                sp.armour += LYRWA_STEP;
                                specialed = true;
                            }
                        }
                    }
                }
            }
            ShipClass::Vezba => {
                if !st.init {
                    // `justBorn`: the bulkhead is made on the first frame.
                    let be = body(&mut commands, assets.load(sprite_path("vezba", "shot_e01")), pos.0, *rot, vel.0, 0.45);
                    commands.entity(be).insert(B10Bulkhead { owner: e, absorbed: 0.0, acc: 0.0 });
                    st.bulkhead = Some(be);
                }
                if fire {
                    let mut rng = rand.keyed(crate::rng::salt("b10_vezba_course"), crate::rng::ship_key(slot, pos.0));
                    // Missile 1 (side -1) from the right, missile 2 (side 1)
                    // from the left; both launched astern.
                    for (sx, side) in [(1.0f32, -1.0f32), (-1.0, 1.0)] {
                        let at = local(pos.0, rot, Vec2::new(sx * 96.0 * 0.32, -96.0 * 0.4));
                        let launch = h + PI;
                        let course = vezba_course(launch, side, &mut rng);
                        let dir = unit(launch);
                        let me_ = shot(
                            &mut commands,
                            plain_sprite(&assets, "vezba", "shot_a01"),
                            e,
                            slot,
                            at,
                            dir,
                            dir * VEZBA_V + vel.0 * SHOT_RELATIVITY,
                            VEZBA_DAMAGE,
                            VEZBA_ARMOUR,
                            VEZBA_RANGE / VEZBA_V,
                            4.0,
                        );
                        commands.entity(me_).insert(course);
                    }
                    fired = true;
                }
                if special {
                    if let Some(mut b) = st.bulkhead.and_then(|x| bulkheads.get_mut(x).ok()) {
                        if b.absorbed >= 1.0 {
                            b.absorbed = (b.absorbed - VEZBA_REGEN).max(0.0);
                            specialed = true;
                        }
                    }
                }
            }
            ShipClass::Koapa => {
                // Turbo (`calculate`): forced thrust while it lasts.
                let frames = tw_frames(&mut st.acc, dt);
                if st.turbo_ms > 0.0 {
                    st.turbo_ms -= frames as f32 * TW_FRAME_MS;
                }
                if st.turbo_ms <= 0.0 && st.turbo {
                    st.turbo_ms = 0.0;
                    st.turbo = false;
                    *derived = ShipPhysicsDerived::from_stats(s, crate::ship::physics_spec(class).collider_radius);
                }
                if fire {
                    // GroupOneActive: one missile, ReleaseAngle1 = 180.
                    let dir = -f;
                    let me_ = shot(
                        &mut commands,
                        plain_sprite(&assets, "koapa", "shot_a01"),
                        e,
                        slot,
                        pos.0,
                        f,
                        dir * KOAPA_V + vel.0 * KOAPA_RELATIVITY,
                        KOAPA_DAMAGE[0],
                        KOAPA_ARMOUR[0],
                        60.0,
                        5.0,
                    );
                    commands.entity(me_).insert(B10Koa {
                        facing: h,
                        ignition_ms: KOAPA_IGNITION_MS,
                        burn_ms: KOAPA_BURN_MS,
                        coast_ms: KOAPA_COAST_MS,
                        phase: 0,
                        acc: 0.0,
                    });
                    fired = true;
                }
                if special {
                    // `activate_special`: the whole battery buys
                    // 1800 ms each; Ship::calculate then takes the drain.
                    st.turbo_ms = KOAPA_FRAMES_PER_BATT * batt.current as f32;
                    batt.current = s.special_drain;
                    st.turbo = true;
                    let mut t = s.clone();
                    t.speed_max = KOAPA_TURBO_SPEED;
                    t.turn_rate = KOAPA_TURBO_TURN;
                    t.accel_rate = KOAPA_TURBO_ACCEL;
                    *derived = ShipPhysicsDerived::from_stats(&t, crate::ship::physics_spec(class).collider_radius);
                    specialed = true;
                }
            }
            _ => {}
        }
        st.init = true;
        if fired {
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate);
        }
        if specialed {
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate);
        }
    }
}

fn sphere_hittable(slot: usize, armour: i32) -> TwlHittable {
    TwlHittable {
        slot,
        radius: lyrwa_ring_out(armour),
        armour,
        damage: 0,
        blocks: true,
        shots: false,
        planet: false,
        despawn: false,
        boom: 0.0,
    }
}

/// `MissileCourse(missile, side)` + `ScrambleCourse(Randomness)`, in our
/// angle sense (TW turns negated).
fn vezba_course(launch: f32, side: f32, rng: &mut crate::rng::GameRng) -> B10Course {
    let turn1_tw = side * (180.0 - VEZBA_SPREAD_ANGLE).to_radians();
    let mut turn = [turn1_tw, 0.0, 0.0, 0.0];
    let mut range = [0.01 * VEZBA_SPREAD_DIST, 0.25, 0.35, 0.37];
    for _ in 0..VEZBA_RANDOMNESS {
        turn[0] += rng.signed_unit() / 30.0;
        turn[1] += rng.signed_unit() / 10.0;
        turn[2] += rng.signed_unit() / 5.0;
        turn[3] += rng.signed_unit() / 2.0;
        range[0] += rng.signed_unit() / 500.0;
        range[1] += rng.signed_unit() / 8.0;
        range[2] += rng.signed_unit() / 8.0;
        range[3] += rng.signed_unit() / 8.0;
    }
    B10Course {
        launch,
        turn: turn.map(|t| -t),
        range,
        speed: VEZBA_V,
        d: 0.0,
        max_d: VEZBA_RANGE,
    }
}

/// Koanua turbo: the thrust key is forced on (`control->keys |= thrust`).
fn koapa_move(
    mut q: Query<(&ShipClass, &B10State, &ShipPhysicsDerived, &mut crate::ship::ThrustForce)>,
) {
    for (class, st, derived, mut force) in &mut q {
        if *class == ShipClass::Koapa && st.turbo {
            force.0 = Vec2::new(0.0, derived.thrust_force);
        }
    }
}

// ---------------------------------------------------------------------
// Shots that steer themselves
// ---------------------------------------------------------------------

/// Yuryul rams ride the hull; Vezlagari missiles follow their course;
/// Koanua missiles ignite, burn and coast.
#[allow(clippy::type_complexity)]
fn tick_b10_shots(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    ships: Query<(&Position, &Rotation, &LinearVelocity), With<Ship>>,
    mut rams: Query<(&B10Ram, &mut Position, &mut Rotation, &mut LinearVelocity), (Without<Ship>, Without<B10Course>, Without<B10Koa>)>,
    mut courses: Query<(&mut B10Course, &mut Rotation, &mut LinearVelocity), (Without<Ship>, Without<B10Ram>, Without<B10Koa>)>,
    mut koas: Query<(Entity, &mut B10Koa, &mut Projectile, &mut ShotArmour, &mut LinearVelocity), (Without<Ship>, Without<B10Ram>, Without<B10Course>)>,
) {
    let dt = time.delta_secs();
    // `YuryulRam::calculate`: facing = hull + offset, position glued to
    // the hull offset, velocity = the hull's.
    for (ram, mut p, mut r, mut v) in &mut rams {
        let Ok((sp, sr, sv)) = ships.get(ram.owner) else { continue };
        p.0 = local(sp.0, sr, ram.off);
        *r = rotation_for(unit(heading(sr) + ram.turn));
        v.0 = sv.0;
    }
    // `VezlagariMissile::calculate`: d += v·dt, then face the course.
    for (mut c, mut r, mut v) in &mut courses {
        c.d += c.speed * dt;
        let a = c.facing(c.d / c.max_d);
        let dir = unit(a);
        v.0 = dir * c.speed;
        *r = rotation_for(dir);
    }
    // `KoanuaMissile::calculate`, once per TW frame.
    let mut dead: Vec<Entity> = Vec::new();
    for (e, mut k, mut proj, mut armour, mut v) in &mut koas {
        let n = tw_frames(&mut k.acc, dt);
        for _ in 0..n {
            if k.phase == 0 {
                if k.ignition_ms >= 0.0 {
                    k.ignition_ms -= TW_FRAME_MS;
                } else {
                    k.phase = 1;
                    proj.damage = KOAPA_DAMAGE[1];
                    armour.0 = KOAPA_ARMOUR[1];
                }
            }
            if k.phase == 1 {
                if k.burn_ms >= 0.0 {
                    k.burn_ms -= TW_FRAME_MS;
                    v.0 = tw_accel(v.0, unit(k.facing) * koapa_accel(), KOAPA_MAX_SPEED);
                } else {
                    k.phase = 2;
                }
            } else if k.phase == 2 {
                k.coast_ms -= TW_FRAME_MS;
                if k.coast_ms <= 0.0 {
                    dead.push(e);
                    break;
                }
            }
        }
    }
    dead.sort_by_key(|e| e.to_bits());
    for e in dead {
        commands.entity(e).sim_despawn();
    }
}

// ---------------------------------------------------------------------
// Lyrmristu sphere and Vezlagari bulkhead
// ---------------------------------------------------------------------

type ShotQ<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Projectile,
        &'static Position,
        Option<&'static LinearVelocity>,
        Option<&'static ShotArmour>,
        Option<&'static ColliderAabb>,
    ),
    (Without<Ship>, Without<B10Sphere>, Without<B10Bulkhead>),
>;

#[derive(Clone, Copy)]
struct ShotI {
    e: Entity,
    slot: usize,
    pos: Vec2,
    vel: Vec2,
    r: f32,
    damage: i32,
    armour: i32,
    alive: bool,
}

fn shot_list(shots: &ShotQ, ships: &[ShipInfo]) -> Vec<ShotI> {
    let mut v: Vec<ShotI> = shots
        .iter()
        .filter(|(_, p, ..)| p.lifetime > 0.0)
        .map(|(e, p, pos, vel, armour, aabb)| ShotI {
            e,
            slot: ships.iter().find(|s| s.e == p.owner).map_or(usize::MAX, |s| s.slot),
            pos: pos.0,
            vel: vel.map_or(Vec2::ZERO, |v| v.0),
            r: aabb.map_or(5.0, |a| {
                let h = a.size() * 0.5;
                ((h.x + h.y) * 0.5).max(2.0)
            }),
            damage: p.damage.max(0),
            armour: armour.map_or(crate::ship::DEFAULT_SHOT_ARMOUR, |a| a.0),
            alive: true,
        })
        .collect();
    v.sort_by_key(|s| s.e.to_bits());
    v
}

fn kill_shot(commands: &mut Commands, assets: &AssetServer, s: &mut ShotI) {
    s.alive = false;
    crate::ship::spawn_asteroid_explosion(commands, assets, s.pos, 7.0);
    commands.entity(s.e).sim_despawn();
}

/// Does a circle (`c`, `r`) touch the ring (inner `LYRWA_RING_IN`, outer
/// `out`) centred at `o`?
fn ring_touch(o: Vec2, out: f32, c: Vec2, r: f32) -> bool {
    let d = md(o, c).length();
    d + r >= LYRWA_RING_IN && d - r <= out
}

/// Distance from a bulkhead's nearest cell to `p` (minus the cell radius).
fn bulkhead_dist(frame: usize, at: Vec2, rot: &Rotation, p: Vec2) -> f32 {
    let rel = md(at, p);
    if rel.length() > 80.0 {
        return f32::MAX;
    }
    let (rt, up) = (right(rot), fwd(rot));
    VEZBA_CELLS[frame]
        .iter()
        .map(|&(x, y)| (rt * x as f32 + up * y as f32 - rel).length())
        .fold(f32::MAX, f32::min)
        - VEZBA_CELL_R
}

/// Whether the swept shot `a`→`b` (world, `b` = now) crosses a cell.
fn bulkhead_swept(frame: usize, at: Vec2, rot: &Rotation, a: Vec2, b: Vec2, r: f32) -> bool {
    let rb = md(at, b);
    if rb.length() > 80.0 + (b - a).length() {
        return false;
    }
    let ra = rb - (b - a);
    let (rt, up) = (right(rot), fwd(rot));
    VEZBA_CELLS[frame]
        .iter()
        .any(|&(x, y)| seg_dist(ra, rb, rt * x as f32 + up * y as f32) <= VEZBA_CELL_R + r)
}

/// The sphere and the bulkhead: follow the hull, resolve contacts, and
/// the sphere's damage soak. Runs before `handle_projectile_hits`, so a
/// shot stopped here never reaches the hull.
#[allow(clippy::type_complexity)]
fn tick_b10_guards(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: InfoQ,
    mut ships: Query<(&Position, &Rotation, &mut LinearVelocity, Option<&mut OverspeedAllowance>), With<Ship>>,
    mut spheres: Query<
        (Entity, &mut B10Sphere, &mut Position, &mut LinearVelocity, Option<&mut TwlHittable>, Has<TwlDestroyed>),
        (Without<Ship>, Without<B10Bulkhead>, Without<Projectile>),
    >,
    mut bulkheads: Query<
        (Entity, &mut B10Bulkhead, &mut Position, &mut Rotation, &mut LinearVelocity),
        (Without<Ship>, Without<B10Sphere>, Without<Projectile>),
    >,
    shots: ShotQ,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>, Without<B10Sphere>, Without<B10Bulkhead>)>,
    planets: Query<(&Position, &Planet), (Without<Ship>, Without<Projectile>, Without<B10Sphere>, Without<B10Bulkhead>)>,
    mut crews: CrewQ,
) {
    let dt = time.delta_secs();
    if spheres.is_empty() && bulkheads.is_empty() {
        return;
    }
    let infos = gather(&info);
    let mut shot_l = shot_list(&shots, &infos);
    let mut rock_l: Vec<(Entity, Vec2, f32, bool)> = rocks.iter().map(|(e, p, a)| (e, p.0, a.radius, true)).collect();
    rock_l.sort_by_key(|r| r.0.to_bits());
    let mut planet_l: Vec<(Vec2, f32)> = planets.iter().map(|(p, pl)| (p.0, pl.radius)).collect();
    planet_l.sort_by_key(|p| crate::rng::pos_key(p.0));

    // ---- Lyrmristu spheres ----
    let mut order: Vec<Entity> = spheres.iter().map(|(e, ..)| e).collect();
    order.sort_by_key(|e| e.to_bits());
    for se in order {
        let Ok((_, mut sp, mut p, mut v, hit, destroyed)) = spheres.get_mut(se) else { continue };
        let Some(me) = infos.iter().find(|i| i.e == sp.owner).copied() else {
            commands.entity(se).sim_despawn();
            continue;
        };
        if ship_dead(&crews, me.e) {
            commands.entity(se).sim_despawn();
            continue;
        }
        let Ok((sp_pos, _, sv, _)) = ships.get(me.e) else { continue };
        p.0 = sp_pos.0;
        v.0 = sv.0;
        // Lasers (`LaserWorld`) take armour off the hittable.
        if let Some(h) = hit.as_ref() {
            if h.armour < sp.hit_seen {
                sp.armour -= sp.hit_seen - h.armour;
                sp.damage = sp.damage.min(sp.armour);
            }
        }
        if destroyed {
            sp.armour = 0;
            sp.damage = 0;
        }
        // `LyrmristuWarDestroyer::handle_damage`: crew the hull lost since
        // last tick comes off the sphere's armour first.
        if let Ok((mut c, _)) = crews.get_mut(me.e) {
            let lost = sp.owner_crew - c.current;
            if lost > 0 && sp.armour > 0 {
                let soak = lost.min(sp.armour);
                c.current = (c.current + soak).min(c.max);
                sp.armour -= soak;
                sp.damage = if sp.armour > 0 { sp.armour } else { 0 };
            }
        }
        let n = tw_frames(&mut sp.acc, dt);
        for _ in 0..n {
            if sp.damage < 1 {
                break;
            }
            let out = lyrwa_ring_out(sp.damage);
            // Enemy ships touching the ring take its full damage
            // (`Shot::inflict_damage`); one with less crew than that
            // only costs the sphere what it had.
            for t in infos.iter().filter(|t| crate::ship::hostile(t.slot, me.slot)) {
                if !ring_touch(p.0, out, t.pos, t.radius) {
                    continue;
                }
                let Ok((mut c, sh)) = crews.get_mut(t.e) else { continue };
                if c.current <= 0 {
                    continue;
                }
                let before = c.current;
                let strength = sp.damage;
                hurt(&mut c, sh, strength);
                if before < strength {
                    sp.damage = strength - before;
                    sp.armour = sp.damage;
                }
            }
            // Enemy shots: the sphere strips their armour (and that much of
            // their damage), they hit it with what's left, and die.
            for s in shot_l.iter_mut().filter(|s| s.alive && crate::ship::hostile(s.slot, me.slot)) {
                if sp.damage < 1 || !ring_touch(p.0, out, s.pos, s.r) {
                    continue;
                }
                let stripped = s.armour.min(sp.damage);
                let left = (s.damage - stripped).max(0);
                sp.armour -= left;
                sp.damage = sp.damage.min(sp.armour.max(0));
                kill_shot(&mut commands, &assets, s);
            }
            // Asteroids break, costing one point.
            for r in rock_l.iter_mut().filter(|r| r.3) {
                if sp.damage >= 1 && ring_touch(p.0, out, r.1, r.2) {
                    r.3 = false;
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, r.1, r.2);
                    commands.entity(r.0).sim_despawn();
                    if sp.damage > 1 {
                        sp.damage -= 1;
                        sp.armour = sp.damage;
                    }
                }
            }
            // Planets: `die()` revives it, but `damage(other, 0, 1)` costs 1.
            for (pp, pr) in &planet_l {
                if ring_touch(p.0, out, *pp, *pr) {
                    sp.armour -= 1;
                    sp.damage = sp.damage.min(sp.armour.max(0));
                }
            }
        }
        if let Ok((c, _)) = crews.get(me.e) {
            sp.owner_crew = c.current;
        }
        if sp.damage < 1 || sp.armour < 1 {
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, p.0, 20.0);
            commands.entity(se).sim_despawn();
            continue;
        }
        if let Some(mut h) = hit {
            h.armour = sp.armour;
            h.radius = lyrwa_ring_out(sp.damage);
            sp.hit_seen = sp.armour;
        }
    }

    // ---- Vezlagari bulkheads ----
    let mut order: Vec<Entity> = bulkheads.iter().map(|(e, ..)| e).collect();
    order.sort_by_key(|e| e.to_bits());
    let mut bumps: Vec<(Entity, Vec2)> = Vec::new();
    for be in order {
        let Ok((_, mut b, mut p, mut r, mut v)) = bulkheads.get_mut(be) else { continue };
        let Some(me) = infos.iter().find(|i| i.e == b.owner).copied() else {
            commands.entity(be).sim_despawn();
            continue;
        };
        if ship_dead(&crews, me.e) {
            commands.entity(be).sim_despawn();
            continue;
        }
        let Ok((sp_pos, sp_rot, sv, _)) = ships.get(me.e) else { continue };
        p.0 = sp_pos.0;
        *r = *sp_rot;
        v.0 = sv.0;
        let rot = *sp_rot;
        // Enemy shots that crossed the bulkhead this tick stop on it
        // (`isblockingweapons`) and add their damage to `damageAbsorbed`.
        for s in shot_l.iter_mut().filter(|s| s.alive && crate::ship::hostile(s.slot, me.slot)) {
            // Swept in the bulkhead's frame (it moved with the hull).
            let a = s.pos - (s.vel - sv.0) * dt;
            if bulkhead_swept(b.frame(), p.0, &rot, a, s.pos, s.r) {
                b.absorbed += s.damage as f32;
                kill_shot(&mut commands, &assets, s);
            }
        }
        // Ships (and planets) touching it are pushed apart, once per frame.
        let n = tw_frames(&mut b.acc, dt);
        let mut lost = false;
        for _ in 0..n {
            for t in infos.iter().filter(|t| crate::ship::hostile(t.slot, me.slot)) {
                if bulkhead_dist(b.frame(), p.0, &rot, t.pos) > t.radius {
                    continue;
                }
                let dir = md(p.0, t.pos).normalize_or_zero();
                if t.mass > 0.0 {
                    bumps.push((t.e, dir * (VEZBA_REPULSE / t.mass * 1000.0)));
                }
                if me.mass > 0.0 {
                    bumps.push((me.e, -dir * (VEZBA_REPULSE / me.mass * 1000.0)));
                }
            }
            for (pp, pr) in &planet_l {
                if bulkhead_dist(b.frame(), p.0, &rot, *pp) > *pr {
                    continue;
                }
                if me.mass > 0.0 {
                    let dir = md(p.0, *pp).normalize_or_zero();
                    bumps.push((me.e, -dir * (VEZBA_REPULSE / me.mass * 1000.0)));
                }
                // Mass 0: `Planet::inflict_damage` calls `die()`, which
                // removes the bulkhead for good.
                lost = true;
            }
            if lost {
                break;
            }
        }
        if lost {
            commands.entity(be).sim_despawn();
        }
    }
    for (e, dv) in bumps {
        let Ok((_, _, mut v, allow)) = ships.get_mut(e) else { continue };
        v.0 = tw_accel(v.0, dv, TW_MAX_SPEED);
        let cap = info.get(e).map_or(0.0, |(_, s, ..)| s.stats.speed_max * VEL);
        let sp = v.0.length();
        allow_overspeed(&mut commands, e, allow, sp, cap);
    }
}

// ---------------------------------------------------------------------
// Visuals
// ---------------------------------------------------------------------

#[allow(clippy::type_complexity)]
fn animate_b10(
    assets: Res<AssetServer>,
    mut hulls: Query<(&ShipClass, &B10State, &mut Sprite), (Without<B10Koa>, Without<B10Sphere>, Without<B10Bulkhead>)>,
    mut koas: Query<(&B10Koa, &mut Sprite), (Without<B10State>, Without<B10Sphere>, Without<B10Bulkhead>)>,
    mut spheres: Query<(&B10Sphere, &mut Sprite), (Without<B10State>, Without<B10Koa>, Without<B10Bulkhead>)>,
    mut bulkheads: Query<(&B10Bulkhead, &mut Sprite), (Without<B10State>, Without<B10Koa>, Without<B10Sphere>)>,
    mut cache: Local<Vec<Handle<Image>>>,
) {
    if cache.is_empty() {
        // 0: koapa turbo hull, 1..2: koapa missile unlit / lit,
        // 3..18: lyrwa rings, 19..34: vezba bulkheads.
        cache.push(assets.load(sprite_path("koapa", "ship_s02")));
        cache.push(assets.load(sprite_path("koapa", "shot_a01")));
        cache.push(assets.load(sprite_path("koapa", "shot_a02")));
        for i in 0..16 {
            cache.push(assets.load(sprite_path("lyrwa", &format!("shot_c{i:02}"))));
        }
        for i in 1..=16 {
            cache.push(assets.load(sprite_path("vezba", &format!("shot_e{i:02}"))));
        }
    }
    for (class, st, mut s) in &mut hulls {
        // `sprite_index + 64` while the turbo is on (`ship_s02`).
        if *class == ShipClass::Koapa && st.turbo && s.image != cache[0] {
            s.image = cache[0].clone();
        }
    }
    for (k, mut s) in &mut koas {
        let h = &cache[if k.phase == 1 { 2 } else { 1 }];
        if s.image != *h {
            s.image = h.clone();
        }
    }
    for (sp, mut s) in &mut spheres {
        let h = &cache[3 + lyrwa_index(sp.damage)];
        if s.image != *h {
            s.image = h.clone();
        }
    }
    for (b, mut s) in &mut bulkheads {
        let h = &cache[19 + b.frame()];
        if s.image != *h {
            s.image = h.clone();
        }
    }
}

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                tick_b10.before(crate::ship::handle_projectile_hits),
                koapa_move.after(crate::ship::apply_player_input).after(tick_b10),
                tick_b10_shots.after(tick_b10).before(crate::ship::handle_projectile_hits),
                tick_b10_guards.after(tick_b10_shots).before(crate::ship::handle_projectile_hits),
            )
                .run_if(crate::netcode::role_is_authoritative)
                .in_set(super::TwlSimSet),
        )
        .add_systems(Update, animate_b10.after(crate::ship::swap_rotation_frame));
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B10State>()
        .rollback_component::<B10Ram>()
        .rollback_component::<B10Course>()
        .rollback_component::<B10Koa>()
        .rollback_component::<B10Sphere>()
        .rollback_component::<B10Bulkhead>();
}
