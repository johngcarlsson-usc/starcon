//! TW-Light ports, batch b8: uosli, utwde, velcr, venke, virli, vuvji, xilcr, xxxas, xxxma, yevme, yusra, zeksh.
//! Ported from `reference/tw-light/src/ships/shp<code>.cpp` + `.ini`.
//!
//! Uoi Slicer (uosli), Utwig Defender (utwde), Velron Cruiser (velcr),
//! Ven-Kek Vectora (venke), Virtao Limb (virli), Vuv Jinx (vuvji), Xillz
//! Crescent (xilcr), Space Monster Assimilator (xxxas), Space Monster
//! Mangler (xxxma), Yev Mech (yevme), Yush Ranger (yusra) and Zekfahan
//! Shocker (zeksh).
//!
//! Unit conversions follow `mhelpers.cpp` (see `crate::sc3`): velocity
//! ×9.6, range ×40, rates (f+1)·50 ms, `scale_acceleration(a, h)` =
//! a·192/(1+h) u/s². One TW pixel is one world unit, so a TW velocity in
//! px/ms is ×1000 u/s. TW angles grow clockwise on screen; ours grow
//! counter-clockwise, so a TW "angle + a" becomes a turn by −a here. A TW
//! shot offset `(x, y)` is `x` to the right of the hull, `y` along the
//! nose. Effects the original evaluates once per TW game frame (25 ms)
//! run on a 25 ms accumulator so their rates match.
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
    sc2_turning, Asteroid, Battery, ControlJam, Crew, Homing, Invisible, OverspeedAllowance, Planet, Projectile,
    ShieldActive, Ship, ShipClass, ShipPhysicsDerived, SC2_RANGE_SCALE, SC2_VEL_SCALE,
};

pub const CLASSES: &[ShipClass] = &[
    ShipClass::Uosli,
    ShipClass::Utwde,
    ShipClass::Velcr,
    ShipClass::Venke,
    ShipClass::Virli,
    ShipClass::Vuvji,
    ShipClass::Xilcr,
    ShipClass::Xxxas,
    ShipClass::Xxxma,
    ShipClass::Yevme,
    ShipClass::Yusra,
    ShipClass::Zeksh,
];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW game frame (TicRate 40).
const TW_FRAME: f32 = 0.025;
/// `scale_acceleration(a, 0)` per unit of `a`, in u/s².
const ACC: f32 = 0.48 / 0.05 / 0.05;
/// TW `MAX_SPEED` (1 px/ms).
const TW_MAX_SPEED: f32 = 1000.0;

fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    let r = match class {
        ShipClass::Uosli => 40.0,
        ShipClass::Utwde => 22.0,
        ShipClass::Velcr => 22.0,
        ShipClass::Venke => 32.0,
        ShipClass::Virli => 26.0,
        ShipClass::Vuvji => 20.0,
        ShipClass::Xilcr => 24.0,
        ShipClass::Xxxas => 13.0,
        ShipClass::Xxxma => 20.0,
        ShipClass::Yevme => 22.0,
        ShipClass::Yusra => 24.0,
        ShipClass::Zeksh => 40.0,
        _ => return None,
    };
    Some(r)
}

pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    // Every ship here is driven by this module's own systems.
    None
}

/// utwde / velcr carry two 64-frame sets, `ship_s0_NNNN_bmp` (lights off)
/// and `ship_s1_NNNN_bmp` (lights on, engine powered). With the shipped
/// `.ini`s the Defender always shows `s1`; the Cruiser shows `s1` while
/// its battery is at or above `MinBattForThrust` and swaps to `s0` below
/// it (`B8Look`). vuvji ships `ship_sNNNN_bmp`. All are 0-indexed,
/// frame 0 = north, clockwise like the rest of the roster.
pub fn rotation_frame_filename(class: ShipClass, frame: usize) -> Option<String> {
    match class {
        ShipClass::Utwde | ShipClass::Velcr => Some(format!("ship_s1_{:04}_bmp.png", frame)),
        ShipClass::Vuvji => Some(format!("ship_s{:04}_bmp.png", frame)),
        _ => None,
    }
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    let mut st = B8State::default();
    match class {
        ShipClass::Uosli => {
            ec.with_children(|c| {
                c.spawn((
                    UosliTurret,
                    Sprite { image: assets.load(sprite_path("uosli", "shot_s01")), custom_size: Some(Vec2::splat(96.0)), ..default() },
                    Transform::from_xyz(0.0, 0.0, 0.01),
                ));
            });
        }
        ShipClass::Velcr => {
            let frames = frames(assets, "velcr", (0..64).map(|i| format!("ship_s0_{i:04}_bmp")));
            ec.insert(B8Look { frames, rotated: true, on: false, idx: 0 });
            st.count = 2;
        }
        ShipClass::Venke => {
            let frames = frames(assets, "venke", (0..8).map(|i| format!("shot_b{i:02}_bmp")));
            ec.with_children(|c| {
                c.spawn((
                    VenkeFlame { frames: frames.clone() },
                    Sprite { image: frames[0].clone(), custom_size: Some(Vec2::splat(120.0)), ..default() },
                    Transform::from_xyz(0.0, -100.0, -0.01),
                    Visibility::Hidden,
                ));
            });
        }
        ShipClass::Xxxas => {
            let frames = frames(assets, "xxxas", (1..=3).map(|i| format!("ship_s{i:02}")));
            ec.insert(B8Look { frames, rotated: false, on: true, idx: 0 });
            st.damage = 1;
        }
        ShipClass::Xxxma => {
            let frames_b = frames(assets, "xxxma", (1..=4).map(|i| format!("ship_s{i:02}")));
            ec.insert(B8Look { frames: frames_b, rotated: false, on: true, idx: 0 });
            let tent = frames(assets, "xxxma", (1..=4).map(|i| format!("shot_a{i:02}")));
            ec.with_children(|c| {
                c.spawn((
                    XxxmaTentacle { frames: tent.clone() },
                    Sprite { image: tent[0].clone(), custom_size: Some(Vec2::new(70.0, 52.0)), ..default() },
                    Transform::from_xyz(0.0, 52.0, 0.01),
                    Visibility::Hidden,
                ));
            });
        }
        ShipClass::Yevme => {
            let saber = frames(assets, "yevme", (1..=5).map(|i| format!("shot_a{i:02}")));
            ec.with_children(|c| {
                c.spawn((
                    YevSaberFx { frames: saber.clone() },
                    Sprite { image: saber[0].clone(), custom_size: Some(Vec2::splat(100.0)), ..default() },
                    Transform::from_xyz(0.0, 40.0, 0.01),
                    Visibility::Hidden,
                ));
                c.spawn((
                    YevShieldFx,
                    Sprite { image: assets.load(sprite_path("yevme", "shot_b01")), custom_size: Some(Vec2::splat(60.0)), ..default() },
                    Transform::from_xyz(0.0, 27.0, 0.01),
                    Visibility::Hidden,
                ));
            });
        }
        _ => {}
    }
    ec.insert(st);
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// A short-lived line drawn by `draw_b8`.
#[derive(Debug, Clone)]
pub struct LineFx {
    pub a: Vec2,
    pub b: Vec2,
    pub life: f32,
    pub color: [f32; 3],
}

/// Uoi rotating laser (`RotatingLaser`): sweeps clockwise around the hull
/// from the nose while it shrinks; gone at the first thing it touches.
#[derive(Debug, Clone)]
pub struct RotLaser {
    pub relangle: f32,
    pub age: f32,
}

/// Mangler tentacle latch (`XXXMangler::inflict_damage`).
#[derive(Debug, Clone)]
pub struct ManglerLatch {
    pub target: Entity,
    pub grab_angle: f32,
    pub grab_dist: f32,
    pub grab_ship_angle: f32,
    pub dmg_left: i32,
    pub period: f32,
    pub timer: f32,
}

/// Per-ship state for every class in this batch. Generic slots are
/// documented at the systems that use them.
#[derive(Component, Debug, Default, Clone)]
pub struct B8State {
    pub weapon_cd: f32,
    /// `weapon_cd` as last seen by `ship::recharge_reset_on_fire`; a rise
    /// since then means the weapon fired.
    pub cd_seen: f32,
    pub special_cd: f32,
    pub timer_a: f32,
    pub timer_b: f32,
    pub acc: f32,
    pub value: f32,
    pub value2: f32,
    pub count: i32,
    pub flag: bool,
    pub flag2: bool,
    pub init: bool,
    pub last_crew: i32,
    pub base_speed: f32,
    pub base_recharge: i32,
    pub orig_speed: f32,
    pub orig_accel: f32,
    pub orig_drain: i32,
    pub damage: i32,
    pub ent: Option<Entity>,
    pub slots: [Option<Entity>; 4],
    pub klast: usize,
    pub lasers: Vec<RotLaser>,
    pub hits: Vec<(Entity, f32)>,
    pub fx: Vec<LineFx>,
    pub latch: Option<ManglerLatch>,
}

/// Shots whose sprite turns to face their velocity.
#[derive(Component, Debug, Clone, Copy)]
pub struct B8Face;

/// Visual: looping frame animation.
#[derive(Component, Debug, Clone)]
pub struct B8Anim {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub age: f32,
}

/// One-shot animation spawned by the simulation; aged and despawned in
/// the simulation, drawn by `animate_b8`.
#[derive(Component, Debug, Clone)]
pub struct B8Fx {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub age: f32,
    pub at: Vec2,
    pub follow: Option<Entity>,
}

/// Visual: alternate hull art. `rotated`: a 64-frame set picked by
/// heading (Velron lights off); otherwise single images picked by `idx`
/// (the Space Monsters' body animation).
#[derive(Component, Debug, Clone)]
pub struct B8Look {
    pub frames: Vec<Handle<Image>>,
    pub rotated: bool,
    pub on: bool,
    pub idx: usize,
}

/// Visual children.
#[derive(Component, Debug, Clone)]
pub struct UosliTurret;
#[derive(Component, Debug, Clone)]
pub struct VenkeFlame {
    pub frames: Vec<Handle<Image>>,
}
#[derive(Component, Debug, Clone)]
pub struct XxxmaTentacle {
    pub frames: Vec<Handle<Image>>,
}
#[derive(Component, Debug, Clone)]
pub struct YevSaberFx {
    pub frames: Vec<Handle<Image>>,
}
#[derive(Component, Debug, Clone)]
pub struct YevShieldFx;

/// Utwig / Velron power bolt (`VelronCrBolt`): damage and sprite fade
/// with the distance flown.
#[derive(Component, Debug, Clone)]
pub struct ChargeBolt {
    pub code: &'static str,
    pub max_damage: i32,
    pub ref_damage: i32,
    pub range: f32,
    pub d: f32,
    pub speed: f32,
}

/// Utwig crew pod (`UtwigDefenderCrewPodPP`).
#[derive(Component, Debug, Clone)]
pub struct UtwdePod {
    pub mother: Entity,
    pub life: f32,
    pub angle: f32,
}

/// Vuv Jinx line shot: invisible, trails magenta sparks.
#[derive(Component, Debug, Clone, Copy)]
pub struct VuvTrail;

/// Xillz orbiter (`XillzCrescentOrbiter`).
#[derive(Component, Debug, Clone)]
pub struct XilOrbiter {
    pub owner: Entity,
    pub slot: usize,
    pub armour: f32,
    pub centre: Option<Entity>,
}

/// Mangler spider mine (`IlwrathSpiderMine`).
#[derive(Component, Debug, Clone)]
pub struct SpiderMine {
    pub owner: Entity,
    pub slot: usize,
    pub life: f32,
    pub step: f32,
    pub idx: i32,
    pub inc: i32,
    pub angle: f32,
}

/// Something stopped dead by a spider mine (`IlwrathStop`).
#[derive(Component, Debug, Clone)]
pub struct B8Frozen {
    pub remaining: f32,
    pub saved: Vec2,
}

/// Yush spear (`YushSpear`).
#[derive(Component, Debug, Clone)]
pub struct YushSpear {
    pub owner: Entity,
    pub slot: usize,
    pub released: bool,
    pub life: f32,
    pub armour: i32,
    pub latched: Option<Entity>,
    pub rel_angle: f32,
    pub old_angle: f32,
    pub rel_dist: f32,
}

/// Zekfahan shockwave (`Shockwave`): passes through everything, hitting
/// what it overlaps once per TW frame.
#[derive(Component, Debug, Clone)]
pub struct ZekWave {
    pub owner: Entity,
    pub slot: usize,
    pub life: f32,
    pub acc: f32,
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
/// World position of a ship-local offset (x to the right, y along the nose).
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
fn atan(v: Vec2) -> f32 {
    v.y.atan2(v.x)
}
fn unit(a: f32) -> Vec2 {
    Vec2::new(a.cos(), a.sin())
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

/// Distance from `p` to the segment `a`→`a + ab`.
fn seg_dist(a: Vec2, ab: Vec2, p: Vec2) -> f32 {
    let ap = md(a, p);
    let t = (ap.dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    (ap - ab * t).length()
}

/// Spawn a sprite projectile (`size` is the drawn sprite size).
#[allow(clippy::too_many_arguments)]
fn shot(
    commands: &mut Commands,
    assets: &AssetServer,
    owner: Entity,
    slot: usize,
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
            B8Face,
            Sprite { image: assets.load(sprite), custom_size: Some(size), ..default() },
            Transform::from_translation(at.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle((size.min_element() * 0.4).max(3.0)),
            // Explicit firer layers (the on-add hook only stamps them when
            // none are present; being explicit keeps own-ship filtering
            // independent of spawn order / helper bundles).
            (Sensor, crate::ship::projectile_layers(slot)),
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
            // Slow/resting bodies (spider mines, pods) must never sleep: a
            // sleeping body can desync. Rollback-registered by b6.
            SleepingDisabled,
            Position(at),
            rot,
            LinearVelocity(vel),
            AngularVelocity::ZERO,
        ))
        .id()
}

fn spawn_fx(commands: &mut Commands, frames: Vec<Handle<Image>>, frame_s: f32, at: Vec2, follow: Option<Entity>, size: f32, rot: f32) {
    commands.spawn((
        Sprite { image: frames.first().cloned().unwrap_or_default(), custom_size: Some(Vec2::splat(size)), ..default() },
        B8Fx { frames, frame_s, age: 0.0, at, follow },
        Transform::from_translation(at.extend(0.7)).with_rotation(Quat::from_rotation_z(rot)),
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
}

type ShipInfoQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Ship, &'static Position, &'static LinearVelocity, &'static Rotation, &'static ShipClass, Has<Invisible>),
>;

fn gather(q: &ShipInfoQuery) -> Vec<ShipInfo> {
    let mut v: Vec<ShipInfo> = q
        .iter()
        .map(|(e, s, p, v, r, c, inv)| ShipInfo {
            e,
            slot: s.player_slot,
            pos: p.0,
            vel: v.0,
            angle: angle_of(r),
            radius: crate::ship::physics_spec(*c).collider_radius,
            mass: s.stats.mass,
            invisible: inv,
        })
        .collect();
    v.sort_by_key(|s| (s.slot, bits(s.pos)));
    v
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

/// The scalar stats a system needs while it mutates `Ship`.
#[derive(Clone, Copy)]
struct Stats8 {
    weapon_drain: i32,
    weapon_rate: f32,
    special_drain: i32,
    special_rate: f32,
    speed_max: f32,
    mass: f32,
}

impl Stats8 {
    fn of(s: &crate::ship::ShipStats) -> Self {
        Self {
            weapon_drain: s.weapon_drain,
            weapon_rate: s.weapon_rate,
            special_drain: s.special_drain,
            special_rate: s.special_rate,
            speed_max: s.speed_max,
            mass: s.mass,
        }
    }
}

fn gate(held: bool, cd: f32, batt: &Battery, drain: i32) -> bool {
    held && cd <= 0.0 && batt.current >= drain
}

fn tick_cds(st: &mut B8State, dt: f32) {
    if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
    if st.special_cd > 0.0 { st.special_cd -= dt; }
}

type ShotQuery<'w, 's> = Query<'w, 's, (Entity, &'static Projectile, &'static Position), Without<Ship>>;
type RockQuery<'w, 's> = Query<'w, 's, (Entity, &'static Position, &'static Asteroid), (Without<Ship>, Without<Projectile>)>;

/// (entity, owner slot, position, damage), sorted by position.
fn shot_list(shots: &ShotQuery, owners: &Query<&Ship>) -> Vec<(Entity, usize, Vec2, i32)> {
    let mut v: Vec<(Entity, usize, Vec2, i32)> = shots
        .iter()
        .map(|(e, p, sp)| (e, owners.get(p.owner).map(|o| o.player_slot).unwrap_or(usize::MAX), sp.0, p.damage))
        .collect();
    v.sort_by_key(|s| bits(s.2));
    v
}

fn rock_list(rocks: &RockQuery) -> Vec<(Entity, Vec2, f32)> {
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

// ---------------------------------------------------------------------
// Uoi Slicer
// ---------------------------------------------------------------------

const UOSLI_LASER_LIFE: f32 = 281.0 * 0.05;
const UOSLI_LASER_RANGE: f32 = 4.0 * RANGE;

/// Fire (special released): a missile from the turret (4 damage). Left /
/// right swing the turret, not the ship, unless special is held. Fire +
/// special: a laser springs from the nose and sweeps clockwise round the
/// hull for 14 s, shrinking as it goes; it is spent on the first thing it
/// touches (1 damage). `B8State`: `value` = turret angle (TW, clockwise),
/// `value2` = turret sub-step accumulator, `lasers` = live lasers.
#[allow(clippy::type_complexity)]
fn tick_uosli(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: ShotQuery,
    rocks: RockQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B8State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let mut shot_l: Option<Vec<(Entity, usize, Vec2, i32)>> = None;
    let mut rock_l: Option<Vec<(Entity, Vec2, f32)>> = None;
    let step = TAU / 64.0;
    let turret_rate = sc2_turning(2.0);
    let laser_rate = sc2_turning(8.0);
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Uosli {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        let spec = inputs.pressed(slot, input::INPUT_SPECIAL);
        // `calculate_turn_turret`: the turret moves in 1/64-turn steps.
        if !spec {
            if inputs.pressed(slot, input::INPUT_LEFT) {
                st.value2 -= dt * turret_rate;
            }
            if inputs.pressed(slot, input::INPUT_RIGHT) {
                st.value2 += dt * turret_rate;
            }
            while st.value2.abs() > step {
                if st.value2 < 0.0 {
                    st.value -= step;
                    st.value2 += step;
                } else {
                    st.value += step;
                    st.value2 -= step;
                }
            }
            st.value = st.value.rem_euclid(TAU);
        }
        if fire && !spec && gate(true, st.weapon_cd, &batt, s.weapon_drain) {
            let dir = turn(fwd(rot), -st.value);
            let speed = 90.0 * VEL;
            shot(&mut commands, &assets, e, ship.player_slot, pos.0 + dir * 50.0, dir, Vec2::ZERO, speed, 4, 40.0 * RANGE / speed, sprite_path("uosli", "shot_a01"), Vec2::splat(16.0));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if fire && spec && gate(true, st.special_cd, &batt, s.special_drain) {
            st.lasers.push(RotLaser { relangle: 0.0, age: 0.0 });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.lasers.is_empty() {
            continue;
        }
        let shots_v = shot_l.get_or_insert_with(|| shot_list(&shots, &owners));
        let rocks_v = rock_l.get_or_insert_with(|| rock_list(&rocks));
        let mut keep = Vec::with_capacity(st.lasers.len());
        for mut l in std::mem::take(&mut st.lasers) {
            l.relangle += laser_rate * dt;
            l.age += dt;
            if l.age >= UOSLI_LASER_LIFE {
                continue;
            }
            let len = UOSLI_LASER_RANGE * (1.0 - l.age / UOSLI_LASER_LIFE);
            let dir = turn(fwd(rot), -l.relangle);
            let origin = pos.0 + dir * 50.0;
            let (_, hit) = laser_trace(origin, dir, len, slot, &ships, shots_v, rocks_v);
            match hit {
                Some(LaserHit::Ship(k)) => {
                    if let Ok((mut c, sh)) = crews.get_mut(ships[k].e) {
                        hurt(&mut c, sh, 1);
                    }
                }
                Some(LaserHit::Shot(k)) => {
                    let se = shots_v[k].0;
                    commands.entity(se).sim_despawn();
                    shots_v.remove(k);
                }
                Some(LaserHit::Rock(k)) => {
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, rocks_v[k].1, 24.0);
                    commands.entity(rocks_v[k].0).sim_despawn();
                    rocks_v.remove(k);
                }
                None => keep.push(l),
            }
        }
        st.lasers = keep;
    }
}

/// Left / right turn the turret, not the hull, unless special is held.
fn uosli_move(
    inputs: Res<input::SlotInputs>,
    mut q: Query<(&Ship, &ShipClass, &mut AngularVelocity, &mut ConstantTorque)>,
) {
    for (ship, class, mut av, mut torque) in &mut q {
        if *class != ShipClass::Uosli {
            continue;
        }
        if !inputs.pressed(ship.player_slot, input::INPUT_SPECIAL) {
            av.0 = 0.0;
            torque.0 = 0.0;
        }
    }
}

// ---------------------------------------------------------------------
// Utwig Defender / Velron Cruiser: the power bolt
// ---------------------------------------------------------------------

/// Bolt numbers from the `.ini` (`[Weapon]` Min/Max pairs).
struct BoltSpec {
    code: &'static str,
    range: (f32, f32),
    vel: (f32, f32),
    damage: (i32, i32),
}

/// `activate_weapon`: the shot's power is the battery left after the
/// drain; firing empties the battery. Returns (speed, damage).
#[allow(clippy::too_many_arguments)]
fn fire_bolt(
    commands: &mut Commands,
    assets: &AssetServer,
    e: Entity,
    slot: usize,
    pos: Vec2,
    rot: &Rotation,
    batt: &mut Battery,
    drain: i32,
    spec: &BoltSpec,
) -> (f32, i32) {
    let r = (batt.current - drain) as f32 / batt.max.max(1) as f32;
    batt.current = 0;
    let wv = (spec.vel.0 + (spec.vel.1 - spec.vel.0) * r) * VEL;
    let wd = spec.damage.0 + ((spec.damage.1 - spec.damage.0) as f32 * r).ceil() as i32;
    let range = spec.range.0 * RANGE + ((spec.range.1 - spec.range.0) * RANGE * r).ceil();
    let at = local(pos, rot, Vec2::new(0.0, 46.0 + 16.0));
    let idx = ((40.0 * (spec.damage.1 - wd) as f32 / spec.damage.1 as f32).floor() as i32).clamp(0, 39);
    let b = shot(commands, assets, e, slot, at, fwd(rot), Vec2::ZERO, wv, wd, range / wv.max(1.0), sprite_path(spec.code, &format!("shot_a_{idx:04}_bmp")), Vec2::splat(32.0));
    commands.entity(b).remove::<B8Face>().insert(ChargeBolt {
        code: spec.code,
        max_damage: wd,
        ref_damage: spec.damage.1,
        range,
        d: 0.0,
        speed: wv,
    });
    (wv, wd)
}

/// `VelronCrBolt::calculate`: damage = max·(range − d)/range, rounded.
fn tick_bolts(time: Res<Time<Physics>>, mut q: Query<(&mut ChargeBolt, &mut Projectile)>) {
    let dt = time.delta_secs();
    for (mut b, mut p) in &mut q {
        b.d += b.speed * dt;
        let tmp = (b.max_damage as f32 * (b.range - b.d) / b.range.max(1.0)).max(0.0);
        let fl = tmp.floor();
        p.damage = fl as i32 + ((tmp - fl) * 2.0).floor() as i32;
    }
}

const UTWDE_BOLT: BoltSpec = BoltSpec { code: "utwde", range: (10.0, 60.0), vel: (65.0, 95.0), damage: (1, 4) };
const VELCR_BOLT: BoltSpec = BoltSpec { code: "velcr", range: (10.0, 60.0), vel: (65.0, 95.0), damage: (4, 18) };

/// Fire: the power bolt (1–4 damage by charge, fading with distance;
/// empties the battery). Special: 10 s of personal shields for the crew —
/// damage taken throws crewmen out in pods (one per point) instead of
/// killing them. Pods fly off along the impact, loop back and rejoin
/// whichever ship touches them; shots and asteroids destroy them.
/// `B8State`: `timer_a` = shield time left, `last_crew` = crew last tick.
#[allow(clippy::type_complexity)]
fn tick_utwde(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B8State, &mut Battery, &Crew)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, ship, class, pos, rot, vel, mut st, mut batt, crew) in &mut q {
        if *class != ShipClass::Utwde {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if !st.init {
            st.init = true;
            st.last_crew = crew.current;
        }
        if st.timer_a > 0.0 && crew.current < st.last_crew {
            let lost = st.last_crew - crew.current;
            let mut rng = rand.keyed(salt("utwde_pods"), ship_key(slot, pos.0));
            // Pods travel along the impact (away from the attacker).
            let impact = nearest_enemy(&ships, slot, pos.0, f32::INFINITY)
                .map(|t| atan(md(t.pos, pos.0)))
                .unwrap_or(atan(-fwd(rot)));
            for _ in 0..lost {
                let a = impact + FRAC_PI_4 * (1.0 - 2.0 * rng.0.f32());
                let at = pos.0 + unit(a) * 0.8 * 92.0;
                let p = body(&mut commands, assets.load(sprite_path("utwde", "shot_c00_bmp")), 32.0, at, rotation_for(unit(a)), unit(a) * 30.0 * VEL + vel.0, 0.4);
                commands.entity(p).insert(UtwdePod { mother: e, life: 20.0, angle: a });
            }
        }
        st.last_crew = crew.current;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            fire_bolt(&mut commands, &assets, e, ship.player_slot, pos.0, rot, &mut batt, s.weapon_drain, &UTWDE_BOLT);
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            st.timer_a = 10.0;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        st.timer_a = (st.timer_a - dt).max(0.0);
    }
}

/// Crew pods turn toward the Defender (1.3 rad/s), accelerate to 288 and
/// give their crewman to the first ship they touch.
#[allow(clippy::type_complexity)]
fn tick_utwde_pods(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: ShotQuery,
    rocks: Query<(&Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    mut pods: Query<(Entity, &mut UtwdePod, &Position, &mut LinearVelocity, &mut Rotation), (Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut crews: Query<&mut Crew>,
) {
    let dt = time.delta_secs();
    if pods.is_empty() {
        return;
    }
    let ships = gather(&info);
    let shots = shot_list(&shots, &owners);
    let turn_rate = sc2_turning(5.0);
    let accel = 6.0 * ACC;
    let vmax = 30.0 * VEL;
    // Applied in pod-position order so two pods can't race for a crewman slot.
    let mut order: Vec<(Entity, (u32, u32))> = pods.iter().map(|(e, _, p, ..)| (e, bits(p.0))).collect();
    order.sort_by_key(|o| o.1);
    for (pe, _) in order {
        let Ok((_, mut p, pp, mut pv, mut pr)) = pods.get_mut(pe) else { continue };
        p.life -= dt;
        let Some(mother) = ships.iter().find(|s| s.e == p.mother).copied() else {
            commands.entity(pe).sim_despawn();
            continue;
        };
        if p.life <= 0.0 {
            commands.entity(pe).sim_despawn();
            continue;
        }
        let da = wrap_pi(atan(md(pp.0, mother.pos)) - p.angle);
        p.angle += da.signum() * (turn_rate * dt).min(da.abs());
        pv.0 = tw_accel(pv.0, unit(p.angle) * accel * dt, vmax);
        *pr = rotation_for(unit(p.angle));
        let taker = ships
            .iter()
            .map(|s| (s, md(pp.0, s.pos).length()))
            .filter(|(s, d)| *d < 8.0 + s.radius)
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.slot.cmp(&b.0.slot)))
            .map(|(s, _)| s.e);
        if let Some(t) = taker {
            if let Ok(mut c) = crews.get_mut(t) {
                c.current = (c.current + 1).min(c.max);
            }
            commands.entity(pe).sim_despawn();
            continue;
        }
        let hit_rock = rocks.iter().any(|(rp, a)| md(pp.0, rp.0).length() < 8.0 + a.radius);
        let hit_shot = shots.iter().any(|(_, sl, sp, _)| *sl != mother.slot && md(pp.0, *sp).length() < 8.0 + 5.0);
        if hit_rock || hit_shot {
            commands.entity(pe).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Velron Cruiser
// ---------------------------------------------------------------------

const VELCR_MIN_BATT: i32 = 8;

/// Velron point-defence aim (`VelronCruiser::get_aim`): the TW (clockwise)
/// angle relative to the nose that intercepts a target, if it lies inside
/// the gun's arc and range.
fn velcr_aim(gun: Vec2, my_vel: Vec2, heading: f32, tpos: Vec2, tvel: Vec2, arc: (f32, f32)) -> Option<f32> {
    let speed = 100.0 * VEL;
    let range = 6.0 * RANGE;
    let tv = tvel - my_vel;
    let r = md(gun, tpos);
    let r2 = r.length_squared();
    let u2 = speed * speed;
    let d2v = u2 - tv.length_squared();
    let t0 = r.dot(tv);
    let t = if (d2v / u2).abs() > 0.01 {
        let q = t0 * t0 + r2 * d2v;
        if q <= 0.0 {
            return None;
        }
        let q = q.sqrt();
        let p = (t0 + q) / d2v;
        let q2 = (t0 - q) / d2v;
        let t = if p > 0.0 { p } else { q2 };
        if t < 0.0 {
            return None;
        }
        t
    } else {
        if t0.abs() < 1e-6 {
            return None;
        }
        let t = -0.5 * r2 / t0;
        if t < 0.0 {
            return None;
        }
        t
    };
    if t * speed > range {
        return None;
    }
    let aim = atan(tv * t + r);
    let rel = (heading - aim).rem_euclid(TAU);
    let lo = wrap_pi(rel - arc.0);
    if lo > 0.0 && wrap_pi(rel - arc.1) < 0.0 {
        Some(rel)
    } else {
        None
    }
}

/// Fire: the power bolt (4–18 damage by charge, fading with distance;
/// empties the battery, kicks the ship back). Special: both point-defence
/// guns fire a 1-damage shot each at the nearest enemy ship, shot or
/// asteroid they can lead within 240 (left gun covers the left side,
/// right gun the right); every second burst costs 1 battery. Below 8
/// battery the engines are dead (no thrust, weaker turning).
/// `B8State`: `count` = special drain counter.
#[allow(clippy::type_complexity)]
fn tick_velcr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    owners: Query<&Ship>,
    shots: ShotQuery,
    shot_vels: Query<&LinearVelocity, (With<Projectile>, Without<Ship>)>,
    rocks: RockQuery,
    rock_vels: Query<&LinearVelocity, (With<Asteroid>, Without<Ship>)>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut B8State, &mut Battery, &mut B8Look, Option<&mut OverspeedAllowance>)>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let mut q = set.p1();
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt, mut look, allow) in &mut q {
        if *class != ShipClass::Velcr {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let (wv, wd) = fire_bolt(&mut commands, &assets, e, ship.player_slot, pos.0, rot, &mut batt, s.weapon_drain, &VELCR_BOLT);
            // Recoil ∝ power² (`accelerate(this, angle + PI, ...)`).
            let kick = 20.0 * VEL * wv * wd as f32 / (18.0 * 95.0 * VEL);
            let cap = 40.0 * VEL;
            vel.0 = tw_accel(vel.0, -fwd(rot) * kick, cap);
            let sp = vel.0.length();
            allow_overspeed(&mut commands, e, allow, sp, s.speed_max * VEL);
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            // SpecialDrainDivisor 2: every other burst is free.
            st.count -= 1;
            if st.count <= 0 {
                st.count = 2;
                batt.current -= s.special_drain;
            }
            st.special_cd += frames_s(s.special_rate as f32);
            let heading = atan(fwd(rot));
            let mut rng = rand.keyed(salt("velcr_pd"), ship_key(slot, pos.0));
            // (gun, arc, default) — TW angles, clockwise from the nose.
            let guns = [
                (Vec2::new(11.5, -16.5), (15.0_f32, 195.0_f32), 90.0_f32),
                (Vec2::new(-11.5, -16.5), (165.0, 345.0), 270.0),
            ];
            for (off, arc, mid) in guns {
                let gun = local(pos.0, rot, off);
                let arc = (arc.0.to_radians(), arc.1.to_radians());
                let mut best: Option<(f32, f32)> = None;
                let mut consider = |tp: Vec2, tv: Vec2| {
                    let d = md(gun, tp).length();
                    if d > 6.0 * RANGE {
                        return;
                    }
                    if let Some(a) = velcr_aim(gun, vel.0, heading, tp, tv, arc) {
                        if best.map_or(true, |b| d < b.0) {
                            best = Some((d, a));
                        }
                    }
                };
                for t in ships.iter().filter(|t| t.slot != slot && !t.invisible) {
                    consider(t.pos, t.vel);
                }
                for (se, p, sp) in &shots {
                    let theirs = owners.get(p.owner).map(|o| o.player_slot != slot).unwrap_or(true);
                    if theirs {
                        consider(sp.0, shot_vels.get(se).map(|v| v.0).unwrap_or(Vec2::ZERO));
                    }
                }
                for (re, rp, _) in &rocks {
                    consider(rp.0, rock_vels.get(re).map(|v| v.0).unwrap_or(Vec2::ZERO));
                }
                let rel = best.map_or(mid.to_radians(), |b| b.1);
                let shift = (rng.0.f32() * 2.0 - 1.0) * 2.0_f32.to_radians();
                let dir = turn(fwd(rot), -(rel + shift));
                let speed = 100.0 * VEL;
                shot(&mut commands, &assets, e, ship.player_slot, gun, dir, vel.0, speed, 1, 6.0 * RANGE / speed, sprite_path("velcr", "shot_c00_bmp"), Vec2::splat(24.0));
            }
        }
        look.on = batt.current < VELCR_MIN_BATT;
    }
}

/// `calculate_thrust` / `calculate_turn_*`: below 8 battery, no thrust
/// and turning scaled by 1 − (1 − batt/8)².
fn velcr_move(mut q: Query<(&ShipClass, &Battery, &mut AngularVelocity, &mut crate::ship::ThrustForce)>) {
    for (class, batt, mut av, mut force) in &mut q {
        if *class != ShipClass::Velcr || batt.current >= VELCR_MIN_BATT {
            continue;
        }
        force.0 = Vec2::ZERO;
        let tmp = 1.0 - batt.current.max(0) as f32 / VELCR_MIN_BATT as f32;
        av.0 *= 1.0 - tmp * tmp;
    }
}

// ---------------------------------------------------------------------
// Ven-Kek Vectora
// ---------------------------------------------------------------------

/// Flame placement per `thrustFacingNumber` (−2..2): (TW rotation of the
/// nose vector in degrees, distance × hull size, spark direction).
fn venke_facing(n: i32) -> (f32, f32, f32) {
    match n {
        -2 => (120.0, 0.65, 0.5 * PI),
        -1 => (150.5, 0.86, 0.75 * PI),
        1 => (209.5, 0.86, 1.25 * PI),
        2 => (240.0, 0.65, 1.5 * PI),
        _ => (180.0, 0.91, PI),
    }
}

fn venke_facing_number(l: bool, r: bool, th: bool) -> i32 {
    match (l, r, th) {
        (true, false, false) => 2,
        (true, false, true) => 1,
        (false, true, true) => -1,
        (false, true, false) => -2,
        _ => 0,
    }
}

/// Fire: alternating twin guns, 1 damage, range 580. The engine flame
/// burns anything it touches (10 damage/s) and sheds sparks astern (2
/// every 125 ms, 1 damage each) whenever the ship thrusts or turns.
/// Special: a 2 s afterburner — full thrust, accel ×2, top speed ×1.5,
/// the flame burns at 30/s and sparks fly faster and wider. Thrusting
/// straight ahead gives ×1.5 accel and top speed; turning on the spot is
/// ×1.5 faster. `B8State`: `flag` = afterburner, `timer_a` = its time
/// left, `acc` = spark timer, `count` = gun side, `flag2` = flame lit,
/// `value2` = flame facing number, `hits` = fractional flame damage.
#[allow(clippy::type_complexity)]
fn tick_venke(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B8State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Venke {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            st.count = if st.count > 0 { -1 } else { 1 };
            let at = local(pos.0, rot, Vec2::new(110.0 * 0.19 * st.count as f32, 110.0 * 0.27));
            let speed = 100.0 * VEL;
            shot(&mut commands, &assets, e, ship.player_slot, at, fwd(rot), vel.0 * 0.5, speed, 1, 14.5 * RANGE / speed, sprite_path("venke", "shot_a00_bmp"), Vec2::splat(25.0));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            st.flag = true;
            st.timer_a = 2.0;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.flag {
            st.timer_a -= dt;
            if st.timer_a <= 0.0 {
                st.flag = false;
            }
        }
        let ab = st.flag;
        let l = inputs.pressed(slot, input::INPUT_LEFT);
        let r = inputs.pressed(slot, input::INPUT_RIGHT);
        let th = inputs.pressed(slot, input::INPUT_THRUST);
        let facing = venke_facing_number(l, r, th);
        st.value2 = facing as f32;
        st.flag2 = l || r || th || ab;
        let (rot_deg, dist, spark_off) = venke_facing(facing);
        // Sparks: 8/s normal, 12/s afterburner, two at a time.
        let thresh = if ab { 1.0 / 12.0 } else { 1.0 / 8.0 };
        st.acc += dt;
        if st.acc > thresh {
            st.acc -= thresh;
            if st.flag2 {
                let mut rng = rand.keyed(salt("venke_sparks"), ship_key(slot, pos.0));
                let (var, speed, range) = if ab { (45, 37.5 * VEL, 5.25 * RANGE) } else { (25, 25.0 * VEL, 3.5 * RANGE) };
                for _ in 0..2 {
                    let d = (rng.0.i32(0..=2 * var) - var) as f32;
                    let dir = turn(fwd(rot), -(spark_off + d.to_radians()));
                    let at = local(pos.0, rot, Vec2::new(0.0, -110.0 * 0.375));
                    shot(&mut commands, &assets, e, ship.player_slot, at, dir, vel.0, speed, 1, range / speed, sprite_path("venke", "shot_c00_bmp"), Vec2::splat(16.0));
                }
            }
        }
        // Flame contact (`VenKekThrust::inflict_damage`): damage per second.
        if st.flag2 {
            let centre = local(pos.0, rot, turn(Vec2::Y, -rot_deg.to_radians()) * 110.0 * dist);
            let fdir = turn(fwd(rot), -(facing as f32) * FRAC_PI_4);
            let (a, ab_vec) = if ab { (centre - fdir * 57.0, fdir * 114.0) } else { (centre, fdir * 56.0) };
            let dps = if ab { 10.0 + 20.0 } else { 10.0 };
            for t in ships.iter().filter(|t| t.slot != slot) {
                if seg_dist(a, ab_vec, t.pos) < t.radius + 6.0 {
                    let i = match st.hits.iter().position(|h| h.0 == t.e) {
                        Some(i) => i,
                        None => {
                            st.hits.push((t.e, 0.0));
                            st.hits.len() - 1
                        }
                    };
                    st.hits[i].1 += dps * dt;
                    let whole = st.hits[i].1.floor();
                    if whole >= 1.0 {
                        st.hits[i].1 -= whole;
                        if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                            hurt(&mut c, sh, whole as i32);
                        }
                    }
                }
            }
        }
    }
}

/// Thrust / turn multipliers and the afterburner's forced thrust. Runs
/// after the player input has set the thrust force and turn rate.
#[allow(clippy::type_complexity)]
fn venke_move(
    mut commands: Commands,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(
        Entity,
        &Ship,
        &ShipClass,
        &LinearVelocity,
        &mut B8State,
        &mut ShipPhysicsDerived,
        &mut AngularVelocity,
        &mut crate::ship::ThrustForce,
        Option<&mut OverspeedAllowance>,
    )>,
) {
    for (e, ship, class, vel, mut st, mut d, mut av, mut force, allow) in &mut q {
        if *class != ShipClass::Venke {
            continue;
        }
        if st.base_speed <= 0.0 {
            st.base_speed = d.speed_max;
        }
        let slot = ship.player_slot;
        let l = inputs.pressed(slot, input::INPUT_LEFT);
        let r = inputs.pressed(slot, input::INPUT_RIGHT);
        let th = inputs.pressed(slot, input::INPUT_THRUST);
        let ab = st.flag;
        // NoFullTurn = 1: the afterburner always thrusts.
        let thrusting = th || ab;
        let (mut am, mut sm) = (1.0, 1.0);
        if !l && !r {
            am *= 1.5;
            sm *= 1.5;
        }
        if ab {
            am *= 2.0;
            sm *= 1.5;
        }
        if thrusting {
            force.0 = Vec2::new(0.0, d.thrust_force * am);
            d.speed_max = st.base_speed * sm;
        } else {
            force.0 = Vec2::ZERO;
            d.speed_max = st.base_speed;
            let sp = vel.0.length();
            allow_overspeed(&mut commands, e, allow, sp, st.base_speed);
        }
        if (l || r) && !th {
            av.0 *= 1.5;
        }
    }
}

// ---------------------------------------------------------------------
// Virtao Limb
// ---------------------------------------------------------------------

/// Fire: a homing missile (1 damage, long range). Special: everything
/// within 320 — enemy ships, shots, asteroids — is shoved 200 straight
/// away from the Limb (no battery spent if nothing is in range).
/// `B8State`: `timer_b` = push ring visual.
#[allow(clippy::type_complexity)]
fn tick_virli(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    owners: Query<&Ship>,
    mut rocks: Query<&mut Position, (With<Asteroid>, Without<Ship>, Without<Projectile>)>,
    mut shots: Query<(Entity, &Projectile, &mut Position), (Without<Ship>, Without<Asteroid>)>,
    mut set: ParamSet<(
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B8State, &mut Battery)>,
        Query<(Entity, &Ship, &mut Position)>,
    )>,
) {
    let dt = time.delta_secs();
    let range = 8.0 * RANGE;
    let power = 5.0 * RANGE;
    let others: Vec<(Entity, usize, Vec2)> = set.p1().iter().map(|(e, s, p)| (e, s.player_slot, p.0)).collect();
    // (pusher slot, centre, ship victims)
    let mut pushes: Vec<(usize, Vec2, Vec<Entity>)> = Vec::new();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut set.p0() {
        if *class != ShipClass::Virli {
            continue;
        }
        tick_cds(&mut st, dt);
        st.timer_b = (st.timer_b - dt).max(0.0);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 90.0 * VEL;
            let m = shot(&mut commands, &assets, e, ship.player_slot, local(pos.0, rot, Vec2::new(0.0, 40.0)), fwd(rot), vel.0 * 0.5, speed, 1, 50.0 * RANGE / speed, sprite_path("virli", "shot_a01"), Vec2::splat(20.0));
            commands.entity(m).insert(Homing { target: ship.target, turn_rate: sc2_turning(9.0) });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let hit: Vec<Entity> = others
                .iter()
                .filter(|(oe, os, op)| *oe != e && *os != slot && md(pos.0, *op).length() < range)
                .map(|(oe, ..)| *oe)
                .collect();
            let mut any = !hit.is_empty();
            // Shots and asteroids move right here (order-free: each moves once).
            for (_, p, mut sp) in &mut shots {
                let theirs = owners.get(p.owner).map(|o| o.player_slot != slot).unwrap_or(true);
                let to = md(pos.0, sp.0);
                if theirs && to.length() < range {
                    sp.0 += to.normalize_or_zero() * power;
                    any = true;
                }
            }
            for mut rp in &mut rocks {
                let to = md(pos.0, rp.0);
                if to.length() < range {
                    rp.0 += to.normalize_or_zero() * power;
                    any = true;
                }
            }
            if any {
                pushes.push((slot, pos.0, hit));
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
                st.timer_b = 0.3;
            }
        }
    }
    pushes.sort_by_key(|p| p.0);
    let mut bodies = set.p1();
    for (_, centre, hit) in pushes {
        for ve in hit {
            if let Ok((_, _, mut vp)) = bodies.get_mut(ve) {
                let to = md(centre, vp.0);
                vp.0 += to.normalize_or_zero() * power;
            }
        }
    }
}

// ---------------------------------------------------------------------
// Vuv Jinx
// ---------------------------------------------------------------------

/// TW `angle + 180` in radians (sic): reverse thrust pushes 180 rad
/// (≈233°) clockwise of the nose.
const VUV_REVERSE: f32 = 180.0;

/// Fire: a shotgun blast of eight short line shots fanned ±27° astern
/// (1 damage each, range 120). Special (hold): reverse thrust instead of
/// the engine (free).
#[allow(clippy::type_complexity)]
fn tick_vuvji(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B8State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Vuvji {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let spread = 1.0 * RANGE;
            let n = 8;
            let speed = 90.0 * VEL;
            for i in 0..n {
                let dy = spread * (i as f32 / (n - 1) as f32 - 0.5);
                let da = PI + dy.atan2(spread);
                let dir = turn(fwd(rot), -da);
                let perp = turn(dir, -FRAC_PI_2);
                let at = pos.0 + dir * (spread + 32.0) + perp * dy;
                commands.spawn((
                    Projectile { owner: e, damage: 1, lifetime: 3.0 * RANGE / speed },
                    VuvTrail,
                    Sprite { color: Color::NONE, custom_size: Some(Vec2::splat(4.0)), ..default() },
                    Transform::from_translation(at.extend(0.5)),
                    RigidBody::Dynamic,
                    Collider::circle(3.0),
                    (Sensor, crate::ship::projectile_layers(slot)),
                    Mass(0.3),
                    Position(at),
                    rotation_for(dir),
                    LinearVelocity(vel.0 + dir * speed),
                    AngularVelocity::ZERO,
                    LinearDamping(0.0),
                    AngularDamping(0.0),
                    CollisionEventsEnabled,
                ));
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
    }
}

/// `VuvJinx::calculate_thrust`: special held → thrust 180 rad round.
fn vuvji_move(
    inputs: Res<input::SlotInputs>,
    mut q: Query<(&Ship, &ShipClass, &ShipPhysicsDerived, &mut crate::ship::ThrustForce)>,
) {
    for (ship, class, d, mut force) in &mut q {
        if *class != ShipClass::Vuvji {
            continue;
        }
        if inputs.pressed(ship.player_slot, input::INPUT_SPECIAL) {
            force.0 = turn(Vec2::Y, -VUV_REVERSE.rem_euclid(TAU)) * d.thrust_force;
        }
    }
}

// ---------------------------------------------------------------------
// Xillz Crescent
// ---------------------------------------------------------------------

const XIL_MAX: usize = 4;
const XIL_RANGE: f32 = 30.0 * RANGE;

/// Fire: a missile out of each flank (2 damage). Special: drop an
/// orbiter astern (max 4). It locks onto the nearest enemy ship or
/// asteroid within 1200 and the two pull on each other (128 u/s²), so
/// the victim is dragged about while the orbiter swings round it; it also
/// bends every shot within 1200 toward itself. An enemy ship that touches
/// an orbiter takes 4 damage and destroys it; shots chip its armour (2).
/// `B8State`: `slots` / `klast` = orbiter bookkeeping.
#[allow(clippy::type_complexity)]
fn tick_xilcr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    orbiters: Query<(Entity, &XilOrbiter)>,
    ships_q: Query<(), With<Ship>>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B8State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Xilcr {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        for k in 0..XIL_MAX {
            if st.slots[k].is_some_and(|o| orbiters.get(o).is_err()) {
                st.slots[k] = None;
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 50.0 * VEL;
            // The left-mounted gun fires right and vice versa (as in TW).
            for (x, dir) in [(-20.0, right(rot)), (20.0, -right(rot))] {
                shot(&mut commands, &assets, e, ship.player_slot, local(pos.0, rot, Vec2::new(x, 0.0)), dir, vel.0, speed, 2, 30.0 * RANGE / speed, sprite_path("xilcr", "shot_a01"), Vec2::splat(32.0));
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let o = body(&mut commands, assets.load(sprite_path("xilcr", "shot_s01")), 32.0, pos.0, rotation_for(-fwd(rot)), -fwd(rot) * 20.0 * VEL, 0.45);
            commands.entity(o).insert(XilOrbiter { owner: e, slot, armour: 2.0, centre: None });
            // `activate_special`: fill a free slot, else replace one —
            // preferring an orbiter without a centre, then one not
            // orbiting a ship, then the one after the last replaced.
            let centre_of = |k: usize| st.slots[k].and_then(|o| orbiters.get(o).ok()).and_then(|(_, x)| x.centre);
            let k = if let Some(k) = (0..XIL_MAX).find(|&k| st.slots[k].is_none()) {
                k
            } else if let Some(k) = (0..XIL_MAX).find(|&k| k != st.klast && centre_of(k).is_none()) {
                st.klast = k;
                k
            } else if let Some(k) = (0..XIL_MAX).find(|&k| k != st.klast && centre_of(k).is_some_and(|c| ships_q.get(c).is_err())) {
                st.klast = k;
                k
            } else {
                let k = (st.klast + 1) % XIL_MAX;
                st.klast = k;
                k
            };
            if let Some(old) = st.slots[k] {
                commands.entity(old).sim_despawn();
            }
            st.slots[k] = Some(o);
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Orbiter gravity (`XillzCrescentOrbiter::calculate`) and contacts.
#[allow(clippy::type_complexity)]
fn tick_orbiters(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    owners: Query<&Ship>,
    planets: Query<(&Position, &Planet), (Without<Ship>, Without<XilOrbiter>)>,
    mut rocks: Query<(Entity, &Position, &Asteroid, &mut LinearVelocity), (Without<Ship>, Without<Projectile>, Without<XilOrbiter>)>,
    mut orbs: Query<(Entity, &mut XilOrbiter, &Position, &mut LinearVelocity), (Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut shots: Query<(Entity, &Projectile, &Position, &mut LinearVelocity), (Without<Ship>, Without<XilOrbiter>, Without<Asteroid>)>,
    mut set: ParamSet<(ShipInfoQuery, Query<&mut LinearVelocity, (With<Ship>, Without<Projectile>, Without<XilOrbiter>, Without<Asteroid>)>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    if orbs.is_empty() || dt <= 0.0 {
        return;
    }
    let ships = gather(&set.p0());
    let accel = 4.0 * ACC / (1.0 + 5.0);
    let decay = 0.001 * dt / TW_FRAME;
    let mut order: Vec<(Entity, (u32, u32))> = orbs.iter().map(|(e, _, p, _)| (e, bits(p.0))).collect();
    order.sort_by_key(|o| o.1);
    // Velocity changes to apply to ships / asteroids / shots, in orbiter order.
    let mut ship_dv: Vec<(Entity, Vec2)> = Vec::new();
    let mut rock_dv: Vec<(Entity, Vec2)> = Vec::new();
    let mut shot_dv: Vec<(Entity, Vec2)> = Vec::new();
    let mut gone_shots: Vec<Entity> = Vec::new();
    let shot_snapshot: Vec<(Entity, usize, Vec2, i32)> = {
        let mut v: Vec<(Entity, usize, Vec2, i32)> = shots
            .iter()
            .map(|(e, p, sp, _)| (e, owners.get(p.owner).map(|o| o.player_slot).unwrap_or(usize::MAX), sp.0, p.damage))
            .collect();
        v.sort_by_key(|s| bits(s.2));
        v
    };
    for (oe, _) in order {
        let Ok((_, mut o, op, mut ov)) = orbs.get_mut(oe) else { continue };
        if !ships.iter().any(|s| s.e == o.owner) {
            commands.entity(oe).sim_despawn();
            continue;
        }
        // Lost centre → scan for the nearest enemy ship / asteroid in range.
        let centre_ok = o.centre.is_some_and(|c| ships.iter().any(|s| s.e == c) || rocks.get(c).is_ok());
        if !centre_ok {
            o.centre = None;
            let mut best: Option<(Entity, f32)> = None;
            for s in ships.iter().filter(|s| s.slot != o.slot) {
                let d = md(op.0, s.pos).length();
                if d < XIL_RANGE && best.map_or(true, |b| d < b.1) {
                    best = Some((s.e, d));
                }
            }
            for (re, rp, ..) in &rocks {
                let d = md(op.0, rp.0).length();
                if d < XIL_RANGE && best.map_or(true, |b| d < b.1) {
                    best = Some((re, d));
                }
            }
            o.centre = best.map(|b| b.0);
        }
        if let Some(c) = o.centre {
            let (cpos, cvel, is_ship) = match ships.iter().find(|s| s.e == c) {
                Some(s) => (s.pos, s.vel, true),
                None => match rocks.get(c) {
                    Ok((_, rp, _, rv)) => (rp.0, rv.0, false),
                    Err(_) => (op.0, ov.0, false),
                },
            };
            let to = md(op.0, cpos);
            let dist = to.length();
            let b = (500.0 / dist.max(1.0).sqrt()).min(1.0);
            let dv = to.normalize_or_zero() * accel * dt * b - (ov.0 - cvel) * decay;
            ov.0 += dv;
            if is_ship {
                ship_dv.push((c, -dv));
            } else {
                rock_dv.push((c, -dv));
            }
            if dist > XIL_RANGE {
                o.centre = None;
            }
        }
        // Bend every shot in reach toward the orbiter.
        for (se, _, sp, _) in &shot_snapshot {
            let to = md(op.0, *sp);
            let d = to.length();
            if d < XIL_RANGE && d > 0.0 {
                let b = (500.0 / d.sqrt()).min(2.0);
                shot_dv.push((*se, -to / d * accel * dt * b));
            }
        }
        // Contacts: an enemy ship takes 4 and kills it; shots chip it.
        let touching = ships.iter().find(|s| s.slot != o.slot && md(op.0, s.pos).length() < s.radius + 10.0);
        if let Some(t) = touching {
            if let Ok((mut c, _)) = crews.get_mut(t.e) {
                hurt(&mut c, None, 4);
            }
            commands.entity(oe).sim_despawn();
            continue;
        }
        if planets.iter().any(|(pp, pl)| md(op.0, pp.0).length() < pl.radius + 10.0) {
            commands.entity(oe).sim_despawn();
            continue;
        }
        let mut dead = false;
        for (se, sl, sp, dmg) in &shot_snapshot {
            if *sl == o.slot || gone_shots.contains(se) {
                continue;
            }
            if md(op.0, *sp).length() < 10.0 + 5.0 {
                gone_shots.push(*se);
                commands.entity(*se).sim_despawn();
                o.armour -= *dmg as f32;
                if o.armour <= 0.0 {
                    dead = true;
                    break;
                }
            }
        }
        if dead {
            commands.entity(oe).sim_despawn();
        }
    }
    {
        let mut bodies = set.p1();
        for (e, dv) in ship_dv {
            if let Ok(mut v) = bodies.get_mut(e) {
                v.0 += dv;
            }
        }
    }
    for (e, dv) in rock_dv {
        if let Ok((_, _, _, mut v)) = rocks.get_mut(e) {
            v.0 += dv;
        }
    }
    for (e, dv) in shot_dv {
        if let Ok((_, _, _, mut v)) = shots.get_mut(e) {
            v.0 += dv;
        }
    }
}

// ---------------------------------------------------------------------
// Space Monster Assimilator
// ---------------------------------------------------------------------

/// Fire: a pellet straight ahead (starts at 1 damage, range 720).
/// Assimilation: when hit by something that does more damage than its
/// pellet, the pellet takes on that damage (and costs that much battery);
/// ramming a ship that is faster or accelerates harder takes its top
/// speed / acceleration. Special (full battery, 34): forget it all and
/// return to the original stats. `B8State`: `damage` = pellet damage,
/// `orig_*` = original stats.
#[allow(clippy::type_complexity)]
fn tick_xxxas(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &mut Ship, &ShipClass, &Position, &Rotation, &mut B8State, &mut Battery, &mut ShipPhysicsDerived)>,
) {
    let dt = time.delta_secs();
    for (e, mut ship, class, pos, rot, mut st, mut batt, mut derived) in &mut q {
        if *class != ShipClass::Xxxas {
            continue;
        }
        tick_cds(&mut st, dt);
        if !st.init {
            st.init = true;
            st.orig_speed = ship.stats.speed_max;
            st.orig_accel = ship.stats.accel_rate;
            st.orig_drain = ship.stats.weapon_drain;
            st.damage = ship.stats.weapon_damage.max(1);
        }
        let slot = ship.player_slot;
        let (wdrain, wrate, sdrain, srate) = (ship.stats.weapon_drain, ship.stats.weapon_rate, ship.stats.special_drain, ship.stats.special_rate);
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, wdrain) {
            let speed = 100.0 * VEL;
            let at = local(pos.0, rot, Vec2::new(0.0, 10.0));
            let p = shot(&mut commands, &assets, e, ship.player_slot, at, fwd(rot), Vec2::ZERO, speed, st.damage, 18.0 * RANGE / speed, sprite_path("xxxas", "shot_a01"), Vec2::splat(20.0));
            commands.entity(p).insert(B8Anim { frames: frames(&assets, "xxxas", (1..=4).map(|i| format!("shot_a{i:02}"))), frame_s: 0.05, age: 0.0 });
            batt.current -= wdrain;
            st.weapon_cd += frames_s(wrate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, sdrain) {
            st.damage = 1;
            ship.stats.weapon_drain = st.orig_drain;
            ship.stats.speed_max = st.orig_speed;
            ship.stats.accel_rate = st.orig_accel;
            *derived = ShipPhysicsDerived::from_stats(&ship.stats, crate::ship::physics_spec(*class).collider_radius);
            batt.current -= sdrain;
            st.special_cd += frames_s(srate as f32);
        }
    }
}

/// Hits taken and rams (`handle_damage` / `collide`). Taking the max is
/// order-independent, so event order can't desync this.
#[allow(clippy::type_complexity)]
fn handle_xxxas_contacts(
    mut reader: MessageReader<CollisionStart>,
    projectiles: Query<&Projectile>,
    mut set: ParamSet<(Query<&Ship>, Query<(&mut Ship, &ShipClass, &mut B8State, &mut ShipPhysicsDerived)>)>,
) {
    // (assimilator, damage, speed, accel)
    let mut gains: Vec<(Entity, i32, f32, f32)> = Vec::new();
    {
        let ships = set.p0();
        for ev in reader.read() {
            for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
                let Ok(me) = ships.get(a) else { continue };
                if me.stats.code != "xxxas" {
                    continue;
                }
                if let Ok(p) = projectiles.get(b) {
                    let theirs = ships.get(p.owner).map(|o| o.player_slot != me.player_slot).unwrap_or(true);
                    if theirs {
                        gains.push((a, p.damage, 0.0, 0.0));
                    }
                } else if let Ok(o) = ships.get(b) {
                    if o.player_slot != me.player_slot {
                        gains.push((a, 0, o.stats.speed_max, o.stats.accel_rate));
                    }
                }
            }
        }
    }
    if gains.is_empty() {
        return;
    }
    let mut q = set.p1();
    for (e, dmg, speed, accel) in gains {
        let Ok((mut ship, class, mut st, mut derived)) = q.get_mut(e) else { continue };
        if *class != ShipClass::Xxxas {
            continue;
        }
        if dmg > st.damage {
            st.damage = dmg;
            ship.stats.weapon_drain = dmg;
        }
        let mut changed = false;
        if speed > ship.stats.speed_max {
            ship.stats.speed_max = speed;
            changed = true;
        }
        if accel > ship.stats.accel_rate {
            ship.stats.accel_rate = accel;
            changed = true;
        }
        if changed {
            *derived = ShipPhysicsDerived::from_stats(&ship.stats, crate::ship::physics_spec(*class).collider_radius);
        }
    }
}

// ---------------------------------------------------------------------
// Space Monster Mangler
// ---------------------------------------------------------------------

/// Fire: lunge — a burst to 624 (if not latched) that opens a 2 s
/// tentacle window; keep holding to keep lunging. Touching an enemy ship
/// during the window latches on: the Mangler rides it, helm and battery
/// recharge locked, grinding 4 damage out over the rest of the window.
/// Every ram also spits the enemy away along the Mangler's nose. Special:
/// five spider mines fanned 210° astern; each drifts, slows and whirls
/// for 8 s, and anything it touches is stopped dead and its helm frozen
/// for 0.75 s. `B8State`: `timer_a` = tentacle window, `latch`, `acc` =
/// spit cooldown, `base_recharge`.
#[allow(clippy::type_complexity)]
fn tick_xxxma(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(
            Entity,
            &mut Ship,
            &ShipClass,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut B8State,
            &mut Battery,
            Option<&mut OverspeedAllowance>,
        )>,
        Query<(Entity, &mut LinearVelocity, Option<&mut OverspeedAllowance>), With<Ship>>,
    )>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
    mut reader: MessageReader<CollisionStart>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    // Physical contacts reported by the solver (`inflict_damage` in TW is
    // collision-driven; the solver separates the hulls, so a pure distance
    // test can miss the touch).
    let mut contacts: Vec<(Entity, Entity)> = Vec::new();
    for ev in reader.read() {
        contacts.push((ev.collider1, ev.collider2));
        contacts.push((ev.collider2, ev.collider1));
    }
    // (victim, dv, my slot) spits to apply after the loop.
    let mut spits: Vec<(usize, Entity, Vec2)> = Vec::new();
    for (e, mut ship, class, mut pos, mut rot, mut vel, mut st, mut batt, allow) in &mut set.p1() {
        if *class != ShipClass::Xxxma {
            continue;
        }
        tick_cds(&mut st, dt);
        if !st.init {
            st.init = true;
            st.base_recharge = ship.stats.recharge_amount;
        }
        let slot = ship.player_slot;
        let me_r = crate::ship::physics_spec(*class).collider_radius;
        if st.timer_a > 0.0 {
            st.timer_a -= dt;
        } else {
            st.latch = None;
        }
        if st.latch.as_ref().is_some_and(|l| !ships.iter().any(|s| s.e == l.target)) {
            st.latch = None;
        }
        let s = Stats8::of(&ship.stats);
        if inputs.pressed(slot, input::INPUT_FIRE) && st.weapon_cd <= 0.0 && batt.current >= s.weapon_drain {
            if st.latch.is_none() {
                vel.0 = tw_accel(vel.0, fwd(&rot) * 1500.0, 65.0 * VEL);
                let sp = vel.0.length();
                allow_overspeed(&mut commands, e, allow, sp, s.speed_max * VEL);
            }
            if st.timer_a <= 0.0 {
                st.timer_a = 2.0;
                batt.current -= s.weapon_drain;
                st.weapon_cd += frames_s(s.weapon_rate as f32);
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let mut rng = rand.keyed(salt("xxxma_mines"), ship_key(slot, pos.0));
            let alpha = 210.0_f32.to_radians() / 5.0;
            let beta = PI - 0.5 * 210.0_f32.to_radians() + rng.0.f32() * alpha;
            let at = local(pos.0, &rot, Vec2::new(0.0, -70.0 * 0.3));
            for i in 0..5 {
                let dir = turn(fwd(&rot), -(beta + alpha * i as f32));
                let m = body(&mut commands, assets.load(sprite_path("xxxma", "spider_smoke0001_bmp")), 60.0, at, rotation_for(dir), dir * 25.0 * VEL, 0.45);
                commands.entity(m).insert(SpiderMine { owner: e, slot, life: 8.0, step: 0.0, idx: 0, inc: 1, angle: atan(dir) });
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        // Rams: latch (during the window) and spit.
        st.acc = (st.acc - dt).max(0.0);
        if st.latch.is_none() {
            let touching = ships
                .iter()
                .find(|t| t.slot != slot && (contacts.contains(&(e, t.e)) || md(pos.0, t.pos).length() < me_r + t.radius + 6.0))
                .copied();
            if let Some(t) = touching {
                if st.timer_a > 0.0 {
                    let to = md(pos.0, t.pos);
                    let period = st.timer_a / 4.0;
                    st.latch = Some(ManglerLatch {
                        target: t.e,
                        grab_angle: atan(to),
                        grab_dist: to.length() * 1.075,
                        grab_ship_angle: t.angle,
                        dmg_left: 4,
                        period,
                        timer: period,
                    });
                }
                if st.acc <= 0.0 {
                    st.acc = TW_FRAME;
                    let dir = fwd(&rot);
                    // DartThrust 1.5 px/ms = 1500 u/s.
                    spits.push((slot, t.e, dir * (1500.0 / (t.mass / 20.0).max(0.05))));
                    vel.0 = tw_accel(vel.0, -dir * (1500.0 / s.mass.max(0.05)), TW_MAX_SPEED);
                }
            }
        }
        // Ride and grind.
        if let Some(l) = st.latch.as_mut() {
            if let Some(t) = ships.iter().find(|s| s.e == l.target) {
                l.timer -= dt;
                if l.timer <= 0.0 && l.dmg_left > 0 {
                    l.timer += l.period;
                    l.dmg_left -= 1;
                    if let Ok((mut c, sh)) = crews.get_mut(l.target) {
                        hurt(&mut c, sh, 1);
                    }
                }
                l.grab_angle += t.angle - l.grab_ship_angle;
                l.grab_ship_angle = t.angle;
                let dir = unit(l.grab_angle);
                pos.0 = t.pos - dir * l.grab_dist;
                *rot = rotation_for(dir);
                vel.0 = t.vel;
            }
            commands.entity(e).try_insert(ControlJam {
                mask: input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST | input::INPUT_FIRE | input::INPUT_SPECIAL,
                remaining: 0.05,
            });
            ship.stats.recharge_amount = 0;
        } else {
            ship.stats.recharge_amount = st.base_recharge;
        }
    }
    if spits.is_empty() {
        return;
    }
    spits.sort_by_key(|s| s.0);
    let mut bodies = set.p2();
    for (_, victim, dv) in spits {
        if let Ok((ve, mut v, allow)) = bodies.get_mut(victim) {
            v.0 = tw_accel(v.0, dv, TW_MAX_SPEED);
            let sp = v.0.length();
            allow_overspeed(&mut commands, ve, allow, sp, 0.0);
        }
    }
}

/// Spider mines (`IlwrathSpiderMine::calculate` / `inflict_damage`).
#[allow(clippy::type_complexity)]
fn tick_spider_mines(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    rand: SimRand,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    mut mines: Query<(Entity, &mut SpiderMine, &Position, &mut LinearVelocity), (Without<Ship>, Without<Projectile>)>,
    mut shots: Query<(Entity, &mut Projectile, &Position, &LinearVelocity), (Without<Ship>, Without<SpiderMine>)>,
    frozen: Query<(), With<B8Frozen>>,
) {
    let dt = time.delta_secs();
    if mines.is_empty() {
        return;
    }
    let ships = gather(&info);
    let mut shot_v: Vec<(Entity, usize, Vec2, Vec2)> = shots
        .iter()
        .map(|(e, p, sp, v)| (e, owners.get(p.owner).map(|o| o.player_slot).unwrap_or(usize::MAX), sp.0, v.0))
        .collect();
    shot_v.sort_by_key(|s| bits(s.2));
    let mut order: Vec<(Entity, (u32, u32))> = mines.iter().map(|(e, _, p, _)| (e, bits(p.0))).collect();
    order.sort_by_key(|o| o.1);
    let mut stopped: Vec<Entity> = Vec::new();
    let hit_frames = || frames(&assets, "xxxma", (1..=20).map(|i| format!("spider_smoke_hit{i:04}_bmp")));
    for (me, _) in order {
        let Ok((_, mut m, mp, mut mv)) = mines.get_mut(me) else { continue };
        if !ships.iter().any(|s| s.e == m.owner) {
            commands.entity(me).sim_despawn();
            continue;
        }
        let mut rng = rand.keyed(salt("spider_mine"), crate::rng::pos_key(mp.0));
        let alpha = (rng.0.i32(0..=20) - 10) as f32;
        m.angle += alpha.to_radians() * 0.05 * dt * 1000.0;
        mv.0 = unit(m.angle) * mv.0.length();
        m.step -= dt;
        if m.step <= 0.0 {
            mv.0 *= 0.95;
            m.step += 0.05;
            m.idx += m.inc;
            if m.idx == 13 {
                m.inc = 1;
            }
            if m.idx == 20 && m.life > 0.0 {
                m.inc = -1;
            }
            if m.idx >= 32 {
                commands.entity(me).sim_despawn();
                continue;
            }
        }
        m.life -= dt;
        let r = if m.idx < 8 { 8.0 } else { 16.0 };
        // Enemy ships first, then enemy shots.
        if let Some(t) = ships.iter().find(|t| t.slot != m.slot && md(mp.0, t.pos).length() < t.radius + r) {
            commands.entity(me).sim_despawn();
            spawn_fx(&mut commands, hit_frames(), 0.05, t.pos, Some(t.e), 60.0, 0.0);
            if t.vel != Vec2::ZERO && !frozen.contains(t.e) && !stopped.contains(&t.e) {
                stopped.push(t.e);
                commands.entity(t.e).try_insert(B8Frozen { remaining: 0.75, saved: Vec2::ZERO });
            }
            continue;
        }
        if let Some((se, _, sp, sv)) = shot_v.iter().find(|s| s.1 != m.slot && !stopped.contains(&s.0) && md(mp.0, s.2).length() < r + 5.0).copied() {
            commands.entity(me).sim_despawn();
            spawn_fx(&mut commands, hit_frames(), 0.05, sp, Some(se), 60.0, 0.0);
            if sv != Vec2::ZERO && !frozen.contains(se) {
                stopped.push(se);
                if let Ok((_, mut p, ..)) = shots.get_mut(se) {
                    p.lifetime += 0.75;
                }
                commands.entity(se).try_insert(B8Frozen { remaining: 0.75, saved: sv });
            }
        }
    }
}

/// `IlwrathStop`: hold the victim still (ships also lose helm) and
/// restore a shot's speed afterwards.
fn tick_frozen(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut q: Query<(Entity, &mut B8Frozen, &mut LinearVelocity, Has<Ship>)>,
) {
    let dt = time.delta_secs();
    for (e, mut f, mut v, is_ship) in &mut q {
        f.remaining -= dt;
        if f.remaining <= 0.0 {
            if !is_ship {
                v.0 = f.saved;
            }
            commands.entity(e).try_remove::<B8Frozen>();
            continue;
        }
        v.0 = Vec2::ZERO;
        if is_ship {
            commands.entity(e).try_insert(ControlJam {
                mask: input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST,
                remaining: f.remaining.min(0.05),
            });
        }
    }
}

// ---------------------------------------------------------------------
// Yev Mech
// ---------------------------------------------------------------------

const YEV_SLASH: f32 = 0.300;

/// Fire: draw the saber (first press), then slash (300 ms). A slash
/// that connects pours the whole battery into the victim as damage (1
/// per TW frame once it's empty). While drawn, the saber stops shots.
/// Special: raise the shield instead (front-left); hold special and use
/// left / right to swing it round the hull (the hull doesn't turn); it
/// destroys any shot it touches. `B8State`: `flag` = saber on, `flag2` =
/// shield on, `timer_a` = slash time (−1 idle), `value` = shield angle
/// (TW, clockwise), `value2` = shield travel, `acc` = 25 ms frame clock.
#[allow(clippy::type_complexity)]
fn tick_yevme(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: ShotQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B8State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let mut shot_l: Option<Vec<(Entity, usize, Vec2, i32)>> = None;
    let mut gone: Vec<Entity> = Vec::new();
    for (_e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Yevme {
            continue;
        }
        tick_cds(&mut st, dt);
        if !st.init {
            st.init = true;
            st.timer_a = -1.0;
        }
        let slot = ship.player_slot;
        let s = &ship.stats;
        let spec = inputs.pressed(slot, input::INPUT_SPECIAL);
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            if st.flag {
                if st.timer_a < 0.0 {
                    st.timer_a = 0.0;
                }
            } else {
                st.flag2 = false;
                st.flag = true;
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if !st.flag2 && gate(spec, st.special_cd, &batt, s.special_drain) {
            st.value = 315.0_f32.to_radians();
            st.value2 = 0.0;
            st.flag2 = true;
            st.flag = false;
            st.timer_a = -1.0;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.timer_a >= 0.0 {
            st.timer_a += dt;
            if st.timer_a > YEV_SLASH * 0.93 {
                st.timer_a = -1.0;
            }
        }
        st.acc += dt;
        let mut frames_now = 0;
        while st.acc >= TW_FRAME {
            st.acc -= TW_FRAME;
            frames_now += 1;
        }
        for _ in 0..frames_now {
            // Shield steering (`YevMech::calculate`).
            if spec && st.flag2 {
                st.value2 += TAU / 64.0;
                if st.value2 >= 33.0 {
                    batt.current = (batt.current - 1).max(0);
                    st.value2 = 0.0;
                }
                if batt.current > 0 {
                    if inputs.pressed(slot, input::INPUT_LEFT) {
                        st.value -= TAU / 64.0;
                    } else if inputs.pressed(slot, input::INPUT_RIGHT) {
                        st.value += TAU / 64.0;
                    }
                }
            }
            // Saber hits during a slash (`YevSaber::inflict_damage`).
            if st.flag && st.timer_a > 0.0 {
                let centre = local(pos.0, rot, Vec2::new(25.0, 40.0 - 5.0));
                for t in ships.iter().filter(|t| t.slot != slot) {
                    if md(centre, t.pos).length() < t.radius + 38.0 {
                        let dmg = if batt.current > 1 {
                            let d = batt.current;
                            batt.current = 0;
                            d
                        } else {
                            1
                        };
                        if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                            hurt(&mut c, sh, dmg);
                        }
                    }
                }
            }
        }
        // Blocking: the drawn saber and the raised shield stop shots.
        if st.flag || st.flag2 {
            let shots_v = shot_l.get_or_insert_with(|| shot_list(&shots, &owners));
            for (se, sl, sp, _) in shots_v.iter() {
                if *sl == slot || gone.contains(se) {
                    continue;
                }
                let blocked = if st.flag {
                    let (off, r) = if st.timer_a >= 0.0 { (Vec2::new(25.0, 35.0), 38.0) } else { (Vec2::new(22.0, 14.0), 24.0) };
                    md(local(pos.0, rot, off), *sp).length() < r + 4.0
                } else {
                    let dir = turn(fwd(rot), -st.value);
                    let c = pos.0 + dir * 27.0;
                    let across = turn(dir, -FRAC_PI_2) * 27.0;
                    seg_dist(c - across, across * 2.0, *sp) < 9.0 + 4.0
                };
                if blocked {
                    gone.push(*se);
                    commands.entity(*se).sim_despawn();
                }
            }
        }
    }
}

/// While the shield is up, holding special stops the hull turning.
fn yevme_move(inputs: Res<input::SlotInputs>, mut q: Query<(&Ship, &ShipClass, &B8State, &mut AngularVelocity, &mut ConstantTorque)>) {
    for (ship, class, st, mut av, mut torque) in &mut q {
        if *class != ShipClass::Yevme {
            continue;
        }
        if st.flag2 && inputs.pressed(ship.player_slot, input::INPUT_SPECIAL) {
            av.0 = 0.0;
            torque.0 = 0.0;
        }
    }
}

// ---------------------------------------------------------------------
// Yush Ranger
// ---------------------------------------------------------------------

/// Fire: throw a spear (2 damage). While fire is held the hull can't
/// turn and left / right push the spear sideways (along the TW
/// `unit_vector(-angle)` axis, as in the original); releasing fire lets
/// it go. A spear that hits a ship sticks in it for good, and any shot
/// that later hits the spear damages that ship. Special: flip the
/// velocity mirror-wise about the hull's axis (and up to double it).
/// `B8State`: `ent` = spear in flight.
#[allow(clippy::type_complexity)]
fn tick_yusra(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut spears: Query<&mut YushSpear>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &ShipPhysicsDerived, &mut B8State, &mut Battery, Option<&mut OverspeedAllowance>)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut vel, d, mut st, mut batt, allow) in &mut q {
        if *class != ShipClass::Yusra {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        if let Some(se) = st.ent {
            match spears.get_mut(se) {
                Ok(mut sp) if !sp.released => {
                    if !fire {
                        sp.released = true;
                        st.ent = None;
                    }
                }
                _ => st.ent = None,
            }
        }
        if st.ent.is_none() && gate(fire, st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 78.0 * VEL;
            let at = local(pos.0, rot, Vec2::new(0.0, 0.5 * 75.0));
            let sp = body(&mut commands, assets.load(sprite_path("yusra", "shot_a01")), 50.0, at, rotation_for(fwd(rot)), vel.0 * 0.5 + fwd(rot) * speed, 0.5);
            commands.entity(sp).insert(YushSpear {
                owner: e,
                slot,
                released: false,
                life: 16.0 * RANGE / speed,
                armour: 2,
                latched: None,
                rel_angle: 0.0,
                old_angle: 0.0,
                rel_dist: 0.0,
            });
            st.ent = Some(sp);
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let alpha = atan(vel.0);
            let mut v = vel.0.length();
            let cap = d.speed_max;
            if v * 2.0 > cap {
                v = v.max(cap);
            } else {
                v *= 2.0;
            }
            let heading = atan(fwd(rot));
            vel.0 = unit(2.0 * heading - alpha) * v;
            allow_overspeed(&mut commands, e, allow, v, cap);
            spawn_fx(&mut commands, frames(&assets, "yusra", (1..=4).map(|i| format!("shot_b{i:02}"))), 0.05, pos.0, None, 140.0, angle_of(rot));
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Holding fire stops the hull turning (left / right steer the spear).
fn yusra_move(inputs: Res<input::SlotInputs>, mut q: Query<(&Ship, &ShipClass, &mut AngularVelocity, &mut ConstantTorque)>) {
    for (ship, class, mut av, mut torque) in &mut q {
        if *class == ShipClass::Yusra && inputs.pressed(ship.player_slot, input::INPUT_FIRE) {
            av.0 = 0.0;
            torque.0 = 0.0;
        }
    }
}

/// Spear flight, steering, sticking, and the stuck spear's lightning rod.
#[allow(clippy::type_complexity)]
fn tick_yush_spears(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: ShotQuery,
    mut spears: Query<(Entity, &mut YushSpear, &mut Position, &mut Rotation, &mut LinearVelocity), (Without<Ship>, Without<Projectile>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    if spears.is_empty() {
        return;
    }
    let ships = gather(&info);
    let shots = shot_list(&shots, &owners);
    let control = 32.0 * VEL;
    let mut gone: Vec<Entity> = Vec::new();
    let mut order: Vec<(Entity, (u32, u32))> = spears.iter().map(|(e, _, p, ..)| (e, bits(p.0))).collect();
    order.sort_by_key(|o| o.1);
    for (se, _) in order {
        let Ok((_, mut sp, mut pos, mut rot, mut vel)) = spears.get_mut(se) else { continue };
        if let Some(v) = sp.latched {
            let Some(t) = ships.iter().find(|s| s.e == v) else {
                commands.entity(se).sim_despawn();
                continue;
            };
            pos.0 = t.pos + unit(t.angle + sp.rel_angle) * sp.rel_dist;
            vel.0 = t.vel;
            *rot = Rotation::radians(sp.old_angle + t.angle);
            // Shots from the victim's enemies that hit the spear hurt the victim.
            for (shot_e, sl, spp, dmg) in &shots {
                if *sl == t.slot || gone.contains(shot_e) {
                    continue;
                }
                if seg_dist(pos.0 - fwd(&rot) * 23.0, fwd(&rot) * 46.0, *spp) < 4.0 + 4.0 {
                    gone.push(*shot_e);
                    commands.entity(*shot_e).sim_despawn();
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, *dmg);
                    }
                }
            }
            continue;
        }
        sp.life -= dt;
        if sp.life <= 0.0 {
            commands.entity(se).sim_despawn();
            continue;
        }
        if !sp.released {
            if !ships.iter().any(|s| s.e == sp.owner) {
                sp.released = true;
            } else {
                // `pos -= control * frame_time * unit_vector(-angle)`, TW coords.
                let a = atan(fwd(&rot));
                let t = Vec2::new(a.cos(), -a.sin());
                if inputs.pressed(sp.slot, input::INPUT_LEFT) {
                    pos.0 -= t * control * dt;
                }
                if inputs.pressed(sp.slot, input::INPUT_RIGHT) {
                    pos.0 += t * control * dt;
                }
            }
        }
        let tip = pos.0 + fwd(&rot) * 20.0;
        if let Some(t) = ships.iter().find(|t| t.slot != sp.slot && md(tip, t.pos).length() < t.radius + 4.0) {
            if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                hurt(&mut c, sh, 2);
            }
            let to_spear = md(t.pos, pos.0);
            sp.latched = Some(t.e);
            sp.released = true;
            sp.rel_angle = atan(to_spear) - t.angle;
            sp.old_angle = angle_of(&rot) - t.angle;
            sp.rel_dist = to_spear.length();
            vel.0 = t.vel;
            continue;
        }
        for (shot_e, sl, spp, dmg) in &shots {
            if *sl == sp.slot || gone.contains(shot_e) {
                continue;
            }
            if md(pos.0, *spp).length() < 8.0 + 4.0 {
                gone.push(*shot_e);
                commands.entity(*shot_e).sim_despawn();
                sp.armour -= dmg;
                if sp.armour <= 0 {
                    commands.entity(se).sim_despawn();
                    break;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Zekfahan Shocker
// ---------------------------------------------------------------------

const ZEK_CHARGE: f32 = 2.550;

/// Fire: twin bolts from the wingtips (2 damage each). Special (all 24
/// battery): charge for 2.55 s with battery recharge off, then a
/// shockwave rolls out ahead (range 1200) that passes through
/// everything, dealing 4 direct damage each TW frame it overlaps a ship
/// and wrecking shots and asteroids. `B8State`: `timer_a` = charge left,
/// `flag` = charging, `count` = pulse counter, `base_recharge`.
#[allow(clippy::type_complexity)]
fn tick_zeksh(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &mut Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B8State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, mut ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Zeksh {
            continue;
        }
        tick_cds(&mut st, dt);
        if !st.init {
            st.init = true;
            st.base_recharge = ship.stats.recharge_amount;
        }
        let slot = ship.player_slot;
        let s = Stats8::of(&ship.stats);
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 70.0 * VEL;
            for x in [42.0, -42.0] {
                let p = shot(&mut commands, &assets, e, ship.player_slot, local(pos.0, rot, Vec2::new(x, 15.0)), fwd(rot), vel.0, speed, 2, 20.0 * RANGE / speed, sprite_path("zeksh", "shot_a01"), Vec2::splat(30.0));
                commands.entity(p).insert(B8Anim { frames: frames(&assets, "zeksh", (1..=5).map(|i| format!("shot_a{i:02}"))), frame_s: 0.012, age: 0.0 });
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            if !st.flag {
                st.flag = true;
                st.timer_a = ZEK_CHARGE;
                st.count = (ZEK_CHARGE / 0.5).floor() as i32 + 1;
                ship.stats.recharge_amount = 0;
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.flag {
            st.timer_a -= dt;
            // A crackle every 500 ms of the charge.
            let pulse = (st.timer_a / 0.5).floor() as i32 + 1;
            if pulse < st.count {
                st.count = pulse;
                spawn_fx(&mut commands, frames(&assets, "zeksh", (1..=6).map(|i| format!("shot_b{i:02}"))), 0.030, pos.0, Some(e), 200.0, 0.0);
            }
            if st.timer_a <= 0.05 {
                st.flag = false;
                st.timer_a = 0.0;
                ship.stats.recharge_amount = st.base_recharge;
                let speed = 120.0 * VEL;
                let at = local(pos.0, rot, Vec2::new(0.0, 70.0));
                let w = body(&mut commands, assets.load(sprite_path("zeksh", "shot_b01")), 200.0, at, *rot, vel.0 * 0.5 + fwd(rot) * speed, 0.5);
                commands.entity(w).insert((
                    ZekWave { owner: e, slot, life: 30.0 * RANGE / speed, acc: TW_FRAME },
                    B8Anim { frames: frames(&assets, "zeksh", (1..=2).map(|i| format!("shot_b{i:02}"))), frame_s: 0.05, age: 0.0 },
                ));
            }
        }
    }
}

/// The shockwave: 4 direct damage per TW frame to every enemy ship it
/// overlaps; shots and asteroids it touches are destroyed.
#[allow(clippy::type_complexity)]
fn tick_zek_waves(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: ShotQuery,
    rocks: RockQuery,
    mut waves: Query<(Entity, &mut ZekWave, &Position), (Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    if waves.is_empty() {
        return;
    }
    let ships = gather(&info);
    let shots = shot_list(&shots, &owners);
    let rocks = rock_list(&rocks);
    let mut gone: Vec<Entity> = Vec::new();
    let boom = || frames(&assets, "zeksh", (1..=6).map(|i| format!("shot_b{i:02}")));
    for (we, mut w, wp) in &mut waves {
        w.life -= dt;
        if w.life <= 0.0 || !ships.iter().any(|s| s.e == w.owner) {
            commands.entity(we).sim_despawn();
            continue;
        }
        w.acc += dt;
        if w.acc < TW_FRAME {
            continue;
        }
        w.acc -= TW_FRAME;
        const R: f32 = 20.0;
        for t in ships.iter().filter(|t| t.slot != w.slot) {
            if md(wp.0, t.pos).length() < R + t.radius {
                if let Ok((mut c, _)) = crews.get_mut(t.e) {
                    hurt(&mut c, None, 4);
                }
                spawn_fx(&mut commands, boom(), 0.030, wp.0, None, 200.0, 0.0);
            }
        }
        for (se, sl, sp, _) in &shots {
            if *sl != w.slot && !gone.contains(se) && md(wp.0, *sp).length() < R + 5.0 {
                gone.push(*se);
                commands.entity(*se).sim_despawn();
            }
        }
        for (re, rp, rr) in &rocks {
            if !gone.contains(re) && md(wp.0, *rp).length() < R + rr {
                gone.push(*re);
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, *rp, 24.0);
                commands.entity(*re).sim_despawn();
            }
        }
    }
}

// ---------------------------------------------------------------------
// Shared upkeep + visuals
// ---------------------------------------------------------------------

fn tick_b8_upkeep(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut states: Query<&mut B8State>,
    mut fx: Query<(Entity, &mut B8Fx)>,
    mut face: Query<(&LinearVelocity, &mut Rotation), With<B8Face>>,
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
fn animate_b8(
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut anims: Query<(&mut B8Anim, &mut Sprite), (Without<B8Fx>, Without<ChargeBolt>, Without<SpiderMine>)>,
    mut fx: Query<(&B8Fx, &mut Sprite, &mut Transform), (Without<B8Anim>, Without<ChargeBolt>, Without<SpiderMine>)>,
    mut bolts: Query<(&ChargeBolt, &mut Sprite), (Without<B8Anim>, Without<B8Fx>, Without<SpiderMine>)>,
    mut mines: Query<(&SpiderMine, &mut Sprite), (Without<B8Anim>, Without<B8Fx>, Without<ChargeBolt>)>,
    positions: Query<&Position>,
    mut cache: Local<Vec<Handle<Image>>>,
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
    for (b, mut s) in &mut bolts {
        let tmp = (b.max_damage as f32 * (b.range - b.d) / b.range.max(1.0)).max(0.0);
        let idx = ((40.0 * (b.ref_damage as f32 - tmp) / b.ref_damage as f32).floor() as i32).clamp(0, 39);
        let want = assets.load(sprite_path(b.code, &format!("shot_a_{idx:04}_bmp")));
        if s.image != want {
            s.image = want;
        }
    }
    if cache.is_empty() {
        *cache = frames(&assets, "xxxma", (1..=32).map(|i| format!("spider_smoke{i:04}_bmp")));
    }
    for (m, mut s) in &mut mines {
        let i = (m.idx.max(0) as usize).min(31);
        if s.image != cache[i] {
            s.image = cache[i].clone();
        }
    }
}

/// Alternate hulls and the visual children. Runs after the rotation
/// frame has been chosen.
#[allow(clippy::type_complexity)]
fn pose_b8_hulls(
    time: Res<Time>,
    mut ships: Query<(&Ship, &ShipClass, &Rotation, &B8State, Option<&mut B8Look>, &mut Sprite), With<Ship>>,
    mut turrets: Query<(&ChildOf, &mut Transform), (With<UosliTurret>, Without<Ship>)>,
    mut flames: Query<(&ChildOf, &VenkeFlame, &mut Transform, &mut Sprite, &mut Visibility), (Without<Ship>, Without<UosliTurret>)>,
    mut tents: Query<(&ChildOf, &XxxmaTentacle, &mut Sprite, &mut Visibility), (Without<Ship>, Without<VenkeFlame>)>,
    mut sabers: Query<(&ChildOf, &YevSaberFx, &mut Sprite, &mut Visibility), (Without<Ship>, Without<VenkeFlame>, Without<XxxmaTentacle>)>,
    mut shields: Query<(&ChildOf, &mut Transform, &mut Visibility), (With<YevShieldFx>, Without<Ship>, Without<UosliTurret>, Without<VenkeFlame>, Without<YevSaberFx>, Without<XxxmaTentacle>)>,
) {
    let t = time.elapsed_secs();
    for (_ship, class, rot, st, look, mut sprite) in &mut ships {
        let Some(mut look) = look else { continue };
        match class {
            ShipClass::Xxxas => {
                // Ping-pong 0,1,2,1,… one frame per second.
                let k = (t as usize) % 4;
                look.idx = [0, 1, 2, 1][k];
            }
            ShipClass::Xxxma => {
                if st.latch.is_some() && st.timer_a > 0.0 {
                    look.idx = (crate::rng::mix64((t * 40.0) as u64) % 4) as usize;
                } else {
                    let k = ((t / 0.4) as usize) % 6;
                    look.idx = [0, 1, 2, 3, 2, 1][k];
                }
            }
            _ => {}
        }
        if !look.on || look.frames.is_empty() {
            continue;
        }
        if look.rotated && look.frames.len() == 64 {
            let a = angle_of(rot);
            let idx = (((-a) / TAU * 64.0).rem_euclid(64.0).round() as usize) % 64;
            sprite.image = look.frames[idx].clone();
        } else if !look.rotated {
            sprite.image = look.frames[look.idx.min(look.frames.len() - 1)].clone();
        }
    }
    for (parent, mut tf) in &mut turrets {
        if let Ok((_, _, _, st, ..)) = ships.get(parent.parent()) {
            tf.rotation = Quat::from_rotation_z(-st.value);
        }
    }
    for (parent, flame, mut tf, mut sprite, mut vis) in &mut flames {
        let Ok((_, _, _, st, ..)) = ships.get(parent.parent()) else { continue };
        let want = if st.flag2 { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        if !st.flag2 {
            continue;
        }
        let facing = st.value2 as i32;
        let (rot_deg, dist, _) = venke_facing(facing);
        let off = turn(Vec2::Y, -rot_deg.to_radians()) * 110.0 * dist;
        tf.translation.x = off.x;
        tf.translation.y = off.y;
        tf.rotation = Quat::from_rotation_z(-(facing as f32) * FRAC_PI_4);
        let seq = ((t / 0.06) as usize) % 4;
        let i = seq + if st.flag { 4 } else { 0 };
        if let Some(h) = flame.frames.get(i) {
            sprite.image = h.clone();
        }
    }
    for (parent, tent, mut sprite, mut vis) in &mut tents {
        let Ok((_, _, _, st, ..)) = ships.get(parent.parent()) else { continue };
        let on = st.latch.is_some() && st.timer_a > 0.0;
        let want = if on { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        if on {
            let i = (crate::rng::mix64((t * 40.0) as u64 ^ 7) % 4) as usize;
            sprite.image = tent.frames[i].clone();
        }
    }
    for (parent, saber, mut sprite, mut vis) in &mut sabers {
        let Ok((_, _, _, st, ..)) = ships.get(parent.parent()) else { continue };
        let want = if st.flag { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        // `YevSaber::calculate`: frame by slash progress.
        let si = if st.timer_a < 0.0 {
            0
        } else {
            let f = st.timer_a / YEV_SLASH;
            if f <= 0.75 {
                1
            } else if f <= 0.81 {
                2
            } else if f <= 0.87 {
                3
            } else {
                4
            }
        };
        sprite.image = saber.frames[si].clone();
    }
    for (parent, mut tf, mut vis) in &mut shields {
        let Ok((_, _, _, st, ..)) = ships.get(parent.parent()) else { continue };
        let want = if st.flag2 { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        let off = turn(Vec2::Y, -st.value) * 27.0;
        tf.translation.x = off.x;
        tf.translation.y = off.y;
        tf.rotation = Quat::from_rotation_z(-st.value);
    }
}

#[allow(clippy::type_complexity)]
fn draw_b8(
    mut gizmos: Gizmos,
    mut lasers: ResMut<crate::vfx::LaserHits>,
    time: Res<Time>,
    states: Query<(&B8State, &ShipClass, &Position, &Rotation)>,
    trails: Query<(&Position, &LinearVelocity), With<VuvTrail>>,
) {
    let t = time.elapsed_secs();
    for (st, class, pos, rot) in &states {
        for f in &st.fx {
            let b = f.a + md(f.a, f.b);
            let c = Color::srgb(f.color[0], f.color[1], f.color[2]);
            lasers.line(f.a, b, c);
            gizmos.line_2d(f.a, b, c);
        }
        match class {
            ShipClass::Uosli => {
                for l in &st.lasers {
                    let a = 1.0 - l.age / UOSLI_LASER_LIFE;
                    let dir = turn(fwd(rot), -l.relangle);
                    let o = pos.0 + dir * 50.0;
                    let col = if a >= 0.5 { Color::srgb(1.0, 0.93, 0.87) } else { Color::srgb(0.0, 0.93, 0.0) };
                    gizmos.line_2d(o, o + dir * UOSLI_LASER_RANGE * a, col);
                }
            }
            ShipClass::Utwde if st.timer_a > 0.0 => {
                let a = st.timer_a / 10.0;
                gizmos.circle_2d(pos.0, 34.0 + 2.0 * (t * 8.0).sin(), Color::srgba(1.0, 0.8 * a, 0.8 * a, 0.6));
            }
            ShipClass::Virli if st.timer_b > 0.0 => {
                let f = 1.0 - st.timer_b / 0.3;
                gizmos.circle_2d(pos.0, 8.0 * RANGE * f, Color::srgba(0.7, 0.9, 1.0, 1.0 - f));
            }
            _ => {}
        }
    }
    for (p, v) in &trails {
        let back = v.0.normalize_or_zero() * 14.0;
        gizmos.line_2d(p.0 - back, p.0, Color::srgb(1.0, 0.0, 1.0));
    }
}

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            ((
                (
                    tick_uosli,
                    tick_utwde,
                    tick_utwde_pods.after(tick_utwde),
                    tick_bolts,
                    tick_velcr,
                    tick_venke,
                    tick_virli,
                    tick_vuvji,
                    tick_xilcr,
                    tick_orbiters.after(tick_xilcr),
                    tick_xxxas,
                    handle_xxxas_contacts.before(crate::ship::handle_projectile_hits),
                ),
                (
                    tick_xxxma,
                    tick_spider_mines,
                    tick_frozen.after(tick_spider_mines),
                    tick_yevme,
                    tick_yusra,
                    tick_yush_spears.after(tick_yusra),
                    tick_zeksh,
                    tick_zek_waves.after(tick_zeksh),
                ),
                tick_b8_upkeep,
            )
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(
            FixedUpdate,
            ((
                uosli_move.after(crate::ship::apply_player_input),
                velcr_move.after(crate::ship::apply_player_input),
                venke_move.after(crate::ship::apply_player_input),
                vuvji_move.after(crate::ship::apply_player_input),
                yevme_move.after(crate::ship::apply_player_input),
                yusra_move.after(crate::ship::apply_player_input),
            )
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(Update, (animate_b8, pose_b8_hulls.after(crate::ship::swap_rotation_frame), draw_b8));
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B8State>()
        .rollback_component::<B8Face>()
        .rollback_component::<B8Anim>()
        .rollback_component::<B8Fx>()
        .rollback_component::<B8Look>()
        .rollback_component::<UosliTurret>()
        .rollback_component::<VenkeFlame>()
        .rollback_component::<XxxmaTentacle>()
        .rollback_component::<YevSaberFx>()
        .rollback_component::<YevShieldFx>()
        .rollback_component::<ChargeBolt>()
        .rollback_component::<UtwdePod>()
        .rollback_component::<VuvTrail>()
        .rollback_component::<XilOrbiter>()
        .rollback_component::<SpiderMine>()
        .rollback_component::<B8Frozen>()
        .rollback_component::<YushSpear>()
        .rollback_component::<ZekWave>();
}
