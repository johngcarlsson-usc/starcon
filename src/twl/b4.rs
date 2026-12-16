//! TW-Light ports, batch b4: Herald Eradicator (herex), Ilwrath Spider
//! (ilwsp), Imperial Katana (impka), Jnkdwo Lazel (jnkla), Jurgatha Cutter
//! (jurcu), Jyglar Starfarer (jygst), Kahr Boomerang (kahbo), Klisru Dragon
//! (klidr), Koanua Javelin (koaja), Korvian Sniper (korsn) and Kterbi Saber
//! (ktesa). Ported from `reference/tw-light/src/ships/shp<code>.cpp` + `.ini`.
//!
//! Unit conversions follow `mhelpers.cpp` (see `crate::sc3`): velocity
//! ×9.6, range ×40, `scale_frames(f)` = (f+1)·50 ms. A TW local offset
//! `(x, y)` is `x` across the hull (+ = starboard), `y` along the nose. TW
//! angles grow clockwise on screen, so a TW `angle + a` is `turn(v, -a)`
//! here. TW ran its per-frame logic at 25 ms frames; per-frame effects are
//! converted to per-second rates or driven by a 25 ms accumulator.
//!
//! Netplay: everything that affects the game lives in rollback-registered
//! components; randomness comes from `SimRand` keyed on entity state, and
//! cross-entity effects are either order-independent (integer damage,
//! idempotent despawns / inserts) or applied in an order sorted by
//! entity state (never query order).

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use avian2d::prelude::*;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;

use crate::ability::ShipAbilities;
use crate::input;
use crate::rng::{pos_key, salt, ship_key};
use crate::rollback::SimDespawnExt;
use crate::ship::{
    sc2_turning, Asteroid, Battery, ControlJam, Crew, Invisible, Planet, Projectile, RechargeTimer, ShieldActive,
    Ship, ShipClass, ShipPhysicsDerived, SC2_RANGE_SCALE, SC2_VEL_SCALE,
};

pub const CLASSES: &[ShipClass] = &[
    ShipClass::Herex,
    ShipClass::Ilwsp,
    ShipClass::Impka,
    ShipClass::Jnkla,
    ShipClass::Jurcu,
    ShipClass::Jygst,
    ShipClass::Kahbo,
    ShipClass::Klidr,
    ShipClass::Koaja,
    ShipClass::Korsn,
    ShipClass::Ktesa,
];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW-Light's game frame (TicRate 40).
const TW_FRAME: f32 = 0.025;

/// TW `scale_frames` / weapon & special rates: (frames + 1) × 50 ms.
fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    Some(match class {
        ShipClass::Herex => 34.0,
        ShipClass::Ilwsp => 24.0,
        ShipClass::Impka => 26.0,
        ShipClass::Jnkla => 28.0,
        ShipClass::Jurcu => 18.0,
        ShipClass::Jygst => 22.0,
        ShipClass::Kahbo => 28.0,
        ShipClass::Klidr => 26.0,
        ShipClass::Koaja => 26.0,
        ShipClass::Korsn => 20.0,
        ShipClass::Ktesa => 22.0,
        _ => return None,
    })
}

/// Every b4 ship reads its own input in this module.
pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    None
}

/// jnkla's 64 rotation frames were extracted as `ship_sp2NNNN_bmp.png`
/// (0-indexed, frame 0 = north, clockwise like the default set).
pub fn rotation_frame_filename(class: ShipClass, frame: usize) -> Option<String> {
    match class {
        ShipClass::Jnkla => Some(format!("ship_sp2{:04}_bmp.png", frame)),
        _ => None,
    }
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// Per-ship runtime state shared by every b4 class. Generic slots are
/// documented per class at the systems that use them.
#[derive(Component, Debug, Default, Clone)]
pub struct B4State {
    pub weapon_cd: f32,
    /// `weapon_cd` as last seen by `ship::recharge_reset_on_fire`; a rise
    /// since then means the weapon fired.
    pub cd_seen: f32,
    pub special_cd: f32,
    /// herex: cloak fade (s, 0..0.3). impka: heat-decay step. ktesa: drain step.
    pub timer_a: f32,
    /// impka: radioactivity build-up.
    pub timer_b: f32,
    /// impka: blade residual damage. jurcu: 25 ms frame accumulator.
    pub acc: f32,
    /// jurcu: `batt_counter`.
    pub counter: i32,
    /// kahbo: weapon choice (0 small, 1 medium, 2 large). ktesa: boost level.
    pub level: i32,
    /// herex: cloak engaged.
    pub flag: bool,
    /// kahbo: small/large boomerang turn signs. koaja: special origin side.
    pub sign: f32,
    pub sign2: f32,
    /// jnkla: per-crystal recharge (s).
    pub crystals: [f32; 8],
    /// kahbo: the large boomerang in flight.
    pub large: Option<Entity>,
    /// ktesa: unboosted [speed_max, thrust_force, target_omega].
    pub normal: Option<[f32; 3]>,
}

/// Ilwrath web mine (`IlwrathSpiderMine`): wobbles, slows, whirls, and
/// freezes the first enemy ship or shot it touches.
#[derive(Component, Debug, Clone)]
pub struct IlwMine {
    pub slot: usize,
    pub angle: f32,
    pub speed: f32,
    pub life: f32,
    pub step: f32,
    pub index: i32,
    pub inc: i32,
}

/// `IlwrathStop`: velocity pinned to zero; a shot gets `saved` back after.
#[derive(Component, Debug, Clone)]
pub struct Stopped {
    pub remaining: f32,
    pub saved: Vec2,
}

/// Imperial Katana radioactivity (`ImperialRadioactivity`): floats free
/// until it touches a ship, then sticks and ticks 1 damage every 3 s,
/// spreading to any other ship that touches the victim.
#[derive(Component, Debug, Clone)]
pub struct Radio {
    pub latched: Option<Entity>,
    /// The ship it can't touch (TW `collide_flag_sameship = 0`).
    pub creator: Entity,
    pub dir: Vec2,
    pub d: f32,
    pub dmg_step: f32,
    pub last_angle: f32,
}

/// Marks Jnkdwo missiles; each hit leaves a `LazelMarks` on the victim.
#[derive(Component, Debug, Clone)]
pub struct LazelMissile;

/// Hit markers (`JnkdwoLazelMarker`): the crystals prefer marked targets.
#[derive(Component, Debug, Clone)]
pub struct LazelMarks(pub u32);

/// A crystal laser (`JnkdwoLazelLaser`).
#[derive(Component, Debug, Clone)]
pub struct LazelLaser {
    pub owner: Entity,
    pub crystal: u8,
    pub angle: f32,
    pub target: Option<Entity>,
    pub frame: f32,
    pub power_left: i32,
    pub armed: bool,
    pub aim: f32,
    pub base_len: f32,
    pub len: f32,
    pub tint: u8,
}

/// Short ship-mounted laser that hits once (`Laser`): Jurgatha cutter.
#[derive(Component, Debug, Clone)]
pub struct CutLaser {
    pub owner: Entity,
    pub off: Vec2,
    pub life: f32,
    pub hit: bool,
    pub len: f32,
}

/// Jurgatha portal (`JurgathaPortal`).
#[derive(Component, Debug, Clone)]
pub struct Portal {
    pub slot: usize,
    pub age: f32,
    pub acc: f32,
}

/// Jyglar note (`JyglarShot` / `JyglarStrayShot`).
#[derive(Component, Debug, Clone)]
pub struct JygShot {
    pub beacon: Vec2,
    pub stray: bool,
    pub minturn: i32,
    pub maxturn: i32,
}

/// Jyglar bubble (`JyglarBubble`).
#[derive(Component, Debug, Clone)]
pub struct JygBubble {
    pub owner: Option<Entity>,
    pub slot: usize,
    pub dist: f32,
    pub dangle: f32,
    pub angle: f32,
    pub countdown: f32,
}

/// Kahr boomerang (`KahrSmall` / `KahrMedium` / `KahrLarge`).
#[derive(Component, Debug, Clone)]
pub struct Boomer {
    pub kind: u8,
    pub owner: Entity,
    pub slot: usize,
    pub angle: f32,
    pub speed: f32,
    pub srange: f32,
    pub returning: bool,
    pub turned: bool,
    /// TW turn rate (rad/s, + = clockwise on screen).
    pub turning: f32,
    pub damage: i32,
    /// Victims currently overlapped (each contact hits once).
    pub touching: Vec<Entity>,
}

/// Klisru torpedo (`KlisruTorpedo`): weakens and accelerates with age.
#[derive(Component, Debug, Clone)]
pub struct KlTorp {
    pub age: f32,
    pub v: f32,
    pub dir: Vec2,
}

/// Klisru homing missile; may lock onto ships, shots or rocks.
#[derive(Component, Debug, Clone)]
pub struct KlMissile {
    pub target: Option<Entity>,
    pub turn: f32,
}

/// Koanua javelin (`KoanuaJavelinMissile`): drifts, ignites, burns, coasts.
#[derive(Component, Debug, Clone)]
pub struct KoaMissile {
    pub t: f32,
    pub phase: u8,
    pub facing: Vec2,
}

/// Kterbi ion blast: double damage over the second half of its range.
#[derive(Component, Debug, Clone)]
pub struct KtIon {
    pub half: f32,
}

/// Very fast shot: swept against ship circles so it can't tunnel.
#[derive(Component, Debug, Clone)]
pub struct Swept;

/// Visual-only looping animation (not rolled back; never read by the sim).
#[derive(Component, Clone)]
pub struct B4Anim {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub t: f32,
    pub reverse: bool,
}

/// Visual-only: Koanua alternate hull while the special recharges.
#[derive(Component, Clone)]
pub struct B4AltLook(pub Handle<Image>);

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    let mut st = B4State { sign: 1.0, sign2: 1.0, ..default() };
    if class == ShipClass::Jnkla {
        st.crystals = [0.001; 8];
    }
    ec.insert(st);
    match class {
        // Batt = 0 in the ini: the Katana's battery is heat.
        ShipClass::Impka => {
            ec.insert(Battery { current: 0, max: 42 });
        }
        ShipClass::Jurcu => {
            ec.insert(Battery { current: 0, max: 20 });
        }
        ShipClass::Ktesa => {
            ec.insert(Battery { current: 10, max: 20 });
        }
        // `KorvianSniper::isInvisible` is always true.
        ShipClass::Korsn => {
            ec.insert(Invisible);
        }
        ShipClass::Koaja => {
            ec.insert(B4AltLook(assets.load("ships/koaja/sprites/ship_s02.png")));
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------
// Geometry + shared helpers (adapted from `crate::sc3`)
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
fn md(a: Vec2, b: Vec2) -> Vec2 {
    crate::physics::min_image(b - a)
}
fn path(code: &str, file: String) -> String {
    format!("ships/{code}/sprites/{file}")
}
fn frames(assets: &AssetServer, code: &str, names: impl Iterator<Item = String>) -> Vec<Handle<Image>> {
    names.map(|n| assets.load(path(code, n))).collect()
}

fn hurt(crew: &mut Crew, shield: Option<&ShieldActive>, dmg: i32) {
    let f = shield.map_or(1.0, |s| s.damage_factor);
    let d = ((dmg as f32) * f).round() as i32;
    crew.current = (crew.current - d.max(0)).max(0);
}

fn gate(held: bool, cd: f32, batt: &Battery, drain: i32) -> bool {
    held && cd <= 0.0 && batt.current >= drain
}

/// A sensor rigid body without `Projectile` (moved by physics).
#[allow(clippy::too_many_arguments)]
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

/// Spawn a sprite projectile (sc3 `shot`, with an explicit hit radius).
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
    radius: f32,
) -> Entity {
    let dir = dir.normalize_or_zero();
    let s = Sprite { image: assets.load(sprite), custom_size: Some(Vec2::splat(size)), ..default() };
    let e = body(commands, at, inherit + dir * speed, rotation_for(dir), s, radius);
    commands.entity(e).insert(Projectile { owner, damage, lifetime: life });
    e
}

/// A non-physics sim entity (moved by its own system).
fn marker(commands: &mut Commands, at: Vec2, sprite: Sprite, z: f32) -> Entity {
    commands.spawn((sprite, Transform::from_translation(at.extend(z)), Position(at))).id()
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

/// (shot, owner slot, position). Shots of non-ship owners count as enemy to all.
fn gather_shots(shots: &ShotQuery, owners: &Query<&Ship>) -> Vec<(Entity, usize, Vec2)> {
    shots
        .iter()
        .map(|(e, p, sp)| (e, owners.get(p.owner).map(|s| s.player_slot).unwrap_or(usize::MAX), sp.0))
        .collect()
}

fn gather_rocks(rocks: &RockQuery) -> Vec<(Entity, Vec2, f32)> {
    rocks.iter().map(|(e, p, a)| (e, p.0, a.radius)).collect()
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
    shots: Vec<(Entity, usize, Vec2)>,
    rocks: Vec<(Entity, Vec2, f32)>,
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

type MeQuery<'w, 's, F = ()> = Query<
    'w,
    's,
    (Entity, &'static Ship, &'static ShipClass, &'static Position, &'static Rotation, &'static LinearVelocity, &'static mut B4State, &'static mut Battery),
    F,
>;

fn cool(st: &mut B4State, dt: f32) {
    if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
    if st.special_cd > 0.0 { st.special_cd -= dt; }
}

// ---------------------------------------------------------------------
// Herald Eradicator
// ---------------------------------------------------------------------

/// Herald: a heavy forward missile; the special toggles a cloak that
/// fades in over 300 ms (invisible once complete). Firing decloaks.
fn tick_herex(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B4State, &mut Battery, Has<Invisible>)>,
) {
    let dt = time.delta_secs();
    let speed = 110.0 * VEL;
    let life = 45.0 * RANGE / speed;
    for (e, ship, class, pos, rot, vel, mut st, mut batt, invisible) in &mut q {
        if *class != ShipClass::Herex {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            st.flag = false;
            shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 54.0)), fwd(rot), vel.0, speed, 4, life, path("herex", "shot_a01.png".into()), 22.0, 5.0);
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        // `calculate_fire_special`: holding toggles every special_rate;
        // cloaking costs special_drain, decloaking is free.
        if inputs.pressed(slot, input::INPUT_SPECIAL) && st.special_cd <= 0.0 {
            if st.flag {
                st.flag = false;
                st.special_cd += frames_s(s.special_rate as f32);
            } else if batt.current >= s.special_drain {
                st.flag = true;
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
            }
        }
        st.timer_a = if st.flag { (st.timer_a + dt).min(0.3) } else { (st.timer_a - dt).max(0.0) };
        let want = st.timer_a >= 0.3;
        if want && !invisible {
            commands.entity(e).try_insert(Invisible);
        } else if !want && invisible {
            commands.entity(e).try_remove::<Invisible>();
        }
    }
}

// ---------------------------------------------------------------------
// Ilwrath Spider
// ---------------------------------------------------------------------

/// Ilwrath Spider: twin short-range bolts angled 7° outward; the special
/// sprays five web mines astern in a 210° fan.
fn tick_ilwsp(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    mut q: MeQuery,
) {
    let dt = time.delta_secs();
    let speed = 30.0 * VEL;
    let life = 3.6 * RANGE / speed;
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Ilwsp {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            for side in [1.0_f32, -1.0] {
                let at = local(pos.0, rot, Vec2::new(side * 80.0 * 0.12, 80.0 * 0.35));
                let dir = turn(fwd(rot), -side * 7.0_f32.to_radians());
                let b = shot(&mut commands, &assets, e, at, dir, vel.0, speed, 1, life, path("ilwsp", "shot_a01.png".into()), 36.0, 6.0);
                commands.entity(b).insert(B4Anim {
                    frames: frames(&assets, "ilwsp", (1..=10).map(|i| format!("shot_a{i:02}.png"))),
                    frame_s: 0.05,
                    t: 0.0,
                    reverse: false,
                });
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let mut rng = rand.keyed(salt("ilwsp"), ship_key(slot, pos.0));
            let spread = 210.0_f32.to_radians();
            let alpha = spread / 5.0;
            let beta = -0.5 * spread + rng.f32() * alpha;
            let at = local(pos.0, rot, Vec2::new(0.0, -80.0 * 0.3));
            let back = -fwd(rot);
            for i in 0..5 {
                let d = turn(back, -(beta + alpha * i as f32));
                let sprite = Sprite { image: assets.load(path("ilwsp", "shot_b01.png".into())), custom_size: Some(Vec2::splat(60.0)), ..default() };
                let m = marker(&mut commands, at, sprite, 0.45);
                commands.entity(m).insert((
                    IlwMine { slot, angle: dir_angle(d), speed: 25.0 * VEL, life: 8.0, step: 0.0, index: 0, inc: 1 },
                    LinearVelocity(d * 25.0 * VEL),
                ));
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// `IlwrathSpiderMine::calculate` + `inflict_damage`.
#[allow(clippy::type_complexity)]
fn tick_ilw_mines(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    rand: crate::rng::SimRand,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position, &LinearVelocity, Has<Stopped>), Without<Ship>>,
    stopped_ships: Query<(), (With<Ship>, With<Stopped>)>,
    mut mines: Query<(Entity, &mut IlwMine, &mut Position, &mut LinearVelocity), (Without<Ship>, Without<Projectile>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shot_list: Vec<(Entity, usize, Vec2, Vec2, bool)> = shots
        .iter()
        .map(|(e, p, sp, v, st)| (e, owners.get(p.owner).map(|s| s.player_slot).unwrap_or(usize::MAX), sp.0, v.0, st))
        .collect();
    // (mine key, mine, target, is_ship, target velocity)
    let mut contacts: Vec<(u64, Entity, Entity, bool, Vec2)> = Vec::new();
    for (me, mut m, mut pos, mut vel) in &mut mines {
        let mut rng = rand.keyed(salt("ilw_mine"), pos_key(pos.0));
        let alpha = (rng.i32(-10..=10) as f32).to_radians() * 0.05;
        m.angle -= alpha * dt * 1000.0;
        let dir = Vec2::from_angle(m.angle);
        if m.step <= 0.0 {
            m.speed *= 0.95;
            m.step += 0.05;
            m.index += m.inc;
            if m.index == 13 {
                m.inc = 1;
            }
            if m.index == 20 && m.life > 0.0 {
                m.inc = -1;
            }
            if m.index >= 32 {
                commands.entity(me).sim_despawn();
                continue;
            }
        } else {
            m.step -= dt;
        }
        m.life -= dt;
        vel.0 = dir * m.speed;
        pos.0 += vel.0 * dt;
        // First contact: the nearest enemy ship or shot.
        let mut best: Option<(f32, Entity, bool, Vec2)> = None;
        for s in ships.iter().filter(|s| crate::ship::hostile(s.slot, m.slot)) {
            let d = md(pos.0, s.pos).length() - s.radius;
            if d < 12.0 && best.map_or(true, |b| d < b.0) {
                best = Some((d, s.e, true, s.vel));
            }
        }
        for (se, sl, sp, sv, _) in &shot_list {
            let d = md(pos.0, *sp).length() - 5.0;
            if crate::ship::hostile(*sl, m.slot) && d < 12.0 && best.map_or(true, |b| d < b.0) {
                best = Some((d, *se, false, *sv));
            }
        }
        if let Some((_, t, is_ship, tv)) = best {
            contacts.push((pos_key(pos.0), me, t, is_ship, tv));
        }
    }
    contacts.sort_by_key(|c| c.0);
    let mut done: HashSet<Entity> = HashSet::default();
    for (_, me, t, is_ship, tv) in contacts {
        commands.entity(me).sim_despawn();
        if !done.insert(t) || tv == Vec2::ZERO {
            continue;
        }
        let already = if is_ship { stopped_ships.get(t).is_ok() } else { shot_list.iter().any(|s| s.0 == t && s.4) };
        if already {
            continue;
        }
        let mut ec = commands.entity(t);
        ec.try_insert(Stopped { remaining: 0.5, saved: tv });
        if is_ship {
            ec.try_insert(ControlJam { mask: input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST, remaining: 0.5 });
        }
    }
}

/// `IlwrathStop::calculate`: hold the victim still; a stopped shot keeps
/// its range (TW counts range in `v`, which is 0 while stopped).
fn tick_stopped(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut q: Query<(Entity, &mut Stopped, &mut LinearVelocity, Option<&mut AngularVelocity>, Option<&mut Projectile>, Has<Ship>)>,
) {
    let dt = time.delta_secs();
    for (e, mut s, mut v, w, proj, is_ship) in &mut q {
        v.0 = Vec2::ZERO;
        if is_ship {
            if let Some(mut w) = w {
                w.0 = 0.0;
            }
        }
        let is_proj = proj.is_some();
        if let Some(mut p) = proj {
            p.lifetime += dt;
        }
        s.remaining -= dt;
        if s.remaining <= 0.0 {
            if is_proj {
                v.0 = s.saved;
            }
            commands.entity(e).try_remove::<Stopped>();
        }
    }
}

// ---------------------------------------------------------------------
// Imperial Katana
// ---------------------------------------------------------------------

const KATANA_BLADE: f32 = 7.0 * RANGE;
const RADIO_RANGE: f32 = 5.0 * RANGE;
const RADIO_SPEED: f32 = 8.0 * VEL;
const RADIO_RATE: f32 = 3.0;

fn spawn_radio(commands: &mut Commands, assets: &AssetServer, at: Vec2, dir: Vec2, creator: Entity, latched: Option<Entity>) {
    let (file, size) = if latched.is_some() { ("shot_be01.png", 150.0) } else { ("shot_ae01.png", 100.0) };
    let sprite = Sprite { image: assets.load(path("impka", file.into())), custom_size: Some(Vec2::splat(size)), ..default() };
    let r = marker(commands, at, sprite, 0.55);
    commands.entity(r).insert(Radio { latched, creator, dir, d: 0.0, dmg_step: RADIO_RATE, last_angle: dir_angle(dir) });
}

/// Imperial Katana: the battery is heat (starts at 0, cools 1 per 50 ms).
/// Holding fire heats the always-on blade; its damage grows with the
/// square of the heat, and going over the top destroys the ship. Above
/// 24 heat radioactivity builds; after 3 s the ship is irradiated (1
/// damage every 3 s). The special vents it: at 0 heat it is ejected as
/// seven drifting clouds that infect enemies, otherwise it costs heat/4
/// crew.
#[allow(clippy::type_complexity)]
fn tick_impka(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    (info, owners, shots, rocks): (ShipInfoQuery, Query<&Ship>, ShotQuery, RockQuery),
    radios: Query<(Entity, &Radio)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B4State, &mut Battery), Without<Radio>>,
    mut crews: CrewQuery,
    mut lw: ResMut<super::LaserWorld>,
) {
    let dt = time.delta_secs();
    let w = World3 { ships: gather(&info), shots: gather_shots(&shots, &owners), rocks: gather_rocks(&rocks) };
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Impka {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        // Reversed recharge: cool by one every 50 ms.
        if batt.current > 0 {
            st.timer_a -= dt;
            if st.timer_a < 0.0 {
                batt.current = (batt.current - 1).max(0);
                st.timer_a += frames_s(0.0);
            }
        }
        if inputs.pressed(slot, input::INPUT_FIRE) {
            if batt.current + s.weapon_drain > batt.max {
                if let Ok((mut c, _)) = crews.get_mut(e) {
                    c.current = 0;
                }
                continue;
            }
            if st.weapon_cd <= 0.0 {
                batt.current += s.weapon_drain;
                st.weapon_cd += frames_s(s.weapon_rate as f32);
            }
        }
        // The blade: 3·(heat/max)² per TW frame to the first thing it touches.
        let rate = batt.current as f32 / batt.max as f32;
        let per_frame = 3.0 * rate * rate;
        let origin = local(pos.0, rot, Vec2::new(0.0, 25.0));
        if let Some((_, hit)) = ray_hit(origin, fwd(rot), KATANA_BLADE, slot, &w, &lw) {
            st.acc += per_frame * dt / TW_FRAME;
            let n = st.acc.floor();
            if n >= 1.0 {
                st.acc -= n;
                apply_hit(&mut commands, &assets, hit, n as i32, &mut crews, &mut lw);
            }
        }
        // Radioactivity build-up.
        if batt.current > 24 {
            st.timer_b += dt;
        }
        let own_rad = radios.iter().find(|(_, r)| r.latched == Some(e)).map(|(re, _)| re);
        if own_rad.is_none() && st.timer_b >= 3.0 {
            spawn_radio(&mut commands, &assets, pos.0, fwd(rot), e, Some(e));
        }
        if inputs.pressed(slot, input::INPUT_SPECIAL) && st.special_cd <= 0.0 && batt.current >= s.special_drain {
            if let Some(re) = own_rad {
                commands.entity(re).sim_despawn();
                st.timer_b = 0.0;
                if batt.current > 0 {
                    let d = batt.current / 4;
                    if let Ok((mut c, sh)) = crews.get_mut(e) {
                        hurt(&mut c, sh, d);
                    }
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, pos.0, 40.0);
                } else {
                    // `for (alpha = angle + 60; alpha <= angle + 300; alpha += 40)`
                    // — in radians, as the original code does.
                    for k in [60.0_f32, 100.0, 140.0, 180.0, 220.0, 260.0, 300.0] {
                        let d = turn(fwd(rot), -k);
                        spawn_radio(&mut commands, &assets, pos.0 + d * 50.0, d, e, None);
                    }
                }
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
            }
        }
    }
}

/// Radioactivity: drift / latch / damage / spread.
#[allow(clippy::type_complexity)]
fn tick_radios(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &mut Radio, &mut Position), Without<Ship>>,
    mut crews: CrewQuery,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let latched_now: HashSet<Entity> = q.iter().filter_map(|(_, r, _)| r.latched).collect();
    // (key, radio, target, radio is free)
    let mut contacts: Vec<(u64, Entity, Entity, bool, Vec2)> = Vec::new();
    for (re, mut r, mut pos) in &mut q {
        match r.latched {
            None => {
                pos.0 += r.dir * RADIO_SPEED * dt;
                r.d += RADIO_SPEED * dt;
                if r.d >= RADIO_RANGE {
                    commands.entity(re).sim_despawn();
                    continue;
                }
                for s in ships.iter().filter(|s| s.e != r.creator) {
                    if md(pos.0, s.pos).length() < 30.0 + s.radius {
                        contacts.push((pos_key(pos.0) ^ pos_key(s.pos).rotate_left(7), re, s.e, true, pos.0));
                    }
                }
            }
            Some(t) => {
                let Some(v) = ships.iter().find(|s| s.e == t) else {
                    // Victim gone: one free cloud floats off.
                    commands.entity(re).sim_despawn();
                    spawn_radio(&mut commands, &assets, pos.0, Vec2::from_angle(r.last_angle + FRAC_PI_2), re, None);
                    continue;
                };
                pos.0 = v.pos;
                r.last_angle = v.angle;
                r.dmg_step -= dt;
                if r.dmg_step < 0.0 {
                    r.dmg_step += RADIO_RATE;
                    if let Ok((mut c, sh)) = crews.get_mut(t) {
                        hurt(&mut c, sh, 1);
                    }
                }
                for s in ships.iter().filter(|s| s.e != t) {
                    if md(pos.0, s.pos).length() < v.radius + s.radius + 4.0 {
                        contacts.push((pos_key(pos.0) ^ pos_key(s.pos).rotate_left(7), re, s.e, false, pos.0));
                    }
                }
            }
        }
    }
    contacts.sort_by_key(|c| c.0);
    let mut infected = latched_now;
    let mut used: HashSet<Entity> = HashSet::default();
    for (_, re, t, free, at) in contacts {
        if infected.contains(&t) {
            continue;
        }
        if free {
            if !used.insert(re) {
                continue;
            }
            infected.insert(t);
            commands.entity(re).sim_despawn();
            spawn_radio(&mut commands, &assets, at, Vec2::Y, t, Some(t));
        } else {
            infected.insert(t);
            spawn_radio(&mut commands, &assets, at, Vec2::Y, t, Some(t));
        }
    }
}

// ---------------------------------------------------------------------
// Jnkdwo Lazel
// ---------------------------------------------------------------------

const LAZEL_RANGE: f32 = 10.0 * RANGE;
const LAZEL_CONE: f32 = 75.0 * PI / 180.0;
const LAZEL_FRAME: f32 = 1.0 / 4.0;

/// Crystal `i`: (ship-local position, facing sign: -1 port, +1 starboard).
fn crystal(i: usize) -> (Vec2, f32) {
    let k = (i % 4) as f32;
    let side = if i < 4 { -1.0 } else { 1.0 };
    (Vec2::new(16.0 * side, 1.0 + (k - 1.5) * 12.0), side)
}

/// Jnkdwo Lazel: twin long-range missiles that tag what they hit. Holding
/// special lets each of the eight broadside crystals (four per side, 75°
/// cones) fire a tracking laser at the best target in reach — tagged
/// targets first, enemy shots too — for up to 4 damage each.
#[allow(clippy::type_complexity)]
fn tick_jnkla(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    (info, owners, shots, rocks): (ShipInfoQuery, Query<&Ship>, ShotQuery, RockQuery),
    marks: Query<&LazelMarks>,
    mut q: MeQuery,
) {
    let dt = time.delta_secs();
    let speed = 100.0 * VEL;
    let life = 40.0 * RANGE / speed;
    let w = World3 { ships: gather(&info), shots: gather_shots(&shots, &owners), rocks: gather_rocks(&rocks) };
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Jnkla {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            for x in [-6.0, 6.0] {
                let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(x, 45.0)), fwd(rot), vel.0, speed, 2, life, path("jnkla", "shot_a00_bmp.png".into()), 20.0, 5.0);
                commands.entity(m).insert(LazelMissile);
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        let held = inputs.pressed(slot, input::INPUT_SPECIAL);
        for i in 0..8 {
            if st.crystals[i] > 0.0 {
                st.crystals[i] -= dt;
                continue;
            }
            if !held || batt.current < s.special_drain {
                continue;
            }
            let (off, side) = crystal(i);
            let cpos = local(pos.0, rot, off);
            let facing = right(rot) * side;
            // Candidates: (score, key, entity, position)
            let mut cands: Vec<(u64, Entity, Vec2, f32)> = Vec::new();
            for t in w.ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                let m = marks.get(t.e).map_or(0.0, |m| m.0 as f32);
                let m = if t.invisible { m * 0.5 } else { m + 1.0 };
                cands.push((pos_key(t.pos), t.e, t.pos, m));
            }
            for (se, sl, sp) in &w.shots {
                if crate::ship::hostile(*sl, slot) {
                    cands.push((pos_key(*sp), *se, *sp, 1.0));
                }
            }
            for (re, rp, _) in &w.rocks {
                cands.push((pos_key(*rp), *re, *rp, 1.0));
            }
            cands.sort_by_key(|c| c.0);
            let mut best: Option<(Entity, Vec2, f32)> = None;
            for (_, ce, cp, m) in cands {
                let to = md(cpos, cp);
                let r1 = to.length();
                if r1 > LAZEL_RANGE {
                    continue;
                }
                if r1 > 0.0 && facing.angle_to(to).abs() > LAZEL_CONE {
                    continue;
                }
                let mut marks = m;
                if r1 >= 10.0 {
                    marks *= 1.0 + 10.0 / r1;
                }
                if marks > best.map_or(0.0, |b| b.2) {
                    best = Some((ce, cp, marks));
                }
            }
            let Some((te, tp, score)) = best else { continue };
            let mut rng = rand.keyed(salt("jnkla"), ship_key(slot, cpos) ^ i as u64);
            let tint = rng.u32_exclusive(0..80) as u8;
            let jitter = 20.0_f32.to_radians() * (1000 - rng.i32(0..=2000)) as f32 / 1000.0;
            let angle = dir_angle(md(cpos, tp)) + jitter;
            commands.spawn((
                LazelLaser {
                    owner: e,
                    crystal: i as u8,
                    angle,
                    target: Some(te),
                    frame: 0.0,
                    power_left: 3,
                    armed: true,
                    aim: 20.0_f32.to_radians() * score,
                    base_len: LAZEL_RANGE,
                    len: 0.0,
                    tint,
                },
                Transform::from_translation(cpos.extend(0.3)),
            ));
            st.crystals[i] += frames_s(s.special_rate as f32);
            batt.current -= s.special_drain;
        }
    }
}

/// `JnkdwoLazelLaser::calculate`: re-arms every 250 ms (4 hits total),
/// swings toward its target, shrinks away once the target is lost.
#[allow(clippy::type_complexity)]
fn tick_lazel_lasers(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    (info, owners, shots, rocks): (ShipInfoQuery, Query<&Ship>, ShotQuery, RockQuery),
    mut lasers: Query<(Entity, &mut LazelLaser)>,
    mut crews: CrewQuery,
    mut lw: ResMut<super::LaserWorld>,
) {
    let dt = time.delta_secs();
    let w = World3 { ships: gather(&info), shots: gather_shots(&shots, &owners), rocks: gather_rocks(&rocks) };
    let find = |t: Entity| -> Option<Vec2> {
        w.ships
            .iter()
            .find(|s| s.e == t && !s.invisible)
            .map(|s| s.pos)
            .or_else(|| w.shots.iter().find(|s| s.0 == t).map(|s| s.2))
            .or_else(|| w.rocks.iter().find(|s| s.0 == t).map(|s| s.1))
    };
    for (le, mut l) in &mut lasers {
        let Some(o) = w.ships.iter().find(|s| s.e == l.owner).copied() else {
            commands.entity(le).sim_despawn();
            continue;
        };
        if l.frame < LAZEL_FRAME {
            l.frame += dt;
        } else {
            if l.target.and_then(find).is_none() {
                commands.entity(le).sim_despawn();
                continue;
            }
            l.frame = 0.0;
            if l.power_left > 0 {
                l.armed = true;
                l.power_left -= 1;
            } else {
                l.target = None;
            }
        }
        let rot = Rotation::radians(o.angle);
        let (off, side) = crystal(l.crystal as usize);
        let cpos = local(o.pos, &rot, off);
        let facing = right(&rot) * side;
        let tpos = l.target.and_then(find);
        if tpos.is_none() {
            l.target = None;
            l.base_len = LAZEL_RANGE * ((LAZEL_FRAME - l.frame) / LAZEL_FRAME).max(0.0);
        }
        let dir = Vec2::from_angle(l.angle);
        l.len = l.base_len;
        if let Some((d, hit)) = ray_hit(cpos, dir, l.base_len, o.slot, &w, &lw) {
            l.len = d;
            if l.armed {
                l.armed = false;
                apply_hit(&mut commands, &assets, hit, 1, &mut crews, &mut lw);
            }
        }
        if let Some(tp) = tpos {
            let d_a = dir.angle_to(md(cpos, tp));
            let step = (l.aim * dt).min(d_a.abs());
            l.angle += step * d_a.signum();
        }
        if facing.angle_to(Vec2::from_angle(l.angle)).abs() > LAZEL_CONE {
            l.target = None;
        }
    }
}

/// Jnkdwo missiles tag what they hit (runs before the generic hit handler).
fn handle_lazel_marks(
    mut commands: Commands,
    mut reader: MessageReader<CollisionStart>,
    missiles: Query<&Projectile, With<LazelMissile>>,
    ships: Query<&Ship>,
    mut marks: Query<&mut LazelMarks>,
) {
    let mut seen: HashSet<Entity> = HashSet::default();
    let mut add: HashMap<Entity, u32> = HashMap::default();
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            let Ok(p) = missiles.get(a) else { continue };
            let (Ok(v), Ok(f)) = (ships.get(b), ships.get(p.owner)) else { continue };
            if crate::ship::hostile(v.player_slot, f.player_slot) && seen.insert(a) {
                *add.entry(b).or_insert(0) += 1;
            }
        }
    }
    for (e, n) in add {
        if let Ok(mut m) = marks.get_mut(e) {
            m.0 += n;
        } else {
            commands.entity(e).try_insert(LazelMarks(n));
        }
    }
}

// ---------------------------------------------------------------------
// Jurgatha Cutter
// ---------------------------------------------------------------------

/// Jurgatha Cutter: the battery charges only while thrusting (and drains
/// otherwise). Fire: two very short lasers from jittered points on the
/// bow. Special: drop a portal that grinds 1 crew per 25 ms from enemy
/// ships inside it (and erases enemy shots) for 1.1 s.
fn tick_jurcu(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    mut q: MeQuery,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, _rot, _vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Jurcu {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let thrust = inputs.pressed(slot, input::INPUT_THRUST);
        st.acc += dt;
        while st.acc >= TW_FRAME {
            st.acc -= TW_FRAME;
            if thrust {
                if st.counter >= 3 {
                    st.counter = 0;
                    batt.current = (batt.current + 1).min(batt.max);
                } else {
                    st.counter += 1;
                }
            } else if st.counter >= 2 {
                st.counter = 0;
                batt.current = (batt.current - 1).max(0);
            } else {
                st.counter += 1;
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let mut rng = rand.keyed(salt("jurcu"), ship_key(slot, pos.0));
            let a = rng.i32(0..=9) as f32;
            let b = rng.i32(0..=9) as f32;
            let life = frames_s(s.weapon_rate as f32);
            for x in [-a, b] {
                commands.spawn((
                    CutLaser { owner: e, off: Vec2::new(x, 2.0), life, hit: false, len: 0.0 },
                    Transform::from_translation(pos.0.extend(0.3)),
                ));
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd = life;
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let sprite = Sprite { image: assets.load(path("jurcu", "shot_a01.png".into())), custom_size: Some(Vec2::splat(110.0)), ..default() };
            let p = marker(&mut commands, pos.0, sprite, 0.2);
            commands.entity(p).insert(Portal { slot, age: 0.0, acc: 0.0 });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

fn tick_cut_lasers(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    (info, owners, shots, rocks): (ShipInfoQuery, Query<&Ship>, ShotQuery, RockQuery),
    mut lasers: Query<(Entity, &mut CutLaser)>,
    mut crews: CrewQuery,
    mut lw: ResMut<super::LaserWorld>,
) {
    let dt = time.delta_secs();
    let w = World3 { ships: gather(&info), shots: gather_shots(&shots, &owners), rocks: gather_rocks(&rocks) };
    let range = 2.0 * RANGE;
    for (le, mut l) in &mut lasers {
        let Some(o) = w.ships.iter().find(|s| s.e == l.owner).copied() else {
            commands.entity(le).sim_despawn();
            continue;
        };
        let rot = Rotation::radians(o.angle);
        let origin = local(o.pos, &rot, l.off);
        l.len = range;
        if !l.hit {
            if let Some((d, hit)) = ray_hit(origin, fwd(&rot), range, o.slot, &w, &lw) {
                l.hit = true;
                l.len = d;
                apply_hit(&mut commands, &assets, hit, 1, &mut crews, &mut lw);
            }
        }
        l.life -= dt;
        if l.life <= 0.0 {
            commands.entity(le).sim_despawn();
        }
    }
}

fn tick_portals(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: ShotQuery,
    mut portals: Query<(Entity, &mut Portal, &Position), Without<Ship>>,
    mut crews: CrewQuery,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shot_list = gather_shots(&shots, &owners);
    const R: f32 = 55.0;
    for (pe, mut p, pos) in &mut portals {
        p.age += dt;
        if p.age >= 1.1 {
            commands.entity(pe).sim_despawn();
            continue;
        }
        p.acc += dt;
        while p.acc >= TW_FRAME {
            p.acc -= TW_FRAME;
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, p.slot)) {
                if md(pos.0, t.pos).length() < R + t.radius * 0.5 {
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, 1);
                    }
                }
            }
        }
        for (se, sl, sp) in &shot_list {
            if crate::ship::hostile(*sl, p.slot) && md(pos.0, *sp).length() < R {
                commands.entity(*se).sim_despawn();
            }
        }
    }
}

// ---------------------------------------------------------------------
// Jyglar Starfarer
// ---------------------------------------------------------------------

/// Jyglar Starfarer: a stream of musical notes with random damage (0–2)
/// and random range; 30% stray erratically. A note that hits tugs the
/// victim toward a point a third of max range ahead of where it was
/// fired. Special: add an orbiting bubble (up to 12) that pops on the
/// first enemy shot it stops.
fn tick_jygst(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    bubbles: Query<&JygBubble>,
    mut q: MeQuery,
) {
    let dt = time.delta_secs();
    let speed = 62.0 * VEL;
    let range = 25.0 * RANGE;
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Jygst {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let mut rng = rand.keyed(salt("jygst"), ship_key(slot, pos.0));
            let stray = rng.i32(0..=99) < 30;
            let x = -2.0 + 0.5 * rng.i32(0..=4) as f32;
            let y = if stray { 80.0 * 0.6 } else { 80.0 * 0.5 };
            let dir = turn(fwd(rot), -((-2 + rng.i32(0..=4)) as f32).to_radians());
            let damage = rng.i32(0..=2);
            let r = rng.i32(0..=range as i32) as f32;
            let (minturn, maxturn) = if stray { (-rng.i32(0..=1), rng.i32(0..=1)) } else { (0, 0) };
            let n = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(x, y)), dir, vel.0, speed, damage, r / speed, path("jygst", "shot_b01.png".into()), 22.0, 5.0);
            commands.entity(n).insert(JygShot { beacon: pos.0 + fwd(rot) * range / 3.0, stray, minturn, maxturn });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        let mine = bubbles.iter().filter(|b| b.owner == Some(e)).count();
        if mine < 12 && gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let mut rng = rand.keyed(salt("jygst_bubble"), ship_key(slot, pos.0));
            let dist = 80.0 / 5.0 + rng.i32(0..=25) as f32;
            let dangle = rng.f32() * TAU;
            let d = turn(fwd(rot), dangle);
            let sprite = Sprite { image: assets.load(path("jygst", "shot_a01.png".into())), custom_size: Some(Vec2::splat(40.0)), ..default() };
            let b = marker(&mut commands, pos.0 + d * dist, sprite, 0.45);
            commands.entity(b).insert(JygBubble { owner: Some(e), slot, dist, dangle, angle: dir_angle(d), countdown: 1.0 + rng.f32() * 2.0 });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Stray notes wander (`JyglarStrayShot::calculate`).
fn tick_jyg_shots(time: Res<Time<Physics>>, rand: crate::rng::SimRand, mut q: Query<(&JygShot, &Position, &mut LinearVelocity)>) {
    let dt = time.delta_secs();
    for (n, pos, mut vel) in &mut q {
        if !n.stray || n.minturn == n.maxturn {
            continue;
        }
        let mut rng = rand.keyed(salt("jyg_stray"), pos_key(pos.0));
        let lo = (n.minturn as f32).to_radians();
        let hi = (n.maxturn as f32).to_radians();
        let r = lo + (hi - lo) * rng.f32();
        vel.0 = turn(vel.0, -r * dt * 1000.0);
    }
}

/// `JyglarShot::inflict_damage`: tug the victim toward the beacon.
fn handle_jyg_hits(
    mut reader: MessageReader<CollisionStart>,
    notes: Query<(&Projectile, &JygShot, &Position)>,
    ships: Query<&Ship>,
    mut set: ParamSet<(Query<&Position, With<Ship>>, Query<&mut LinearVelocity, With<Ship>>)>,
) {
    let mut pulls: Vec<(u64, Entity, Vec2)> = Vec::new();
    let mut seen: HashSet<Entity> = HashSet::default();
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            let Ok((p, n, np)) = notes.get(a) else { continue };
            let (Ok(v), Ok(f)) = (ships.get(b), ships.get(p.owner)) else { continue };
            if !crate::ship::hostile(v.player_slot, f.player_slot) || !seen.insert(a) {
                continue;
            }
            let Ok(vp) = set.p0().get(b).map(|p| p.0) else { continue };
            let dv = md(vp, n.beacon).normalize_or_zero() * (40.0 * VEL / v.stats.mass.max(0.1));
            pulls.push((pos_key(np.0), b, dv));
        }
    }
    pulls.sort_by_key(|p| p.0);
    let mut vels = set.p1();
    for (_, e, dv) in pulls {
        if let Ok(mut v) = vels.get_mut(e) {
            v.0 += dv;
        }
    }
}

/// Bubbles follow their ship and soak enemy shots.
fn tick_bubbles(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: ShotQuery,
    mut q: Query<(Entity, &mut JygBubble, &mut Position), (Without<Ship>, Without<Projectile>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shot_list = gather_shots(&shots, &owners);
    let mut contacts: Vec<(u64, Entity, Entity)> = Vec::new();
    for (be, mut b, mut pos) in &mut q {
        match b.owner.and_then(|o| ships.iter().find(|s| s.e == o)) {
            Some(o) => {
                let d = turn(fwd(&Rotation::radians(o.angle)), b.dangle);
                pos.0 = o.pos + d * b.dist;
                b.angle = dir_angle(d);
            }
            None => {
                b.owner = None;
                b.countdown -= dt;
                if b.countdown <= 0.0 {
                    commands.entity(be).sim_despawn();
                    continue;
                }
            }
        }
        for (se, sl, sp) in &shot_list {
            if crate::ship::hostile(*sl, b.slot) && md(pos.0, *sp).length() < 14.0 + 5.0 {
                contacts.push((pos_key(*sp) ^ pos_key(pos.0).rotate_left(13), be, *se));
            }
        }
    }
    contacts.sort_by_key(|c| c.0);
    let mut gone: HashSet<Entity> = HashSet::default();
    for (_, be, se) in contacts {
        if gone.contains(&be) || gone.contains(&se) {
            continue;
        }
        gone.insert(be);
        gone.insert(se);
        commands.entity(be).sim_despawn();
        commands.entity(se).sim_despawn();
    }
}

// ---------------------------------------------------------------------
// Kahr Boomerang
// ---------------------------------------------------------------------

/// Kahr Boomerang: fires boomerangs that return to the ship. The special
/// cycles the type: small (cheap, rapid, 1 dmg), medium (3 dmg, up to 4
/// out), large (6 dmg, one at a time, flies while fire is held and turns
/// back on release, steered by the turn key you hold).
fn tick_kahbo(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    mut boomers: Query<(Entity, &mut Boomer)>,
    mut q: MeQuery<Without<Boomer>>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Kahbo {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if st.large.is_some_and(|l| boomers.get(l).is_err()) {
            st.large = None;
        }
        // (drain, rate frames, velocity, range, turn, damage)
        let (drain, rate, v, srange, turn_t, dmg) = match st.level {
            0 => (2, 2.0, 70.0, 12.0, 1.0, 1),
            1 => (6, 10.0, 80.0, 30.0, 3.0, 3),
            _ => (10, 8.0, 120.0, 1.0, 2.0, 6),
        };
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, drain) {
            let mediums = boomers.iter().filter(|(_, b)| b.owner == e && b.kind == 1).count();
            let turning_mag = sc2_turning(turn_t);
            let fire = match st.level {
                0 => {
                    let t = turning_mag * st.sign;
                    st.sign = -st.sign;
                    Some(t)
                }
                1 => (mediums < 4).then_some(-turning_mag),
                _ => {
                    let mut rng = rand.keyed(salt("kahbo"), ship_key(slot, pos.0));
                    if rng.bool() {
                        st.sign2 = -st.sign2;
                    }
                    st.large.is_none().then_some(turning_mag * st.sign2)
                }
            };
            if let Some(turning) = fire {
                let kind = st.level as u8;
                let (file, size, n, fs): (&str, f32, usize, f32) = match kind {
                    0 => ("shot_a", 15.0, 64, 0.003),
                    1 => ("shot_b", 30.0, 32, 0.004),
                    _ => ("shot_c", 50.0, 64, 0.003),
                };
                let sprite = Sprite { image: assets.load(path("kahbo", format!("{file}01.png"))), custom_size: Some(Vec2::splat(size)), ..default() };
                let b = marker(&mut commands, pos.0, sprite, 0.5);
                commands.entity(b).insert((
                    Boomer {
                        kind,
                        owner: e,
                        slot,
                        angle: dir_angle(fwd(rot)),
                        speed: v * VEL,
                        srange: srange * RANGE,
                        returning: false,
                        turned: false,
                        turning,
                        damage: dmg,
                        touching: Vec::new(),
                    },
                    LinearVelocity(vel.0 + fwd(rot) * v * VEL),
                    B4Anim { frames: frames(&assets, "kahbo", (1..=n).map(|i| format!("{file}{i:02}.png"))), frame_s: fs, t: 0.0, reverse: turning > 0.0 },
                ));
                if kind == 2 {
                    st.large = Some(b);
                }
                batt.current -= drain;
                st.weapon_cd += frames_s(rate);
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            st.level = (st.level + 1) % 3;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        // Releasing fire turns the large boomerang back.
        if !inputs.pressed(slot, input::INPUT_FIRE) {
            if let Some(Ok((_, mut b))) = st.large.map(|l| boomers.get_mut(l)) {
                if !b.returning {
                    b.returning = true;
                    if inputs.pressed(slot, input::INPUT_LEFT) && b.turning > 0.0 {
                        b.turning = -b.turning;
                    } else if inputs.pressed(slot, input::INPUT_RIGHT) && b.turning < 0.0 {
                        b.turning = -b.turning;
                    }
                }
            }
        }
    }
}

fn boomer_radius(kind: u8) -> f32 {
    match kind {
        0 => 5.0,
        1 => 10.0,
        _ => 18.0,
    }
}

/// `KahrSmall/Medium/Large::calculate` + `inflict_damage`.
#[allow(clippy::type_complexity)]
fn tick_boomers(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    rocks: RockQuery,
    mut q: Query<(Entity, &mut Boomer, &mut Position, &mut LinearVelocity), (Without<Ship>, Without<Asteroid>, Without<Projectile>)>,
    mut crews: CrewQuery,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let rock_list = gather_rocks(&rocks);
    for (be, mut b, mut pos, mut vel) in &mut q {
        let Some(o) = ships.iter().find(|s| s.e == b.owner).copied() else {
            commands.entity(be).sim_despawn();
            continue;
        };
        if b.kind != 2 && md(pos.0, o.pos).length() > b.srange {
            b.returning = true;
        }
        if b.returning {
            let traj = dir_angle(md(pos.0, o.pos));
            if (b.angle - traj).rem_euclid(TAU) > 15.0_f32.to_radians() {
                b.angle -= b.turning * dt;
            } else {
                b.turned = true;
            }
            if b.turned {
                b.angle = traj;
            }
            let alpha = dir_angle(vel.0) + PI;
            let thr = if b.kind == 2 { 0.5_f32.to_radians() } else { 0.5 };
            if wrap_pi(alpha - b.angle).abs() > thr {
                vel.0 = Vec2::from_angle(b.angle) * b.speed;
            }
        }
        pos.0 += vel.0 * dt;
        let r = boomer_radius(b.kind);
        if b.returning && md(pos.0, o.pos).length() < r + o.radius {
            commands.entity(be).sim_despawn();
            continue;
        }
        let mut now: Vec<Entity> = Vec::new();
        let mut bounce = false;
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, b.slot)) {
            if md(pos.0, t.pos).length() < r + t.radius {
                now.push(t.e);
                if !b.touching.contains(&t.e) {
                    bounce = true;
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, b.damage);
                    }
                }
            }
        }
        let mut dead = false;
        for (re, rp, rr) in &rock_list {
            if md(pos.0, *rp).length() < r + rr {
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, *rp, 24.0);
                commands.entity(*re).sim_despawn();
                if b.kind == 2 {
                    bounce = true;
                } else {
                    dead = true;
                }
            }
        }
        if dead {
            commands.entity(be).sim_despawn();
            continue;
        }
        if bounce {
            b.angle += PI;
            b.returning = true;
            b.turned = false;
        }
        b.touching = now;
    }
}

// ---------------------------------------------------------------------
// Klisru Dragon
// ---------------------------------------------------------------------

/// Klisru Dragon: a slow torpedo that accelerates as it ages while its
/// damage fades from 5 to 1 over 3 s. Special: a homing missile at the
/// nearest enemy thing in range (ships, shots, asteroids).
#[allow(clippy::type_complexity)]
fn tick_klidr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    (info, owners, shots, rocks): (ShipInfoQuery, Query<&Ship>, ShotQuery, RockQuery),
    planets: Query<(Entity, &Position), (With<Planet>, Without<Ship>)>,
    mut q: MeQuery,
) {
    let dt = time.delta_secs();
    let w = World3 { ships: gather(&info), shots: gather_shots(&shots, &owners), rocks: gather_rocks(&rocks) };
    let mrange = 14.5 * RANGE;
    let mspeed = 45.0 * VEL;
    for (e, ship, class, pos, rot, _vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Klidr {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let v = 10.0 * VEL;
            let t = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 32.0)), fwd(rot), Vec2::ZERO, v, 5, 3.1, path("klidr", "shot_a00_bmp.png".into()), 48.0, 8.0);
            commands.entity(t).insert(KlTorp { age: 0.0, v, dir: fwd(rot) });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            // `FindMissileTarget`: the locked target if in range, else the nearest.
            let manual = ship.target.and_then(|t| w.ships.iter().find(|s| s.e == t && md(pos.0, s.pos).length() < mrange)).map(|s| (s.e, s.pos));
            let target = manual.or_else(|| {
                let mut best: Option<(f32, u64, Entity, Vec2)> = None;
                let mut consider = |ce: Entity, cp: Vec2| {
                    let d = md(pos.0, cp).length();
                    let k = pos_key(cp);
                    if d < mrange && best.map_or(true, |b| d < b.0 || (d == b.0 && k < b.1)) {
                        best = Some((d, k, ce, cp));
                    }
                };
                for t in w.ships.iter().filter(|t| crate::ship::hostile(t.slot, slot) && !t.invisible) {
                    consider(t.e, t.pos);
                }
                for (se, sl, sp) in &w.shots {
                    if crate::ship::hostile(*sl, slot) {
                        consider(*se, *sp);
                    }
                }
                for (re, rp, _) in &w.rocks {
                    consider(*re, *rp);
                }
                for (pe, pp) in &planets {
                    consider(pe, pp.0);
                }
                best.map(|b| (b.2, b.3))
            });
            let dir = target.map_or(fwd(rot), |(_, tp)| md(pos.0, tp).normalize_or(fwd(rot)));
            let m = shot(&mut commands, &assets, e, pos.0, dir, Vec2::ZERO, mspeed, 1, mrange / mspeed, path("klidr", "shot_c01_bmp.png".into()), 20.0, 5.0);
            commands.entity(m).insert(KlMissile { target: target.map(|t| t.0), turn: sc2_turning(0.25) });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// `KlisruTorpedo::calculate`: damage 5→1, friction 0→−0.002/ms (it speeds up).
fn tick_kl_torps(mut commands: Commands, time: Res<Time<Physics>>, mut q: Query<(Entity, &mut KlTorp, &mut Projectile, &mut LinearVelocity)>) {
    let dt = time.delta_secs();
    for (e, mut t, mut p, mut v) in &mut q {
        t.age += dt;
        let f = (t.age / 3.0).max(0.0);
        if f >= 0.999 {
            commands.entity(e).sim_despawn();
            continue;
        }
        let friction = -0.002 * f;
        p.damage = ((1.0 - f) * 5.0 + f * 1.0).round() as i32;
        t.v *= 1.0 - friction * dt * 1000.0;
        v.0 = t.dir * t.v;
    }
}

/// Klisru missiles home on any entity; one that reaches an enemy shot
/// destroys it (projectiles otherwise pass through each other here).
#[allow(clippy::type_complexity)]
fn tick_kl_missiles(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    targets: Query<(&Position, Has<Invisible>, Has<Projectile>), Without<KlMissile>>,
    mut q: Query<(Entity, &mut KlMissile, &Position, &mut LinearVelocity)>,
) {
    let dt = time.delta_secs();
    for (e, mut m, pos, mut vel) in &mut q {
        let Some(t) = m.target else { continue };
        let Ok((tp, inv, is_shot)) = targets.get(t) else {
            m.target = None;
            continue;
        };
        if inv {
            continue;
        }
        let to = md(pos.0, tp.0);
        if is_shot && to.length() < 10.0 {
            commands.entity(t).sim_despawn();
            commands.entity(e).sim_despawn();
            continue;
        }
        let speed = vel.0.length();
        if speed <= 0.0 || to.length_squared() == 0.0 {
            continue;
        }
        let d_a = vel.0.angle_to(to);
        let step = (m.turn * dt).min(d_a.abs()) * d_a.signum();
        vel.0 = turn(vel.0, step);
    }
}

// ---------------------------------------------------------------------
// Koanua Javelin
// ---------------------------------------------------------------------

/// Koanua Javelin: drops a javelin astern that ignites after 0.5 s and
/// rockets forward (the ship's heading at launch) to very high speed for
/// 6 damage. Special: an 8-pellet shotgun blast forward.
fn tick_koaja(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    mut q: MeQuery,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Koaja {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let m = shot(&mut commands, &assets, e, pos.0, -fwd(rot), vel.0, 6.0 * VEL, 0, 4.0, path("koaja", "shot_a01_bmp.png".into()), 80.0, 6.0);
            commands.entity(m).insert((KoaMissile { t: 0.5, phase: 0, facing: fwd(rot) }, Swept));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let mut rng = rand.keyed(salt("koaja"), ship_key(slot, pos.0));
            for _ in 0..8 {
                let da = rng.signed_unit() * 25.0_f32.to_radians();
                let v = 88.0 * VEL + rng.signed_unit() * 12.0 * VEL;
                let at = local(pos.0, rot, Vec2::new(0.3 * 80.0 * st.sign, 0.4 * 80.0));
                shot(&mut commands, &assets, e, at, turn(fwd(rot), -da), vel.0, v, 1, 8.0 * RANGE / v, path("koaja", "shot_c01_bmp.png".into()), 12.0, 4.0);
                st.sign = -st.sign;
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// `KoanuaJavelinMissile::calculate`.
fn tick_koa_missiles(mut commands: Commands, time: Res<Time<Physics>>, mut q: Query<(Entity, &mut KoaMissile, &mut Projectile, &mut LinearVelocity)>) {
    let dt = time.delta_secs();
    // scale_acceleration(300, hotspot 4) / mass 1, in units/s².
    let accel = 300.0 * 0.48 / 5.0 / 0.05 / 0.05;
    let max_speed = 250.0 * VEL;
    for (e, mut m, mut p, mut v) in &mut q {
        m.t -= dt;
        p.lifetime = 1.0;
        match m.phase {
            0 => {
                if m.t < 0.0 {
                    m.phase = 1;
                    m.t = 1.5;
                    p.damage = 6;
                }
            }
            1 => {
                if m.t < 0.0 {
                    m.phase = 2;
                    m.t = 1.25;
                } else {
                    v.0 += m.facing * accel * dt;
                    let sp = v.0.length();
                    if sp > max_speed {
                        v.0 *= max_speed / sp;
                    }
                }
            }
            _ => {
                if m.t <= 0.0 {
                    commands.entity(e).sim_despawn();
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Korvian Sniper
// ---------------------------------------------------------------------

/// Korvian Sniper: permanently cloaked. Fire: an extremely fast,
/// very long-range 7-damage missile (costs 20 of 30 battery). Special:
/// stop dead.
fn tick_korsn(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut B4State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let speed = 350.0 * VEL;
    let life = 80.0 * RANGE / speed;
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Korsn {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 40.0)), fwd(rot), vel.0, speed, 7, life, path("korsn", "shot_a01.png".into()), 60.0, 6.0);
            commands.entity(m).insert(Swept);
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            if vel.0.length() > 0.00001 {
                vel.0 = Vec2::ZERO;
                batt.current -= s.special_drain;
            }
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Very fast shots: sweep the last step against enemy ship circles so they
/// can't skip through a hull between two ticks. Shots the physics engine
/// already reported touching a ship this tick are left to the generic
/// handler.
#[allow(clippy::type_complexity)]
fn sweep_fast_shots(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    mut reader: MessageReader<CollisionStart>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    q: Query<(Entity, &Projectile, &Position, &LinearVelocity), (With<Swept>, Without<Ship>)>,
    mut crews: CrewQuery,
) {
    let dt = time.delta_secs();
    let mut touched: HashSet<Entity> = HashSet::default();
    for ev in reader.read() {
        touched.insert(ev.collider1);
        touched.insert(ev.collider2);
    }
    let ships = gather(&info);
    for (e, p, pos, vel) in &q {
        if touched.contains(&e) {
            continue;
        }
        let step = vel.0 * dt;
        let len = step.length();
        if len < 8.0 {
            continue;
        }
        let slot = owners.get(p.owner).map(|s| s.player_slot).unwrap_or(usize::MAX);
        let from = pos.0 - step;
        let dir = step / len;
        let mut best: Option<(f32, u64, Entity)> = None;
        for s in ships.iter().filter(|s| crate::ship::hostile(s.slot, slot)) {
            if let Some(d) = ray_circle(from, dir, len, s.pos, s.radius) {
                let k = pos_key(s.pos);
                if best.map_or(true, |b| d < b.0 || (d == b.0 && k < b.1)) {
                    best = Some((d, k, s.e));
                }
            }
        }
        if let Some((d, _, t)) = best {
            if let Ok((mut c, sh)) = crews.get_mut(t) {
                hurt(&mut c, sh, p.damage);
            }
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, from + dir * d, 14.0);
            commands.entity(e).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Kterbi Saber
// ---------------------------------------------------------------------

/// Kterbi Saber: battery overflow turns into crew and an empty battery
/// burns crew. Fire: twin ion blasts that double their damage over the
/// second half of their range. Special (hold): afterburner — up to 2.5×
/// speed and acceleration, 2× turning and rate of fire, but the battery
/// drains, and every second there's a ~30% chance to lose 2 max crew.
#[allow(clippy::type_complexity)]
fn tick_ktesa(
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
        &mut B4State,
        &mut Battery,
        &mut Crew,
        &mut ShipPhysicsDerived,
        &mut RechargeTimer,
    )>,
) {
    let dt = time.delta_secs();
    let speed = 105.0 * VEL;
    let life = 10.0 * RANGE / speed;
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut crew, mut der, mut rt) in &mut q {
        if *class != ShipClass::Ktesa {
            continue;
        }
        cool(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if st.level == 0 || st.normal.is_none() {
            st.normal = Some([der.speed_max, der.thrust_force, der.target_omega]);
        }
        let normal = st.normal.unwrap_or_default();
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        if (!special || (crew.current == 1 && batt.current == 0) || crew.max <= 2) && st.level != 0 {
            st.level = 0;
            der.speed_max = normal[0];
            der.thrust_force = normal[1];
            der.target_omega = normal[2];
            rt.remaining_s = 0.0;
        }
        if st.level >= 1 {
            let mut rng = rand.keyed(salt("ktesa"), ship_key(slot, pos.0));
            if rng.f32() < 0.3 * dt {
                crew.max -= 2;
                crew.current = crew.current.min(crew.max);
            }
        }
        // Weapon (burning crew for energy when short).
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        if fire && batt.current < s.weapon_drain && crew.current > 1 {
            crew.current -= 1;
            batt.current += batt.max;
        }
        let rof: f32 = 0.15 / [1.0_f32, 1.33, 1.66, 2.0][st.level.clamp(0, 3) as usize];
        if gate(fire, st.weapon_cd, &batt, s.weapon_drain) {
            for x in [-1.0_f32, 1.0] {
                let b = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(x * 75.0 * 0.35, 75.0 / 3.0)), fwd(rot), vel.0, speed, 1, life, path("ktesa", "shot_a01.png".into()), 11.0, 4.0);
                commands.entity(b).insert((
                    KtIon { half: life / 2.0 },
                    B4Anim { frames: frames(&assets, "ktesa", (1..=10).map(|i| format!("shot_a{i:02}.png"))), frame_s: 0.001, t: 0.0, reverse: false },
                ));
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd = (rof * 1000.0).floor() / 1000.0;
        }
        if batt.current > batt.max && crew.current < crew.max {
            crew.current += 1;
            batt.current -= batt.max;
        }
        batt.current = batt.current.min(batt.max);
        // Special: each activation raises the boost level.
        if special && batt.current < s.special_drain && crew.current > 1 {
            crew.current -= 1;
            batt.current += batt.max;
        }
        if gate(special, st.special_cd, &batt, s.special_drain) && st.level < 3 {
            st.level += 1;
            let (sp, ac, tr) = match st.level {
                1 => (1.5, 1.5, 1.33),
                2 => (2.0, 2.0, 1.0 / 66.0),
                _ => (2.5, 2.5, 2.0),
            };
            der.speed_max = normal[0] * sp;
            der.thrust_force = normal[1] * ac;
            der.target_omega = normal[2] * tr;
            st.timer_a = 0.0;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if batt.current > batt.max && crew.current < crew.max {
            crew.current += 1;
            batt.current -= batt.max;
        }
        batt.current = batt.current.min(batt.max);
        // Boosted recharge: none at level 1, −1 per 150 ms at 2, per 75 ms at 3.
        if st.level >= 1 {
            rt.remaining_s = 1.0e6;
            if st.level >= 2 {
                let period = if st.level >= 3 { 0.075 } else { 0.15 };
                st.timer_a -= dt;
                while st.timer_a < 0.0 {
                    batt.current -= 1;
                    st.timer_a += period;
                }
            }
        }
        if batt.current < 0 && crew.current != 1 {
            batt.current += batt.max;
            crew.current -= 1;
        } else if batt.current < 0 {
            batt.current = 0;
        }
        if crew.current != crew.max && batt.current >= batt.max {
            batt.current -= batt.max;
            crew.current += 1;
        }
    }
}

fn tick_kt_ions(mut q: Query<(&KtIon, &mut Projectile)>) {
    for (k, mut p) in &mut q {
        p.damage = if p.lifetime > k.half { 1 } else { 2 };
    }
}

// ---------------------------------------------------------------------
// Visuals (Update; never feed back into the simulation)
// ---------------------------------------------------------------------

fn animate_loops(time: Res<Time>, mut q: Query<(&mut B4Anim, &mut Sprite)>) {
    let dt = time.delta_secs();
    for (mut a, mut s) in &mut q {
        if a.frames.is_empty() {
            continue;
        }
        a.t += dt;
        let n = a.frames.len();
        let mut i = ((a.t / a.frame_s) as usize) % n;
        if a.reverse {
            i = n - 1 - i;
        }
        s.image = a.frames[i].clone();
    }
}

fn mine_visuals(assets: Res<AssetServer>, mut cache: Local<Vec<Handle<Image>>>, mut q: Query<(&IlwMine, &mut Sprite)>) {
    if cache.is_empty() {
        *cache = frames(&assets, "ilwsp", (1..=32).map(|i| format!("shot_b{i:02}.png")));
    }
    for (m, mut s) in &mut q {
        s.image = cache[(m.index.clamp(0, 31)) as usize].clone();
    }
}

#[allow(clippy::type_complexity)]
fn radio_visuals(
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut cache: Local<(Vec<Handle<Image>>, Vec<Handle<Image>>)>,
    invisible: Query<(), With<Invisible>>,
    mut q: Query<(&Radio, &mut Sprite, &mut Transform, &mut Visibility)>,
) {
    if cache.0.is_empty() {
        cache.0 = frames(&assets, "impka", (1..=14).map(|i| format!("shot_ae{i:02}.png")));
        cache.1 = frames(&assets, "impka", (1..=10).map(|i| format!("shot_be{i:02}.png")));
    }
    // Ping-pong 0..9 at 150 ms.
    let k = (time.elapsed_secs() / 0.15) as usize % 18;
    let pp = if k < 10 { k } else { 18 - k };
    for (r, mut s, mut t, mut vis) in &mut q {
        match r.latched {
            None => {
                let i = ((14.0 * r.d / RADIO_RANGE) as usize).min(13);
                s.image = cache.0[i].clone();
                s.custom_size = Some(Vec2::splat(100.0));
                t.rotation = Quat::from_rotation_z(dir_angle(r.dir) - FRAC_PI_2);
                *vis = Visibility::Inherited;
            }
            Some(v) => {
                s.image = cache.1[pp.min(9)].clone();
                s.custom_size = Some(Vec2::splat(150.0));
                t.rotation = Quat::IDENTITY;
                *vis = if invisible.get(v).is_ok() { Visibility::Hidden } else { Visibility::Inherited };
            }
        }
    }
}

fn portal_visuals(assets: Res<AssetServer>, mut cache: Local<Vec<Handle<Image>>>, mut q: Query<(&Portal, &mut Sprite)>) {
    if cache.is_empty() {
        *cache = frames(&assets, "jurcu", (1..=11).map(|i| format!("shot_a{i:02}.png")));
    }
    for (p, mut s) in &mut q {
        s.image = cache[((p.age / 0.1) as usize).min(10)].clone();
    }
}

fn bubble_visuals(mut q: Query<(&JygBubble, &mut Transform)>) {
    for (b, mut t) in &mut q {
        t.rotation = Quat::from_rotation_z(b.angle - FRAC_PI_2);
    }
}

fn torp_visuals(assets: Res<AssetServer>, mut cache: Local<Vec<Handle<Image>>>, mut q: Query<(&KlTorp, &mut Sprite)>) {
    if cache.is_empty() {
        *cache = frames(&assets, "klidr", (0..24).map(|i| format!("shot_a{i:02}_bmp.png")));
    }
    for (k, mut s) in &mut q {
        s.image = cache[(((k.age / 3.0) * 16.0) as usize).min(23)].clone();
    }
}

fn koa_visuals(assets: Res<AssetServer>, mut cache: Local<Vec<Handle<Image>>>, mut q: Query<(&KoaMissile, &mut Sprite, &mut Transform)>) {
    if cache.is_empty() {
        *cache = frames(&assets, "koaja", (1..=2).map(|i| format!("shot_a{i:02}_bmp.png")));
    }
    for (m, mut s, mut t) in &mut q {
        s.image = cache[if m.phase == 1 { 1 } else { 0 }].clone();
        t.rotation = Quat::from_rotation_z(dir_angle(m.facing) - FRAC_PI_2);
    }
}

fn koaja_alt_look(mut q: Query<(&B4State, &B4AltLook, &mut Sprite)>) {
    for (st, alt, mut s) in &mut q {
        if st.special_cd > 0.0 {
            s.image = alt.0.clone();
        }
    }
}

/// Lines: Jnkdwo crystal lasers, Jurgatha cutters, the Katana blade.
#[allow(clippy::type_complexity)]
fn draw_lines(
    mut gizmos: Gizmos,
    ships: Query<(&Transform, &Rotation, &ShipClass, Option<&Battery>), With<Ship>>,
    lazels: Query<&LazelLaser>,
    cuts: Query<&CutLaser>,
    mut lasers: ResMut<crate::vfx::LaserHits>,
) {
    for l in &lazels {
        let Ok((t, rot, ..)) = ships.get(l.owner) else { continue };
        let (off, _) = crystal(l.crystal as usize);
        let a = local(t.translation.truncate(), rot, off);
        let c = l.tint as f32 / 255.0;
        let col = Color::srgb(160.0 / 255.0 + c, 120.0 / 255.0 + c, (175.0 / 255.0 + c).min(1.0));
        lasers.line(a, a + Vec2::from_angle(l.angle) * l.len, col);
        gizmos.line_2d(a, a + Vec2::from_angle(l.angle) * l.len, col);
    }
    for l in &cuts {
        let Ok((t, rot, ..)) = ships.get(l.owner) else { continue };
        let a = local(t.translation.truncate(), rot, l.off);
        lasers.line(a, a + fwd(rot) * l.len, Color::srgb(0.0, 0.67, 0.0));
        gizmos.line_2d(a, a + fwd(rot) * l.len, Color::srgb(0.0, 0.67, 0.0));
    }
    for (t, rot, class, batt) in &ships {
        if *class != ShipClass::Impka {
            continue;
        }
        let Some(b) = batt else { continue };
        let rate = b.current as f32 / b.max.max(1) as f32;
        let idx = (12.0 * (1.0 - rate)) as i32;
        let color = if idx == 0 {
            Color::WHITE
        } else {
            let k = (idx - 1) as f32 / 11.0;
            Color::srgb(1.0 - 0.5 * k, 0.9 * (1.0 - k), 0.0)
        };
        let a = local(t.translation.truncate(), rot, Vec2::new(0.0, 25.0));
        gizmos.line_2d(a, a + fwd(rot) * KATANA_BLADE, color);
        gizmos.circle_2d(t.translation.truncate(), 10.0, color);
    }
}

/// Cloak tints. Runs after the generic black-cloak tint.
fn cloak_tints(mut q: Query<(&ShipClass, &B4State, &mut Sprite), With<Ship>>) {
    const FADE: [(f32, f32, f32); 3] = [(1.0, 1.0, 1.0), (0.33, 1.0, 1.0), (0.33, 0.33, 1.0)];
    for (class, st, mut s) in &mut q {
        match class {
            ShipClass::Herex if st.timer_a > 0.0 && st.timer_a < 0.3 => {
                let (r, g, b) = FADE[((st.timer_a / 0.1) as usize).min(2)];
                s.color = Color::srgb(r, g, b);
            }
            // TW draws the always-cloaked Korvian dark red for local pilots.
            ShipClass::Korsn => s.color = Color::srgb(0.55, 0.0, 0.0),
            _ => {}
        }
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
                    tick_herex,
                    tick_ilwsp,
                    tick_ilw_mines,
                    tick_stopped,
                    tick_impka,
                    tick_radios,
                    tick_jnkla,
                    tick_lazel_lasers.after(tick_jnkla),
                    handle_lazel_marks.before(crate::ship::handle_projectile_hits),
                    tick_jurcu,
                    tick_cut_lasers.after(tick_jurcu),
                    tick_portals,
                ),
                (
                    tick_jygst,
                    tick_jyg_shots,
                    handle_jyg_hits.before(crate::ship::handle_projectile_hits),
                    tick_bubbles,
                    tick_kahbo,
                    tick_boomers.after(tick_kahbo),
                    tick_klidr,
                    tick_kl_torps,
                    tick_kl_missiles,
                    tick_koaja,
                    tick_koa_missiles,
                    tick_korsn,
                    sweep_fast_shots.before(crate::ship::handle_projectile_hits),
                    tick_ktesa,
                    tick_kt_ions,
                ),
            )
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(
            Update,
            (
                animate_loops,
                mine_visuals,
                radio_visuals,
                portal_visuals,
                bubble_visuals,
                torp_visuals,
                koa_visuals,
                koaja_alt_look.after(crate::ship::swap_rotation_frame),
                draw_lines,
            ),
        )
        .add_systems(PostUpdate, cloak_tints);
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B4State>()
        .rollback_component::<IlwMine>()
        .rollback_component::<Stopped>()
        .rollback_component::<Radio>()
        .rollback_component::<LazelMissile>()
        .rollback_component::<LazelMarks>()
        .rollback_component::<LazelLaser>()
        .rollback_component::<CutLaser>()
        .rollback_component::<Portal>()
        .rollback_component::<JygShot>()
        .rollback_component::<JygBubble>()
        .rollback_component::<Boomer>()
        .rollback_component::<KlTorp>()
        .rollback_component::<KlMissile>()
        .rollback_component::<KoaMissile>()
        .rollback_component::<KtIon>()
        .rollback_component::<Swept>();
}
