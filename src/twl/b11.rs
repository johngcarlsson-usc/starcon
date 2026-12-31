//! TW-Light ports, batch b11: sclfr, ulzin, alhdr, gahmo, hydcr.
//! Ported from the 2006 TimeWarp sources `newships/shp<code>.cpp` + `.ini`.
//!
//! Sclore Frigate (sclfr), Ulzrak Interceptor (ulzin), Alhordian
//! Dreadnought (alhdr), Gahmur Monitor (gahmo) and Hydrovar Cruiser
//! (hydcr). These replace earlier stand-ins in `ship.rs`.
//!
//! Unit conversions follow `mhelpers.cpp` (see `crate::sc3`): velocity
//! ×9.6, range ×40, rates `scale_frames` = (f+1)·50 ms, turning
//! `scale_turning(t)` = (2π/16)/(t+1)/50 ms. One TW pixel is one world
//! unit. TW angles grow clockwise on screen with y down; ours grow
//! counter-clockwise with y up, so a TW angle `θ` is `-θ` here. A TW
//! shot / laser offset `(x, y)` is `x` to the right of the hull, `y`
//! along the nose. Effects the original evaluates once per TW game frame
//! (25 ms) run on a 25 ms accumulator so their rates match.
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
use crate::rng::{SimRand, pos_key, salt};
use crate::rollback::SimDespawnExt;
use crate::ship::{
    Asteroid, Battery, Crew, Invisible, OverspeedAllowance, Planet, Projectile, RechargeTimer,
    SC2_RANGE_SCALE, SC2_VEL_SCALE, ShieldActive, Ship, ShipClass, ShipFrames, ShotArmour,
};

pub const CLASSES: &[ShipClass] = &[
    ShipClass::Sclfr,
    ShipClass::Ulzin,
    ShipClass::Alhdr,
    ShipClass::Gahmo,
    ShipClass::Hydcr,
];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW game frame (TicRate 40), seconds.
const TW_FRAME: f32 = 0.025;
/// TW frame in ms (`frame_time`).
const TW_FRAME_MS: f32 = 25.0;

fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

/// `scale_turning`, rad/s.
fn turning(t: f32) -> f32 {
    (TAU / 16.0) / (t + 1.0) / 0.050
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    // The 90th-percentile opaque radius of each hull sprite (the hull
    // collider itself is the sprite polygon; this is the circle that
    // lasers and the fallback collider use).
    let r = match class {
        ShipClass::Sclfr => 20.0,
        ShipClass::Ulzin => 18.0,
        ShipClass::Alhdr => 38.0,
        ShipClass::Gahmo => 48.0,
        ShipClass::Hydcr => 33.0,
        _ => return None,
    };
    Some(r)
}

pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    // Driven by this module's own systems.
    None
}

pub fn rotation_frame_filename(_class: ShipClass, _frame: usize) -> Option<String> {
    // hydcr's `ship_s_NNNN` set and the single `ship_base` hulls are
    // named in `ship::rotation_frame_filename`.
    None
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, _assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    let mut st = B11State::default();
    st.launch_point = -1.0;
    st.laser_dir = 1;
    st.default_angle = 0.0001;
    ec.insert(st);
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// Per-ship state for every class in this batch. (No ship here has
/// RechargeAmount > 1, so canon's recharge restart on firing never
/// applies.)
#[derive(Component, Debug, Default, Clone)]
pub struct B11State {
    pub weapon_cd: f32,
    pub special_cd: f32,
    /// 25 ms TW-frame accumulator.
    pub acc: f32,
    // ---- sclfr ----
    /// `launchPoint` (±1, alternates per shot).
    pub launch_point: f32,
    /// The held sting (`Sting`).
    pub sting: Option<Entity>,
    // ---- ulzin ----
    /// `zoomCounter` (ms).
    pub zoom_ms: f32,
    pub zoom_init: bool,
    pub zoom_active: bool,
    pub zoom_reversed: bool,
    /// `zoomVel` direction (unit) as last set while zooming.
    pub zoom_dir: Vec2,
    /// `spriteShift` (0..3).
    pub shift: u8,
    // ---- alhdr ----
    pub sweep_on: bool,
    /// `currentSweepTime` (ms).
    pub sweep_ms: f32,
    pub laser_dir: i32,
    /// `laser_direction_change` (ms).
    pub dir_change_ms: f32,
    /// `laser_angle` (TW radians, relative to the hull).
    pub laser_angle: f32,
    // ---- gahmo ----
    pub charging: bool,
    pub too_early: bool,
    /// `chargingTime` (ms).
    pub charge_ms: f32,
    pub last_fire: bool,
    pub last_special: bool,
    pub tractoring: bool,
    /// `tractorPower`.
    pub power: f32,
    pub t_target: Option<Entity>,
    pub t_old: Option<Entity>,
    /// `tractorAngle` (our radians, world).
    pub t_angle: f32,
    /// `tractorLockTime` (ms).
    pub lock_ms: f32,
    /// Fractional battery already spent (TW batteries are doubles):
    /// the effective battery is `current - batt_debt`.
    pub batt_debt: f32,
    /// `defaultFiringAngle` (TW radians, flips sign per untargeted shot).
    pub default_angle: f32,
    /// The tractor beam drawn this tick: (from, to, VGA colour, locked).
    pub t_line: Option<(Vec2, Vec2, u8, bool)>,
    /// `tractorSpriteIndex` (0..5).
    pub t_sprite: u8,
}

/// A TW `Laser` (or `HydrovarBeam`) that follows its source.
#[derive(Component, Debug, Clone)]
pub struct B11Laser {
    /// The body it follows (a ship or a fighter).
    pub src: Entity,
    pub slot: usize,
    /// Offset on the source (x right, y along its nose).
    pub off: Vec2,
    /// With `sync`, the angle relative to the source's facing (our
    /// radians); otherwise the fixed world angle.
    pub rel: f32,
    pub sync: bool,
    pub range: f32,
    pub damage: i32,
    /// Remaining life (ms); canon `frame < frame_count`.
    pub age_ms: f32,
    pub frames_ms: f32,
    /// Hit something (canon clears its collide flags): stop testing.
    pub hit: bool,
    pub len: f32,
    pub a: Vec2,
    pub b: Vec2,
    /// VGA palette index.
    pub color: u8,
    /// Colour brightness (hydcr beams fade).
    pub fade: f32,
    /// `HydrovarBeam`: damage per ms, range attenuation, time
    /// attenuation, fractional damage carried.
    pub beam: Option<(f32, f32, f32, f32)>,
}

/// Sclore sting (`ScloreSting`): held 44 px astern or launched.
#[derive(Component, Debug, Clone)]
pub struct SclSting {
    pub owner: Entity,
    pub slot: usize,
    pub power: i32,
    /// `damage_factor`.
    pub damage: i32,
    pub armour: i32,
    pub launched: bool,
    /// Remaining flight after launch (s).
    pub life: f32,
    /// The `TwlHittable` armour last written (lasers lower it).
    pub hit_seen: i32,
}

/// Ulzrak missile: slows what it hits (`FrictionEffect`).
#[derive(Component, Debug, Clone)]
pub struct UlzMissile;

/// Alhordian torpedo (`AlhordianTorpedo`).
#[derive(Component, Debug, Clone)]
pub struct AlhTorp {
    /// `lifetimeCounter` (ms).
    pub age_ms: f32,
    /// `v`.
    pub v: f32,
    pub dir: Vec2,
}

/// Gahmur plasma (`GahmurPlasma`).
#[derive(Component, Debug, Clone)]
pub struct GahPlasma {
    pub target: Option<Entity>,
    /// Heading (our radians).
    pub angle: f32,
    pub turn_step: f32,
    pub v: f32,
    pub d: f32,
    pub range: f32,
    pub max_damage: i32,
    /// Sprite level 0..14.
    pub level: u8,
}

/// Hydrovar escort fighter (`HydrovarEsFighter`).
#[derive(Component, Debug, Clone)]
pub struct HydFighter {
    pub owner: Option<Entity>,
    pub slot: usize,
    /// Heading (our radians).
    pub angle: f32,
    pub turn_step: f32,
    pub target: Option<Entity>,
    pub has_enemy: bool,
    pub shots: i32,
    pub fuel_ms: f32,
    pub orphan_ms: f32,
    pub retreat_ms: f32,
    pub search_ms: f32,
}

/// Alhordian laser emitter (`spriteExtra`): render only.
#[derive(Component)]
pub struct AlhEmitter {
    pub owner: Entity,
    pub left: bool,
}

/// Gahmur tractor hit spark (`spriteSpecialExplosion`): render only.
#[derive(Component)]
pub struct GahSpark {
    pub owner: Entity,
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
/// Facing angle (our radians) of a rotation.
fn facing(rot: &Rotation) -> f32 {
    rot.as_radians() + FRAC_PI_2
}
fn wrap_pi(a: f32) -> f32 {
    let mut a = a.rem_euclid(TAU);
    if a > PI {
        a -= TAU;
    }
    a
}

fn allow_overspeed(
    commands: &mut Commands,
    e: Entity,
    allow: Option<Mut<OverspeedAllowance>>,
    speed: f32,
    cap: f32,
) {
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

/// `HomingMissile::calculate` turning: steer towards `want` at `rate`,
/// moving the heading in whole 1/64 turns.
fn home(angle: &mut f32, turn_step: &mut f32, want: f32, rate: f32, dt: f32) {
    let step = TAU / 64.0;
    let da = wrap_pi(want - (*angle + *turn_step));
    let ta = (rate * dt).min(da.abs());
    *turn_step += if da > 0.0 { ta } else { -ta };
    while turn_step.abs() > step / 2.0 {
        if *turn_step < 0.0 {
            *angle -= step;
            *turn_step += step;
        } else {
            *angle += step;
            *turn_step -= step;
        }
    }
    *angle = angle.rem_euclid(TAU);
}

#[derive(Clone, Copy)]
struct ShipInfo {
    e: Entity,
    slot: usize,
    pos: Vec2,
    vel: Vec2,
    radius: f32,
    mass: f32,
    invisible: bool,
}

type InfoQ<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Ship,
        &'static ShipClass,
        &'static Position,
        &'static LinearVelocity,
        Has<Invisible>,
    ),
>;

fn gather(q: &InfoQ) -> Vec<ShipInfo> {
    let mut v: Vec<ShipInfo> = q
        .iter()
        .map(|(e, s, c, p, v, inv)| ShipInfo {
            e,
            slot: s.player_slot,
            pos: p.0,
            vel: v.0,
            radius: crate::ship::physics_spec(*c).collider_radius,
            mass: s.stats.mass,
            invisible: inv,
        })
        .collect();
    v.sort_by_key(|s| (s.slot, s.e.to_bits()));
    v
}

type ShotQ<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Projectile,
        &'static Position,
        Option<&'static ShotArmour>,
        Option<&'static ColliderAabb>,
    ),
    Without<Ship>,
>;
type RockQ<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Position, &'static Asteroid),
    (Without<Ship>, Without<Projectile>),
>;
type PlanetQ<'w, 's> =
    Query<'w, 's, (&'static Position, &'static Planet), (Without<Ship>, Without<Projectile>)>;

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
            slot: ships
                .iter()
                .find(|s| s.e == p.owner)
                .map_or(usize::MAX, |s| s.slot),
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
    let mut v: Vec<(Entity, Vec2, f32, bool)> = rocks
        .iter()
        .map(|(e, p, a)| (e, p.0, a.radius, true))
        .collect();
    v.sort_by_key(|r| r.0.to_bits());
    v
}

fn planet_list(planets: &PlanetQ) -> Vec<(Vec2, f32)> {
    let mut v: Vec<(Vec2, f32)> = planets.iter().map(|(p, pl)| (p.0, pl.radius)).collect();
    v.sort_by_key(|p| pos_key(p.0));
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
fn body(
    commands: &mut Commands,
    sprite: Sprite,
    at: Vec2,
    rot: Rotation,
    vel: Vec2,
    z: f32,
) -> Entity {
    commands
        .spawn((
            sprite,
            Transform::from_translation(at.extend(z))
                .with_rotation(Quat::from_rotation_z(rot.as_radians())),
            RigidBody::Kinematic,
            SleepingDisabled,
            Position(at),
            rot,
            LinearVelocity(vel),
            AngularVelocity::ZERO,
        ))
        .id()
}

/// A canon `Shot`: a sensor projectile the generic code resolves.
#[allow(clippy::too_many_arguments)]
fn shot(
    commands: &mut Commands,
    owner: Entity,
    slot: usize,
    sprite: Sprite,
    at: Vec2,
    rot: Rotation,
    vel: Vec2,
    damage: i32,
    life: f32,
    armour: i32,
    radius: f32,
) -> Entity {
    commands
        .spawn((
            Projectile {
                owner,
                damage,
                lifetime: life,
            },
            ShotArmour(armour),
            sprite,
            Transform::from_translation(at.extend(0.5))
                .with_rotation(Quat::from_rotation_z(rot.as_radians())),
            RigidBody::Dynamic,
            Collider::circle(radius),
            (Sensor, crate::ship::projectile_layers(slot)),
            Mass(0.3),
            Position(at),
            rot,
            LinearVelocity(vel),
            AngularVelocity::ZERO,
            (
                LinearDamping(0.0),
                AngularDamping(0.0),
                CollisionEventsEnabled,
            ),
        ))
        .id()
}

#[allow(clippy::too_many_arguments)]
fn laser(
    commands: &mut Commands,
    src: Entity,
    slot: usize,
    off: Vec2,
    rel: f32,
    sync: bool,
    range: f32,
    damage: i32,
    frames_ms: f32,
    color: u8,
) -> Entity {
    commands
        .spawn((
            // A `Transform` tags it as a rolled-back sim entity.
            Transform::default(),
            B11Laser {
                src,
                slot,
                off,
                rel,
                sync,
                range,
                damage,
                age_ms: 0.0,
                frames_ms,
                hit: false,
                len: 0.0,
                a: Vec2::ZERO,
                b: Vec2::ZERO,
                color,
                fade: 1.0,
                beam: None,
            },
        ))
        .id()
}

fn ship_dead(crews: &Query<(&mut Crew, Option<&ShieldActive>)>, e: Entity) -> bool {
    crews.get(e).map_or(true, |(c, _)| c.current <= 0)
}

/// VGA colour `palette_color[i]` (TW's palette for 0..15).
fn vga(i: u8, fade: f32) -> Color {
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
    let c = P[(i as usize).min(15)];
    let f = fade.clamp(0.0, 1.0);
    Color::srgb(
        c[0] as f32 / 255.0 * f,
        c[1] as f32 / 255.0 * f,
        c[2] as f32 / 255.0 * f,
    )
}

/// Apply fractional battery drain (see `B11State::batt_debt`).
fn drain(batt: &mut Battery, debt: &mut f32, e: f32) {
    *debt += e;
    while *debt >= 1.0 {
        batt.current -= 1;
        *debt -= 1.0;
    }
}

/// Hold the generic recharge countdown (canon `recharge_step = recharge_rate`).
fn hold_recharge(timer: &mut RechargeTimer, ship: &Ship) {
    timer.remaining_s = frames_s(ship.stats.recharge_rate);
}

// ---------------------------------------------------------------------
// Lasers (shared)
// ---------------------------------------------------------------------

/// Every `B11Laser`, in entity order: follow the source, then (until it
/// has hit something) stop on the nearest enemy ship or `LaserWorld`
/// obstacle and deal its damage once. `HydrovarBeam`s instead reset
/// their length every frame and burn what they touch continuously, with
/// range and time attenuation.
#[allow(clippy::type_complexity)]
fn tick_b11_lasers(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    mut lw: ResMut<super::LaserWorld>,
    info: InfoQ,
    srcs: Query<(&Position, &Rotation), Without<B11Laser>>,
    mut lasers: Query<(Entity, &mut B11Laser)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    if lasers.is_empty() {
        return;
    }
    let dt_ms = time.delta_secs() * 1000.0;
    let ships = gather(&info);
    let mut order: Vec<Entity> = lasers.iter().map(|(e, _)| e).collect();
    order.sort_by_key(|e| e.to_bits());
    for le in order {
        let Ok((_, mut l)) = lasers.get_mut(le) else {
            continue;
        };
        let Ok((sp, sr)) = srcs.get(l.src) else {
            commands.entity(le).sim_despawn();
            continue;
        };
        // `Laser::calculate`: live while `frame < frame_count`.
        if l.age_ms >= l.frames_ms {
            commands.entity(le).sim_despawn();
            continue;
        }
        let origin = local(sp.0, sr, l.off);
        let ang = if l.sync { facing(sr) + l.rel } else { l.rel };
        let dir = unit(ang);
        if let Some((dpm, ra, ta, mut carry)) = l.beam {
            // `HydrovarBeam::calculate` / `inflict_damage`.
            let tt = (1.01 - l.age_ms / l.frames_ms).max(1e-6).powf(ta);
            let cur = if tt < 1.0 { dpm * tt } else { dpm };
            l.fade = tt.min(1.0);
            let best = ships
                .iter()
                .filter(|t| crate::ship::hostile(t.slot, l.slot))
                .filter_map(|t| ray_circle(origin, dir, l.range, t.pos, t.radius).map(|d| (d, t.e)))
                .fold(None::<(f32, Entity)>, |b, x| {
                    if b.is_none_or(|b| x.0 < b.0) {
                        Some(x)
                    } else {
                        b
                    }
                });
            let lim = best.map_or(l.range, |b| b.0);
            let obj = lw
                .cast(origin, dir, lim, l.slot)
                .filter(|o| best.is_none_or(|b| o.t < b.0));
            let len = obj.map(|o| o.t).or(best.map(|b| b.0));
            l.len = len.unwrap_or(l.range);
            if let Some(len) = len {
                let rr = (1.01 - len / l.range).max(1e-6).powf(ra).min(1.0);
                carry += cur * rr * dt_ms;
                let whole = carry.floor();
                if whole >= 1.0 {
                    carry -= whole;
                    if let Some(o) = obj {
                        lw.strike(&mut commands, &assets, &o, origin + dir * o.t, whole as i32);
                    } else if let Some((_, te)) = best {
                        if let Ok((mut c, sh)) = crews.get_mut(te) {
                            hurt(&mut c, sh, whole as i32);
                        }
                    }
                }
            }
            l.beam = Some((dpm, ra, ta, carry));
        } else if !l.hit {
            let best = ships
                .iter()
                .filter(|t| crate::ship::hostile(t.slot, l.slot))
                .filter_map(|t| ray_circle(origin, dir, l.range, t.pos, t.radius).map(|d| (d, t.e)))
                .fold(None::<(f32, Entity)>, |b, x| {
                    if b.is_none_or(|b| x.0 < b.0) {
                        Some(x)
                    } else {
                        b
                    }
                });
            let (len, ship_hit) = lw.trace(
                &mut commands,
                &assets,
                origin,
                dir,
                l.range,
                l.slot,
                best.map(|b| b.0),
                l.damage,
            );
            l.len = len;
            if ship_hit || len < l.range {
                l.hit = true;
                if let (true, Some((_, te))) = (ship_hit, best) {
                    if let Ok((mut c, sh)) = crews.get_mut(te) {
                        hurt(&mut c, sh, l.damage);
                    }
                }
            }
        }
        l.a = origin;
        l.b = origin + dir * l.len;
        l.age_ms += dt_ms;
    }
}

// ---------------------------------------------------------------------
// Sclore Frigate
// ---------------------------------------------------------------------

const SCLFR_SHOT_V: f32 = 90.0 * VEL;
const SCLFR_SHOT_RANGE: f32 = 4.0 * RANGE;
const SCLFR_RELATIVITY: f32 = 0.5;
const SCLFR_MULTIPLICITY: usize = 2;
const SCLFR_ANGLE_VARIANCE: i32 = 30;
const SCLFR_STING_V: f32 = 180.0 * VEL;
const SCLFR_STING_RANGE: f32 = 21.5 * RANGE;
const SCLFR_STING_MAX: i32 = 9;
/// `scale_range(1.1)` astern.
const SCLFR_STING_BACK: f32 = 1.1 * RANGE;
/// Opaque radius of the sting sprite.
const SCLFR_STING_R: f32 = 12.0;

fn sting_hittable(slot: usize, armour: i32) -> TwlHittable {
    TwlHittable {
        slot,
        radius: SCLFR_STING_R,
        armour: armour.max(1),
        damage: 0,
        blocks: false,
        shots: false,
        planet: false,
        despawn: false,
        boom: 0.0,
    }
}

/// `ScloreSting::handle_damage`: armour comes off; a sting knocked to 0
/// with power left survives at one power level less (if the hit was
/// over 1.5) with its armour restored to its power.
fn sting_take(s: &mut SclSting, d: i32) -> bool {
    if d <= 0 {
        return true;
    }
    s.armour -= d;
    if s.armour > 0 {
        return true;
    }
    if s.power > 1 {
        if d as f32 > 1.5 {
            s.power -= 1;
        }
        s.damage = s.power;
        s.armour = s.power;
        return true;
    }
    false
}

/// `ScloreSting::inflict_damage` on a non-ship it touched: one power
/// level is spent (a level-1 sting is left at 0).
fn sting_spend(s: &mut SclSting) {
    if s.power <= 1 {
        s.power = 0;
        return;
    }
    s.power -= 1;
    s.damage = s.power;
    s.armour = s.power;
}

/// Fire: two short-range bolts (Multiplicity 2) from alternating sides,
/// each deflected by a uniform whole-degree angle in ±30 (half the
/// hull's velocity). Special: the first press grows a sting 44 px astern
/// (free); each further press while it's held adds one damage and one
/// armour up to 9 (6 battery, 300 ms). Fire + special together fires the
/// held sting backwards at 180 (range 21.5) and fires no bolts.
#[allow(clippy::type_complexity)]
fn tick_sclfr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    mut set: ParamSet<(
        InfoQ,
        Query<(
            Entity,
            &Ship,
            &ShipClass,
            &Position,
            &Rotation,
            &LinearVelocity,
            &mut B11State,
            &mut Battery,
        )>,
    )>,
    mut stings: Query<
        (
            Entity,
            &mut SclSting,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            Option<&mut TwlHittable>,
            Has<TwlDestroyed>,
        ),
        (
            Without<Ship>,
            Without<Projectile>,
            Without<Asteroid>,
            Without<Planet>,
        ),
    >,
    shots: ShotQ,
    rocks: RockQ,
    planets: PlanetQ,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    // Stings die with their ship (`ScloreFrigate::death`, `Shot::calculate`).
    let mut orphans: Vec<Entity> = stings
        .iter()
        .filter(|(_, s, ..)| ship_dead(&crews, s.owner))
        .map(|(e, ..)| e)
        .collect();
    orphans.sort_by_key(|e| e.to_bits());
    for e in &orphans {
        commands.entity(*e).sim_despawn();
    }
    let ships = gather(&set.p0());
    {
        let mut q = set.p1();
        for info in &ships {
            let Ok((e, ship, class, pos, rot, vel, mut st, mut batt)) = q.get_mut(info.e) else {
                continue;
            };
            if *class != ShipClass::Sclfr || ship_dead(&crews, e) {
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
            let fire = inputs.pressed(slot, input::INPUT_FIRE);
            let special = inputs.pressed(slot, input::INPUT_SPECIAL);
            if st
                .sting
                .is_some_and(|se| stings.get(se).is_err() || orphans.contains(&se))
            {
                st.sting = None;
            }
            let f = fwd(rot);
            // `calculate`: fire + special launches the held sting.
            if fire && special {
                if let Some(se) = st.sting.take() {
                    if let Ok((_, mut sg, _, _, mut sv, ..)) = stings.get_mut(se) {
                        sg.launched = true;
                        // FiresBackwards, Relativity 0; `range` from launch.
                        sv.0 = -f * SCLFR_STING_V;
                        sg.life = SCLFR_STING_RANGE / SCLFR_STING_V;
                    }
                }
            }
            // Weapon (`activate_weapon` refuses while both are held).
            if fire
                && st.weapon_cd <= 0.0
                && batt.current >= s.weapon_drain
                && !(special && batt.current >= 1)
            {
                let mut rng = rand.keyed(salt("tick_sclfr"), crate::rng::ship_key(slot, pos.0));
                for _ in 0..SCLFR_MULTIPLICITY {
                    let defl = rng.i32(-SCLFR_ANGLE_VARIANCE..=SCLFR_ANGLE_VARIANCE) as f32;
                    st.launch_point = -st.launch_point;
                    let off = Vec2::new(60.0 * st.launch_point * 0.4, 60.0 * 0.35);
                    let at = local(pos.0, rot, off);
                    // TW `angle + defl` (clockwise) is `-defl` here.
                    let dir = unit(facing(rot) - defl.to_radians());
                    shot(
                        &mut commands,
                        e,
                        slot,
                        crate::ship::shot_sprite(&assets, &sprite_path("sclfr", "shot_a00")),
                        at,
                        rotation_for(dir),
                        dir * SCLFR_SHOT_V + vel.0 * SCLFR_RELATIVITY,
                        1,
                        SCLFR_SHOT_RANGE / SCLFR_SHOT_V,
                        1,
                        5.0,
                    );
                }
                batt.current -= s.weapon_drain;
                st.weapon_cd += frames_s(s.weapon_rate);
            }
            // Special (`activate_special`).
            if special
                && !fire
                && st.special_cd <= 0.0
                && batt.current >= s.special_drain
                && batt.current > 0
            {
                match st.sting {
                    None => {
                        // `createSting`: returns FALSE (free, no cooldown).
                        let at = pos.0 - f * SCLFR_STING_BACK;
                        let se = body(
                            &mut commands,
                            crate::ship::shot_sprite(&assets, &sprite_path("sclfr", "shot_a01")),
                            at,
                            rotation_for(-f),
                            vel.0,
                            0.45,
                        );
                        commands.entity(se).insert((
                            SclSting {
                                owner: e,
                                slot,
                                power: 1,
                                damage: 1,
                                armour: 1,
                                launched: false,
                                life: 0.0,
                                hit_seen: 1,
                            },
                            sting_hittable(slot, 1),
                        ));
                        st.sting = Some(se);
                    }
                    Some(se) => {
                        // `addPowerToSting`.
                        if let Ok((_, mut sg, ..)) = stings.get_mut(se) {
                            if sg.power < SCLFR_STING_MAX {
                                sg.damage += 1;
                                sg.armour += 1;
                                sg.power += 1;
                                batt.current -= s.special_drain;
                                st.special_cd += frames_s(s.special_rate);
                            }
                        }
                    }
                }
            }
            // The held sting rides 44 px astern, pointing back.
            if let Some(se) = st.sting {
                if let Ok((_, _, mut sp, mut sr, mut sv, ..)) = stings.get_mut(se) {
                    sp.0 = pos.0 - f * SCLFR_STING_BACK;
                    *sr = rotation_for(-f);
                    sv.0 = vel.0;
                }
            }
        }
    }
    // Contacts, in entity order.
    if stings.is_empty() {
        return;
    }
    let mut shot_l = shot_list(&shots, &ships);
    let mut rock_l = rock_list(&rocks);
    let planet_l = planet_list(&planets);
    let mut order: Vec<Entity> = stings
        .iter()
        .map(|(e, ..)| e)
        .filter(|e| !orphans.contains(e))
        .collect();
    order.sort_by_key(|e| e.to_bits());
    for se in order {
        let Ok((_, mut sg, sp, _, _, hit, destroyed)) = stings.get_mut(se) else {
            continue;
        };
        let at = sp.0;
        let slot = sg.slot;
        let hit_armour = hit.as_ref().map(|h| h.armour);
        let mut alive = true;
        // Lasers (via `LaserWorld`).
        if let Some(ha) = hit_armour {
            let lost = sg.hit_seen - ha;
            if lost > 0 || destroyed {
                alive = sting_take(&mut sg, lost.max(1));
            }
        }
        if sg.launched && alive {
            sg.life -= dt;
            if sg.life <= 0.0 {
                alive = false;
            }
        }
        // Enemy ships: full damage, and the sting is spent.
        if alive {
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                if md(at, t.pos).length() < t.radius + SCLFR_STING_R {
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, sg.damage);
                    }
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, at, 8.0);
                    alive = false;
                    break;
                }
            }
        }
        // Enemy shots trade damage; touching one spends a power level.
        if alive {
            for sh in shot_l.iter_mut().filter(|x| x.alive && crate::ship::hostile(x.slot, slot)) {
                if md(at, sh.pos).length() >= sh.r + SCLFR_STING_R {
                    continue;
                }
                sh.touched = true;
                sh.armour -= sg.damage;
                if sh.armour <= 0 {
                    sh.alive = false;
                }
                sting_spend(&mut sg);
                if !sting_take(&mut sg, sh.damage) {
                    alive = false;
                    break;
                }
            }
        }
        // Asteroids break; the sting loses a level (dies at level 1).
        if alive {
            for r in rock_l.iter_mut().filter(|r| r.3) {
                if md(at, r.1).length() < r.2 + SCLFR_STING_R {
                    kill_rock(&mut commands, &assets, r);
                    if sg.power <= 1 {
                        alive = false;
                        break;
                    }
                    sting_spend(&mut sg);
                }
            }
        }
        // Mass 0: a planet destroys it.
        if alive
            && planet_l
                .iter()
                .any(|(pp, pr)| md(at, *pp).length() < pr + SCLFR_STING_R)
        {
            alive = false;
        }
        if !alive {
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, at, 7.0);
            commands.entity(se).sim_despawn();
            continue;
        }
        if hit_armour.is_some_and(|ha| destroyed || ha != sg.armour.max(1))
            || sg.hit_seen != sg.armour.max(1)
        {
            sg.hit_seen = sg.armour.max(1);
            let mut ec = commands.entity(se);
            if destroyed {
                ec.remove::<TwlDestroyed>();
            }
            ec.insert(sting_hittable(slot, sg.armour));
        }
    }
    flush_shots(&mut commands, &assets, &shot_l);
}

// ---------------------------------------------------------------------
// Ulzrak Interceptor
// ---------------------------------------------------------------------

const ULZIN_SHOT_V: f32 = 85.0 * VEL;
const ULZIN_SHOT_RANGE: f32 = 8.5 * RANGE;
const ULZIN_RELATIVITY: f32 = 0.5;
const ULZIN_FRICTION: f32 = 0.35;
const ULZIN_ACTIVATION_MS: f32 = 300.0;
const ULZIN_ZOOM_MS: f32 = 600.0;
const ULZIN_ZOOM_V: f32 = 125.0 * VEL;
const ULZIN_ZOOM_MASS: f32 = 1.0;
const ULZIN_RAM_DAMAGE: i32 = 5;
const ULZIN_SKIP: f32 = 0.5 * RANGE;

/// Fire: a missile (85, range 8.5, half the hull's velocity) that slows
/// whatever it hits to 65 % of its speed. Special (4 battery, 1.05 s):
/// 300 ms of spooling (the engines glow brighter), then 600 ms of zoom
/// at a fixed 1200 along the facing (turning steers it) with mass 1.
/// While zooming, touching a ship, asteroid or planet deals 5, reverses
/// the zoom and skips 20 px forward (a planet also ends it); at the end
/// the hull keeps SpeedMax along the facing.
#[allow(clippy::type_complexity)]
fn tick_ulzin(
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
        &mut LinearVelocity,
        &mut B11State,
        &mut Battery,
        &mut Mass,
        &Crew,
        Option<&mut OverspeedAllowance>,
    )>,
) {
    let dt = time.delta_secs();
    let dt_ms = dt * 1000.0;
    let mut list: Vec<(usize, Entity)> = q
        .iter()
        .filter(|x| *x.2 == ShipClass::Ulzin)
        .map(|x| (x.1.player_slot, x.0))
        .collect();
    list.sort_by_key(|x| (x.0, x.1.to_bits()));
    for (_, ue) in list {
        let Ok((e, ship, _, pos, rot, mut vel, mut st, mut batt, mut mass, crew, allow)) =
            q.get_mut(ue)
        else {
            continue;
        };
        if crew.current <= 0 {
            continue;
        }
        let slot = ship.player_slot;
        let s = &ship.stats;
        let f = fwd(rot);
        if st.weapon_cd > 0.0 {
            st.weapon_cd -= dt;
        }
        if st.special_cd > 0.0 {
            st.special_cd -= dt;
        }
        // `calculate`: the zoom sequence.
        let mut unzoom = false;
        if !st.zoom_active && !st.zoom_init {
            st.shift = 0;
        }
        if st.zoom_active {
            mass.0 = ULZIN_ZOOM_MASS;
            st.zoom_dir = if st.zoom_reversed { -f } else { f };
            vel.0 = st.zoom_dir * ULZIN_ZOOM_V;
            st.zoom_ms += dt_ms;
            st.shift = 3;
            if st.zoom_ms >= ULZIN_ZOOM_MS {
                unzoom = true;
            }
        } else if st.zoom_init && st.zoom_ms >= ULZIN_ACTIVATION_MS {
            st.zoom_active = true;
            st.zoom_reversed = false;
            st.zoom_init = false;
            st.zoom_ms = 0.0;
            st.zoom_dir = f;
        } else if st.zoom_init {
            st.zoom_ms += dt_ms;
            st.shift = ((st.zoom_ms / ULZIN_ACTIVATION_MS) * 3.0 + 0.5).clamp(0.0, 3.0) as u8;
        }
        if unzoom {
            // `UnZoom` (ZoomVelocityBecomesBaseVelocityDirection).
            st.zoom_active = false;
            st.zoom_init = false;
            let mut nv = st.zoom_dir * s.speed_max * VEL;
            if st.zoom_reversed {
                nv = -nv;
            }
            vel.0 = nv;
            st.shift = 0;
            st.zoom_ms = 0.0;
            st.zoom_reversed = false;
            mass.0 = s.mass;
        }
        allow_overspeed(&mut commands, e, allow, vel.0.length(), s.speed_max * VEL);
        // Weapon.
        if inputs.pressed(slot, input::INPUT_FIRE)
            && st.weapon_cd <= 0.0
            && batt.current >= s.weapon_drain
        {
            shot(
                &mut commands,
                e,
                slot,
                crate::ship::shot_sprite(&assets, &sprite_path("ulzin", "shot_a01")),
                pos.0,
                rotation_for(f),
                f * ULZIN_SHOT_V + vel.0 * ULZIN_RELATIVITY,
                1,
                ULZIN_SHOT_RANGE / ULZIN_SHOT_V,
                1,
                6.0,
            );
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate);
        }
        // Special.
        if inputs.pressed(slot, input::INPUT_SPECIAL)
            && st.special_cd <= 0.0
            && batt.current >= s.special_drain
            && !st.zoom_init
            && !st.zoom_active
        {
            st.zoom_init = true;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate);
        }
    }
}

/// Contacts read before `handle_projectile_hits` despawns the shots:
/// Ulzrak missile friction and zoom rams, and the canon impact
/// animations of the Alhordian torpedo and Gahmur plasma.
#[allow(clippy::type_complexity)]
fn b11_collisions(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut reader: MessageReader<CollisionStart>,
    projs: Query<(
        &Projectile,
        &Position,
        Has<UlzMissile>,
        Option<&AlhTorp>,
        Has<GahPlasma>,
    )>,
    mut ships: Query<
        (
            Entity,
            &Ship,
            &ShipClass,
            &mut Position,
            &Rotation,
            Option<&mut B11State>,
        ),
        Without<Projectile>,
    >,
    mut vels: Query<&mut LinearVelocity, With<Ship>>,
    rocks: Query<(&Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    planets: Query<(), With<Planet>>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let evs: Vec<(Entity, Entity)> = reader.read().map(|e| (e.collider1, e.collider2)).collect();
    if evs.is_empty() {
        return;
    }
    let mut gone: Vec<Entity> = Vec::new();
    for (c1, c2) in evs {
        for (a, b) in [(c1, c2), (c2, c1)] {
            // Our shots hitting an enemy ship.
            if let Ok((p, ppos, ulz, torp, plasma)) = projs.get(a) {
                let firer = ships.get(p.owner).map(|s| s.1.player_slot).ok();
                let Ok((_, victim, ..)) = ships.get(b) else {
                    continue;
                };
                if firer.is_none_or(|f| !crate::ship::hostile(f, victim.player_slot)) {
                    continue;
                }
                let at = ppos.0;
                if ulz {
                    // `UlzrakMissile::inflict_damage`: other->vel *= 1 - 0.35.
                    if let Ok(mut v) = vels.get_mut(b) {
                        v.0 *= 1.0 - ULZIN_FRICTION;
                    }
                    crate::ship::spawn_anim_fx(
                        &mut commands,
                        &assets,
                        "ships/ulzin/sprites/shot_b",
                        1,
                        10,
                        0.05,
                        at,
                        32.0,
                    );
                }
                if let Some(t) = torp {
                    // Explosion = the weapon sprite from the current frame on.
                    let x = ((t.age_ms / ALHDR_LIFETIME_MS).min(0.999) * 16.0) as u32;
                    crate::ship::spawn_anim_fx(
                        &mut commands,
                        &assets,
                        "ships/alhdr/sprites/shot_a",
                        x,
                        24 - x,
                        0.05,
                        at,
                        48.0,
                    );
                }
                if plasma {
                    crate::ship::spawn_anim_fx(
                        &mut commands,
                        &assets,
                        "ships/gahmo/sprites/shot_b",
                        1,
                        20,
                        0.05,
                        at,
                        80.0,
                    );
                }
                continue;
            }
            // Ulzrak zoom rams.
            let Ok((_, s, class, _, _, Some(st))) = ships.get(a) else {
                continue;
            };
            if *class != ShipClass::Ulzin || !st.zoom_active {
                continue;
            }
            let slot = s.player_slot;
            let is_planet = planets.get(b).is_ok();
            let rock = rocks.get(b).ok().map(|(p, r)| (p.0, r.radius));
            let other_ship = ships.get(b).ok().map(|o| (o.1.player_slot, o.3.0));
            if !is_planet && rock.is_none() && other_ship.is_none_or(|o| !crate::ship::hostile(o.0, slot)) {
                continue;
            }
            let Ok((_, _, _, mut pos, rot, Some(mut st))) = ships.get_mut(a) else {
                continue;
            };
            let at = pos.0;
            if is_planet {
                // `UnZoom` happens in `tick_ulzin` next tick via the counter.
                st.zoom_ms = ULZIN_ZOOM_MS;
            }
            if other_ship.is_some() {
                if let Ok((mut c, sh)) = crews.get_mut(b) {
                    hurt(&mut c, sh, ULZIN_RAM_DAMAGE);
                }
            }
            if let Some((rp, rr)) = rock {
                if !gone.contains(&b) {
                    gone.push(b);
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, rp, rr);
                    commands.entity(b).sim_despawn();
                }
            }
            st.zoom_reversed = !st.zoom_reversed;
            pos.0 += fwd(rot) * ULZIN_SKIP;
            let fx_at = other_ship.map_or(at, |o| o.1);
            crate::ship::spawn_anim_fx(
                &mut commands,
                &assets,
                "ships/ulzin/sprites/shot_c",
                1,
                10,
                0.1,
                fx_at,
                48.0,
            );
        }
    }
}

// ---------------------------------------------------------------------
// Alhordian Dreadnought
// ---------------------------------------------------------------------

const ALHDR_SHOT_V: f32 = 102.5 * VEL;
const ALHDR_LIFETIME_MS: f32 = 3000.0;
const ALHDR_DAMAGE: (f32, f32) = (1.0, 4.0);
const ALHDR_ARMOUR: (f32, f32) = (5.0, 1.0);
const ALHDR_FRICTION: (f32, f32) = (0.0, 0.00275);
/// `[Flash]` (angle °, range, damage), mirrored either side.
const ALHDR_FLASH: [(f32, f32, i32); 7] = [
    (5.0, 1.5, 1),
    (15.0, 1.25, 0),
    (25.0, 1.5, 1),
    (35.0, 0.75, 0),
    (45.0, 1.0, 1),
    (55.0, 0.25, 0),
    (65.0, 0.5, 1),
];
const ALHDR_FLASH_COLOR: u8 = 9;
const ALHDR_SWEEP_START: f32 = -185.0;
const ALHDR_SWEEP_END: f32 = -5.0;
const ALHDR_SWEEP_RANGE: (f32, f32) = (3.0 * RANGE, 8.0 * RANGE);
const ALHDR_SWEEP_MS: f32 = 1200.0;
const ALHDR_SWEEP_SUSTAIN: f32 = 125.0;
/// `DX`, `DY`.
const ALHDR_DX: f32 = -40.0;
const ALHDR_DY: f32 = -34.0;

/// Fire (8 battery, 300 ms; not while special is held): a torpedo that
/// grows from 1 to 4 damage while its armour falls from 5 to 1 and drag
/// builds up over its 3 s life, plus a flash of 14 short lasers fanned
/// ±5..65° off the nose (alternate ones deal 1). Special (held, 1
/// battery per 50 ms): the two rear emitters sweep a laser each from
/// astern round the sides to the bow (±185..5° over 1.2 s, 120..320
/// long, every laser 1 damage for 125 ms); fire reverses the sweep, and
/// the sweep position is kept between uses.
#[allow(clippy::type_complexity)]
fn tick_alhdr(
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
        &mut B11State,
        &mut Battery,
        &Crew,
    )>,
    mut torps: Query<(
        &mut AlhTorp,
        &mut Projectile,
        &mut LinearVelocity,
        &mut ShotArmour,
    )>,
) {
    let dt = time.delta_secs();
    let dt_ms = dt * 1000.0;
    // Torpedoes (`AlhordianTorpedo::calculate`).
    for (mut t, mut p, mut v, mut a) in &mut torps {
        t.age_ms += dt_ms;
        let mut fd = t.age_ms / ALHDR_LIFETIME_MS;
        let friction = ALHDR_FRICTION.0 * (1.0 - fd) + ALHDR_FRICTION.1 * fd;
        if fd >= 0.999 {
            fd = 0.999;
            p.lifetime = 0.0;
        }
        let dmg = (1.0 - fd) * ALHDR_DAMAGE.0 + fd * ALHDR_DAMAGE.1;
        let arm = (1.0 - fd) * ALHDR_ARMOUR.0 + fd * ALHDR_ARMOUR.1;
        p.damage = dmg.round() as i32;
        // Armour is reset every frame: only a hit of at least `arm` kills.
        a.0 = arm.ceil() as i32;
        t.v *= 1.0 - friction * dt_ms;
        v.0 = t.dir * t.v;
    }
    let mut list: Vec<(usize, Entity)> = q
        .iter()
        .filter(|x| *x.2 == ShipClass::Alhdr)
        .map(|x| (x.1.player_slot, x.0))
        .collect();
    list.sort_by_key(|x| (x.0, x.1.to_bits()));
    for (_, ae) in list {
        let Ok((e, ship, _, pos, rot, mut st, mut batt, crew)) = q.get_mut(ae) else {
            continue;
        };
        if crew.current <= 0 {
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
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        if batt.current < 1 || !special {
            st.sweep_on = false;
        }
        let f = fwd(rot);
        // Weapon.
        if fire && !special && st.weapon_cd <= 0.0 && batt.current >= s.weapon_drain {
            let at = local(pos.0, rot, Vec2::new(0.0, 100.0 * 0.4));
            let (sprite, anim) = crate::ship::anim_shot(
                &assets,
                "ships/alhdr/sprites/shot_a",
                0,
                16,
                ALHDR_LIFETIME_MS / 16000.0,
                true,
            );
            // Relativity: the torpedo is built with 0.0 (not the ini 0.5).
            let te = shot(
                &mut commands,
                e,
                slot,
                sprite,
                at,
                Rotation::IDENTITY,
                f * ALHDR_SHOT_V,
                1,
                1e6,
                5,
                10.0,
            );
            commands.entity(te).insert((
                anim,
                crate::ship::ShotUpright,
                AlhTorp {
                    age_ms: 0.0,
                    v: ALHDR_SHOT_V,
                    dir: f,
                },
            ));
            // `weapon_flash`: world-fixed angles, from the nose.
            let fa = facing(rot);
            for (ang, range, dmg) in ALHDR_FLASH {
                for sgn in [1.0, -1.0] {
                    laser(
                        &mut commands,
                        e,
                        slot,
                        Vec2::new(0.0, 100.0 * 0.5),
                        fa + sgn * ang.to_radians(),
                        false,
                        range * RANGE,
                        dmg,
                        50.0,
                        ALHDR_FLASH_COLOR,
                    );
                }
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate);
        }
        // Special (`activate_special` → `calculate_laser_sweep`).
        if special && st.special_cd <= 0.0 && batt.current >= s.special_drain {
            st.sweep_on = true;
            st.sweep_ms = st.sweep_ms.clamp(0.0, ALHDR_SWEEP_MS);
            let fd = st.sweep_ms / ALHDR_SWEEP_MS;
            let ang = (ALHDR_SWEEP_START * (1.0 - fd) + ALHDR_SWEEP_END * fd).to_radians();
            let len = ALHDR_SWEEP_RANGE.0 * (1.0 - fd) + ALHDR_SWEEP_RANGE.1 * fd;
            st.laser_angle = ang;
            // rotate(rP2, π/2) = (-DY.., ..): left-rear emitter at TW
            // relative angle `ang`; its mirror on the right at `-ang`.
            laser(
                &mut commands,
                e,
                slot,
                Vec2::new(ALHDR_DY, ALHDR_DX),
                -ang,
                true,
                len,
                1,
                ALHDR_SWEEP_SUSTAIN,
                9,
            );
            laser(
                &mut commands,
                e,
                slot,
                Vec2::new(-ALHDR_DY, ALHDR_DX),
                ang,
                true,
                len,
                1,
                ALHDR_SWEEP_SUSTAIN,
                9,
            );
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate);
        }
        // After `Ship::calculate`: the sweep advances; fire reverses it.
        if st.sweep_on {
            st.sweep_ms += st.laser_dir as f32 * dt_ms;
            if st.dir_change_ms > 0.0 {
                st.dir_change_ms -= dt_ms;
            }
            if fire && st.dir_change_ms <= 0.0 {
                st.laser_dir = -st.laser_dir;
                st.dir_change_ms = 250.0;
            }
        }
    }
}

// ---------------------------------------------------------------------
// Gahmur Monitor
// ---------------------------------------------------------------------

const GAHMO_WEAPON_DRAIN_S: f32 = 10.0;
const GAHMO_SPECIAL_INITIAL: f32 = 4.0;
const GAHMO_SPECIAL_DRAIN_S: f32 = 4.0;
const GAHMO_SPECIAL_LOCKED_S: f32 = 1.0;
const GAHMO_MIN_BATT: f32 = 2.5;
const GAHMO_MIN_CHARGE: f32 = 200.0;
const GAHMO_MAX_CHARGE: f32 = 2000.0;
const GAHMO_RANGE: (f32, f32) = (10.0 * RANGE, 85.0 * RANGE);
const GAHMO_V: (f32, f32) = (25.0 * VEL, 65.0 * VEL);
const GAHMO_DAMAGE: (f32, f32) = (3.0, 16.0);
const GAHMO_BEAM_RANGE: (f32, f32) = (5.0 * RANGE, 40.0 * RANGE);
const GAHMO_BEAM_DAMAGE: (f32, f32) = (1.0, 5.0);
const GAHMO_BEAM_DIV: (f32, f32) = (-3.6, -1.0);
const GAHMO_HOMING: f32 = 1.5;
const GAHMO_VULNERABILITY: f32 = 0.75;
const GAHMO_POWER_MUL: f32 = 5.0;
const GAHMO_DECAY_MUL: f32 = 25.0;
const GAHMO_MAX_ENERGY: f32 = 25.0;
const GAHMO_INITIAL_ENERGY: f32 = 5.0;
const GAHMO_MAX_LENGTH: f32 = 25.0 * RANGE;
const GAHMO_COUPLING: f32 = 0.05;
const GAHMO_SIZE: f32 = 130.0;
/// Plasma armour: hits come off its range instead (`handle_damage`).
const GAHMO_PLASMA_ARMOUR: i32 = 1000;
/// TW planet mass (mcbodies.cpp).
const TW_PLANET_MASS: f32 = 9_999_999.0;

#[derive(Clone, Copy, PartialEq)]
enum TKind {
    Ship,
    Rock,
    Planet,
}

/// Fire (hold): charge, 10 battery/s (needs > 2.5 to start; recharge
/// frozen), up to 2 s; release after 200 ms launches a homing plasma
/// aimed at the nearest enemy (3..16 damage, 10..85 range, 25..65 by
/// charge) whose damage falls off with distance flown and whose range
/// shrinks when hit. An empty battery (or a full charge) fires by
/// itself. Releasing with special held instead fires two converging
/// lasers (1..5 damage, 5..40 range). Special (press, 4 battery):
/// toggle a tractor beam that grows 5 px... per second of power (4/s,
/// 1/s once locked), locks onto the first ship, rock or planet it
/// touches and couples their velocities; off, it decays.
#[allow(clippy::type_complexity)]
fn tick_gahmo(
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
            &mut B11State,
            &mut Battery,
            &mut RechargeTimer,
            &Crew,
        )>,
        Query<&mut LinearVelocity, With<Ship>>,
        Query<(&mut LinearVelocity, &Mass), (With<Asteroid>, Without<Ship>)>,
    )>,
    mut plasmas: Query<
        (
            &mut GahPlasma,
            &mut Projectile,
            &Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut ShotArmour,
        ),
        (Without<Ship>, Without<Asteroid>),
    >,
    rocks: RockQ,
    planets: PlanetQ,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    // Plasma (`GahmurPlasma::calculate`).
    for (mut g, mut p, ppos, mut prot, mut pv, mut parm) in &mut plasmas {
        // Hits taken come off the range (VulnerabilityFactor 0.75).
        let lost = GAHMO_PLASMA_ARMOUR - parm.0;
        if lost != 0 {
            parm.0 = GAHMO_PLASMA_ARMOUR;
            if lost > 0 && g.max_damage > 0 {
                g.d += lost as f32 * GAHMO_VULNERABILITY / g.max_damage as f32 * g.range;
            }
        }
        if let Some(t) = g.target.and_then(|te| ships.iter().find(|s| s.e == te)) {
            if !t.invisible {
                let want = md(ppos.0, t.pos).to_angle();
                let (mut a, mut ts) = (g.angle, g.turn_step);
                home(&mut a, &mut ts, want, turning(GAHMO_HOMING), dt);
                g.angle = a;
                g.turn_step = ts;
            }
        }
        g.d += g.v * dt;
        if g.d >= g.range {
            p.lifetime = 0.0;
        }
        let dmg = g.max_damage - ((g.d / g.range).clamp(0.0, 1.0) * g.max_damage as f32) as i32;
        p.damage = dmg.max(0);
        g.level = (dmg as f32 + 0.5).clamp(0.0, 14.0) as u8;
        pv.0 = unit(g.angle) * g.v;
        *prot = rotation_for(unit(g.angle));
    }
    let rock_l = rock_list(&rocks);
    let planet_l = planet_list(&planets);
    // Velocity changes for tractored bodies: (target, kind, new velocity).
    let mut couple: Vec<(Entity, TKind, Vec2)> = Vec::new();
    let mut rock_v: Vec<(Entity, Vec2, f32)> = {
        let rq = set.p3();
        let mut v: Vec<(Entity, Vec2, f32)> = rock_l
            .iter()
            .map(|r| {
                (
                    r.0,
                    rq.get(r.0).map_or(Vec2::ZERO, |x| x.0.0),
                    rq.get(r.0).map_or(15.0, |x| x.1.0),
                )
            })
            .collect();
        v.sort_by_key(|x| x.0.to_bits());
        v
    };
    let mut ship_v: Vec<(Entity, Vec2)> = ships.iter().map(|s| (s.e, s.vel)).collect();
    {
        let mut q = set.p1();
        for info in &ships {
            let Ok((e, ship, class, pos, rot, mut vel, mut st, mut batt, mut timer, crew)) =
                q.get_mut(info.e)
            else {
                continue;
            };
            if *class != ShipClass::Gahmo || crew.current <= 0 {
                continue;
            }
            let slot = ship.player_slot;
            let fire = inputs.pressed(slot, input::INPUT_FIRE);
            let special = inputs.pressed(slot, input::INPUT_SPECIAL);
            let frames = tw_frames(&mut st.acc, dt);
            st.t_line = None;
            for _ in 0..frames {
                let mut st_v = vel.0;
                let eff = |b: &Battery, debt: f32| b.current as f32 - debt;
                // Special press: toggle the tractor (BeamEnabled = 1, so
                // not while fire is held).
                if !fire
                    && special
                    && !st.last_special
                    && (eff(&batt, st.batt_debt) >= GAHMO_SPECIAL_INITIAL || st.tractoring)
                {
                    st.tractoring = !st.tractoring;
                    if st.tractoring {
                        let mut debt = st.batt_debt;
                        drain(&mut batt, &mut debt, GAHMO_SPECIAL_INITIAL);
                        st.batt_debt = debt;
                        st.power = GAHMO_INITIAL_ENERGY;
                        st.t_angle = facing(rot);
                    }
                }
                if fire && !st.last_fire && eff(&batt, st.batt_debt) > GAHMO_MIN_BATT {
                    st.charging = true;
                    if !st.too_early {
                        st.charge_ms = 0.0;
                    }
                }
                let (mut launch, mut beam) = (false, false);
                if (!fire && st.last_fire) || st.too_early {
                    if st.charge_ms >= GAHMO_MIN_CHARGE && st.charging {
                        st.charging = false;
                        st.too_early = false;
                        if special {
                            beam = true;
                        } else {
                            launch = true;
                        }
                    } else if st.charging {
                        st.too_early = true;
                    }
                }
                if st.charging {
                    let need = GAHMO_WEAPON_DRAIN_S / 1000.0 * TW_FRAME_MS;
                    if eff(&batt, st.batt_debt) > need && st.charge_ms < GAHMO_MAX_CHARGE {
                        st.charge_ms += TW_FRAME_MS;
                        let mut debt = st.batt_debt;
                        drain(&mut batt, &mut debt, need);
                        st.batt_debt = debt;
                    } else {
                        if !fire {
                            st.charging = false;
                            st.too_early = false;
                        }
                        // AlwaysFireOnEmptyBattery.
                        st.charging = false;
                        st.too_early = false;
                        if special {
                            beam = true;
                            launch = false;
                        } else {
                            launch = true;
                            beam = false;
                        }
                    }
                }
                st.charge_ms = st.charge_ms.min(GAHMO_MAX_CHARGE);
                if launch || beam {
                    if st.charge_ms >= GAHMO_MIN_CHARGE {
                        let fd = ((st.charge_ms - GAHMO_MIN_CHARGE)
                            / (GAHMO_MAX_CHARGE - GAHMO_MIN_CHARGE))
                            .clamp(0.0, 1.0);
                        if launch {
                            // `LaunchPlasma`.
                            let dmg = (1.0 - fd) * GAHMO_DAMAGE.0 + fd * GAHMO_DAMAGE.1;
                            let range = (1.0 - fd) * GAHMO_RANGE.0 + fd * GAHMO_RANGE.1;
                            let v = (1.0 - fd) * GAHMO_V.0 + fd * GAHMO_V.1;
                            let target = ships
                                .iter()
                                .filter(|t| crate::ship::hostile(t.slot, slot) && !t.invisible)
                                .min_by(|a, b| {
                                    md(pos.0, a.pos)
                                        .length()
                                        .total_cmp(&md(pos.0, b.pos).length())
                                        .then(a.slot.cmp(&b.slot))
                                })
                                .map(|t| (t.e, t.pos));
                            let fa = facing(rot);
                            let ta = match target {
                                Some((_, tp)) => md(pos.0, tp).to_angle(),
                                None => {
                                    let a = fa - st.default_angle;
                                    st.default_angle = -st.default_angle;
                                    a
                                }
                            };
                            // TW: rta = angle - ta (clockwise): the target
                            // is to the right when it's over π.
                            let r = wrap_pi(fa - ta); // TW `ta - angle`
                            let rta = (-r).rem_euclid(TAU);
                            let sv = if rta > PI {
                                0.24 * GAHMO_SIZE
                            } else {
                                -0.24 * GAHMO_SIZE
                            };
                            let tv = Vec2::new(r.sin(), r.cos()) * 0.20 * GAHMO_SIZE;
                            let at = local(pos.0, rot, Vec2::new(sv, 0.0) + tv);
                            let max_damage = dmg.round() as i32;
                            let level = (max_damage as f32 + 0.5).clamp(0.0, 14.0) as u8;
                            let pe = shot(
                                &mut commands,
                                e,
                                slot,
                                crate::ship::shot_sprite(
                                    &assets,
                                    &sprite_path("gahmo", &format!("shot_a{:02}", level + 1)),
                                ),
                                at,
                                rotation_for(unit(ta)),
                                unit(ta) * v,
                                max_damage,
                                1e6,
                                GAHMO_PLASMA_ARMOUR,
                                10.0,
                            );
                            commands.entity(pe).insert(GahPlasma {
                                target: target.map(|t| t.0),
                                angle: ta,
                                turn_step: 0.0,
                                v,
                                d: 0.0,
                                range,
                                max_damage,
                                level,
                            });
                        } else {
                            // `BeamPlasma`: two lasers converging ahead.
                            let dmg = ((1.0 - fd) * GAHMO_BEAM_DAMAGE.0 + fd * GAHMO_BEAM_DAMAGE.1)
                                .round() as i32;
                            let range = (1.0 - fd) * GAHMO_BEAM_RANGE.0 + fd * GAHMO_BEAM_RANGE.1;
                            let div = ((1.0 - fd) * GAHMO_BEAM_DIV.0 + fd * GAHMO_BEAM_DIV.1)
                                .to_radians();
                            let (x, y) = (GAHMO_SIZE * 0.27, GAHMO_SIZE * 0.13);
                            laser(
                                &mut commands,
                                e,
                                slot,
                                Vec2::new(x, y),
                                -div,
                                true,
                                range,
                                dmg,
                                100.0,
                                5,
                            );
                            laser(
                                &mut commands,
                                e,
                                slot,
                                Vec2::new(-x, y),
                                div,
                                true,
                                range,
                                dmg,
                                100.0,
                                5,
                            );
                        }
                    }
                    st.charging = false;
                    st.charge_ms = 0.0;
                }
                if !st.charging {
                    st.charge_ms = 0.0;
                }
                // StopsDynamo (weapon and special).
                if st.charging || st.tractoring {
                    hold_recharge(&mut timer, ship);
                }
                // `PowerTractor` / `DecayTractor`.
                if st.tractoring {
                    let energy = if st.t_target.is_some() {
                        st.lock_ms += TW_FRAME_MS;
                        GAHMO_SPECIAL_LOCKED_S / 1000.0 * TW_FRAME_MS
                    } else {
                        st.lock_ms = 0.0;
                        GAHMO_SPECIAL_DRAIN_S / 1000.0 * TW_FRAME_MS
                    };
                    if eff(&batt, st.batt_debt) > energy {
                        st.power += GAHMO_POWER_MUL / 1000.0 * TW_FRAME_MS;
                        let mut debt = st.batt_debt;
                        drain(&mut batt, &mut debt, energy);
                        st.batt_debt = debt;
                    } else {
                        st.tractoring = false;
                    }
                    st.power = st.power.min(GAHMO_MAX_ENERGY);
                } else {
                    st.power -= GAHMO_DECAY_MUL / 1000.0 * TW_FRAME_MS;
                    if st.power < 0.0 {
                        st.lock_ms = 0.0;
                        st.power = 0.0;
                        st.t_old = None;
                        st.t_target = None;
                        st.t_angle = 0.0;
                        st.tractoring = false;
                    }
                }
                // `CalculateTractor`.
                let src = pos.0 + fwd(rot) * GAHMO_SIZE * 0.3;
                let target_pos = |te: Entity| -> Option<(Vec2, TKind)> {
                    if let Some(t) = ships.iter().find(|s| s.e == te) {
                        return Some((t.pos, TKind::Ship));
                    }
                    if let Some(r) = rock_l.iter().find(|r| r.0 == te) {
                        return Some((r.1, TKind::Rock));
                    }
                    None
                };
                if st
                    .t_target
                    .is_some_and(|te| target_pos(te).is_none() && te != Entity::PLACEHOLDER)
                {
                    st.t_target = None;
                }
                if st.power >= 0.0001 {
                    let length = (RANGE * st.power).min(GAHMO_MAX_LENGTH);
                    let (ang, color, locked) = if let Some(te) = st.t_target {
                        // A planet lock is kept as PLACEHOLDER + its angle.
                        let tp = if te == Entity::PLACEHOLDER {
                            None
                        } else {
                            target_pos(te).map(|x| x.0)
                        };
                        if let Some(tp) = tp {
                            st.t_angle = md(src, tp).to_angle();
                            if md(src, tp).length() > length + 0.5 * RANGE {
                                st.t_target = None;
                            }
                        }
                        (st.t_angle, 6 + st.tractoring as u8, true)
                    } else {
                        st.t_angle = facing(rot);
                        if st.t_old.is_some() {
                            st.tractoring = false;
                        }
                        (st.t_angle, 9 + st.tractoring as u8, false)
                    };
                    st.t_old = st.t_target;
                    if locked {
                        st.t_sprite = (st.t_sprite + 1) % 6;
                    }
                    // The tractor line (`GahmurTractor`) stops on the
                    // first ship, rock or planet and locks onto it.
                    let dir = unit(ang);
                    let mut best: Option<(f32, Entity, TKind)> = None;
                    for t in ships.iter().filter(|t| t.e != e) {
                        if let Some(d) = ray_circle(src, dir, length, t.pos, t.radius) {
                            if best.is_none_or(|b| d < b.0) {
                                best = Some((d, t.e, TKind::Ship));
                            }
                        }
                    }
                    for r in rock_l.iter() {
                        if let Some(d) = ray_circle(src, dir, length, r.1, r.2) {
                            if best.is_none_or(|b| d < b.0) {
                                best = Some((d, r.0, TKind::Rock));
                            }
                        }
                    }
                    for (pp, pr) in planet_l.iter() {
                        if let Some(d) = ray_circle(src, dir, length, *pp, *pr) {
                            if best.is_none_or(|b| d < b.0) {
                                best = Some((d, Entity::PLACEHOLDER, TKind::Planet));
                            }
                        }
                    }
                    let len = best.map_or(length, |b| b.0);
                    if let Some((_, he, _)) = best {
                        let dist_of = |te: Entity| {
                            if te == Entity::PLACEHOLDER {
                                len
                            } else {
                                target_pos(te).map_or(f32::MAX, |x| md(pos.0, x.0).length())
                            }
                        };
                        match st.t_target {
                            None => st.t_target = Some(he),
                            Some(cur) => {
                                if dist_of(cur) > dist_of(he) {
                                    st.t_target = Some(he);
                                }
                            }
                        }
                    }
                    st.t_line = Some((src, src + dir * len, color, locked));
                }
                // `CalculateTractorEffect`: momentum coupling.
                if let Some(te) = st.t_target {
                    let vt = (GAHMO_COUPLING * TW_FRAME_MS) / (1.0 + GAHMO_COUPLING * TW_FRAME_MS);
                    let m = ship.stats.mass;
                    let (tv, tm, kind) = if te == Entity::PLACEHOLDER {
                        (Vec2::ZERO, TW_PLANET_MASS, TKind::Planet)
                    } else if let Some(sv) = ship_v.iter().find(|x| x.0 == te) {
                        let tm = ships.iter().find(|s| s.e == te).map_or(1.0, |s| s.mass);
                        (sv.1, tm, TKind::Ship)
                    } else if let Some(rv) = rock_v.iter().find(|x| x.0 == te) {
                        (rv.1, rv.2, TKind::Rock)
                    } else {
                        (Vec2::ZERO, 0.0, TKind::Planet)
                    };
                    if tm > 0.01 {
                        let tmv = (st_v * m + tv * tm) / (m + tm);
                        st_v = st_v * (1.0 - vt) + tmv * vt;
                        let ntv = tv * (1.0 - vt) + tmv * vt;
                        match kind {
                            TKind::Ship => {
                                if let Some(x) = ship_v.iter_mut().find(|x| x.0 == te) {
                                    x.1 = ntv;
                                }
                                couple.retain(|c| c.0 != te);
                                couple.push((te, kind, ntv));
                            }
                            TKind::Rock => {
                                if let Some(x) = rock_v.iter_mut().find(|x| x.0 == te) {
                                    x.1 = ntv;
                                }
                                couple.retain(|c| c.0 != te);
                                couple.push((te, kind, ntv));
                            }
                            TKind::Planet => {}
                        }
                    }
                }
                vel.0 = st_v;
                if let Some(x) = ship_v.iter_mut().find(|x| x.0 == e) {
                    x.1 = st_v;
                }
                st.last_special = special;
                st.last_fire = fire;
            }
        }
    }
    if !couple.is_empty() {
        {
            let mut vq = set.p2();
            for (te, kind, v) in couple.iter() {
                if *kind == TKind::Ship {
                    if let Ok(mut tv) = vq.get_mut(*te) {
                        tv.0 = *v;
                    }
                }
            }
        }
        let mut rq = set.p3();
        for (te, kind, v) in couple.iter() {
            if *kind == TKind::Rock {
                if let Ok((mut tv, _)) = rq.get_mut(*te) {
                    tv.0 = *v;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Hydrovar Cruiser
// ---------------------------------------------------------------------

/// `[Weapon]` beams: (offset x, y, TW angle °, range, damage, frames ms).
const HYDCR_BEAMS: [(f32, f32, f32, f32, f32, f32); 5] = [
    (0.0, 36.0, 0.0, 12.0, 12.0, 1250.0),
    (3.0, 36.0, -0.53, 8.0, 10.0, 1100.0),
    (-3.0, 36.0, 0.53, 8.0, 10.0, 1100.0),
    (6.0, 38.0, -1.6, 4.0, 8.0, 950.0),
    (-6.0, 38.0, 1.6, 4.0, 8.0, 950.0),
];
const HYDCR_BEAM_COLOR: u8 = 15;
const HYDCR_RANGE_ATT: f32 = 0.5;
const HYDCR_TIME_ATT: f32 = 0.16;
const HYDCR_LASER_DAMAGE: i32 = 1;
const HYDCR_LASER_COLOR: u8 = 14;
const HYDCR_LASER_RANGE: f32 = 3.0 * RANGE;
const HYDCR_LASER_MS: f32 = 50.0;
const HYDCR_FIGHTER_V: f32 = 36.0 * VEL;
const HYDCR_FIGHTER_ARMOUR: i32 = 3;
const HYDCR_TRACKING_RANGE: f32 = 15.0 * RANGE;
const HYDCR_TRACKING_ARC: f32 = 240.0;
const HYDCR_ARC_DEFENSE: f32 = 15.0;
const HYDCR_ARC_OFFENSE: f32 = 45.0;
const HYDCR_TURN: f32 = 1.5;
const HYDCR_MAX_FIGHTERS: usize = 8;
const HYDCR_ORPHAN_MS: f32 = 60000.0;
const HYDCR_FUEL_FULL: f32 = 60000.0;
const HYDCR_FUEL_CRITICAL: f32 = 10000.0;
const HYDCR_SHOTS: i32 = 8;
const HYDCR_SHOT_FUEL: f32 = (HYDCR_FUEL_FULL - HYDCR_FUEL_CRITICAL) / HYDCR_SHOTS as f32;
const HYDCR_CREW_COST: i32 = 1;
const HYDCR_SEARCH_MS: f32 = 200.0;
const HYDCR_FIGHTER_R: f32 = 9.0;

/// Fire (12 battery, 2.55 s): five nearly parallel beams (0, ±0.53°,
/// ±1.6°; 480 / 320 / 160 long) that burn for 1.25 / 1.1 / 0.95 s,
/// 12 / 10 / 8 damage each in total at point blank, weaker with distance
/// and as they fade. Special (8 battery, 550 ms, 1 crew): launch an
/// escort fighter (max 8 out) that hunts enemy ships and shots within
/// 600, fires 8 short lasers (1 damage, 120) with a U-turn after each,
/// then flies home and returns its crew; it bounces off ships and rocks,
/// runs out of fuel after 60 s, and dies 60 s after its carrier.
#[allow(clippy::type_complexity)]
fn tick_hydcr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    mut set: ParamSet<(
        InfoQ,
        Query<(
            Entity,
            &Ship,
            &ShipClass,
            &Position,
            &Rotation,
            &mut B11State,
            &mut Battery,
        )>,
    )>,
    mut fighters: Query<
        (
            Entity,
            &mut HydFighter,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            Has<TwlDestroyed>,
        ),
        (
            Without<Ship>,
            Without<Projectile>,
            Without<Asteroid>,
            Without<Planet>,
        ),
    >,
    hittables: Query<
        (Entity, &TwlHittable, &Position),
        (Without<TwlDestroyed>, Without<HydFighter>, Without<Ship>),
    >,
    shots: ShotQ,
    rocks: RockQ,
    planets: PlanetQ,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let dt_ms = dt * 1000.0;
    let ships = gather(&set.p0());
    // Fighters out per carrier.
    let mut out: Vec<(Entity, usize)> = Vec::new();
    for (_, f, .., destroyed) in fighters.iter() {
        if destroyed {
            continue;
        }
        if let Some(o) = f.owner {
            match out.iter_mut().find(|x| x.0 == o) {
                Some(x) => x.1 += 1,
                None => out.push((o, 1)),
            }
        }
    }
    {
        let mut q = set.p1();
        for info in &ships {
            let Ok((e, ship, class, pos, rot, mut st, mut batt)) = q.get_mut(info.e) else {
                continue;
            };
            if *class != ShipClass::Hydcr || ship_dead(&crews, e) {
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
            if inputs.pressed(slot, input::INPUT_FIRE)
                && st.weapon_cd <= 0.0
                && batt.current >= s.weapon_drain
            {
                for (x, y, ang, range, dmg, frames) in HYDCR_BEAMS {
                    commands.spawn((
                        Transform::default(),
                        B11Laser {
                            src: e,
                            slot,
                            off: Vec2::new(x, y),
                            rel: -ang.to_radians(),
                            sync: true,
                            range: range * RANGE,
                            damage: 1,
                            age_ms: 0.0,
                            frames_ms: frames,
                            hit: false,
                            len: range * RANGE,
                            a: Vec2::ZERO,
                            b: Vec2::ZERO,
                            color: HYDCR_BEAM_COLOR,
                            fade: 1.0,
                            beam: Some((dmg / frames, HYDCR_RANGE_ATT, HYDCR_TIME_ATT, 0.0)),
                        },
                    ));
                }
                batt.current -= s.weapon_drain;
                st.weapon_cd += frames_s(s.weapon_rate);
            }
            let n_out = out.iter().find(|x| x.0 == e).map_or(0, |x| x.1);
            let crew_now = crews.get(e).map_or(0, |(c, _)| c.current);
            if inputs.pressed(slot, input::INPUT_SPECIAL)
                && st.special_cd <= 0.0
                && batt.current >= s.special_drain
                && n_out < HYDCR_MAX_FIGHTERS
                && crew_now > HYDCR_CREW_COST
            {
                if let Ok((mut c, _)) = crews.get_mut(e) {
                    c.current -= HYDCR_CREW_COST;
                }
                let a = facing(rot);
                let (sprite, frames) = crate::ship::rot_shot_from(
                    (0..64)
                        .map(|i| assets.load(sprite_path("hydcr", &format!("shot_c_{i:04}"))))
                        .collect(),
                );
                let fe = body(
                    &mut commands,
                    sprite,
                    pos.0,
                    rotation_for(unit(a)),
                    unit(a) * HYDCR_FIGHTER_V,
                    0.45,
                );
                let mut h = TwlHittable::shot(slot, HYDCR_FIGHTER_R, HYDCR_FIGHTER_ARMOUR, 1);
                h.despawn = false;
                commands.entity(fe).insert((
                    frames,
                    h,
                    HydFighter {
                        owner: Some(e),
                        slot,
                        angle: a,
                        turn_step: 0.0,
                        target: Some(e),
                        has_enemy: false,
                        shots: HYDCR_SHOTS,
                        fuel_ms: HYDCR_FUEL_FULL,
                        orphan_ms: -HYDCR_ORPHAN_MS,
                        retreat_ms: 0.0,
                        search_ms: 0.0,
                    },
                ));
                if let Some(x) = out.iter_mut().find(|x| x.0 == e) {
                    x.1 += 1;
                } else {
                    out.push((e, 1));
                }
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate);
            }
        }
    }
    if fighters.is_empty() {
        return;
    }
    // Things a fighter can hunt: enemy ships, shots and objects that
    // lasers can hit. (entity, pos, slot, is_shot)
    let mut prey: Vec<(Entity, Vec2, usize, bool)> = Vec::new();
    for s in ships.iter().filter(|s| !s.invisible) {
        prey.push((s.e, s.pos, s.slot, false));
    }
    for s in shot_list(&shots, &ships) {
        if s.slot != usize::MAX {
            prey.push((s.e, s.pos, s.slot, true));
        }
    }
    let mut hits: Vec<(Entity, Vec2, usize)> =
        hittables.iter().map(|(e, h, p)| (e, p.0, h.slot)).collect();
    hits.sort_by_key(|x| x.0.to_bits());
    for (e, p, s) in hits {
        prey.push((e, p, s, false));
    }
    let fpos: Vec<(Entity, Vec2, usize)> = {
        let mut v: Vec<(Entity, Vec2, usize)> = fighters
            .iter()
            .map(|(e, f, p, ..)| (e, p.0, f.slot))
            .collect();
        v.sort_by_key(|x| x.0.to_bits());
        v
    };
    for (e, p, s) in fpos.iter() {
        prey.push((*e, *p, *s, false));
    }
    let rock_l = rock_list(&rocks);
    let planet_l = planet_list(&planets);
    let mut order: Vec<Entity> = fpos.iter().map(|x| x.0).collect();
    order.sort_by_key(|e| e.to_bits());
    for fe in order {
        let Ok((_, mut f, mut fp, mut fr, mut fv, destroyed)) = fighters.get_mut(fe) else {
            continue;
        };
        if destroyed {
            // Shot down: canon explosion (spriteSpecialExplosion).
            crate::ship::spawn_anim_fx(
                &mut commands,
                &assets,
                "ships/hydcr/sprites/shot_d_00",
                0,
                20,
                0.05,
                fp.0,
                70.0,
            );
            commands.entity(fe).sim_despawn();
            continue;
        }
        let at = fp.0;
        let mut rng = rand.keyed(salt("tick_hydcr_fighter"), pos_key(at));
        let mut die = false;
        let mut done = false;
        let owner_info = f
            .owner
            .and_then(|o| ships.iter().find(|s| s.e == o).copied())
            .filter(|o| !ship_dead(&crews, o.e));
        if f.owner.is_some() && owner_info.is_none() {
            // Orphaned: the 60 s countdown starts.
            f.owner = None;
            f.orphan_ms = -f.orphan_ms;
        }
        // Home with no shots left: give the crew back.
        if let Some(o) = owner_info {
            if md(at, o.pos).length() < 0.5 * RANGE && f.shots < 1 {
                if let Ok((mut c, _)) = crews.get_mut(o.e) {
                    c.current = (c.current + HYDCR_CREW_COST).min(c.max);
                }
                commands.entity(fe).sim_despawn();
                continue;
            }
        }
        if f.orphan_ms > 0.0 {
            f.orphan_ms -= dt_ms;
            if f.orphan_ms <= 0.0 {
                die = true;
            }
        }
        if !die && f.fuel_ms > 0.0 {
            f.fuel_ms -= dt_ms;
            if f.fuel_ms <= 0.0 {
                die = true;
            } else if f.owner.is_some() && f.fuel_ms < HYDCR_FUEL_CRITICAL + HYDCR_SHOT_FUEL {
                f.shots = 0;
            }
        }
        if die {
            commands.entity(fe).sim_despawn();
            continue;
        }
        if f.retreat_ms > 0.0 {
            f.retreat_ms -= dt_ms;
            done = true;
        }
        // Keep clear of planets.
        if !done {
            if let Some((pp, pr)) = planet_l
                .iter()
                .find(|(pp, pr)| md(at, *pp).length() < pr * 2.0 * 2.2)
            {
                let _ = pr;
                f.angle = md(*pp, at).to_angle();
                f.turn_step = 0.0;
                f.retreat_ms = rng.i32(0..=199) as f32 + 75.0;
                done = true;
            }
        }
        if !done {
            // `HomingMissile::calculate` towards the target.
            if let Some(tp) = f
                .target
                .and_then(|t| prey.iter().find(|p| p.0 == t))
                .map(|p| p.1)
            {
                let want = md(at, tp).to_angle();
                let (mut a, mut ts) = (f.angle, f.turn_step);
                home(&mut a, &mut ts, want, turning(HYDCR_TURN), dt);
                f.angle = a;
                f.turn_step = ts;
            }
            // `searchForTarget` every 200 ms.
            if f.search_ms <= 0.0 {
                if f.owner.is_some() {
                    f.target = f.owner;
                }
                if f.shots >= 1 {
                    let mut dist = f32::MAX;
                    let my_slot = f.slot;
                    for p in prey.iter().filter(|p| crate::ship::hostile(p.2, my_slot) && p.0 != fe) {
                        let d = md(at, p.1).length();
                        if d > HYDCR_TRACKING_RANGE {
                            continue;
                        }
                        // `getTarget`: within the tracking arc.
                        let diff = (md(at, p.1).to_angle() - f.angle).rem_euclid(TAU);
                        let half = HYDCR_TRACKING_ARC.to_radians() / 2.0;
                        if diff > half && diff < TAU - half {
                            continue;
                        }
                        if d < dist {
                            dist = d;
                            f.target = Some(p.0);
                            f.has_enemy = true;
                        }
                    }
                }
                while f.search_ms <= 0.0 {
                    f.search_ms += HYDCR_SEARCH_MS;
                }
            } else {
                f.search_ms -= dt_ms;
            }
            let tgt = f
                .target
                .and_then(|t| prey.iter().find(|p| p.0 == t).copied());
            if tgt.is_none() || f.target == f.owner {
                f.has_enemy = false;
            }
            // `tryToFire`.
            let fuel_ok = !(f.fuel_ms > 0.0 && f.fuel_ms < HYDCR_FUEL_CRITICAL + HYDCR_SHOT_FUEL);
            if let (true, true, Some(t)) = (fuel_ok, f.has_enemy, tgt) {
                let to = md(at, t.1);
                let dif = wrap_pi(to.to_angle() - f.angle).abs();
                let arc = if t.3 {
                    HYDCR_ARC_DEFENSE
                } else {
                    HYDCR_ARC_OFFENSE
                }
                .to_radians();
                if to.length() <= HYDCR_LASER_RANGE * 0.975 && dif <= arc / 2.0 && f.shots > 0 {
                    laser(
                        &mut commands,
                        fe,
                        f.slot,
                        Vec2::ZERO,
                        f.angle,
                        false,
                        HYDCR_LASER_RANGE,
                        HYDCR_LASER_DAMAGE,
                        HYDCR_LASER_MS,
                        HYDCR_LASER_COLOR,
                    );
                    // `UTurn(250, 100)`.
                    f.angle = (f.angle + PI).rem_euclid(TAU);
                    f.retreat_ms = rng.i32(0..=99) as f32 + 250.0;
                    f.shots -= 1;
                    if f.fuel_ms > 0.0 {
                        f.fuel_ms -= HYDCR_SHOT_FUEL;
                    }
                }
            }
        }
        // Bounce off enemy ships and rocks (`RetreatFrom(.., 250, 100)`).
        let bump = ships
            .iter()
            .filter(|t| crate::ship::hostile(t.slot, f.slot))
            .find(|t| md(at, t.pos).length() < t.radius + HYDCR_FIGHTER_R)
            .map(|t| t.pos)
            .or_else(|| {
                rock_l
                    .iter()
                    .find(|r| md(at, r.1).length() < r.2 + HYDCR_FIGHTER_R)
                    .map(|r| r.1)
            });
        if let Some(bp) = bump {
            if f.retreat_ms <= 0.0 || md(bp, at).dot(unit(f.angle)) < 0.0 {
                f.angle = md(bp, at).to_angle();
                f.turn_step = 0.0;
                f.retreat_ms = rng.i32(0..=249) as f32 + 100.0;
            }
        }
        fv.0 = unit(f.angle) * HYDCR_FIGHTER_V;
        *fr = rotation_for(unit(f.angle));
        let _ = &mut fp;
    }
}

// ---------------------------------------------------------------------
// Visuals
// ---------------------------------------------------------------------

#[allow(clippy::type_complexity)]
fn animate_b11(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut stings: Query<
        (&SclSting, &mut Sprite),
        (Without<GahPlasma>, Without<AlhEmitter>, Without<GahSpark>),
    >,
    mut plasmas: Query<
        (&GahPlasma, &mut Sprite),
        (Without<SclSting>, Without<AlhEmitter>, Without<GahSpark>),
    >,
    mut hulls: Query<(
        Entity,
        &ShipClass,
        &B11State,
        &Position,
        &Rotation,
        Option<&mut ShipFrames>,
    )>,
    mut emitters: Query<
        (Entity, &AlhEmitter, &mut Transform, &mut Sprite),
        (
            Without<SclSting>,
            Without<GahPlasma>,
            Without<GahSpark>,
            Without<crate::starfield::PrimaryCamera>,
        ),
    >,
    mut sparks: Query<
        (
            Entity,
            &GahSpark,
            &mut Transform,
            &mut Sprite,
            &mut Visibility,
        ),
        (
            Without<SclSting>,
            Without<GahPlasma>,
            Without<AlhEmitter>,
            Without<crate::starfield::PrimaryCamera>,
        ),
    >,
    camera: Query<
        &Transform,
        (
            With<crate::starfield::PrimaryCamera>,
            Without<AlhEmitter>,
            Without<GahSpark>,
        ),
    >,
    mut cache: Local<Vec<Handle<Image>>>,
) {
    if cache.is_empty() {
        // 0..9: sting levels; 9..24: plasma levels; 24..28: ulzin hulls;
        // 28..34: tractor sparks.
        for i in 1..=9 {
            cache.push(assets.load(sprite_path("sclfr", &format!("shot_a{i:02}"))));
        }
        for i in 1..=15 {
            cache.push(assets.load(sprite_path("gahmo", &format!("shot_a{i:02}"))));
        }
        cache.push(assets.load(sprite_path("ulzin", "ship_base")));
        for i in 2..=4 {
            cache.push(assets.load(sprite_path("ulzin", &format!("ship_s{i:02}"))));
        }
        for i in 1..=6 {
            cache.push(assets.load(sprite_path("gahmo", &format!("specialx_a{i:02}"))));
        }
    }
    let focus = camera.single().ok().map(|t| t.translation.truncate());
    let image = |p: Vec2| focus.map_or(p, |f| crate::physics::nearest_image(p, f));
    for (s, mut sp) in &mut stings {
        let x = (s.damage - 1).clamp(0, 8) as usize;
        if sp.image != cache[x] {
            sp.image = cache[x].clone();
        }
    }
    for (p, mut sp) in &mut plasmas {
        let h = &cache[9 + p.level.min(14) as usize];
        if sp.image != *h {
            sp.image = h.clone();
        }
    }
    for (e, class, st, pos, rot, frames) in &mut hulls {
        match class {
            ShipClass::Ulzin => {
                if let Some(mut fr) = frames {
                    let h = &cache[24 + st.shift.min(3) as usize];
                    if fr.frames.first() != Some(h) {
                        fr.frames = vec![h.clone()];
                    }
                }
            }
            ShipClass::Alhdr => {
                for left in [true, false] {
                    if !emitters
                        .iter()
                        .any(|(_, m, ..)| m.owner == e && m.left == left)
                    {
                        commands.spawn((
                            AlhEmitter { owner: e, left },
                            Sprite::from_image(assets.load(sprite_path("alhdr", "shot_z01"))),
                            Transform::from_translation(pos.0.extend(0.6)),
                        ));
                    }
                }
                let _ = rot;
            }
            ShipClass::Gahmo => {
                if !sparks.iter().any(|(_, m, ..)| m.owner == e) {
                    commands.spawn((
                        GahSpark { owner: e },
                        Sprite::from_image(cache[28].clone()),
                        Transform::from_translation(pos.0.extend(0.6)),
                        Visibility::Hidden,
                    ));
                }
            }
            _ => {}
        }
    }
    for (me, m, mut tf, _) in &mut emitters {
        let Ok((_, _, st, pos, rot, _)) = hulls.get(m.owner) else {
            commands.entity(me).despawn();
            continue;
        };
        // `animate`: P = pos + rotate(rP1 / rP2, angle), each facing its
        // laser (TW `angle ± laser_angle`).
        let back = ALHDR_DX;
        let side = if m.left { ALHDR_DY } else { -ALHDR_DY };
        let p = image(local(pos.0, rot, Vec2::new(side, back)));
        let a = facing(rot)
            + if m.left {
                -st.laser_angle
            } else {
                st.laser_angle
            };
        tf.translation.x = p.x;
        tf.translation.y = p.y;
        tf.rotation = Quat::from_rotation_z(a - FRAC_PI_2);
    }
    for (me, m, mut tf, mut sp, mut vis) in &mut sparks {
        let Ok((_, _, st, ..)) = hulls.get(m.owner) else {
            commands.entity(me).despawn();
            continue;
        };
        match st.t_line {
            Some((_, b, _, true)) => {
                let b = image(b);
                tf.translation.x = b.x;
                tf.translation.y = b.y;
                let h = &cache[28 + st.t_sprite.min(5) as usize];
                if sp.image != *h {
                    sp.image = h.clone();
                }
                if *vis != Visibility::Inherited {
                    *vis = Visibility::Inherited;
                }
            }
            _ => {
                if *vis != Visibility::Hidden {
                    *vis = Visibility::Hidden;
                }
            }
        }
    }
}

fn draw_b11(
    mut gizmos: Gizmos,
    mut hits: ResMut<crate::vfx::LaserHits>,
    lasers: Query<&B11Laser>,
    ships: Query<(&ShipClass, &B11State, &Position, &Rotation)>,
) {
    for l in &lasers {
        if l.len <= 0.0 {
            continue;
        }
        let c = vga(l.color, l.fade);
        hits.line(l.a, l.b, c);
        gizmos.line_2d(l.a, l.b, c);
    }
    for (class, st, pos, rot) in &ships {
        match class {
            ShipClass::Gahmo => {
                if let Some((a, b, c, _)) = st.t_line {
                    gizmos.line_2d(a, b, vga(c, 1.0));
                }
            }
            ShipClass::Ulzin if st.zoom_active => {
                // `DrawZoomLines`: five grey streaks astern (ahead once reversed).
                let dir = if st.zoom_reversed {
                    fwd(rot)
                } else {
                    -fwd(rot)
                };
                for (x, len) in [
                    (0.0, 2.0),
                    (6.5, 1.5),
                    (-6.5, 1.5),
                    (14.3, 1.0),
                    (-14.3, 1.0),
                ] {
                    let a = local(pos.0, rot, Vec2::new(x, 0.0));
                    gizmos.line_2d(a, a + dir * len * RANGE, vga(7, 1.0));
                }
            }
            _ => {}
        }
    }
}

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                b11_collisions.before(crate::ship::handle_projectile_hits),
                tick_sclfr,
                tick_ulzin
                    .after(crate::ship::apply_player_input)
                    .after(b11_collisions),
                tick_alhdr,
                tick_gahmo.after(crate::ship::apply_player_input),
                tick_hydcr,
                tick_b11_lasers
                    .after(tick_sclfr)
                    .after(tick_alhdr)
                    .after(tick_gahmo)
                    .after(tick_hydcr),
            )
                .run_if(crate::netcode::role_is_authoritative)
                .in_set(super::TwlSimSet),
        )
        .add_systems(Update, (animate_b11, draw_b11));
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B11State>()
        .rollback_component::<B11Laser>()
        .rollback_component::<SclSting>()
        .rollback_component::<UlzMissile>()
        .rollback_component::<AlhTorp>()
        .rollback_component::<GahPlasma>()
        .rollback_component::<HydFighter>();
}

#[cfg(test)]
mod split_conflict_tests {
    use super::*;

    /// Bevy's B0001 access check runs at schedule initialisation: this
    /// catches conflicting queries without a window or a match.
    #[test]
    fn b11_systems_have_no_query_conflict() {
        let mut world = World::new();
        let mut sched = Schedule::default();
        sched.add_systems((
            tick_b11_lasers,
            tick_sclfr,
            tick_ulzin,
            b11_collisions,
            tick_alhdr,
            tick_gahmo,
            tick_hydcr,
            animate_b11,
        ));
        let _ = sched.initialize(&mut world);
    }
}
