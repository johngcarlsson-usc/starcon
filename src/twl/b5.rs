//! TW-Light ports, batch b5: mekpi, moisp, narlu, nisha, oliha, ostdi, ostor, panav, phepa, plala, qlore.
//! Ported from `reference/tw-light/src/ships/shp<code>.cpp` + `.ini`.
//!
//! Meknik Pincer (mekpi), Moian Speeder (moisp), Narool Lurker (narlu),
//! Nissk Harasser (nisha), Olidandee Habitat (oliha), Ostok Displacer
//! (ostdi), Ostok Orion (ostor), PanCoh Avian (panav), Phedar Patrol Ship
//! (phepa), Planet Lander (plala) and Qlon Redeemer (qlore).
//!
//! Unit conversions follow `mhelpers.cpp` (see `crate::sc3`): velocity
//! ×9.6, range ×40, rates (f+1)·50 ms, `scale_acceleration(a, h)` =
//! a·192/(1+h) u/s². One TW pixel is one world unit, so a TW velocity in
//! px/ms is ×1000 u/s. TW angles grow clockwise on screen; ours grow
//! counter-clockwise, so a TW "angle + a" becomes a turn by −a here.
//! Contact effects that the original evaluates once per TW game frame
//! (25 ms) run on a 25 ms accumulator so their rates match.
//!
//! Netplay: all state lives in rollback-registered components; random
//! draws use `SimRand` keyed on entity state; anything that touches
//! another entity is either commutative (integer crew changes) or
//! collected and applied in an order derived from component state.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use avian2d::prelude::*;
use bevy::prelude::*;

use crate::ability::ShipAbilities;
use crate::input;
use crate::rng::{salt, ship_key, SimRand};
use crate::rollback::SimDespawnExt;
use crate::ship::{
    Asteroid, Battery, Crew, InertialessDrive, Invisible, Limpet, OverspeedAllowance, Planet, Projectile,
    ShieldActive, Ship, ShipClass, ShipPhysicsDerived, SC2_RANGE_SCALE, SC2_VEL_SCALE,
};

pub const CLASSES: &[ShipClass] = &[
    ShipClass::Mekpi,
    ShipClass::Moisp,
    ShipClass::Narlu,
    ShipClass::Nisha,
    ShipClass::Oliha,
    ShipClass::Ostdi,
    ShipClass::Ostor,
    ShipClass::Panav,
    ShipClass::Phepa,
    ShipClass::Plala,
    ShipClass::Qlore,
];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW game frame (TicRate 40).
const TW_FRAME: f32 = 0.025;
/// `scale_acceleration(a, 0)` per unit of `a`, in u/s².
const ACC: f32 = 0.48 / 0.05 / 0.05;

fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    let r = match class {
        ShipClass::Mekpi => 28.0,
        ShipClass::Moisp => 18.0,
        ShipClass::Narlu => 34.0,
        ShipClass::Nisha => 14.0,
        ShipClass::Oliha => 24.0,
        ShipClass::Ostdi => 24.0,
        ShipClass::Ostor => 26.0,
        ShipClass::Panav => 22.0,
        ShipClass::Phepa => 16.0,
        ShipClass::Plala => 6.0,
        ShipClass::Qlore => 9.0,
        _ => return None,
    };
    Some(r)
}

pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    // Every ship here is driven by this module's own systems.
    None
}

/// narlu and ostdi ship 64 frames as `ship_s01..s64`, which the default
/// naming already covers; the rest are single-image ships handled by the
/// shared single-sprite support.
pub fn rotation_frame_filename(_class: ShipClass, _frame: usize) -> Option<String> {
    None
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    let mut st = B5State::default();
    match class {
        ShipClass::Nisha => {
            ec.insert(B5Look { alt: assets.load(sprite_path("nisha", "ship_s02_bmp")), on: false });
        }
        ShipClass::Oliha => {
            // Arms at rest: left flared +45°, right −45° (see `tick_oliha`).
            st.value = FRAC_PI_4;
            st.value2 = -FRAC_PI_4;
            ec.with_children(|c| {
                c.spawn((
                    OlihaRightArm,
                    Sprite {
                        image: assets.load(sprite_path("oliha", "ship_s02")),
                        custom_size: Some(Vec2::splat(80.0)),
                        ..default()
                    },
                    Transform::from_xyz(0.0, 0.0, 0.01),
                ));
            });
        }
        // `PlanetLander::calculate`: no thrust → dead stop; external
        // accelerations (gravity whips) are rejected.
        ShipClass::Plala => {
            ec.insert(InertialessDrive);
        }
        _ => {}
    }
    ec.insert(st);
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// A short-lived line drawn by `draw_b5` (lasers).
#[derive(Debug, Clone)]
pub struct LineFx {
    pub a: Vec2,
    pub b: Vec2,
    pub life: f32,
    pub color: [f32; 3],
}

/// Per-ship state for every class in this batch. Generic slots are
/// documented at the systems that use them.
#[derive(Component, Debug, Default, Clone)]
pub struct B5State {
    pub weapon_cd: f32,
    /// `weapon_cd` as last seen by `ship::recharge_reset_on_fire`; a rise
    /// since then means the weapon fired.
    pub cd_seen: f32,
    pub special_cd: f32,
    pub timer_a: f32,
    pub count: u32,
    pub flag: bool,
    pub prev_special: bool,
    pub init: bool,
    pub batt_lock: i32,
    pub last_crew: i32,
    pub value: f32,
    pub value2: f32,
    pub base_speed: f32,
    pub base_omega: f32,
    pub base_recharge: f32,
    pub ent: Option<Entity>,
    pub saws: [Option<Entity>; 3],
    pub fx: Vec<LineFx>,
}

/// Shots whose sprite turns to face their velocity.
#[derive(Component, Debug, Clone, Copy)]
pub struct B5Face;

/// Visual: looping frame animation driven by `animate_b5`.
#[derive(Component, Debug, Clone)]
pub struct B5Anim {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub age: f32,
}

/// One-shot animation spawned by the simulation (explosions, smoke);
/// aged and despawned in the simulation, drawn by `animate_b5`.
#[derive(Component, Debug, Clone)]
pub struct B5Fx {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub age: f32,
    pub at: Vec2,
    pub follow: Option<Entity>,
}

/// Visual: single-image alternate hull (Nissk inertialess form).
#[derive(Component, Debug, Clone)]
pub struct B5Look {
    pub alt: Handle<Image>,
    pub on: bool,
}

/// Visual: Olidandee right arm (child sprite of the ship).
#[derive(Component, Debug, Clone)]
pub struct OlihaRightArm;

/// Meknik chainsaw (`MeknikChainsaw`): orbits the ship while the special
/// is held, grinding 1 damage per 20 ms of contact and blocking shots.
#[derive(Component, Debug, Clone)]
pub struct MekSaw {
    pub owner: Entity,
    pub slot: usize,
    pub idx: usize,
    pub dist: f32,
    pub inflict: f32,
}

/// Moian speed missile (`SpeedMissile`): homes, then latches onto
/// whatever it touches and drops speed blobs in its wake.
#[derive(Component, Debug, Clone)]
pub struct MoispMissile {
    pub owner: Entity,
    pub slot: usize,
    pub target: Option<Entity>,
    pub life: f32,
    pub releaser: Option<Entity>,
    pub trelease: f32,
    pub next_release: f32,
    pub n: u32,
}

/// Moian speed blob (`SpeedBlob`): boosts the Speeder while it is near.
#[derive(Component, Debug, Clone)]
pub struct MoispBlob {
    pub owner: Entity,
    pub life: f32,
    pub dv: Vec2,
}

/// Narool poison gas cloud (on a `Projectile`).
#[derive(Component, Debug, Clone)]
pub struct NarluGas;

/// Narool poison on a victim ship (`NaroolPoison`).
#[derive(Component, Debug, Clone)]
pub struct NarluPoison {
    pub remaining: f32,
    pub acc: f32,
}

/// Olidandee habitat (`OlidandeeHabitat`).
#[derive(Component, Debug, Clone)]
pub struct Habitat {
    pub owner: Entity,
    pub slot: usize,
    pub armour: f32,
    pub batt: f32,
    pub t_c: f32,
    pub t_l: f32,
    pub contact: f32,
    pub dockable: bool,
    pub fx: Vec<LineFx>,
}

/// Ostok Orion missile (`OstokOrionMissile`).
#[derive(Component, Debug, Clone)]
pub struct OrionMissile {
    pub side: f32,
    pub launch_dir: Vec2,
    pub facing: Vec2,
    pub phase: u8,
    pub t: f32,
    pub rot_t: f32,
    pub smoke: f32,
}

/// Ostok Orion warhead (`OstokOrionWarhead`).
#[derive(Component, Debug, Clone)]
pub struct OrionBomb {
    pub owner: Entity,
    pub slot: usize,
    pub armour: i32,
    pub spin: f32,
}

/// PanCoh crystal (`PanCohCrystal`): bounces off what it hits.
#[derive(Component, Debug, Clone)]
pub struct PanavCrystal {
    pub owner: Entity,
    pub slot: usize,
    pub life: f32,
}

/// PanCoh feather (`PanCohFeather`): a pendulum-swinging mine.
#[derive(Component, Debug, Clone)]
pub struct PanavFeather {
    pub angle0: f32,
    pub alpha: f32,
    pub dalpha: f32,
}

/// Phedar crew pod (`CrewPodPP`).
#[derive(Component, Debug, Clone)]
pub struct PhepaPod {
    pub mother: Entity,
    pub life: f32,
}

/// Qlon limpet, steered by the Redeemer's heading.
#[derive(Component, Debug, Clone)]
pub struct QloreLimpet {
    pub owner: Entity,
}

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

fn sprite_path(code: &str, name: &str) -> String {
    format!("ships/{code}/sprites/{name}.png")
}
fn frames(assets: &AssetServer, code: &str, names: impl Iterator<Item = String>) -> Vec<Handle<Image>> {
    names.map(|n| assets.load(sprite_path(code, &n))).collect()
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
fn local_dir(rot: &Rotation, d: Vec2) -> Vec2 {
    right(rot) * d.x + fwd(rot) * d.y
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

/// Let a ship keep a speed above its cap (TW velocity changes that
/// ignore `speed_max`).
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

/// Direction to fire a shot of `speed` (plus `inherit`) so it meets a
/// target moving at `tvel` (TW `intercept_angle2`).
fn lead_dir(from: Vec2, inherit: Vec2, speed: f32, tpos: Vec2, tvel: Vec2) -> Option<Vec2> {
    let r = md(from, tpos);
    let w = tvel - inherit;
    let a = w.length_squared() - speed * speed;
    let b = 2.0 * r.dot(w);
    let c = r.length_squared();
    let t = if a.abs() < 1e-6 {
        if b.abs() < 1e-6 {
            return None;
        }
        -c / b
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc < 0.0 {
            return None;
        }
        let s = disc.sqrt();
        let t1 = (-b - s) / (2.0 * a);
        let t2 = (-b + s) / (2.0 * a);
        let lo = t1.min(t2);
        let hi = t1.max(t2);
        if lo > 0.0 {
            lo
        } else {
            hi
        }
    };
    if t <= 0.0 {
        return None;
    }
    let aim = r + w * t;
    (aim.length_squared() > 1e-6).then(|| aim.normalize())
}

/// Spawn a sprite projectile (`size` is the drawn sprite size).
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
    size: Vec2,
) -> Entity {
    let dir = dir.normalize_or_zero();
    commands
        .spawn((
            Projectile { owner, damage, lifetime: life },
            B5Face,
            Sprite { image: assets.load(sprite), custom_size: Some(size), ..default() },
            Transform::from_translation(at.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle((size.max_element() * 0.35).max(3.0)),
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

/// Spawn a non-projectile body (moved by its own system, no collider:
/// contacts are resolved by distance in this module).
fn body(commands: &mut Commands, image: Handle<Image>, size: f32, at: Vec2, rot: Rotation, vel: Vec2, z: f32) -> Entity {
    commands
        .spawn((
            Sprite { image, custom_size: Some(Vec2::splat(size)), ..default() },
            Transform::from_translation(at.extend(z)),
            RigidBody::Kinematic,
            Position(at),
            rot,
            LinearVelocity(vel),
            AngularVelocity::ZERO,
        ))
        .id()
}

fn spawn_fx(commands: &mut Commands, frames: Vec<Handle<Image>>, frame_s: f32, at: Vec2, follow: Option<Entity>, size: f32) {
    commands.spawn((
        Sprite { image: frames.first().cloned().unwrap_or_default(), custom_size: Some(Vec2::splat(size)), ..default() },
        B5Fx { frames, frame_s, age: 0.0, at, follow },
        Transform::from_translation(at.extend(0.7)),
    ));
}

#[derive(Clone, Copy)]
struct ShipInfo {
    e: Entity,
    slot: usize,
    pos: Vec2,
    vel: Vec2,
    radius: f32,
    invisible: bool,
}

type ShipInfoQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Ship, &'static Position, &'static LinearVelocity, &'static ShipClass, Has<Invisible>),
>;

fn gather(q: &ShipInfoQuery) -> Vec<ShipInfo> {
    let mut v: Vec<ShipInfo> = q
        .iter()
        .map(|(e, s, p, v, c, inv)| ShipInfo {
            e,
            slot: s.player_slot,
            pos: p.0,
            vel: v.0,
            radius: crate::ship::physics_spec(*c).collider_radius,
            invisible: inv,
        })
        .collect();
    v.sort_by_key(|s| (s.slot, bits(s.pos)));
    v
}

fn pick_target(ships: &[ShipInfo], me: &Ship, my_pos: Vec2) -> Option<ShipInfo> {
    if let Some(t) = me.target {
        if let Some(s) = ships.iter().find(|s| s.e == t && !s.invisible) {
            return Some(*s);
        }
    }
    nearest_enemy(ships, me.player_slot, my_pos, f32::INFINITY)
}

fn nearest_enemy(ships: &[ShipInfo], slot: usize, from: Vec2, within: f32) -> Option<ShipInfo> {
    let mut best: Option<(ShipInfo, f32)> = None;
    for s in ships {
        if s.slot == slot || s.invisible {
            continue;
        }
        let d = md(from, s.pos).length();
        if d < within && best.map_or(true, |(_, bd)| d < bd) {
            best = Some((*s, d));
        }
    }
    best.map(|(s, _)| s)
}

fn hurt(crew: &mut Crew, shield: Option<&ShieldActive>, dmg: i32) {
    let f = shield.map_or(1.0, |s| s.damage_factor);
    let d = ((dmg as f32) * f).round() as i32;
    crew.current = (crew.current - d.max(0)).max(0);
}

fn gate(held: bool, cd: f32, batt: &Battery, drain: i32) -> bool {
    held && cd <= 0.0 && batt.current >= drain
}

fn tick_cds(st: &mut B5State, dt: f32) {
    if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
    if st.special_cd > 0.0 { st.special_cd -= dt; }
}

/// (entity, owner slot, position, damage), sorted by position.
fn shot_list(shots: &Query<(Entity, &Projectile, &Position), Without<Ship>>, owners: &Query<&Ship>) -> Vec<(Entity, usize, Vec2, i32)> {
    let mut v: Vec<(Entity, usize, Vec2, i32)> = shots
        .iter()
        .map(|(e, p, sp)| (e, owners.get(p.owner).map(|o| o.player_slot).unwrap_or(usize::MAX), sp.0, p.damage))
        .collect();
    v.sort_by_key(|s| bits(s.2));
    v
}

fn rock_list(rocks: &Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>) -> Vec<(Entity, Vec2, f32)> {
    let mut v: Vec<(Entity, Vec2, f32)> = rocks.iter().map(|(e, p, a)| (e, p.0, a.radius)).collect();
    v.sort_by_key(|r| bits(r.1));
    v
}

#[derive(Clone, Copy, PartialEq)]
enum LaserHit {
    Ship(usize),
    Shot(usize),
    Rock(usize),
}

/// First enemy ship / enemy shot / asteroid along a laser.
fn laser_trace(
    origin: Vec2,
    dir: Vec2,
    range: f32,
    slot: usize,
    ships: &[ShipInfo],
    shots: &[(Entity, usize, Vec2, i32)],
    rocks: &[(Entity, Vec2, f32)],
) -> (f32, Option<LaserHit>) {
    let mut best: Option<(f32, LaserHit)> = None;
    let mut consider = |d: f32, h: LaserHit| {
        if best.map_or(true, |b| d < b.0) {
            best = Some((d, h));
        }
    };
    for (i, t) in ships.iter().enumerate() {
        if t.slot != slot {
            if let Some(d) = ray_circle(origin, dir, range, t.pos, t.radius) {
                consider(d, LaserHit::Ship(i));
            }
        }
    }
    for (i, (_, sl, sp, _)) in shots.iter().enumerate() {
        if *sl != slot {
            if let Some(d) = ray_circle(origin, dir, range, *sp, 5.0) {
                consider(d, LaserHit::Shot(i));
            }
        }
    }
    for (i, (_, rp, rr)) in rocks.iter().enumerate() {
        if let Some(d) = ray_circle(origin, dir, range, *rp, *rr) {
            consider(d, LaserHit::Rock(i));
        }
    }
    match best {
        Some((d, h)) => (d, Some(h)),
        None => (range, None),
    }
}

/// Palette colours used by the TW lasers here.
const COL_MEKPI: [f32; 3] = [0.5, 0.0, 0.25];
const COL_PAL9: [f32; 3] = [0.33, 0.33, 1.0];
const COL_PAL15: [f32; 3] = [1.0, 1.0, 1.0];

// ---------------------------------------------------------------------
// Meknik Pincer
// ---------------------------------------------------------------------

/// Fire: a fan of five lasers (1 damage each; the centre one reaches 360,
/// the outer ones less). Special (hold): three chainsaws spin out around
/// the hull, grinding anything they touch and blocking shots. Destroying
/// an asteroid flings a rock astern and kicks the Pincer forward.
/// `B5State`: `saws` = the chainsaws, `value` = saw angle (TW, clockwise),
/// `count` = asteroids destroyed but not yet answered with a rock.
#[allow(clippy::type_complexity)]
fn tick_mekpi(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    saws: Query<&MekSaw>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(
            Entity,
            &Ship,
            &ShipClass,
            &Position,
            &Rotation,
            &mut LinearVelocity,
            &ShipPhysicsDerived,
            Option<&mut OverspeedAllowance>,
            &mut B5State,
            &mut Battery,
        )>,
    )>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let shots = shot_list(&shots, &owners);
    let rocks = rock_list(&rocks);
    let mut gone: Vec<Entity> = Vec::new();
    for (e, ship, class, pos, rot, mut vel, derived, allow, mut st, mut batt) in &mut set.p1() {
        if *class != ShipClass::Mekpi {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            for i in -2i32..=2 {
                let da = i as f32 * 0.125 * PI;
                let origin = local(pos.0, rot, Vec2::new(50.0 * da.sin(), 5.0 + 50.0 * da.cos()));
                let dir = turn(fwd(rot), -da);
                let range = 9.0 * RANGE / (1.0 + i.abs() as f32);
                let (len, hit) = laser_trace(origin, dir, range, slot, &ships, &shots, &rocks);
                st.fx.push(LineFx { a: origin, b: origin + dir * len, life: frames_s(s.weapon_rate as f32), color: COL_MEKPI });
                match hit {
                    Some(LaserHit::Ship(k)) => {
                        if let Ok((mut c, sh)) = crews.get_mut(ships[k].e) {
                            hurt(&mut c, sh, 1);
                        }
                    }
                    Some(LaserHit::Shot(k)) => {
                        if !gone.contains(&shots[k].0) {
                            gone.push(shots[k].0);
                            commands.entity(shots[k].0).sim_despawn();
                        }
                    }
                    Some(LaserHit::Rock(k)) => {
                        if !gone.contains(&rocks[k].0) {
                            gone.push(rocks[k].0);
                            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, rocks[k].1, 24.0);
                            commands.entity(rocks[k].0).sim_despawn();
                            // `LaserInform` → `getinformed(1, asteroid)`.
                            st.count += 1;
                        }
                    }
                    None => {}
                }
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        // Rock quirk (`MeknikPincer::getinformed`).
        let mut allow = allow;
        while st.count > 0 {
            st.count -= 1;
            let speed = 50.0 * VEL;
            shot(
                &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, -41.0)), -fwd(rot), vel.0, speed, 2, 30.0 * RANGE / speed,
                sprite_path("mekpi", "shot_a01"), Vec2::splat(30.0),
            );
            if vel.0.length() < derived.speed_max {
                vel.0 += fwd(rot) * speed;
                let sp = vel.0.length();
                allow_overspeed(&mut commands, e, allow.take(), sp, derived.speed_max);
            }
        }
        // Chainsaws.
        for slot_saw in st.saws.iter_mut() {
            if slot_saw.is_some_and(|se| saws.get(se).is_err()) {
                *slot_saw = None;
            }
        }
        let held = inputs.pressed(slot, input::INPUT_SPECIAL);
        if held
            && st.special_cd <= 0.0
            && batt.current >= s.special_drain
            && (st.saws[0].is_some() || batt.current >= 4)
        {
            for idx in 0..3 {
                if st.saws[idx].is_none() {
                    let se = body(
                        &mut commands,
                        assets.load(sprite_path("mekpi", "shot_s01")),
                        48.0,
                        pos.0,
                        Rotation::default(),
                        Vec2::ZERO,
                        0.45,
                    );
                    commands.entity(se).insert((
                        MekSaw { owner: e, slot, idx, dist: 30.0, inflict: 0.0 },
                        B5Anim { frames: frames(&assets, "mekpi", (1..=3).map(|i| format!("shot_s{:02}", i))), frame_s: 0.2, age: 0.0 },
                    ));
                    st.saws[idx] = Some(se);
                }
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.saws.iter().any(|s| s.is_some()) {
            st.value += TAU * dt / 1.5;
            if st.value > PI {
                st.value -= TAU;
            }
        }
    }
}

/// Position the chainsaws, grind what they touch, block enemy shots.
#[allow(clippy::type_complexity)]
fn tick_mek_saws(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    mut states: Query<&mut B5State>,
    mut saws: Query<(Entity, &mut MekSaw, &mut Position, &mut Rotation), (Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shots = shot_list(&shots, &owners);
    let rocks = rock_list(&rocks);
    const SAW_R: f32 = 18.0;
    let mut list: Vec<(usize, usize, Entity)> = saws.iter().map(|(e, s, ..)| (s.slot, s.idx, e)).collect();
    list.sort_by_key(|l| (l.0, l.1));
    let mut gone: Vec<Entity> = Vec::new();
    for (_, _, se) in list {
        let Ok((_, mut saw, mut sp, mut srot)) = saws.get_mut(se) else { continue };
        let Some(me) = ships.iter().find(|s| s.e == saw.owner).copied() else {
            commands.entity(se).sim_despawn();
            continue;
        };
        if !inputs.pressed(saw.slot, input::INPUT_SPECIAL) {
            commands.entity(se).sim_despawn();
            continue;
        }
        let Ok(mut ost) = states.get_mut(saw.owner) else { continue };
        let a_tw = ost.value + saw.idx as f32 * TAU / 3.0;
        // Starcon angle of the saw's facing; it sits 90° clockwise of it.
        let beta = -a_tw;
        saw.dist = (saw.dist + 30.0 * dt).min(60.0);
        sp.0 = me.pos + Vec2::from_angle(beta - FRAC_PI_2) * saw.dist;
        *srot = rotation_for(Vec2::from_angle(beta));
        let mut hit_any = false;
        let my_slot = saw.slot;
        for t in ships.iter().filter(|t| t.slot != my_slot) {
            if md(sp.0, t.pos).length() < SAW_R + t.radius {
                hit_any = true;
                saw.inflict += dt;
                while saw.inflict > 0.02 {
                    saw.inflict -= 0.02;
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, 1);
                    }
                }
            }
        }
        for (re, rp, rr) in &rocks {
            if !gone.contains(re) && md(sp.0, *rp).length() < SAW_R + rr {
                hit_any = true;
                gone.push(*re);
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, *rp, 24.0);
                commands.entity(*re).sim_despawn();
                ost.count += 1;
            }
        }
        let _ = hit_any;
        for (she, sl, shp, _) in &shots {
            if *sl != saw.slot && !gone.contains(she) && md(sp.0, *shp).length() < SAW_R + 5.0 {
                gone.push(*she);
                commands.entity(*she).sim_despawn();
            }
        }
    }
}

// ---------------------------------------------------------------------
// Moian Speeder
// ---------------------------------------------------------------------

/// Fire: quick short-range pellets (no inherited velocity). Special: a
/// slow-turning homing "speed missile" that does no damage; whatever it
/// hits starts leaving speed blobs in its wake for 5 s, and each blob
/// pushes the Speeder along (half the victim's velocity per second)
/// while it flies within 120 of it.
#[allow(clippy::type_complexity)]
fn tick_moisp(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B5State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Moisp {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 90.0 * VEL;
            shot(
                &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 40.0)), fwd(rot), Vec2::ZERO, speed, 1, 6.0 * RANGE / speed,
                sprite_path("moisp", "shot_a01"), Vec2::splat(10.0),
            );
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let speed = 90.0 * VEL;
            let at = local(pos.0, rot, Vec2::new(0.0, 40.0));
            let m = body(&mut commands, assets.load(sprite_path("moisp", "shot_s01")), 40.0, at, rotation_for(fwd(rot)), fwd(rot) * speed, 0.5);
            commands.entity(m).insert(MoispMissile {
                owner: e,
                slot,
                target: pick_target(&ships, ship, pos.0).map(|t| t.e),
                life: 75.0 * RANGE / speed,
                releaser: None,
                trelease: 5.0,
                next_release: 5.0,
                n: 10,
            });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

#[allow(clippy::type_complexity)]
fn tick_moisp_missiles(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    rand: SimRand,
    info: ShipInfoQuery,
    rocks: Query<(Entity, &Position, &LinearVelocity, &Asteroid), (Without<Ship>, Without<MoispMissile>)>,
    mut q: Query<(Entity, &mut MoispMissile, &mut Position, &mut LinearVelocity, &mut Rotation), (Without<Ship>, Without<Asteroid>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let speed = 90.0 * VEL;
    let turn_rate = (TAU / 16.0) / 11.0 / 0.05;
    for (me, mut m, mut pos, mut vel, mut rot) in &mut q {
        if !ships.iter().any(|s| s.e == m.owner) {
            commands.entity(me).sim_despawn();
            continue;
        }
        if let Some(r) = m.releaser {
            // Stuck to the victim: follow it and drop blobs in its wake.
            let victim = ships
                .iter()
                .find(|s| s.e == r)
                .map(|s| (s.pos, s.vel, s.radius * 2.0))
                .or_else(|| rocks.get(r).ok().map(|(_, p, v, a)| (p.0, v.0, a.radius * 2.0)));
            let Some((vp, vv, vsize)) = victim else {
                commands.entity(me).sim_despawn();
                continue;
            };
            pos.0 = vp;
            vel.0 = Vec2::ZERO;
            m.trelease -= dt;
            if m.trelease < 0.0 {
                commands.entity(me).sim_despawn();
                continue;
            }
            let interval = 5.0 / m.n as f32;
            if m.trelease < m.next_release {
                m.next_release -= interval;
                let mut rng = rand.keyed(salt("moisp_blob"), crate::rng::pos_key(vp) ^ m.slot as u64);
                let back = if vv.length_squared() > 1e-6 { vv.y.atan2(vv.x) + PI } else { PI };
                let a = back + rng.f32() * 2.0 - 1.0;
                let at = vp + Vec2::from_angle(a) * vsize;
                let b = body(&mut commands, assets.load(sprite_path("moisp", "shot_s02")), 20.0, at, Rotation::default(), Vec2::ZERO, 0.3);
                commands.entity(b).insert(MoispBlob { owner: m.owner, life: 6.0, dv: 0.5 * vv });
            }
            continue;
        }
        m.life -= dt;
        if m.life <= 0.0 {
            commands.entity(me).sim_despawn();
            continue;
        }
        // HomingMissile: turn toward the target, capped.
        if let Some(t) = m.target.and_then(|t| ships.iter().find(|s| s.e == t && !s.invisible)) {
            let cur = vel.0.y.atan2(vel.0.x);
            let want = md(pos.0, t.pos);
            let da = wrap_pi(want.y.atan2(want.x) - cur);
            let step = da.clamp(-turn_rate * dt, turn_rate * dt);
            vel.0 = Vec2::from_angle(cur + step) * speed;
        }
        *rot = rotation_for(vel.0);
        // Latch onto the first enemy ship or asteroid touched.
        let hit_ship = ships.iter().find(|s| s.slot != m.slot && md(pos.0, s.pos).length() < 12.0 + s.radius).map(|s| s.e);
        let hit = hit_ship.or_else(|| {
            let mut v: Vec<(Entity, Vec2, f32)> = rocks.iter().map(|(e, p, _, a)| (e, p.0, a.radius)).collect();
            v.sort_by_key(|r| bits(r.1));
            v.into_iter().find(|(_, p, r)| md(pos.0, *p).length() < 12.0 + r).map(|r| r.0)
        });
        if let Some(h) = hit {
            m.releaser = Some(h);
            vel.0 = Vec2::ZERO;
        }
    }
}

/// Speed blobs push their Speeder along while it is within 120.
#[allow(clippy::type_complexity)]
fn tick_moisp_blobs(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut blobs: Query<(Entity, &mut MoispBlob, &Position), Without<Ship>>,
    mut ships: Query<(Entity, &Position, &mut LinearVelocity, &ShipPhysicsDerived, Option<&mut OverspeedAllowance>), With<Ship>>,
) {
    let dt = time.delta_secs();
    let mut pushes: Vec<((u32, u32), Entity, Vec2)> = Vec::new();
    for (be, mut b, bp) in &mut blobs {
        let Ok((_, sp, ..)) = ships.get(b.owner) else {
            commands.entity(be).sim_despawn();
            continue;
        };
        if b.life < 0.0 {
            commands.entity(be).sim_despawn();
            continue;
        }
        b.life -= dt;
        if md(bp.0, sp.0).length() < 3.0 * RANGE {
            pushes.push((bits(bp.0), b.owner, b.dv * dt));
        }
    }
    pushes.sort_by_key(|p| p.0);
    for (_, owner, dv) in pushes {
        if let Ok((e, _, mut v, d, allow)) = ships.get_mut(owner) {
            v.0 += dv;
            let sp = v.0.length();
            allow_overspeed(&mut commands, e, allow, sp, d.speed_max);
        }
    }
}

// ---------------------------------------------------------------------
// Narool Lurker
// ---------------------------------------------------------------------

/// Fire: a poison gas cloud aimed to intercept the target (2 damage);
/// a ship it hits is poisoned for 10 s (on average 0.3 damage a second,
/// at random moments; a new hit restarts the 10 s). Special: toggle the
/// cloak. Cloaked, the battery does not recharge, and once faded in
/// (0.3 s) the Lurker is invisible except for 2 s after it touches
/// anything. `B5State`: `flag` = cloaked, `value` = cloak fade (s),
/// `timer_a` = spark time after a contact.
#[allow(clippy::type_complexity)]
fn tick_narlu(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &LinearVelocity, &Rotation, &mut B5State, &mut Battery, Has<Invisible>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, ship, class, pos, vel, rot, mut st, mut batt, invisible) in &mut q {
        if *class != ShipClass::Narlu {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 50.0 * VEL;
            let dir = pick_target(&ships, ship, pos.0)
                .and_then(|t| lead_dir(pos.0, vel.0, speed, t.pos, t.vel))
                .unwrap_or(fwd(rot));
            let g = shot(&mut commands, &assets, e, pos.0, dir, vel.0, speed, 2, 13.0 * RANGE / speed, sprite_path("narlu", "shot_a01"), Vec2::splat(45.0));
            commands.entity(g).remove::<B5Face>().insert((
                NarluGas,
                B5Anim { frames: frames(&assets, "narlu", (1..=50).map(|i| format!("shot_a{:02}", i))), frame_s: 0.021, age: 0.0 },
            ));
            batt.current -= s.weapon_drain;
            st.batt_lock = (st.batt_lock - s.weapon_drain).max(0);
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        // `NaroolLurker::calculate_fire_special`: toggle, free.
        if inputs.pressed(slot, input::INPUT_SPECIAL) && st.special_cd <= 0.0 && (st.flag || batt.current >= s.special_drain) {
            st.flag = !st.flag;
            st.batt_lock = batt.current;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.flag {
            // recharge_amount = 0 while cloaked.
            batt.current = batt.current.min(st.batt_lock);
            st.batt_lock = batt.current;
            st.value = (st.value + dt).min(0.3);
        } else {
            st.value = (st.value - dt).max(0.0);
        }
        st.timer_a = (st.timer_a - dt).max(0.0);
        let want = st.value >= 0.3 && st.timer_a <= 0.0;
        if want && !invisible {
            commands.entity(e).try_insert(Invisible);
        } else if !want && invisible {
            commands.entity(e).try_remove::<Invisible>();
        }
    }
}

/// Gas hits poison ships; any contact makes a cloaked Lurker spark.
/// Inserting the same component value is order-independent.
#[allow(clippy::type_complexity)]
fn handle_narlu_contacts(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut reader: MessageReader<CollisionStart>,
    gas: Query<&Projectile, With<NarluGas>>,
    ships: Query<(&Ship, &ShipClass)>,
    mut states: Query<&mut B5State>,
) {
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            if let Ok(p) = gas.get(a) {
                if let (Ok((victim, _)), Ok((firer, _))) = (ships.get(b), ships.get(p.owner)) {
                    if victim.player_slot != firer.player_slot {
                        commands.entity(b).try_insert(NarluPoison { remaining: 10.0, acc: 0.0 });
                        spawn_fx(
                            &mut commands,
                            frames(&assets, "narlu", (1..=8).map(|i| format!("shot_b{:02}", i))),
                            0.15,
                            Vec2::ZERO,
                            Some(b),
                            45.0,
                        );
                    }
                }
            }
            if let Ok((_, class)) = ships.get(a) {
                if *class == ShipClass::Narlu {
                    if let Ok(mut st) = states.get_mut(a) {
                        st.timer_a = 2.0;
                    }
                }
            }
        }
    }
}

/// `NaroolPoison::calculate`: each TW frame, a `poison`·25/1000 chance
/// of 1 direct damage.
fn tick_narlu_poison(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    rand: SimRand,
    mut q: Query<(Entity, &Ship, &Position, &mut NarluPoison, &mut Crew)>,
) {
    let dt = time.delta_secs();
    for (e, ship, pos, mut p, mut crew) in &mut q {
        p.remaining -= dt;
        if p.remaining < 0.0 {
            commands.entity(e).try_remove::<NarluPoison>();
            continue;
        }
        p.acc += dt;
        let mut k = 0u64;
        while p.acc >= TW_FRAME {
            p.acc -= TW_FRAME;
            k += 1;
            let mut rng = rand.keyed(salt("narlu_poison"), ship_key(ship.player_slot, pos.0) ^ k);
            if rng.f32() * 1000.0 < 25.0 * 0.3 {
                crew.current = (crew.current - 1).max(0);
            }
        }
    }
}

// ---------------------------------------------------------------------
// Nissk Harasser
// ---------------------------------------------------------------------

/// Fire: one missile per shot, alternating guns, each angled 3° inward.
/// Special: toggle the inertialess form (faster, always under thrust,
/// slower turning, slower battery recharge). `B5State`: `flag` = in the
/// inertialess form, `count` = which gun fires next.
#[allow(clippy::type_complexity)]
fn tick_nisha(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &mut Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B5State, &mut Battery, &mut B5Look)>,
) {
    let dt = time.delta_secs();
    for (e, mut ship, class, pos, rot, vel, mut st, mut batt, mut look) in &mut q {
        if *class != ShipClass::Nisha {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        if !st.init {
            st.init = true;
            st.base_recharge = ship.stats.recharge_rate;
        }
        let (wd, wr, sd, sr) = (ship.stats.weapon_drain, ship.stats.weapon_rate, ship.stats.special_drain, ship.stats.special_rate);
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, wd) {
            let speed = 100.0 * VEL;
            let left = st.count == 0;
            let (x, a) = if left { (-14.0, -3.0_f32) } else { (14.0, 3.0) };
            shot(
                &mut commands, &assets, e, local(pos.0, rot, Vec2::new(x, 16.0)), turn(fwd(rot), a.to_radians()), vel.0 * 0.5, speed, 1,
                15.0 * RANGE / speed, sprite_path("nisha", "shot_a01"), Vec2::splat(20.0),
            );
            st.count = 1 - st.count;
            batt.current -= wd;
            st.weapon_cd += frames_s(wr as f32);
        }
        let held = inputs.pressed(slot, input::INPUT_SPECIAL);
        let edge = held && !st.prev_special;
        st.prev_special = held;
        if edge && gate(true, st.special_cd, &batt, sd) {
            st.flag = !st.flag;
            batt.current -= sd;
            st.special_cd += frames_s(sr as f32);
        }
        ship.stats.recharge_rate = if st.flag { 8.0 } else { st.base_recharge };
        look.on = st.flag;
    }
}

/// The inertialess form: velocity locked to 60 (SC2) along the nose.
/// Runs after the player input has set the thrust force.
#[allow(clippy::type_complexity)]
fn nisha_drive(
    mut q: Query<(&ShipClass, &Rotation, &mut B5State, &mut ShipPhysicsDerived, &mut LinearVelocity, &mut crate::ship::ThrustForce)>,
) {
    let special_speed = 60.0 * VEL;
    let special_omega = (TAU / 16.0) / 6.0 / 0.05;
    for (class, rot, mut st, mut d, mut vel, mut force) in &mut q {
        if *class != ShipClass::Nisha {
            continue;
        }
        if st.base_speed <= 0.0 {
            st.base_speed = d.speed_max;
            st.base_omega = d.target_omega;
        }
        if st.flag {
            d.speed_max = special_speed;
            d.target_omega = special_omega;
            vel.0 = fwd(rot) * special_speed;
            force.0 = Vec2::ZERO;
        } else {
            d.speed_max = st.base_speed;
            d.target_omega = st.base_omega;
        }
    }
}

// ---------------------------------------------------------------------
// Olidandee Habitat
// ---------------------------------------------------------------------

/// Fire: one shot from the tip of each arm. At rest the arms trail back
/// and shoot astern; at full speed they swing forward and shoot
/// broadside. Special: leave a habitat behind manned by 4 crew (max 5).
/// `B5State`: `value` / `value2` = left / right arm angle relative to
/// the hull (counter-clockwise).
#[allow(clippy::type_complexity)]
fn tick_oliha(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    habitats: Query<&Habitat>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &ShipPhysicsDerived, &mut B5State, &mut Battery, &mut Crew)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, d, mut st, mut batt, mut crew) in &mut q {
        if *class != ShipClass::Oliha {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        // `OlidandeeArm::calculate`: angle follows speed, 90°/s max.
        let f = if d.speed_max > 0.0 { (vel.0.length() / d.speed_max).min(1.0) } else { 0.0 };
        let goal = FRAC_PI_4 - FRAC_PI_2 * f;
        let step = FRAC_PI_2 * dt;
        st.value += (goal - st.value).clamp(-step, step);
        st.value2 += (-goal - st.value2).clamp(-step, step);
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 80.0 * VEL;
            for (off, dir) in [
                (turn(Vec2::new(-30.0, 0.0), st.value), turn(Vec2::Y, st.value + 0.75 * PI)),
                (turn(Vec2::new(30.0, 0.0), st.value2), turn(Vec2::Y, st.value2 - 0.75 * PI)),
            ] {
                shot(
                    &mut commands, &assets, e, local(pos.0, rot, off), local_dir(rot, dir), vel.0, speed, 1, 12.0 * RANGE / speed,
                    sprite_path("oliha", "shot_a01"), Vec2::splat(16.0),
                );
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        let mine = habitats.iter().filter(|h| h.owner == e).count();
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) && crew.current > 4 && mine < 5 {
            let at = pos.0 - fwd(rot) * 50.0;
            let h = body(&mut commands, assets.load(sprite_path("oliha", "shot_s01")), 15.0, at, Rotation::default(), Vec2::ZERO, 0.4);
            commands.entity(h).insert(Habitat {
                owner: e,
                slot,
                armour: 4.0,
                batt: 10.0,
                t_c: 0.0,
                t_l: 0.0,
                contact: 0.0,
                dockable: false,
                fx: Vec::new(),
            });
            crew.current -= 4;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Habitats: regrow crew, laser the nearest object, refuel from the
/// mothership, return their crew when it docks.
#[allow(clippy::type_complexity)]
fn tick_habitats(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    mut habs: Query<(Entity, &mut Habitat, &Position, &mut LinearVelocity), (Without<Ship>, Without<Projectile>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
    mut batts: Query<&mut Battery>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shots = shot_list(&shots, &owners);
    let rocks = rock_list(&rocks);
    let laser_range = 5.0 * RANGE;
    let mut gone: Vec<Entity> = Vec::new();
    let mut list: Vec<(usize, (u32, u32), Entity)> = habs.iter().map(|(e, h, p, _)| (h.slot, bits(p.0), e)).collect();
    list.sort_by_key(|l| (l.0, l.1));
    for (_, _, he) in list {
        let Ok((_, mut h, hp, mut hv)) = habs.get_mut(he) else { continue };
        let Some(mother) = ships.iter().find(|s| s.e == h.owner).copied() else {
            commands.entity(he).sim_despawn();
            continue;
        };
        for f in h.fx.iter_mut() {
            f.life -= dt;
        }
        h.fx.retain(|f| f.life > 0.0);
        hv.0 *= 1.0 - 0.1 * dt;
        let crew_max = crews.get(h.owner).map(|(c, _)| c.max).unwrap_or(16);
        h.t_c += dt;
        if h.t_c > 4.0 && (h.armour as i32) < crew_max {
            h.armour += 1.0;
            h.t_c -= 4.0;
        }
        // Nearest object (not ours) within laser range.
        let mut best: Option<(f32, LaserHit)> = None;
        let mut consider = |d: f32, hit: LaserHit| {
            if d < laser_range && best.map_or(true, |b| d < b.0) {
                best = Some((d, hit));
            }
        };
        for (i, t) in ships.iter().enumerate() {
            if t.slot != h.slot && !t.invisible {
                consider(md(hp.0, t.pos).length(), LaserHit::Ship(i));
            }
        }
        for (i, (se, sl, sp, _)) in shots.iter().enumerate() {
            if *sl != h.slot && !gone.contains(se) {
                consider(md(hp.0, *sp).length(), LaserHit::Shot(i));
            }
        }
        for (i, (re, rp, _)) in rocks.iter().enumerate() {
            if !gone.contains(re) {
                consider(md(hp.0, *rp).length(), LaserHit::Rock(i));
            }
        }
        if h.t_l < 0.2 {
            h.t_l += dt;
        }
        if let Some((_, hit)) = best {
            if h.t_l >= 0.2 && h.batt >= 1.0 {
                h.batt = (h.batt - 1.0).max(0.0);
                h.t_l -= 0.2;
                let tp = match hit {
                    LaserHit::Ship(i) => ships[i].pos,
                    LaserHit::Shot(i) => shots[i].2,
                    LaserHit::Rock(i) => rocks[i].1,
                };
                let origin = hp.0;
                h.fx.push(LineFx { a: origin, b: origin + md(origin, tp), life: 0.2, color: COL_PAL9 });
                match hit {
                    LaserHit::Ship(i) => {
                        if let Ok((mut c, sh)) = crews.get_mut(ships[i].e) {
                            hurt(&mut c, sh, 1);
                        }
                    }
                    LaserHit::Shot(i) => {
                        gone.push(shots[i].0);
                        commands.entity(shots[i].0).sim_despawn();
                    }
                    LaserHit::Rock(i) => {
                        gone.push(rocks[i].0);
                        crate::ship::spawn_asteroid_explosion(&mut commands, &assets, rocks[i].1, 24.0);
                        commands.entity(rocks[i].0).sim_despawn();
                    }
                }
            }
        }
        // Refuel from the mothership. (The original adds the mothership's
        // whole battery without taking it unless there's surplus.)
        let dm = md(hp.0, mother.pos).length();
        if dm < 6.0 * RANGE && h.batt < 10.0 {
            if let Ok(mut mb) = batts.get_mut(h.owner) {
                h.batt += mb.current as f32;
                let surplus = h.batt - 10.0;
                if surplus > 0.0 {
                    mb.current = surplus as i32;
                    h.batt = 10.0;
                }
            }
        }
        // Dock: the mothership picks the habitat (and its crew) back up.
        let touch = dm < mother.radius + 8.0;
        if !touch {
            h.dockable = true;
        }
        if touch && h.dockable {
            if let Ok((mut c, _)) = crews.get_mut(h.owner) {
                c.current = (c.current + h.armour as i32).min(c.max);
            }
            commands.entity(he).sim_despawn();
            continue;
        }
        // Enemy shots: each costs the habitat its damage plus one.
        for (se, sl, sp, dmg) in &shots {
            if *sl != h.slot && !gone.contains(se) && md(hp.0, *sp).length() < 8.0 + 5.0 {
                gone.push(*se);
                commands.entity(*se).sim_despawn();
                h.armour -= *dmg as f32 + 1.0;
            }
        }
        // Enemy ships: one damage each way per TW frame of contact.
        let touching: Vec<Entity> =
            ships.iter().filter(|t| t.slot != h.slot && md(hp.0, t.pos).length() < 8.0 + t.radius).map(|t| t.e).collect();
        if touching.is_empty() {
            h.contact = 0.0;
        } else {
            h.contact += dt;
            while h.contact >= TW_FRAME && h.armour >= 0.0 {
                h.contact -= TW_FRAME;
                for t in &touching {
                    if let Ok((mut c, sh)) = crews.get_mut(*t) {
                        hurt(&mut c, sh, 1);
                    }
                    h.armour -= 1.0;
                }
            }
        }
        if h.armour < 0.0 {
            commands.entity(he).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Ostok Displacer
// ---------------------------------------------------------------------

/// Fire: fast short-range missile. Special: swap places with the target
/// (up to 4000 away). Arriving inside a planet or asteroid is fatal.
#[allow(clippy::type_complexity)]
fn tick_ostdi(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    planets: Query<(&Position, &Planet), (Without<Ship>, Without<Asteroid>)>,
    rocks: Query<(&Position, &Asteroid), (Without<Ship>, Without<Planet>)>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B5State, &mut Battery)>,
        Query<(&mut Position, &mut Crew), With<Ship>>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let mut swaps: Vec<(usize, Entity, Vec2, Entity, Vec2)> = Vec::new();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut set.p1() {
        if *class != ShipClass::Ostdi {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 96.0 * VEL;
            shot(
                &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 34.0)), fwd(rot), vel.0, speed, 1, 9.0 * RANGE / speed,
                sprite_path("ostdi", "shot_a01"), Vec2::splat(8.0),
            );
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            // `OstokDisplacer::activate_special`: out of range → no
            // activation; no target at all → the battery is spent anyway.
            let fire = match pick_target(&ships, ship, pos.0) {
                Some(t) => {
                    if md(pos.0, t.pos).length() > 100.0 * RANGE {
                        false
                    } else {
                        swaps.push((slot, e, pos.0, t.e, t.pos));
                        true
                    }
                }
                None => true,
            };
            if fire {
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
            }
        }
    }
    swaps.sort_by_key(|s| s.0);
    let mut bodies = set.p2();
    for (slot, me, mp, te, tp) in swaps {
        if let Ok((mut p, _)) = bodies.get_mut(te) {
            p.0 = mp;
        }
        let my_r = ships.iter().find(|s| s.slot == slot && s.e == me).map_or(24.0, |s| s.radius);
        if let Ok((mut p, mut crew)) = bodies.get_mut(me) {
            p.0 = tp;
            let telefrag = planets.iter().any(|(pp, pl)| md(tp, pp.0).length() < pl.radius + my_r)
                || rocks.iter().any(|(rp, a)| md(tp, rp.0).length() < a.radius + my_r);
            if telefrag {
                crew.current = 0;
            }
        }
    }
}

// ---------------------------------------------------------------------
// Ostok Orion
// ---------------------------------------------------------------------

/// Fire: six rockets dropped to the sides; after 0.2 s they ignite, swing
/// onto the ship's heading at launch and burn for 0.6 s (wiggling), then
/// coast for 1.05 s. Special: drop a nuclear warhead astern; it blows
/// once it is 80 away and the special is released, damaging everything
/// within 160 and kicking it away (the Orion's own ship is spared the
/// damage when facing away from the blast, so the kick drives it on).
/// `B5State`: `ent` = the warhead in flight.
#[allow(clippy::type_complexity)]
fn tick_ostor(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    bombs: Query<&OrionBomb>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B5State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Ostor {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if st.ent.is_some_and(|b| bombs.get(b).is_err()) {
            st.ent = None;
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            for i in 1..4 {
                for j in [-1.0_f32, 1.0] {
                    let inc = 10.0 * i as f32;
                    // TW clockwise launch angle relative to the nose.
                    let a = if j > 0.0 { 290.0 - inc } else { 70.0 + inc };
                    let dir = turn(fwd(rot), -(a as f32).to_radians());
                    let speed = 4.0 * VEL * i as f32;
                    let m = shot(
                        &mut commands, &assets, e, pos.0, dir, vel.0, speed, 1, 10.0, sprite_path("ostor", "shot_a0_00_bmp"),
                        Vec2::splat(44.0),
                    );
                    commands.entity(m).remove::<B5Face>().insert((
                        rotation_for(fwd(rot)),
                        OrionMissile { side: j, launch_dir: dir, facing: fwd(rot), phase: 0, t: 0.2, rot_t: 0.0, smoke: 0.0 },
                    ));
                }
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if st.ent.is_none() && gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let at = local(pos.0, rot, Vec2::new(0.0, -40.0));
            let b = body(
                &mut commands,
                assets.load(sprite_path("ostor", "shot_c0_00_bmp")),
                32.0,
                at,
                rotation_for(-fwd(rot)),
                vel.0 - fwd(rot) * 20.0 * VEL,
                0.5,
            );
            commands.entity(b).insert(OrionBomb { owner: e, slot, armour: 3, spin: 0.0 });
            st.ent = Some(b);
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

fn tick_orion_missiles(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    mut q: Query<(Entity, &mut OrionMissile, &Position, &mut LinearVelocity, &mut Rotation, &mut Projectile)>,
) {
    let dt = time.delta_secs();
    let accel = 15.0 * ACC / 1.5;
    let wiggle = 7.0 * ACC;
    let max = 75.0 * VEL;
    for (e, mut m, pos, mut vel, mut rot, mut p) in &mut q {
        p.lifetime = 10.0;
        *rot = rotation_for(m.facing);
        match m.phase {
            0 => {
                m.t -= dt;
                if m.t < 0.0 {
                    m.phase = 1;
                    m.t = 0.6;
                    vel.0 = turn(m.launch_dir, -FRAC_PI_2 * m.side) * 500.0;
                }
                continue;
            }
            1 => {
                vel.0 = tw_accel(vel.0, m.facing * accel * dt, max);
                m.t -= dt;
                if m.t < 0.0 {
                    m.phase = 2;
                    m.t = 1.05;
                }
            }
            _ => {
                m.t -= dt;
                if m.t <= 0.0 {
                    commands.entity(e).sim_despawn();
                    continue;
                }
            }
        }
        // Wiggle (both burning and coasting).
        m.rot_t += dt;
        let n = Vec2::new(-vel.0.y, vel.0.x).normalize_or_zero();
        let a = (TAU * m.rot_t + FRAC_PI_2 * m.side).sin();
        vel.0 += n * (wiggle * dt * a);
        // Smoke trail every scale_frames(0.5) = 75 ms.
        m.smoke -= dt;
        if m.smoke <= 0.0 {
            m.smoke += 0.075;
            let at = pos.0 - m.facing * 30.0;
            spawn_fx(&mut commands, frames(&assets, "ostor", (0..10).map(|i| format!("shot_e{:04}_bmp", i))), 0.1, at, None, 24.0);
        }
    }
}

/// Warheads: arm, detonate on release / contact / destruction.
#[allow(clippy::type_complexity)]
fn tick_orion_bombs(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    mut bombs: Query<(Entity, &mut OrionBomb, &Position, &mut Rotation), (Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(&Ship, &Rotation, &mut LinearVelocity, &mut Crew, Option<&ShieldActive>, &ShipPhysicsDerived, Option<&mut OverspeedAllowance>), Without<OrionBomb>>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let mut ship_q = set.p1();
    let shots = shot_list(&shots, &owners);
    let rocks = rock_list(&rocks);
    let mut list: Vec<(usize, Entity)> = bombs.iter().map(|(e, b, ..)| (b.slot, e)).collect();
    list.sort_by_key(|l| l.0);
    let mut gone: Vec<Entity> = Vec::new();
    let blast = 4.0 * RANGE;
    let kick = 60.0 * VEL;
    let boost_max = 70.0 * VEL;
    let safe = 50.0_f32.to_radians();
    for (_, be) in list {
        let Ok((_, mut b, bp, mut br)) = bombs.get_mut(be) else { continue };
        // Spin one frame per TW frame.
        b.spin += dt;
        *br = Rotation::radians(angle_of(&br) - TAU / 64.0 * (dt / TW_FRAME));
        let owner = ships.iter().find(|s| s.e == b.owner).copied();
        let mut boom = match owner {
            None => true,
            Some(o) => md(bp.0, o.pos).length() > 2.0 * RANGE && !inputs.pressed(b.slot, input::INPUT_SPECIAL),
        };
        if ships.iter().any(|s| s.slot != b.slot && md(bp.0, s.pos).length() < 12.0 + s.radius) {
            boom = true;
        }
        for (se, sl, sp, dmg) in &shots {
            if *sl != b.slot && !gone.contains(se) && md(bp.0, *sp).length() < 12.0 + 5.0 {
                gone.push(*se);
                commands.entity(*se).sim_despawn();
                b.armour -= *dmg;
            }
        }
        if b.armour <= 0 {
            boom = true;
        }
        if !boom {
            continue;
        }
        gone.push(be);
        commands.entity(be).sim_despawn();
        spawn_fx(&mut commands, frames(&assets, "ostor", (0..10).map(|i| format!("shot_d_{:02}_tga", i))), 0.05, bp.0, None, 120.0);
        // `OstokOrionWarhead::animateExplosion`.
        for t in &ships {
            let to = md(bp.0, t.pos);
            let d = to.length();
            if d > blast {
                continue;
            }
            let r = (blast - d) / blast;
            let total = (4.0 * r).ceil() as i32;
            let direct = if r > 0.5 { (4.0 * (r - 0.5)).ceil() as i32 } else { 0 };
            let Ok((s, srot, mut v, mut crew, sh, derived, allow)) = ship_q.get_mut(t.e) else { continue };
            let spared = t.e == b.owner && {
                let away = to.y.atan2(to.x);
                wrap_pi(away - heading(srot)).abs() <= safe
            };
            if !spared {
                hurt(&mut crew, sh, total - direct);
                crew.current = (crew.current - direct).max(0);
            }
            let mass = s.stats.mass;
            let k = kick * r / if mass > 1.0 { mass.sqrt() } else { 1.0 };
            let dir = if d > 1e-3 { to / d } else { Vec2::Y };
            v.0 = tw_accel(v.0, dir * k, boost_max);
            let sp = v.0.length();
            let cap = derived.speed_max;
            allow_overspeed(&mut commands, t.e, allow, sp, cap);
        }
        for (re, rp, rr) in &rocks {
            if !gone.contains(re) && md(bp.0, *rp).length() < blast + rr {
                gone.push(*re);
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, *rp, 24.0);
                commands.entity(*re).sim_despawn();
            }
        }
        for (se, _, sp, _) in &shots {
            if !gone.contains(se) && md(bp.0, *sp).length() < blast {
                gone.push(*se);
                commands.entity(*se).sim_despawn();
            }
        }
    }
}

// ---------------------------------------------------------------------
// PanCoh Avian
// ---------------------------------------------------------------------

/// Fire: a crystal that flies for 2 s and bounces off whatever it hits
/// (1 damage per hit). Special: two feathers drift astern for 10 s on a
/// swinging, pendulum-like path; each is a 1-damage mine.
#[allow(clippy::type_complexity)]
fn tick_panav(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B5State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Panav {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let at = local(pos.0, rot, Vec2::new(0.0, 65.0 / 1.5));
            let c = body(&mut commands, assets.load(sprite_path("panav", "shot_a01")), 20.0, at, rotation_for(fwd(rot)), fwd(rot) * 80.0 * VEL, 0.5);
            commands.entity(c).insert((PanavCrystal { owner: e, slot, life: 2.0 }, B5Face));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let at = local(pos.0, rot, Vec2::new(0.0, -65.0 / 1.5));
            // TW (clockwise) heading of the ship.
            let tw_heading = -heading(rot);
            for i in [-1.0_f32, 1.0] {
                let angle0 = tw_heading + PI * (1.0 + 0.1 * i);
                let tw_dir = Vec2::from_angle(angle0);
                let dir = Vec2::new(tw_dir.x, -tw_dir.y);
                let f = shot(&mut commands, &assets, e, at, dir, Vec2::ZERO, 40.0 * VEL, 1, 10.0, sprite_path("panav", "shot_s01"), Vec2::splat(20.0));
                commands.entity(f).insert(PanavFeather { angle0, alpha: i * 0.4 * PI, dalpha: 0.0 });
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// `PanCohFeather::calculate`: an inverted pendulum steering a slow drift.
fn tick_panav_feathers(time: Res<Time<Physics>>, mut q: Query<(&mut PanavFeather, &mut LinearVelocity)>) {
    let dt = time.delta_secs();
    let vref = 40.0 * VEL;
    let (g, r) = (1.0_f32, 0.1_f32);
    for (mut f, mut vel) in &mut q {
        f.dalpha += (g / r) * f.alpha.sin() * dt;
        f.alpha += f.dalpha * dt;
        let v = Vec2::new(0.1, 0.0) + r * f.dalpha * Vec2::from_angle(f.alpha - FRAC_PI_2);
        let tw = turn(v, f.angle0) * vref;
        vel.0 = Vec2::new(tw.x, -tw.y);
    }
}

/// Crystals: bounce off enemy ships (1 damage), asteroids (smashed) and
/// planets; an enemy shot destroys a crystal and dies with it.
#[allow(clippy::type_complexity)]
fn tick_panav_crystals(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    planets: Query<(&Position, &Planet), (Without<Ship>, Without<PanavCrystal>)>,
    mut q: Query<(Entity, &mut PanavCrystal, &Position, &mut LinearVelocity), (Without<Ship>, Without<Projectile>, Without<Asteroid>, Without<Planet>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shots = shot_list(&shots, &owners);
    let rocks = rock_list(&rocks);
    const R: f32 = 7.0;
    let mut list: Vec<((u32, u32), Entity)> = q.iter().map(|(e, _, p, _)| (bits(p.0), e)).collect();
    list.sort_by_key(|l| l.0);
    let mut gone: Vec<Entity> = Vec::new();
    let bounce = |v: Vec2, n: Vec2, other: Vec2| -> Option<Vec2> {
        let rel = v - other;
        let vn = rel.dot(n);
        (vn < 0.0).then(|| v - 2.0 * vn * n)
    };
    for (_, ce) in list {
        let Ok((_, mut c, cp, mut cv)) = q.get_mut(ce) else { continue };
        c.life -= dt;
        if c.life <= 0.0 || !ships.iter().any(|s| s.e == c.owner) {
            commands.entity(ce).sim_despawn();
            continue;
        }
        for t in ships.iter().filter(|t| t.slot != c.slot) {
            let to = md(t.pos, cp.0);
            let d = to.length();
            if d < R + t.radius && d > 1e-3 {
                if let Some(v) = bounce(cv.0, to / d, t.vel) {
                    cv.0 = v;
                    if let Ok((mut crew, sh)) = crews.get_mut(t.e) {
                        hurt(&mut crew, sh, 1);
                    }
                }
            }
        }
        for (re, rp, rr) in &rocks {
            let to = md(*rp, cp.0);
            let d = to.length();
            if !gone.contains(re) && d < R + rr && d > 1e-3 {
                gone.push(*re);
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, *rp, 24.0);
                commands.entity(*re).sim_despawn();
                if let Some(v) = bounce(cv.0, to / d, Vec2::ZERO) {
                    cv.0 = v;
                }
            }
        }
        for (pp, pl) in &planets {
            let to = md(pp.0, cp.0);
            let d = to.length();
            if d < R + pl.radius && d > 1e-3 {
                if let Some(v) = bounce(cv.0, to / d, Vec2::ZERO) {
                    cv.0 = v;
                }
            }
        }
        for (se, sl, sp, _) in &shots {
            if *sl != c.slot && !gone.contains(se) && md(cp.0, *sp).length() < R + 5.0 {
                gone.push(*se);
                commands.entity(*se).sim_despawn();
                commands.entity(ce).sim_despawn();
                break;
            }
        }
    }
}

// ---------------------------------------------------------------------
// Phedar Patrol Ship
// ---------------------------------------------------------------------

/// Fire: a short laser (80, 1 damage). Special: 4 s of personal armour —
/// damage taken while it's up throws crewmen out into space instead of
/// killing them (one pod per point). Pods drift back to the ship (fast
/// while the armour is up) and rejoin it; any ship that touches a pod
/// gets the crewman. `B5State`: `timer_a` = armour time left,
/// `last_crew` = crew seen last tick.
#[allow(clippy::type_complexity)]
fn tick_phepa(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B5State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shots = shot_list(&shots, &owners);
    let rocks = rock_list(&rocks);
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Phepa {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if !st.init {
            st.init = true;
            st.last_crew = crews.get(e).map(|(c, _)| c.current).unwrap_or(0);
        }
        // Crew lost while armoured becomes pods (`handle_damage`).
        let now = crews.get(e).map(|(c, _)| c.current).unwrap_or(0);
        if st.timer_a > 0.0 && now < st.last_crew {
            let lost = st.last_crew - now;
            let mut rng = rand.keyed(salt("phepa_pods"), ship_key(slot, pos.0));
            for _ in 0..lost {
                let jitter = Vec2::new(rng.f32() * 50.0 - 25.0, rng.f32() * 50.0 - 25.0);
                let at = pos.0 + Vec2::new(-48.0, 0.0) + jitter;
                let p = body(&mut commands, assets.load(sprite_path("phepa", "ship_t01")), 8.0, at, Rotation::default(), Vec2::ZERO, 0.4);
                commands.entity(p).insert(PhepaPod { mother: e, life: 20.0 });
            }
        }
        st.last_crew = now;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let origin = local(pos.0, rot, Vec2::new(0.0, 24.0));
            let dir = fwd(rot);
            let (len, hit) = laser_trace(origin, dir, 2.0 * RANGE, slot, &ships, &shots, &rocks);
            st.fx.push(LineFx { a: origin, b: origin + dir * len, life: 0.1, color: COL_PAL15 });
            match hit {
                Some(LaserHit::Ship(k)) => {
                    if let Ok((mut c, sh)) = crews.get_mut(ships[k].e) {
                        hurt(&mut c, sh, 1);
                    }
                }
                Some(LaserHit::Shot(k)) => commands.entity(shots[k].0).sim_despawn(),
                Some(LaserHit::Rock(k)) => {
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, rocks[k].1, 24.0);
                    commands.entity(rocks[k].0).sim_despawn();
                }
                None => {}
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            st.timer_a = 4.0;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        st.timer_a = (st.timer_a - dt).max(0.0);
    }
}

/// Crew pods: home on the mothership, rejoin whichever ship touches them.
#[allow(clippy::type_complexity)]
fn tick_phepa_pods(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(&Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    states: Query<&B5State>,
    mut pods: Query<(Entity, &mut PhepaPod, &Position, &mut LinearVelocity), (Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut crews: Query<&mut Crew>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shots = shot_list(&shots, &owners);
    for (pe, mut p, pp, mut pv) in &mut pods {
        p.life -= dt;
        let Some(mother) = ships.iter().find(|s| s.e == p.mother).copied() else {
            commands.entity(pe).sim_despawn();
            continue;
        };
        if p.life <= 0.0 {
            commands.entity(pe).sim_despawn();
            continue;
        }
        let armoured = states.get(p.mother).is_ok_and(|s| s.timer_a > 0.0);
        let speed = if armoured { 30.0 } else { 8.0 } * VEL;
        pv.0 = md(pp.0, mother.pos).normalize_or_zero() * speed;
        // Nearest ship in contact takes the crewman.
        let taker = ships
            .iter()
            .map(|s| (s, md(pp.0, s.pos).length()))
            .filter(|(s, d)| *d < 4.0 + s.radius)
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.slot.cmp(&b.0.slot)))
            .map(|(s, _)| s.e);
        if let Some(t) = taker {
            if let Ok(mut c) = crews.get_mut(t) {
                c.current = (c.current + 1).min(c.max);
            }
            commands.entity(pe).sim_despawn();
            continue;
        }
        // Destroyed by asteroids and enemy shots (the shot flies on).
        let hit_rock = rocks.iter().any(|(rp, a)| md(pp.0, rp.0).length() < 4.0 + a.radius);
        let hit_shot = shots.iter().any(|(_, sl, sp, _)| *sl != mother.slot && md(pp.0, *sp).length() < 4.0 + 5.0);
        if hit_rock || hit_shot {
            commands.entity(pe).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Planet Lander
// ---------------------------------------------------------------------

/// Fire: a slow, very short-range missile (2 damage). No special (the
/// original's is an unimplemented placeholder). The lander stops dead
/// whenever thrust is released (`InertialessDrive`).
fn tick_plala(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B5State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Plala {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 15.0 * VEL;
            shot(
                &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 3.0)), fwd(rot), vel.0, speed, 2, 2.0 * RANGE / speed,
                sprite_path("plala", "shot_a00_bmp"), Vec2::new(2.0, 7.0),
            );
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
    }
}

// ---------------------------------------------------------------------
// Qlon Redeemer
// ---------------------------------------------------------------------

/// Fire: point lasers hit every enemy ship, enemy shot and asteroid
/// within 200 for 1 damage (no battery is spent if nothing is in reach).
/// Special: a limpet steered by the Redeemer's heading; it does no
/// damage but permanently slows the ship it sticks to.
#[allow(clippy::type_complexity)]
fn tick_qlore(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B5State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shots = shot_list(&shots, &owners);
    let rocks = rock_list(&rocks);
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Qlore {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let origin = local(pos.0, rot, Vec2::new(0.0, 10.0));
            let range = 5.0 * RANGE;
            let life = 0.1;
            let mut any = false;
            for t in ships.iter().filter(|t| t.slot != slot && !t.invisible) {
                if md(origin, t.pos).length() < range + t.radius {
                    any = true;
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, 1);
                    }
                    st.fx.push(LineFx { a: origin, b: origin + md(origin, t.pos), life, color: COL_PAL9 });
                }
            }
            for (se, sl, sp, _) in &shots {
                if *sl != slot && md(origin, *sp).length() < range {
                    any = true;
                    commands.entity(*se).sim_despawn();
                    st.fx.push(LineFx { a: origin, b: origin + md(origin, *sp), life, color: COL_PAL9 });
                }
            }
            for (re, rp, rr) in &rocks {
                if md(origin, *rp).length() < range + rr {
                    any = true;
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, *rp, 24.0);
                    commands.entity(*re).sim_despawn();
                    st.fx.push(LineFx { a: origin, b: origin + md(origin, *rp), life, color: COL_PAL9 });
                }
            }
            if any {
                batt.current -= s.weapon_drain;
                st.weapon_cd += frames_s(s.weapon_rate as f32);
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let speed = 50.0 * VEL;
            let l = shot(
                &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 20.0)), fwd(rot), Vec2::ZERO, speed, 0, 50.0 * RANGE / speed,
                sprite_path("qlore", "shot_a01"), Vec2::splat(18.0),
            );
            commands.entity(l).remove::<B5Face>().insert((
                Limpet { slowdown_factor: 0.5 },
                QloreLimpet { owner: e },
                B5Anim { frames: frames(&assets, "qlore", (1..=5).map(|i| format!("shot_a{:02}", i))), frame_s: 0.1, age: 0.0 },
            ));
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// `QlonLimpet::calculate`: while the Redeemer has a target, the limpet
/// flies along the Redeemer's heading.
fn tick_qlore_limpets(
    mut commands: Commands,
    info: ShipInfoQuery,
    owners: Query<(&Ship, &Rotation)>,
    mut q: Query<(Entity, &QloreLimpet, &mut LinearVelocity), Without<Ship>>,
) {
    let ships = gather(&info);
    for (e, l, mut v) in &mut q {
        let Ok((ship, rot)) = owners.get(l.owner) else {
            commands.entity(e).sim_despawn();
            continue;
        };
        let me = ships.iter().find(|s| s.e == l.owner).map_or(Vec2::ZERO, |s| s.pos);
        if pick_target(&ships, ship, me).is_some() {
            v.0 = fwd(rot) * 50.0 * VEL;
        }
    }
}

// ---------------------------------------------------------------------
// Shared upkeep + visuals
// ---------------------------------------------------------------------

fn tick_b5_upkeep(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut states: Query<&mut B5State>,
    mut fx: Query<(Entity, &mut B5Fx)>,
    mut face: Query<(&LinearVelocity, &mut Rotation), With<B5Face>>,
) {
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
    for (v, mut r) in &mut face {
        if v.0.length_squared() > 1.0 {
            *r = rotation_for(v.0);
        }
    }
}

#[allow(clippy::type_complexity)]
fn animate_b5(
    time: Res<Time>,
    mut anims: Query<(&mut B5Anim, &mut Sprite), Without<B5Fx>>,
    mut fx: Query<(&B5Fx, &mut Sprite, &mut Transform), Without<B5Anim>>,
    positions: Query<&Position>,
    mut missiles: Query<(&MoispMissile, &mut Visibility)>,
    mut orion: Query<(&OrionMissile, &mut Sprite), (Without<B5Anim>, Without<B5Fx>)>,
    assets: Res<AssetServer>,
    mut lit: Local<Option<Handle<Image>>>,
) {
    let dt = time.delta_secs();
    for (mut a, mut s) in &mut anims {
        a.age += dt;
        let n = a.frames.len();
        if n > 0 {
            let i = ((a.age / a.frame_s) as usize) % n;
            s.image = a.frames[i].clone();
        }
    }
    for (f, mut s, mut t) in &mut fx {
        let i = ((f.age / f.frame_s) as usize).min(f.frames.len().saturating_sub(1));
        if let Some(h) = f.frames.get(i) {
            s.image = h.clone();
        }
        let at = f.follow.and_then(|e| positions.get(e).ok()).map_or(f.at, |p| p.0);
        t.translation.x = at.x;
        t.translation.y = at.y;
    }
    for (m, mut vis) in &mut missiles {
        let want = if m.releaser.is_some() { Visibility::Hidden } else { Visibility::Inherited };
        if *vis != want {
            *vis = want;
        }
    }
    let lit = lit.get_or_insert_with(|| assets.load(sprite_path("ostor", "shot_a1_00_bmp")));
    for (m, mut s) in &mut orion {
        if m.phase > 0 && s.image != *lit {
            s.image = lit.clone();
        }
    }
}

/// Nissk alternate hull; Olidandee arms. Runs after the rotation frame
/// has been chosen.
#[allow(clippy::type_complexity)]
fn pose_b5_hulls(
    mut ships: Query<(&ShipClass, &B5State, Option<&B5Look>, &mut Sprite, &mut Transform), With<Ship>>,
    mut arms: Query<(&ChildOf, &mut Transform), (With<OlihaRightArm>, Without<Ship>)>,
) {
    for (class, st, look, mut sprite, mut tf) in &mut ships {
        if let Some(l) = look {
            if l.on {
                sprite.image = l.alt.clone();
            }
        }
        if *class == ShipClass::Oliha {
            tf.rotation *= Quat::from_rotation_z(st.value);
        }
    }
    for (parent, mut tf) in &mut arms {
        if let Ok((_, st, ..)) = ships.get(parent.parent()) {
            tf.rotation = Quat::from_rotation_z(st.value2 - st.value);
        }
    }
}

#[allow(clippy::type_complexity)]
fn draw_b5(
    mut gizmos: Gizmos,
    mut lasers: ResMut<crate::vfx::LaserHits>,
    time: Res<Time>,
    states: Query<(&B5State, &ShipClass, &Position)>,
    habs: Query<&Habitat>,
    poisoned: Query<&Position, With<NarluPoison>>,
) {
    let t = time.elapsed_secs();
    for (st, class, pos) in &states {
        for f in &st.fx {
            let b = f.a + md(f.a, f.b);
            let c = Color::srgb(f.color[0], f.color[1], f.color[2]);
            lasers.line(f.a, b, c);
            gizmos.line_2d(f.a, b, c);
        }
        // Narool sparks after a contact (red fading to blue).
        if *class == ShipClass::Narlu && st.timer_a > 0.0 {
            let f = st.timer_a / 2.0;
            let col = Color::srgb(f, 0.0, 1.0 - f);
            let mut p = pos.0;
            for i in 0..7u32 {
                let h = crate::rng::mix64((t * 30.0) as u64 * 31 + i as u64);
                let a = (h % 360) as f32 * PI / 180.0;
                let q = p + Vec2::from_angle(a) * 12.0;
                gizmos.line_2d(p, q, col);
                p = q;
            }
        }
    }
    for h in &habs {
        for f in &h.fx {
            let b = f.a + md(f.a, f.b);
            let c = Color::srgb(f.color[0], f.color[1], f.color[2]);
            lasers.line(f.a, b, c);
            gizmos.line_2d(f.a, b, c);
        }
    }
    for p in &poisoned {
        let pulse = 0.5 + 0.5 * (t * 6.0).sin();
        gizmos.circle_2d(p.0, 30.0 + 4.0 * pulse, Color::srgba(0.2, 0.9, 0.1, 0.5));
    }
}

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            ((
                (
                    tick_mekpi,
                    tick_mek_saws.after(tick_mekpi),
                    tick_moisp,
                    tick_moisp_missiles,
                    tick_moisp_blobs,
                    tick_narlu,
                    handle_narlu_contacts.before(crate::ship::handle_projectile_hits),
                    tick_narlu_poison,
                    tick_nisha,
                    tick_oliha,
                    tick_habitats.after(tick_oliha),
                ),
                (
                    tick_ostdi,
                    tick_ostor,
                    tick_orion_missiles,
                    tick_orion_bombs.after(tick_ostor),
                    tick_panav,
                    tick_panav_feathers,
                    tick_panav_crystals,
                    tick_phepa,
                    tick_phepa_pods.after(tick_phepa),
                    tick_plala,
                    tick_qlore,
                    tick_qlore_limpets,
                ),
                tick_b5_upkeep,
            )
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(
            FixedUpdate,
            (nisha_drive.after(crate::ship::apply_player_input).after(tick_nisha).run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(Update, (animate_b5, pose_b5_hulls.after(crate::ship::swap_rotation_frame), draw_b5));
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B5State>()
        .rollback_component::<B5Face>()
        .rollback_component::<B5Anim>()
        .rollback_component::<B5Fx>()
        .rollback_component::<B5Look>()
        .rollback_component::<OlihaRightArm>()
        .rollback_component::<MekSaw>()
        .rollback_component::<MoispMissile>()
        .rollback_component::<MoispBlob>()
        .rollback_component::<NarluGas>()
        .rollback_component::<NarluPoison>()
        .rollback_component::<Habitat>()
        .rollback_component::<OrionMissile>()
        .rollback_component::<OrionBomb>()
        .rollback_component::<PanavCrystal>()
        .rollback_component::<PanavFeather>()
        .rollback_component::<PhepaPod>()
        .rollback_component::<QloreLimpet>();
}
