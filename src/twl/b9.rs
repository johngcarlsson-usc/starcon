//! TW-Light ports, batch b9: dajem, arkpi, kolfl.
//! Ported from the 2006 TimeWarp sources `newships/shp<code>.cpp` + `.ini`.
//!
//! Dajielka Emissary (dajem), Arkanoid Pincer (arkpi) and Kolory Flamer
//! (kolfl). These replace earlier stand-ins in `ship.rs`.
//!
//! Unit conversions follow `mhelpers.cpp` (see `crate::sc3`): velocity
//! ×9.6, range ×40, rates `scale_frames` = (f+1)·50 ms. One TW pixel is
//! one world unit. TW angles grow clockwise on screen with y down; ours
//! grow counter-clockwise with y up, so a TW angle `θ` is `-θ` here. A TW
//! shot offset `(x, y)` is `x` to the right of the hull, `y` along the
//! nose. Effects the original evaluates once per TW game frame (25 ms)
//! run on a 25 ms accumulator so their rates match.
//!
//! Netplay: all state lives in rollback-registered components; ships are
//! processed in slot order and every list of other objects is sorted, so
//! the order of side effects never depends on query iteration order.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use avian2d::prelude::*;
use bevy::prelude::*;

use super::{TwlDestroyed, TwlHittable};
use crate::ability::ShipAbilities;
use crate::input;
use crate::rollback::SimDespawnExt;
use crate::ship::{
    Asteroid, Battery, Crew, OverspeedAllowance, Planet, Projectile, ShieldActive, Ship, ShipClass, ShotArmour,
    SC2_RANGE_SCALE, SC2_VEL_SCALE,
};

pub const CLASSES: &[ShipClass] = &[ShipClass::Dajem, ShipClass::Arkpi, ShipClass::Kolfl];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW game frame (TicRate 40), seconds.
const TW_FRAME: f32 = 0.025;
/// TW frame in ms (`frame_time`).
const TW_FRAME_MS: f32 = 25.0;
/// TW `MAX_SPEED` (1 px/ms).
const TW_MAX_SPEED: f32 = 1000.0;

fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    let r = match class {
        ShipClass::Dajem => 26.0,
        ShipClass::Arkpi => 26.0,
        ShipClass::Kolfl => 30.0,
        _ => return None,
    };
    Some(r)
}

pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    // Driven by this module's own systems.
    None
}

pub fn rotation_frame_filename(_class: ShipClass, _frame: usize) -> Option<String> {
    // dajem's `ship_s5_NNNN` set and the single `ship_base` hulls of
    // arkpi / kolfl are named in `ship::rotation_frame_filename`.
    None
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, _assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    let mut st = B9State::default();
    if class == ShipClass::Arkpi {
        st.frac_open = 1.0;
    }
    if class == ShipClass::Dajem {
        st.muzzle = 1;
    }
    ec.insert(st);
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// Per-ship state for every class in this batch.
#[derive(Component, Debug, Default, Clone)]
pub struct B9State {
    /// (All three ships have RechargeAmount <= 1, so canon's recharge
    /// restart on firing never applies and there's no `cd_seen`.)
    pub weapon_cd: f32,
    pub special_cd: f32,
    /// 25 ms TW-frame accumulator.
    pub acc: f32,
    pub init: bool,
    /// kolfl: flamers (nose, tail). arkpi: pincers (left, right).
    pub ents: [Option<Entity>; 2],
    // ---- arkpi ----
    /// `fractionJawsOpen` (1 = open).
    pub frac_open: f32,
    pub closing: bool,
    pub opening: bool,
    /// `regrowthCount` (ms).
    pub regrow_ms: f32,
    pub scuttling: bool,
    /// `scuttlingFrameCount` (ms).
    pub scuttle_ms: f32,
    // ---- dajem ----
    /// `weaponToFire` (1..4).
    pub muzzle: u8,
    pub sanctuary: Option<Entity>,
    pub redeploy_ms: f32,
    /// `accumulatedCharge`.
    pub charge: i32,
    /// `accumulatedRegeneration`.
    pub regen: i32,
}

/// Kolory flamer (`Flamer`): a stationary flame stuck to the nose or tail.
/// Its armour lives in its `TwlHittable`.
#[derive(Component, Debug, Clone)]
pub struct B9Flamer {
    pub owner: Entity,
    pub nose: bool,
    /// `animate_time` driver (seconds since spawn).
    pub age: f32,
}

/// Arkanoid pincer (`ArkanoidPincer`). Never despawned while the ship
/// lives: a destroyed pincer is passive and invisible until it regrows.
#[derive(Component, Debug, Clone)]
pub struct B9Pincer {
    pub owner: Entity,
    pub left: bool,
    pub alive: bool,
    pub armour: i32,
    /// `damage_factor`.
    pub damage: i32,
    /// `shipStruck != NULL`.
    pub struck: bool,
    pub mass: f32,
    /// The `TwlHittable` armour last written (lasers lower it).
    pub hit_seen: i32,
    /// Heading of the sprite (our radians, CCW from +x).
    pub dir: f32,
}

/// Dajielka sanctuary (`DajielkaSanctuary`) and its 30 tendrils
/// (`DajielkaTendril`). It sits in TW's `LAYER_LOCATIONS`, which lines
/// never test, so lasers pass through it (no `TwlHittable`).
#[derive(Component, Debug, Clone)]
pub struct B9Sanctuary {
    pub owner: Entity,
    pub armour: i32,
    /// `regenerationCount` (ms).
    pub regen: f32,
    pub energy: [i32; 30],
    /// Tendril angles, TW radians (clockwise).
    pub angle: [f32; 30],
    /// Drawn tendril length this frame (0 = inactive).
    pub len: [f32; 30],
    pub idx: usize,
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

/// Distance from `p` to the segment `a`→`b`.
fn seg_dist(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    let ab = md(a, b);
    let ap = md(a, p);
    let t = (ap.dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    (ap - ab * t).length()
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

#[derive(Clone, Copy)]
struct ShipInfo {
    e: Entity,
    slot: usize,
    pos: Vec2,
    vel: Vec2,
    radius: f32,
    mass: f32,
}

type InfoQ<'w, 's> = Query<'w, 's, (Entity, &'static Ship, &'static ShipClass, &'static Position, &'static LinearVelocity)>;

fn gather(q: &InfoQ) -> Vec<ShipInfo> {
    let mut v: Vec<ShipInfo> = q
        .iter()
        .map(|(e, s, c, p, v)| ShipInfo {
            e,
            slot: s.player_slot,
            pos: p.0,
            vel: v.0,
            radius: crate::ship::physics_spec(*c).collider_radius,
            mass: s.stats.mass,
        })
        .collect();
    v.sort_by_key(|s| (s.slot, s.e.to_bits()));
    v
}

type ShotQ<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Projectile, &'static Position, Option<&'static ShotArmour>, Option<&'static ColliderAabb>),
    Without<Ship>,
>;
type RockQ<'w, 's> = Query<'w, 's, (Entity, &'static Position, &'static Asteroid), (Without<Ship>, Without<Projectile>)>;
type PlanetQ<'w, 's> = Query<'w, 's, (&'static Position, &'static Planet), (Without<Ship>, Without<Projectile>)>;

#[derive(Clone, Copy)]
struct ShotI {
    e: Entity,
    slot: usize,
    pos: Vec2,
    r: f32,
    damage: i32,
    armour: i32,
    alive: bool,
    touched: bool,
}

/// Every projectile (side = owner slot, `usize::MAX` for non-ship
/// owners), sorted by entity.
fn shot_list(shots: &ShotQ, ships: &[ShipInfo]) -> Vec<ShotI> {
    let mut v: Vec<ShotI> = shots
        .iter()
        .filter(|(_, p, ..)| p.lifetime > 0.0)
        .map(|(e, p, pos, armour, aabb)| ShotI {
            e,
            slot: ships.iter().find(|s| s.e == p.owner).map_or(usize::MAX, |s| s.slot),
            pos: pos.0,
            r: aabb.map_or(5.0, |a| {
                let h = a.size() * 0.5;
                ((h.x + h.y) * 0.5).max(2.0)
            }),
            damage: p.damage.max(0),
            armour: armour.map_or(crate::ship::DEFAULT_SHOT_ARMOUR, |a| a.0),
            alive: true,
            touched: false,
        })
        .collect();
    v.sort_by_key(|s| s.e.to_bits());
    v
}

/// Write back shot armour changes: dead shots spark and go, damaged ones
/// keep their new armour.
fn flush_shots(commands: &mut Commands, assets: &AssetServer, list: &[ShotI]) {
    for s in list.iter().filter(|s| s.touched) {
        if !s.alive || s.armour <= 0 {
            crate::ship::spawn_asteroid_explosion(commands, assets, s.pos, 7.0);
            commands.entity(s.e).sim_despawn();
        } else {
            commands.entity(s.e).try_insert(ShotArmour(s.armour));
        }
    }
}

fn rock_list(rocks: &RockQ) -> Vec<(Entity, Vec2, f32, bool)> {
    let mut v: Vec<(Entity, Vec2, f32, bool)> = rocks.iter().map(|(e, p, a)| (e, p.0, a.radius, true)).collect();
    v.sort_by_key(|r| r.0.to_bits());
    v
}

fn planet_list(planets: &PlanetQ) -> Vec<(Vec2, f32)> {
    let mut v: Vec<(Vec2, f32)> = planets.iter().map(|(p, pl)| (p.0, pl.radius)).collect();
    v.sort_by_key(|p| crate::rng::pos_key(p.0));
    v
}

fn kill_rock(commands: &mut Commands, assets: &AssetServer, rock: &mut (Entity, Vec2, f32, bool)) {
    if rock.3 {
        rock.3 = false;
        crate::ship::spawn_asteroid_explosion(commands, assets, rock.1, rock.2);
        commands.entity(rock.0).sim_despawn();
    }
}

/// A kinematic sim body with no collider (contacts are resolved by
/// distance in this module).
fn body(commands: &mut Commands, image: Handle<Image>, size: Vec2, at: Vec2, rot: Rotation, vel: Vec2, z: f32) -> Entity {
    commands
        .spawn((
            Sprite { image, custom_size: Some(size), ..default() },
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

fn ship_dead(crews: &Query<(&mut Crew, Option<&ShieldActive>)>, e: Entity) -> bool {
    crews.get(e).map_or(true, |(c, _)| c.current <= 0)
}

// ---------------------------------------------------------------------
// Kolory Flamer
// ---------------------------------------------------------------------

/// `Accelerate = 2.0` (`scale_velocity`), added once per TW frame.
const KOLFL_PUSH: f32 = 2.0 * VEL;
/// Flame centre distance from the hull centre: (hull 112 + flame 128) / 2.
const KOLFL_FLAME_D: f32 = 120.0;
/// Flame body in flamer-local coordinates (x right, y towards the hot
/// end, which faces the hull): a capsule along x = 4 from y = -34 to 58,
/// radius 12 (measured from `shot_a01..04`).
const KOLFL_FLAME_A: Vec2 = Vec2::new(4.0, 58.0);
const KOLFL_FLAME_B: Vec2 = Vec2::new(4.0, -34.0);
const KOLFL_FLAME_R: f32 = 12.0;
const KOLFL_ARMOUR: i32 = 4;
const KOLFL_DAMAGE: i32 = 6;
/// `[Special] HalfTime` (s).
const KOLFL_HALF_TIME: f32 = 0.5;

fn flame_segment(c: Vec2, rot: &Rotation) -> (Vec2, Vec2) {
    (local(c, rot, KOLFL_FLAME_A), local(c, rot, KOLFL_FLAME_B))
}

/// Fire: put a flamer on the nose and the tail (whichever are missing;
/// nothing happens, and nothing is paid, while both burn). A flamer
/// stays put relative to the hull, burns enemy ships for 6 and dies on
/// touching one, trades damage with shots (armour 4), and pushes the
/// hull away from itself (`accelerate_gravwhip`, up to `MAX_SPEED`):
/// with both burning the pushes cancel, with one left it is a rocket.
/// Special (hold): see `kolfl_drag`; it also drains 1 battery every
/// 300 ms while there is battery (canon `activate_special` returns TRUE).
#[allow(clippy::type_complexity)]
fn tick_kolfl(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut set: ParamSet<(
        InfoQ,
        Query<(
            Entity,
            &Ship,
            &ShipClass,
            &Position,
            &Rotation,
            &mut LinearVelocity,
            &mut B9State,
            &mut Battery,
            Option<&mut OverspeedAllowance>,
        )>,
    )>,
    mut flamers: Query<
        (Entity, &mut B9Flamer, &mut Position, &mut Rotation, &mut LinearVelocity, &mut TwlHittable),
        (Without<Ship>, Without<Projectile>, Without<Asteroid>, Without<Planet>, Without<TwlDestroyed>),
    >,
    shots: ShotQ,
    rocks: RockQ,
    planets: PlanetQ,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    // Flamers die with their ship.
    let mut orphans: Vec<Entity> = flamers.iter().filter(|(_, f, ..)| ship_dead(&crews, f.owner)).map(|(e, ..)| e).collect();
    orphans.sort_by_key(|e| e.to_bits());
    for e in orphans {
        commands.entity(e).sim_despawn();
    }
    let ships = gather(&set.p0());
    if !ships.iter().any(|s| set.p1().get(s.e).is_ok_and(|q| *q.2 == ShipClass::Kolfl)) {
        return;
    }
    let mut shot_l = shot_list(&shots, &ships);
    let mut rock_l = rock_list(&rocks);
    let planet_l = planet_list(&planets);
    let mut q = set.p1();
    for info in &ships {
        let Ok((e, ship, class, pos, rot, mut vel, mut st, mut batt, allow)) = q.get_mut(info.e) else { continue };
        if *class != ShipClass::Kolfl || ship_dead(&crews, e) {
            continue;
        }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if st.weapon_cd > 0.0 {
            st.weapon_cd -= dt;
        }
        if st.special_cd > 0.0 {
            st.special_cd -= dt;
        }
        // Forget flamers that are gone (lasers despawn them directly).
        for k in 0..2 {
            if st.ents[k].is_some_and(|f| flamers.get(f).is_err()) {
                st.ents[k] = None;
            }
        }
        let f = fwd(rot);
        if inputs.pressed(slot, input::INPUT_FIRE)
            && st.weapon_cd <= 0.0
            && batt.current >= s.weapon_drain
            && (st.ents[0].is_none() || st.ents[1].is_none())
        {
            for k in 0..2 {
                if st.ents[k].is_some() {
                    continue;
                }
                let nose = k == 0;
                let dir = if nose { f } else { -f };
                let at = pos.0 + dir * KOLFL_FLAME_D;
                let fe = body(
                    &mut commands,
                    assets.load(sprite_path("kolfl", "shot_a01")),
                    Vec2::splat(128.0),
                    at,
                    rotation_for(-dir),
                    vel.0,
                    0.4,
                );
                let mut h = TwlHittable::shot(slot, 30.0, KOLFL_ARMOUR, KOLFL_DAMAGE);
                h.shots = false;
                h.planet = false;
                h.boom = 12.0;
                commands.entity(fe).insert((B9Flamer { owner: e, nose, age: 0.0 }, h));
                st.ents[k] = Some(fe);
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate);
        }
        if inputs.pressed(slot, input::INPUT_SPECIAL) && st.special_cd <= 0.0 && batt.current >= s.special_drain {
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate);
        }
        // Thrust from the flames (`Flamer::calculate`), nose then tail.
        let mut v = vel.0;
        for k in 0..2 {
            let Some(fe) = st.ents[k] else { continue };
            if flamers.get(fe).is_err() {
                continue;
            }
            let push = if k == 0 { -f } else { f };
            v = tw_accel(v, push * KOLFL_PUSH * dt / TW_FRAME, TW_MAX_SPEED);
        }
        vel.0 = v;
        allow_overspeed(&mut commands, e, allow, v.length(), s.speed_max * VEL);
        // Place the flames, then resolve their contacts.
        for k in 0..2 {
            let Some(fe) = st.ents[k] else { continue };
            let Ok((_, mut fl, mut fp, mut fr, mut fv, mut h)) = flamers.get_mut(fe) else { continue };
            let dir = if fl.nose { f } else { -f };
            fp.0 = pos.0 + dir * KOLFL_FLAME_D;
            *fr = rotation_for(-dir);
            fv.0 = v;
            fl.age += dt;
            let (a, b) = flame_segment(fp.0, &fr);
            let mut dead = false;
            // Enemy ships: 6 damage, and the ship's touch kills the flame
            // (`Flamer::handle_damage`: a ship source takes all armour).
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                if seg_dist(a, b, t.pos) < t.radius + KOLFL_FLAME_R {
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, KOLFL_DAMAGE);
                    }
                    dead = true;
                    break;
                }
            }
            // Enemy shots trade damage (a flame is a shot: it doesn't block).
            if !dead {
                for sh in shot_l.iter_mut().filter(|x| x.alive && crate::ship::hostile(x.slot, slot)) {
                    if seg_dist(a, b, sh.pos) >= sh.r + KOLFL_FLAME_R {
                        continue;
                    }
                    sh.touched = true;
                    sh.armour -= KOLFL_DAMAGE;
                    if sh.armour <= 0 {
                        sh.alive = false;
                    }
                    h.armour -= sh.damage;
                    if h.armour <= 0 {
                        dead = true;
                        break;
                    }
                }
            }
            if !dead {
                for r in rock_l.iter_mut().filter(|r| r.3) {
                    if seg_dist(a, b, r.1) < r.2 + KOLFL_FLAME_R {
                        kill_rock(&mut commands, &assets, r);
                    }
                }
                // Mass 0: a planet kills it (`Planet::inflict_damage`).
                dead = planet_l.iter().any(|(pp, pr)| seg_dist(a, b, *pp) < pr + KOLFL_FLAME_R);
            }
            if dead {
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, fp.0, 12.0);
                commands.entity(fe).sim_despawn();
                st.ents[k] = None;
            }
        }
    }
    flush_shots(&mut commands, &assets, &shot_l);
}

/// Kolory special (held, battery or not): `KoloryFlamer::calculate` —
/// everything within 1000 px except planets and the Flamer itself loses
/// velocity at `exp(-dt / HalfTime)` (shots keep their lifetime, which
/// time-based projectiles do by themselves).
#[allow(clippy::type_complexity)]
fn kolfl_drag(
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    ships: Query<(Entity, &Ship, &ShipClass, &Position, &Crew)>,
    mut bodies: Query<(Entity, &Position, &mut LinearVelocity, &RigidBody), Without<Planet>>,
) {
    let dt = time.delta_secs();
    let mut kol: Vec<(usize, Entity, Vec2)> = ships
        .iter()
        .filter(|(_, s, c, _, crew)| **c == ShipClass::Kolfl && crew.current > 0 && inputs.pressed(s.player_slot, input::INPUT_SPECIAL))
        .map(|(e, s, _, p, _)| (s.player_slot, e, p.0))
        .collect();
    if kol.is_empty() {
        return;
    }
    kol.sort_by_key(|k| (k.0, k.1.to_bits()));
    for (_, me, at) in kol {
        let factor = (-dt / KOLFL_HALF_TIME).exp();
        for (e, p, mut v, rb) in &mut bodies {
            if e == me || matches!(rb, RigidBody::Static) {
                continue;
            }
            if md(at, p.0).length_squared() <= 1000.0 * 1000.0 {
                v.0 *= factor;
            }
        }
    }
}

// ---------------------------------------------------------------------
// Arkanoid Pincer
// ---------------------------------------------------------------------

const ARKPI_ANGLE_OPEN: f32 = PI; // AngleOpen 180
const ARKPI_ANGLE_CLOSED: f32 = 0.0;
const ARKPI_RANGE_OPEN: f32 = 1.0 * RANGE;
const ARKPI_RANGE_CLOSED: f32 = 2.0 * RANGE;
const ARKPI_TIME_CLOSE: f32 = 200.0;
const ARKPI_TIME_OPEN: f32 = 500.0;
const ARKPI_DAMAGE: i32 = 3;
const ARKPI_CRUSH: i32 = 8;
const ARKPI_ARMOUR: i32 = 8;
const ARKPI_MASS: f32 = 12.0;
const ARKPI_REGROW_MS: f32 = 4000.0;
const ARKPI_MIN_BATT_REGROW: i32 = 0;
const ARKPI_SCUTTLE_V: f32 = 60.0 * VEL;
const ARKPI_FRAMES_PER_ENERGY: f32 = 300.0;
/// Laser-hit circle around the pincer sprite centre (the arc is ~45 out).
const ARKPI_LASER_R: f32 = 40.0;

/// Opaque 6×6 cells of the left pincer sprite (`shot_a01`, 96×96),
/// relative to its centre, x right / y towards the sprite's "up" (the
/// pincer's heading). The right pincer (`shot_a02`) is its mirror image.
const ARKPI_CELLS: [(i8, i8); 47] = [
    (-15, 45), (-9, 45), (-3, 45), (-27, 39), (-21, 39), (-33, 33), (-39, 27), (-39, 21), (-9, 21), (-3, 21),
    (-45, 15), (-45, 9), (-45, 3), (-39, 3), (-45, -3), (-39, -3), (-45, -9), (-39, -9), (-33, -9), (-27, -9),
    (-45, -15), (-39, -15), (-33, -15), (-27, -15), (-21, -15), (-39, -21), (-33, -21), (-27, -21), (-21, -21),
    (-39, -27), (-33, -27), (-27, -27), (-21, -27), (-15, -27), (-33, -33), (-27, -33), (-21, -33), (-15, -33),
    (-9, -33), (-27, -39), (-21, -39), (-15, -39), (-9, -39), (-3, -39), (-15, -45), (-9, -45), (-3, -45),
];
const ARKPI_CELL_R: f32 = 3.0;

/// World points of a pincer's body.
fn pincer_points(c: Vec2, dir: f32, left: bool) -> impl Iterator<Item = Vec2> {
    let up = unit(dir);
    let rt = Vec2::new(up.y, -up.x);
    let sx = if left { 1.0 } else { -1.0 };
    ARKPI_CELLS.iter().map(move |&(x, y)| c + rt * (x as f32 * sx) + up * y as f32)
}

/// Closest approach of a pincer's body to `p` (minus the cell radius).
fn pincer_dist(c: Vec2, dir: f32, left: bool, p: Vec2) -> f32 {
    if md(c, p).length() > 70.0 {
        return f32::MAX;
    }
    pincer_points(c, dir, left).map(|q| md(q, p).length()).fold(f32::MAX, f32::min) - ARKPI_CELL_R
}

/// HD pincer: 64 pre-rotated frames (`ships_hd/arkpi/shot_a01`, `shot_a02`),
/// 208 px at 2x, centred like the 96 px classic sprite. Render-only: the hit
/// cells stay those of the classic sprite.
fn hd_pincer(assets: &AssetServer, left: bool) -> (Sprite, crate::ship::ShotRotFrames) {
    let part = if left { "shot_a01" } else { "shot_a02" };
    let frames: Vec<Handle<Image>> =
        (0..64).map(|i| assets.load(format!("ships_hd/arkpi/{part}/r{i:02}.png"))).collect();
    let sprite = Sprite { image: frames[0].clone(), custom_size: Some(Vec2::splat(104.0)), ..default() };
    (sprite, crate::ship::ShotRotFrames(frames))
}

fn pincer_hittable(slot: usize, armour: i32) -> TwlHittable {
    TwlHittable {
        slot,
        radius: ARKPI_LASER_R,
        armour,
        damage: 0,
        blocks: true,
        shots: false,
        planet: false,
        despawn: false,
        boom: 0.0,
    }
}

/// Fire (hold): the two pincers, which rest together behind the hull,
/// swing round both sides and snap shut 80 ahead (200 ms), then reopen
/// (500 ms). Closing, each deals 3 to the first ship it meets; the first
/// to bite adds 8 crush damage to the other. Live pincers stop every
/// enemy shot; they lose armour (8) only while resting. A lost pincer
/// regrows after 4 s. Special (hold, 1 battery per 300 ms): scuttle —
/// the turn keys strafe sideways at 60 instead of turning, thrust is
/// off, the hull stops dead without a key, and on release.
#[allow(clippy::type_complexity)]
fn tick_arkpi(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut set: ParamSet<(
        InfoQ,
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut B9State, &mut Battery)>,
        Query<&mut LinearVelocity, With<Ship>>,
    )>,
    mut pincers: Query<
        (
            Entity,
            &mut B9Pincer,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            Option<&mut TwlHittable>,
            Has<TwlDestroyed>,
            &mut Visibility,
        ),
        (Without<Ship>, Without<Projectile>, Without<Asteroid>, Without<Planet>),
    >,
    shots: ShotQ,
    rocks: RockQ,
    planets: PlanetQ,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let dt_ms = dt * 1000.0;
    let mut orphans: Vec<Entity> = pincers.iter().filter(|(_, p, ..)| ship_dead(&crews, p.owner)).map(|(e, ..)| e).collect();
    orphans.sort_by_key(|e| e.to_bits());
    for e in orphans {
        commands.entity(e).sim_despawn();
    }
    let ships = gather(&set.p0());
    if !ships.iter().any(|s| set.p1().get(s.e).is_ok_and(|q| *q.2 == ShipClass::Arkpi)) {
        return;
    }
    let mut shot_l = shot_list(&shots, &ships);
    let mut rock_l = rock_list(&rocks);
    let planet_l = planet_list(&planets);
    // Velocity changes for other ships from pincer bounces.
    let mut bumps: Vec<(Entity, Vec2)> = Vec::new();
    {
        let mut q = set.p1();
        for info in &ships {
            let Ok((e, ship, class, pos, rot, mut vel, mut st, mut batt)) = q.get_mut(info.e) else { continue };
            if *class != ShipClass::Arkpi || ship_dead(&crews, e) {
                continue;
            }
            let slot = ship.player_slot;
            let frames = tw_frames(&mut st.acc, dt);
            if !st.init {
                st.init = true;
                for k in 0..2 {
                    let left = k == 0;
                    let pe = body(
                        &mut commands,
                        assets.load(sprite_path("arkpi", if left { "shot_a01" } else { "shot_a02" })),
                        Vec2::splat(96.0),
                        pos.0,
                        *rot,
                        vel.0,
                        0.45,
                    );
                    if crate::hdart::use_hd(ShipClass::Arkpi) {
                        commands.entity(pe).insert(hd_pincer(&assets, left));
                    }
                    commands.entity(pe).insert((
                        B9Pincer {
                            owner: e,
                            left,
                            alive: true,
                            armour: ARKPI_ARMOUR,
                            damage: ARKPI_DAMAGE,
                            struck: false,
                            mass: ARKPI_MASS,
                            hit_seen: ARKPI_ARMOUR,
                            dir: 0.0,
                        },
                        pincer_hittable(slot, ARKPI_ARMOUR),
                    ));
                    st.ents[k] = Some(pe);
                }
            }
            let [Some(pl), Some(pr)] = st.ents else { continue };
            if pincers.get(pl).is_err() || pincers.get(pr).is_err() {
                // Spawned this tick (deferred): start next tick.
                continue;
            }
            let ents = [pl, pr];
            // `activate_weapon` (WeaponRate 0, WeaponDrain 0: every frame held).
            if inputs.pressed(slot, input::INPUT_FIRE) && !st.opening && !st.closing {
                st.closing = true;
                for pe in ents {
                    if let Ok((_, mut p, ..)) = pincers.get_mut(pe) {
                        if st.frac_open > 0.95 {
                            p.damage = ARKPI_DAMAGE;
                        }
                        p.struck = false;
                    }
                }
            }
            // Scuttle (`calculate`): the motion itself is `arkpi_move`.
            let was = st.scuttling;
            st.scuttling = inputs.pressed(slot, input::INPUT_SPECIAL) && batt.current > 0;
            if st.scuttling {
                st.scuttle_ms += dt_ms;
            }
            if st.scuttle_ms > ARKPI_FRAMES_PER_ENERGY {
                batt.current -= 1;
                st.scuttle_ms -= ARKPI_FRAMES_PER_ENERGY;
            }
            if was && !st.scuttling {
                // ZeroesNormalVelocity = 1.
                vel.0 = Vec2::ZERO;
            }
            // Jaws.
            if st.closing {
                for pe in ents {
                    if let Ok((_, mut p, ..)) = pincers.get_mut(pe) {
                        p.mass = 0.0;
                    }
                }
                st.frac_open -= dt_ms / ARKPI_TIME_CLOSE;
                if st.frac_open < 0.0 {
                    st.frac_open = 0.0;
                    st.closing = false;
                    st.opening = true;
                }
            } else if st.opening {
                st.frac_open += dt_ms / ARKPI_TIME_OPEN;
                if st.frac_open > 1.0 {
                    st.frac_open = 1.0;
                    st.opening = false;
                    for pe in ents {
                        if let Ok((_, mut p, ..)) = pincers.get_mut(pe) {
                            p.mass = 0.0;
                        }
                    }
                }
            }
            let fr = st.frac_open;
            let jaw = ARKPI_ANGLE_OPEN * fr + ARKPI_ANGLE_CLOSED * (1.0 - fr);
            let range = ARKPI_RANGE_OPEN * fr + ARKPI_RANGE_CLOSED * (1.0 - fr);
            let heading = fwd(rot).to_angle();
            // Regrowth (one pincer per 4 s, left first).
            let any_dead = ents.iter().any(|pe| pincers.get(*pe).is_ok_and(|p| !p.1.alive));
            if any_dead && batt.current >= ARKPI_MIN_BATT_REGROW {
                st.regrow_ms += dt_ms;
                if st.regrow_ms > ARKPI_REGROW_MS {
                    st.regrow_ms -= ARKPI_REGROW_MS;
                    for pe in ents {
                        let Ok((_, mut p, ..)) = pincers.get_mut(pe) else { continue };
                        if !p.alive {
                            p.alive = true;
                            p.damage = 0;
                            p.armour = ARKPI_ARMOUR;
                            p.mass = ARKPI_MASS;
                            p.hit_seen = ARKPI_ARMOUR;
                            commands.entity(pe).remove::<TwlDestroyed>().insert(pincer_hittable(slot, ARKPI_ARMOUR));
                            break;
                        }
                    }
                }
            }
            let vulnerable = !st.closing && !st.opening;
            let closing = st.closing;
            // Place both, then resolve contacts in order L, R.
            for pe in ents {
                let Ok((_, mut p, mut pp, mut prot, mut pv, ..)) = pincers.get_mut(pe) else { continue };
                let a = if p.left { heading + jaw } else { heading - jaw };
                pp.0 = pos.0 + unit(a) * range;
                p.dir = a;
                *prot = rotation_for(unit(a));
                pv.0 = vel.0;
            }
            for k in 0..2 {
                let pe = ents[k];
                let other = ents[1 - k];
                let Ok((_, p, pp, _, _, hit, destroyed, _)) = pincers.get(pe) else { continue };
                let mut p = p.clone();
                let c = pp.0;
                let hit_armour = hit.map(|h| h.armour);
                if !p.alive {
                    continue;
                }
                let mut crush_other = 0;
                let other_struck = pincers.get(other).map_or(true, |o| o.1.struck);
                // Lasers (via `LaserWorld`): armour comes off only at rest.
                if let Some(ha) = hit_armour {
                    let lost = p.hit_seen - ha;
                    if lost > 0 && vulnerable {
                        p.armour -= lost;
                    }
                }
                // Enemy ships.
                for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                    if pincer_dist(c, p.dir, p.left, t.pos) >= t.radius {
                        continue;
                    }
                    if closing && p.damage > 0 {
                        if !other_struck {
                            crush_other += ARKPI_CRUSH;
                        }
                        if let Ok((mut cr, sh)) = crews.get_mut(t.e) {
                            hurt(&mut cr, sh, p.damage);
                        }
                        crate::ship::spawn_asteroid_explosion(&mut commands, &assets, t.pos, 7.0);
                        p.damage = 0;
                        p.struck = true;
                    }
                    if p.mass > 0.0 {
                        // `SpaceObject::collide`, the pincer carrying the
                        // hull's velocity, which then takes the pincer's.
                        let dp = md(t.pos, c).normalize_or_zero();
                        let m = p.mass * t.mass / (p.mass + t.mass);
                        let tmp = -2.0 * (vel.0 - t.vel).dot(dp) * m;
                        if tmp >= 0.0 && dp != Vec2::ZERO {
                            vel.0 += dp * tmp / p.mass;
                            bumps.push((t.e, -dp * tmp / t.mass));
                        }
                    }
                }
                // Enemy shots: always stopped (a pincer blocks weapons).
                for sh in shot_l.iter_mut().filter(|x| x.alive && crate::ship::hostile(x.slot, slot)) {
                    if pincer_dist(c, p.dir, p.left, sh.pos) >= sh.r {
                        continue;
                    }
                    if closing && p.damage > 0 && !other_struck {
                        crush_other += ARKPI_CRUSH;
                    }
                    sh.touched = true;
                    sh.alive = false;
                    if vulnerable {
                        p.armour -= sh.damage;
                    }
                }
                // Asteroids: crushed while closing.
                if closing && p.damage > 0 {
                    for r in rock_l.iter_mut().filter(|r| r.3) {
                        if pincer_dist(c, p.dir, p.left, r.1) < r.2 {
                            if !other_struck {
                                crush_other += ARKPI_CRUSH;
                            }
                            kill_rock(&mut commands, &assets, r);
                        }
                    }
                }
                // Planets (`Planet::inflict_damage` + `handle_damage`).
                if frames > 0 && planet_l.iter().any(|(pp, pr)| pincer_dist(c, p.dir, p.left, *pp) < *pr) {
                    if p.mass == 0.0 {
                        p.armour = 0;
                    } else {
                        p.armour -= p.armour / 3;
                        if vulnerable {
                            p.armour -= 1;
                        }
                    }
                }
                if p.armour <= 0 {
                    p.alive = false;
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, c, 16.0);
                    commands.entity(pe).remove::<TwlHittable>().remove::<TwlDestroyed>();
                } else if hit_armour.is_some_and(|ha| destroyed || ha != p.armour || p.hit_seen != p.armour) {
                    p.hit_seen = p.armour;
                    let mut ec = commands.entity(pe);
                    if destroyed {
                        ec.remove::<TwlDestroyed>();
                    }
                    ec.insert(pincer_hittable(slot, p.armour));
                }
                if let Ok((_, mut pm, ..)) = pincers.get_mut(pe) {
                    *pm = p;
                }
                if crush_other > 0 {
                    if let Ok((_, mut o, ..)) = pincers.get_mut(other) {
                        o.damage += crush_other;
                    }
                }
            }
            // Pincers move with the (possibly bounced) hull.
            for pe in ents {
                if let Ok((_, _, _, _, mut pv, ..)) = pincers.get_mut(pe) {
                    pv.0 = vel.0;
                }
            }
        }
    }
    if !bumps.is_empty() {
        let mut vq = set.p2();
        for (e, dv) in bumps {
            if let Ok(mut v) = vq.get_mut(e) {
                v.0 += dv;
            }
        }
    }
    flush_shots(&mut commands, &assets, &shot_l);
}

/// Scuttle steering: while scuttling the hull doesn't turn or thrust;
/// left / right set the velocity to 60 sideways (right wins if both),
/// neither stops it dead (`calculate_turn_left/right`, `IsRelativistic=0`).
#[allow(clippy::type_complexity)]
fn arkpi_move(
    mut commands: Commands,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(
        Entity,
        &Ship,
        &ShipClass,
        &Rotation,
        &B9State,
        &mut LinearVelocity,
        &mut AngularVelocity,
        &mut ConstantTorque,
        &mut crate::ship::ThrustForce,
        Option<&mut OverspeedAllowance>,
    )>,
) {
    for (e, ship, class, rot, st, mut vel, mut av, mut torque, mut force, allow) in &mut q {
        if *class != ShipClass::Arkpi || !st.scuttling {
            continue;
        }
        av.0 = 0.0;
        torque.0 = 0.0;
        force.0 = Vec2::ZERO;
        let slot = ship.player_slot;
        let f = fwd(rot);
        let left = Vec2::new(-f.y, f.x);
        vel.0 = if inputs.pressed(slot, input::INPUT_RIGHT) {
            -left * ARKPI_SCUTTLE_V
        } else if inputs.pressed(slot, input::INPUT_LEFT) {
            left * ARKPI_SCUTTLE_V
        } else {
            Vec2::ZERO
        };
        allow_overspeed(&mut commands, e, allow, vel.0.length(), ship.stats.speed_max * VEL);
    }
}

// ---------------------------------------------------------------------
// Dajielka Emissary
// ---------------------------------------------------------------------

const DAJEM_SHOT_V: f32 = 90.0 * VEL;
const DAJEM_SHOT_RANGE: f32 = 22.5 * RANGE;
const DAJEM_RELATIVITY: f32 = 0.5;
const DAJEM_CHARGE_THRESHOLD: i32 = 2400;
const DAJEM_REGEN_THRESHOLD: i32 = 24000;
const DAJEM_ABSORB_EFF: f32 = 3.0;
const DAJEM_HARVEST_EFF: f32 = 3.0;
const DAJEM_ENERGY_PER_FRAME: i32 = 25;
const DAJEM_DEFENSE_EFF: f32 = 4.0;
const DAJEM_PER_DP: i32 = 800;
const DAJEM_SANCT_DAMAGE: i32 = 1;
const DAJEM_SANCT_START: i32 = 1;
const DAJEM_SANCT_MAX: i32 = 100;
const DAJEM_SANCT_MASS: f32 = 1000.0;
const DAJEM_SANCT_REGEN: f32 = 5000.0;
const DAJEM_REDEPLOY_MS: f32 = 3000.0;
/// Opaque radius of the sanctuary sprite `shot_c01..10` per index.
const DAJEM_SANCT_R: [f32; 10] = [3.5, 6.5, 10.6, 11.8, 11.8, 17.6, 17.6, 17.6, 17.7, 20.3];

/// (first tendril, count, range, rotation °/s, step multiple, energy max)
const DAJEM_RINGS: [(usize, usize, f32, f32, f32, i32); 4] = [
    (0, 3, 2.5 * RANGE, 120.0, 1.0, 6400),
    (3, 5, 5.0 * RANGE, -77.0, 2.0, 4400),
    (8, 7, 7.5 * RANGE, 47.0, 3.0, 2400),
    (15, 15, 10.0 * RANGE, -26.1, 4.0, 1200),
];

fn tendril_ring(i: usize) -> (f32, f32, i32) {
    for (first, n, range, rot, _, max) in DAJEM_RINGS {
        if i < first + n {
            return (range, rot.to_radians(), max);
        }
    }
    (0.0, 0.0, 0)
}

fn new_sanctuary(owner: Entity) -> B9Sanctuary {
    let mut angle = [0.0; 30];
    for (first, n, _, _, mul, _) in DAJEM_RINGS {
        for j in 0..n {
            angle[first + j] = (TAU / n as f32) * (mul * j as f32);
        }
    }
    B9Sanctuary {
        owner,
        armour: DAJEM_SANCT_START,
        regen: 0.0,
        energy: [0; 30],
        angle,
        len: [0.0; 30],
        idx: 0,
    }
}

/// VGA colour `palette_color[i]` (TW's palette for 0..15).
fn vga(i: usize) -> Color {
    const P: [[u8; 3]; 16] = [
        [0, 0, 0],
        [0, 0, 170],
        [0, 170, 0],
        [0, 170, 170],
        [170, 0, 0],
        [170, 0, 170],
        [170, 85, 0],
        [170, 170, 170],
        [85, 85, 85],
        [85, 85, 255],
        [85, 255, 85],
        [85, 255, 255],
        [255, 85, 85],
        [255, 85, 255],
        [255, 255, 85],
        [255, 255, 255],
    ];
    let c = P[i.min(15)];
    Color::srgb_u8(c[0], c[1], c[2])
}

/// Fire: green-glow torpedoes from four muzzles in turn (1 damage,
/// armour 2, half the hull's velocity). The Dajielka has no battery
/// recharge of its own. Special (press): drop a stationary sanctuary
/// 40 px astern; holding special for 3 s without touching a tendril
/// replaces it. The sanctuary feeds 1000 energy/s into 30 rotating
/// tendril lasers in four rings (100..400 px); a tendril with ≥800
/// energy is lit and burns what it touches for 1 (800 energy per ship
/// hit, 200 per anything else). A lit tendril touching the Dajielka
/// recharges its battery; with special held it is harvested whole into
/// battery, or crew once the battery is full. The sanctuary itself is
/// immovable (mass 1000), hurts enemy ships that bump it, starts with 1
/// armour and grows to 100 while tendrils are lit.
#[allow(clippy::type_complexity)]
fn tick_dajem(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut lw: ResMut<super::LaserWorld>,
    mut set: ParamSet<(
        InfoQ,
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B9State, &mut Battery)>,
        Query<(&mut Position, &mut LinearVelocity), With<Ship>>,
    )>,
    mut sancts: Query<(Entity, &mut B9Sanctuary, &Position), (Without<Ship>, Without<Projectile>, Without<Asteroid>, Without<Planet>)>,
    shots: ShotQ,
    rocks: RockQ,
    planets: PlanetQ,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let dt_ms = dt * 1000.0;
    let mut orphans: Vec<Entity> = sancts.iter().filter(|(_, s, ..)| ship_dead(&crews, s.owner)).map(|(e, ..)| e).collect();
    orphans.sort_by_key(|e| e.to_bits());
    for e in orphans {
        commands.entity(e).sim_despawn();
    }
    let ships = gather(&set.p0());
    if !ships.iter().any(|s| set.p1().get(s.e).is_ok_and(|q| *q.2 == ShipClass::Dajem)) {
        return;
    }
    let mut shot_l = shot_list(&shots, &ships);
    let mut rock_l = rock_list(&rocks);
    let planet_l = planet_list(&planets);
    // (ship, position push, velocity change) from sanctuary bumps.
    let mut bumps: Vec<(Entity, Vec2, Vec2)> = Vec::new();
    {
        let mut q = set.p1();
        for info in &ships {
            let Ok((e, ship, class, pos, rot, vel, mut st, mut batt)) = q.get_mut(info.e) else { continue };
            if *class != ShipClass::Dajem || ship_dead(&crews, e) {
                continue;
            }
            let slot = ship.player_slot;
            let s = &ship.stats;
            if st.weapon_cd > 0.0 {
                st.weapon_cd -= dt;
            }
            if st.sanctuary.is_some_and(|se| sancts.get(se).is_err()) {
                st.sanctuary = None;
            }
            // Weapon: four muzzles in turn (`activate_weapon`).
            if inputs.pressed(slot, input::INPUT_FIRE) && st.weapon_cd <= 0.0 && batt.current >= s.weapon_drain {
                let sy = 60.0;
                let off = match st.muzzle {
                    2 => Vec2::new(-0.3 * sy, 0.6 * sy),
                    3 => Vec2::new(-0.15 * sy, 0.7 * sy),
                    4 => Vec2::new(0.3 * sy, 0.6 * sy),
                    _ => Vec2::new(0.15 * sy, 0.7 * sy),
                };
                st.muzzle = if st.muzzle >= 4 { 1 } else { st.muzzle + 1 };
                let dir = fwd(rot);
                let at = local(pos.0, rot, off);
                let (sprite, anim) = crate::ship::anim_shot(&assets, "ships/dajem/sprites/shot_a", 1, 27, 0.015, false);
                commands.spawn((
                    Projectile { owner: e, damage: 1, lifetime: DAJEM_SHOT_RANGE / DAJEM_SHOT_V },
                    ShotArmour(2),
                    sprite,
                    anim,
                    crate::ship::ShotUpright,
                    Transform::from_translation(at.extend(0.5)),
                    RigidBody::Dynamic,
                    Collider::circle(6.0),
                    (Sensor, crate::ship::projectile_layers(slot)),
                    Mass(0.3),
                    Position(at),
                    rotation_for(dir),
                    LinearVelocity(dir * DAJEM_SHOT_V + vel.0 * DAJEM_RELATIVITY),
                    AngularVelocity::ZERO,
                    (LinearDamping(0.0), AngularDamping(0.0), CollisionEventsEnabled),
                ));
                batt.current -= s.weapon_drain;
                st.weapon_cd += frames_s(s.weapon_rate);
            }
            // Special (`activate_special`, every frame held; returns FALSE).
            let special = inputs.pressed(slot, input::INPUT_SPECIAL);
            if special {
                if let Some(se) = st.sanctuary {
                    st.redeploy_ms += dt_ms;
                    if st.redeploy_ms > DAJEM_REDEPLOY_MS {
                        commands.entity(se).sim_despawn();
                        st.sanctuary = None;
                        st.redeploy_ms = 0.0;
                    }
                }
                if st.sanctuary.is_none() {
                    let at = pos.0 - fwd(rot) * RANGE;
                    let se = body(
                        &mut commands,
                        assets.load(sprite_path("dajem", "shot_c01")),
                        Vec2::splat(40.0),
                        at,
                        Rotation::IDENTITY,
                        Vec2::ZERO,
                        0.3,
                    );
                    commands.entity(se).insert(new_sanctuary(e));
                    st.sanctuary = Some(se);
                }
            } else {
                st.redeploy_ms = 0.0;
            }
            let frames = tw_frames(&mut st.acc, dt);
            let mut crew_now = crews.get(e).map_or(0, |(c, _)| c.current);
            let crew_max = crews.get(e).map_or(0, |(c, _)| c.max);
            for _ in 0..frames {
                // `DajielkaCruiser::calculate`: charge → battery, regeneration → crew.
                if st.charge > DAJEM_CHARGE_THRESHOLD {
                    if batt.current < batt.max {
                        batt.current += 1;
                        st.charge -= DAJEM_CHARGE_THRESHOLD;
                    } else {
                        st.charge = DAJEM_CHARGE_THRESHOLD;
                    }
                }
                if st.regen > DAJEM_REGEN_THRESHOLD {
                    if crew_now < crew_max {
                        crew_now += 1;
                        if let Ok((mut c, _)) = crews.get_mut(e) {
                            c.current = (c.current + 1).min(c.max);
                        }
                        st.regen -= DAJEM_REGEN_THRESHOLD;
                    } else {
                        st.regen = DAJEM_REGEN_THRESHOLD;
                    }
                }
            }
            let Some(se) = st.sanctuary else { continue };
            let Ok((_, mut sa, spos)) = sancts.get_mut(se) else { continue };
            let origin = spos.0;
            // The sanctuary's TW frames run on the ship's accumulator.
            for _ in 0..frames {
                // `addEnergy(25)`: all of it to the first tendril (in
                // order) below its next damage point.
                let mut energy = DAJEM_ENERGY_PER_FRAME;
                'fill: for j in 1..10 {
                    for i in 0..30 {
                        let (_, _, max) = tendril_ring(i);
                        if DAJEM_PER_DP * j > sa.energy[i] && sa.energy[i] < max {
                            sa.energy[i] += energy;
                            energy = 0;
                        }
                        if energy <= 0 {
                            break 'fill;
                        }
                    }
                }
                // Tendrils turn; lit ones grow the sanctuary.
                let mut lit = 0;
                for i in 0..30 {
                    let (_, rot_rate, _) = tendril_ring(i);
                    sa.angle[i] = (sa.angle[i] + TW_FRAME * rot_rate).rem_euclid(TAU);
                    if sa.energy[i] >= DAJEM_PER_DP {
                        lit += 1;
                    }
                }
                sa.regen += TW_FRAME_MS * lit as f32;
                let mult = sa.armour as f32;
                if sa.regen > DAJEM_SANCT_REGEN * mult {
                    if sa.armour < DAJEM_SANCT_MAX {
                        sa.armour += 1;
                        sa.regen -= DAJEM_SANCT_REGEN * mult;
                    } else {
                        sa.regen = 0.0;
                    }
                }
                sa.idx = ((sa.armour as f32 / DAJEM_SANCT_MAX as f32 * 10.0 + 0.2) as i32).clamp(0, 9) as usize;
                // Tendril lasers (`check_linecollision`: the nearest object).
                for i in 0..30 {
                    sa.len[i] = 0.0;
                    if sa.energy[i] < DAJEM_PER_DP {
                        continue;
                    }
                    let (range, _, _) = tendril_ring(i);
                    let dir = unit(-sa.angle[i]);
                    // 0 = ship k, 1 = own shot k, 2 = LaserWorld.
                    let mut best: Option<(f32, u8, usize)> = None;
                    for (k, t) in ships.iter().enumerate() {
                        if let Some(d) = ray_circle(origin, dir, range, t.pos, t.radius) {
                            if best.is_none_or(|b| d < b.0) {
                                best = Some((d, 0, k));
                            }
                        }
                    }
                    for (k, sh) in shot_l.iter().enumerate() {
                        if !sh.alive || sh.slot != slot {
                            continue;
                        }
                        if let Some(d) = ray_circle(origin, dir, range, sh.pos, sh.r) {
                            if best.is_none_or(|b| d < b.0) {
                                best = Some((d, 1, k));
                            }
                        }
                    }
                    let lim = best.map_or(range, |b| b.0);
                    let obj = lw.cast(origin, dir, lim, slot).filter(|o| best.is_none_or(|b| o.t < b.0));
                    if let Some(o) = obj {
                        sa.len[i] = o.t;
                        // Anything but a ship: 1 damage, 800/4 energy.
                        lw.strike(&mut commands, &assets, &o, origin + dir * o.t, 1);
                        sa.energy[i] -= (DAJEM_PER_DP as f32 / DAJEM_DEFENSE_EFF) as i32;
                        continue;
                    }
                    let Some((d, kind, k)) = best else {
                        sa.len[i] = range;
                        continue;
                    };
                    sa.len[i] = d;
                    if kind == 1 {
                        let sh = &mut shot_l[k];
                        sh.touched = true;
                        sh.armour -= 1;
                        if sh.armour <= 0 {
                            sh.alive = false;
                        }
                        sa.energy[i] -= (DAJEM_PER_DP as f32 / DAJEM_DEFENSE_EFF) as i32;
                        continue;
                    }
                    let t = ships[k];
                    if t.e == e {
                        // The creator: absorb / harvest (`inflict_damage`).
                        st.redeploy_ms = 0.0;
                        if batt.current < batt.max {
                            st.charge += (TW_FRAME_MS * DAJEM_ABSORB_EFF).round() as i32;
                        }
                        if special {
                            if batt.current < batt.max {
                                st.charge += (sa.energy[i] as f32 * DAJEM_HARVEST_EFF).round() as i32;
                                sa.energy[i] = 0;
                            } else if crew_now < crew_max {
                                st.regen += (sa.energy[i] as f32 * DAJEM_HARVEST_EFF).round() as i32;
                                sa.energy[i] = 0;
                            }
                        }
                        continue;
                    }
                    // Another ship: 1 damage; 800 energy if it told.
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        let before = c.current;
                        hurt(&mut c, sh, 1);
                        if c.current != before {
                            sa.energy[i] -= DAJEM_PER_DP;
                        }
                    }
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, origin + dir * d, 4.0);
                }
                // The sanctuary body: ships bounce off it (mass 1000);
                // enemies take 1. Asteroids break; planets chip it.
                let sr = DAJEM_SANCT_R[sa.idx];
                for t in &ships {
                    let to = md(origin, t.pos);
                    let reach = t.radius + sr;
                    if to.length_squared() >= reach * reach {
                        continue;
                    }
                    let n = to.normalize_or(Vec2::X);
                    let vn = t.vel.dot(n);
                    let dv = if vn < 0.0 { -n * vn * 2.0 * DAJEM_SANCT_MASS / (DAJEM_SANCT_MASS + t.mass) } else { Vec2::ZERO };
                    bumps.push((t.e, n * (reach - to.length()), dv));
                    if crate::ship::hostile(t.slot, slot) {
                        if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                            hurt(&mut c, sh, DAJEM_SANCT_DAMAGE);
                        }
                    }
                }
                for r in rock_l.iter_mut().filter(|r| r.3) {
                    if md(origin, r.1).length() < r.2 + sr {
                        kill_rock(&mut commands, &assets, r);
                    }
                }
                if planet_l.iter().any(|(pp, pr)| md(origin, *pp).length() < pr + sr) {
                    sa.armour -= 1;
                    sa.regen /= 2.0;
                }
                // Enemy shots: each takes 1, the sanctuary takes theirs
                // (`isblockingweapons = false`: a shot that survives
                // flies on).
                for sh in shot_l.iter_mut().filter(|x| x.alive && crate::ship::hostile(x.slot, slot)) {
                    let r = sh.r + sr;
                    if md(origin, sh.pos).length_squared() >= r * r {
                        continue;
                    }
                    sh.touched = true;
                    sh.armour -= DAJEM_SANCT_DAMAGE;
                    if sh.armour <= 0 {
                        sh.alive = false;
                    }
                    if sh.damage > 0 {
                        sa.armour -= sh.damage;
                        sa.regen /= 2.0;
                    }
                }
                if sa.armour <= 0 {
                    break;
                }
            }
            if sa.armour <= 0 {
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, origin, 16.0);
                commands.entity(se).sim_despawn();
                st.sanctuary = None;
                continue;
            }
        }
    }
    if !bumps.is_empty() {
        let mut bq = set.p2();
        for (e, push, dv) in bumps {
            if let Ok((mut p, mut v)) = bq.get_mut(e) {
                p.0 += push;
                v.0 += dv;
            }
        }
    }
    flush_shots(&mut commands, &assets, &shot_l);
}

// ---------------------------------------------------------------------
// Visuals
// ---------------------------------------------------------------------

#[allow(clippy::type_complexity)]
fn animate_b9(
    assets: Res<AssetServer>,
    mut flamers: Query<(&B9Flamer, &mut Sprite), (Without<B9Pincer>, Without<B9Sanctuary>)>,
    mut pincers: Query<(&B9Pincer, &mut Visibility), Without<B9Flamer>>,
    mut sancts: Query<(&B9Sanctuary, &mut Sprite), (Without<B9Flamer>, Without<B9Pincer>)>,
    mut cache: Local<Vec<Handle<Image>>>,
) {
    if cache.is_empty() {
        for i in 1..=4 {
            cache.push(assets.load(sprite_path("kolfl", &format!("shot_a{i:02}"))));
        }
        for i in 1..=10 {
            cache.push(assets.load(sprite_path("dajem", &format!("shot_c{i:02}"))));
        }
    }
    for (f, mut s) in &mut flamers {
        // `nextpictime = 250`: four flame frames.
        let i = ((f.age / 0.25) as usize) % 4;
        if s.image != cache[i] {
            s.image = cache[i].clone();
        }
    }
    for (p, mut v) in &mut pincers {
        let want = if p.alive { Visibility::Inherited } else { Visibility::Hidden };
        if *v != want {
            *v = want;
        }
    }
    for (sa, mut s) in &mut sancts {
        let h = &cache[4 + sa.idx.min(9)];
        if s.image != *h {
            s.image = h.clone();
        }
    }
}

fn draw_b9(mut gizmos: Gizmos, mut lasers: ResMut<crate::vfx::LaserHits>, sancts: Query<(&B9Sanctuary, &Position)>) {
    for (sa, pos) in &sancts {
        for i in 0..30 {
            if sa.len[i] <= 0.0 {
                continue;
            }
            let c = vga((sa.energy[i].max(0) / DAJEM_PER_DP) as usize + 7);
            let b = pos.0 + unit(-sa.angle[i]) * sa.len[i];
            lasers.line(pos.0, b, c);
            gizmos.line_2d(pos.0, b, c);
        }
    }
}

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                tick_kolfl,
                kolfl_drag.after(tick_kolfl),
                arkpi_move.after(crate::ship::apply_player_input),
                tick_arkpi.after(arkpi_move),
                tick_dajem,
            )
                .run_if(crate::netcode::role_is_authoritative)
                .in_set(super::TwlSimSet),
        )
        .add_systems(Update, (animate_b9, draw_b9));
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B9State>()
        .rollback_component::<B9Flamer>()
        .rollback_component::<B9Pincer>()
        .rollback_component::<B9Sanctuary>();
}
