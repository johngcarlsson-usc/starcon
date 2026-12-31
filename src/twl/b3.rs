//! TW-Light ports, batch b3: earc3, estgu, fiear, fopsl, forsh, fweav, garty, gerhe, geror, glads, gluse.
//! Ported from `reference/tw-light/src/ships/shp<code>.cpp` + `.ini`.
//!
//! Earthling Cruiser Mk III (earc3), Estion Gunner (estgu), Fieras
//! Arbiter (fiear), Fop Vob (fopsl), Forevian Shocker (forsh), Fweiks
//! Avian (fweav), Garash Tyrant (garty), Gerl Hero (gerhe), Gerbillian Orion
//! (geror), Glathriel Destroyer (glads) and Gluta Sensor (gluse).
//!
//! Unit conversions follow `mhelpers.cpp` (see `crate::sc3`): velocity
//! ×9.6, range ×40, `scale_frames(f)` = (f+1)·50 ms. A raw TW velocity
//! in px/ms is ×1000 world units/s; a TW `accelerate(..., MAX_SPEED)`
//! uses `MAX_SPEED` = 1 px/ms = 1000 u/s (`tw_accel`). A TW local offset
//! `(x, y)` is `x` across the hull, `y` along the nose. TW angles grow
//! clockwise on screen, ours counter-clockwise, so a TW angle offset `+a`
//! becomes `-a` here (only matters for asymmetric patterns).
//!
//! Netplay: all gameplay state lives in rollback-registered components;
//! randomness goes through `SimRand` keyed on entity state; any effect
//! several entities can apply to the same body is applied in an order
//! derived from component state (slot / position bits), never query
//! order. Non-ship bodies are sensors or have no collider at all.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use avian2d::prelude::*;
use bevy::prelude::*;

use crate::ability::ShipAbilities;
use crate::input;
use crate::rollback::SimDespawnExt;
use crate::ship::{
    sc2_turning, Asteroid, Battery, ControlJam, Crew, Homing, Invisible, OverspeedAllowance, Planet,
    Projectile, RechargeTimer, ShieldActive, Ship, ShipClass, ShipFrames, SC2_RANGE_SCALE, SC2_VEL_SCALE,
};

pub const CLASSES: &[ShipClass] = &[ShipClass::Earc3, ShipClass::Estgu, ShipClass::Fiear, ShipClass::Fopsl, ShipClass::Forsh, ShipClass::Fweav, ShipClass::Garty, ShipClass::Gerhe, ShipClass::Geror, ShipClass::Glads, ShipClass::Gluse];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW `MAX_SPEED` (1 px/ms) in world units per second.
const TW_MAX_SPEED: f32 = 1000.0;

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    Some(match class {
        ShipClass::Earc3 => 26.0,
        ShipClass::Estgu => 30.0,
        ShipClass::Fiear => 28.0,
        ShipClass::Fopsl => 30.0,
        ShipClass::Forsh => 45.0,
        ShipClass::Fweav => 24.0,
        ShipClass::Garty => 55.0,
        ShipClass::Gerhe => 8.0,
        ShipClass::Geror => 22.0,
        ShipClass::Glads => 30.0,
        ShipClass::Gluse => 30.0,
        _ => return None,
    })
}

/// Every ship here is driven by this module's own systems.
pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    None
}

/// Ships with a full 64-frame set under non-default names. Frame 0 is
/// north and frames turn the same way as the default set. (fopsl, fweav,
/// garty, gerhe and geror have one hull image rotated at runtime, which
/// the shared `single_sprite_file` support handles.)
pub fn rotation_frame_filename(class: ShipClass, frame: usize) -> Option<String> {
    match class {
        ShipClass::Earc3 => Some(format!("ship_s0_{:02}_bmp.png", frame)),
        ShipClass::Fiear => Some(format!("ship_s0_{:04}_bmp.png", frame)),
        ShipClass::Forsh => Some(format!("ship_ss_{:03}_bmp.png", frame)),
        ShipClass::Glads => Some(format!("ship_s_{:04}_bmp.png", frame)),
        _ => None,
    }
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    ec.insert(B3State { repulsor: -1.0, ..default() });
    // The shared `.ini` reader doesn't strip trailing `;` comments, so
    // `SpeedMax = 25 ;30` etc. load as 0. Patch those values here
    // (TW-Light's reader ignores the comment).
    if matches!(class, ShipClass::Fiear | ShipClass::Gerhe) {
        ec.queue(move |mut e: EntityWorldMut| {
            let Some(mut ship) = e.get_mut::<Ship>() else { return };
            if class == ShipClass::Fiear {
                ship.stats.speed_max = 25.0;
                ship.stats.weapon_drain = 10;
                ship.stats.special_drain = 10;
            } else {
                ship.stats.weapon_drain = 10;
            }
            let stats = ship.stats.clone();
            let r = collider_radius(class).unwrap_or(20.0);
            e.insert(crate::ship::ShipPhysicsDerived::from_stats(&stats, r));
        });
    }
    if class == ShipClass::Gerhe {
        // The player flies the tiny hero vessel (`spriteExtra`); the big
        // "moron" carrier is a separate body spawned by `tick_gerhe`.
        // `.ini` Batt = 10 of BattMax 20.
        ec.insert((
            Battery { current: 10, max: 20 },
            ShipFrames::classic(vec![assets.load("ships/gerhe/sprites/spec_a01.png")]),
            Sprite::from_image(assets.load("ships/gerhe/sprites/spec_a01.png")),
            Collider::circle(8.0),
        ));
    }
}

// ---------------------------------------------------------------------
// State + components
// ---------------------------------------------------------------------

/// Per-ship runtime state; the generic slots are documented per class.
#[derive(Component, Debug, Default, Clone)]
pub struct B3State {
    pub weapon_cd: f32,
    /// `weapon_cd` as last seen by `ship::recharge_reset_on_fire`; a rise
    /// since then means the weapon fired.
    pub cd_seen: f32,
    pub special_cd: f32,
    /// Fire must be released before the next shot (Fieras).
    pub fire_latch: bool,
    /// Earthling Mk III: tracking offset of the gun (radians, ours).
    pub launch_angle: f32,
    /// Earthling Mk III: the point-defence beam in progress.
    pub beam: Option<Mk3Beam>,
    /// Estion: weapon sprite cycle.
    pub gfx: i32,
    /// Estion: platform creation counter (oldest = lowest).
    pub seq: u32,
    /// Fieras guided missile / Garash charge shot / Jad warhead.
    pub linked: Option<Entity>,
    /// Fieras repulsor radius (< 0 = off).
    pub repulsor: f32,
    /// Forevian: charge time left (s), 0 = idle.
    pub charge: f32,
    pub charge_flash: bool,
    /// Gluta: tagged targets and how long they've been tagged (s).
    pub tags: [(Option<Entity>, f32); 3],
    pub gerhe: Option<GerheState>,
}

#[derive(Debug, Clone, Default)]
pub struct Mk3Beam {
    pub target: Option<Entity>,
    pub age: f32,
    pub accum: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GerMode {
    #[default]
    Free,
    Boarding,
    Attached,
    Leaving,
}

#[derive(Debug, Clone, Default)]
pub struct GerheState {
    pub init: bool,
    pub morons: Option<Entity>,
    pub armour: f32,
    pub last_crew: i32,
    pub fuel: f32,
    pub mode: GerMode,
    pub target: Option<Entity>,
    pub movetotip: bool,
    pub atot: f32,
    pub prevangle: f32,
    pub lastvel: Vec2,
    pub vb: Vec2,
}

/// Sprite follows the velocity heading.
#[derive(Component, Debug, Clone, Copy)]
pub struct B3Face;

/// Visual animation on a sim entity (explosions, flashes, stun halo).
#[derive(Component, Debug, Clone)]
pub struct B3Fx {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub age: f32,
    pub life: f32,
    pub follow: Option<Entity>,
}

/// Visual: projectile sprite stepped through `frames` over its lifetime.
#[derive(Component, Debug, Clone)]
pub struct B3LifeAnim {
    pub frames: Vec<Handle<Image>>,
    pub total: f32,
}

/// Estion relay platform.
#[derive(Component, Debug, Clone)]
pub struct EstPlatform {
    pub owner: Entity,
    pub slot: usize,
    pub hp: i32,
    pub seq: u32,
    pub spin: i32,
    pub blink: f32,
    pub age: f32,
}

/// Estion shot: can be relayed by its own platforms.
#[derive(Component, Debug, Clone)]
pub struct EstRelay {
    pub slot: usize,
    pub last: Option<Entity>,
    pub full_life: f32,
}

/// Fop Vob queued shot, oscillating along the ship's axis.
#[derive(Component, Debug, Clone)]
pub struct FopOrb {
    pub owner: Entity,
    pub age: f32,
}

/// Forevian chain-lightning shockwave.
#[derive(Component, Debug, Clone)]
pub struct ForshBolt {
    #[allow(dead_code)]
    pub owner: Entity,
    pub slot: usize,
    pub power: i32,
    pub last_hit: Option<Entity>,
    pub traveled: f32,
}

/// Fweiks crystal: bounces off what it hits instead of dying.
#[derive(Component, Debug, Clone)]
pub struct FwCrystal {
    pub owner: Entity,
    pub slot: usize,
    pub life: f32,
}

/// Fweiks feather: pendulum flutter.
#[derive(Component, Debug, Clone)]
pub struct FwFeather {
    pub alpha: f32,
    pub dalpha: f32,
    pub dir0: Vec2,
}

/// Garash charge shot.
#[derive(Component, Debug, Clone)]
pub struct GarShot {
    pub owner: Entity,
    pub slot: usize,
    pub timer: f32,
    pub step: f32,
    pub frame: u32,
    pub charge_frame: u32,
    pub phase: u32,
    pub damage: i32,
    pub range: f32,
    pub traveled: f32,
    pub released: bool,
    pub ship_hit: bool,
    pub start: Vec2,
}

/// Gerl moron carrier.
#[derive(Component, Debug, Clone)]
pub struct GerMorons {
    pub owner: Entity,
}

/// Gerbillian Orion side-ejected missile.
#[derive(Component, Debug, Clone)]
pub struct OrionMissile {
    pub side: f32,
    pub launch: Vec2,
    pub age: f32,
    pub stage: u8,
    pub stage_t: f32,
    pub facing: Vec2,
    pub wiggle_t: f32,
}

/// Gerbillian Orion pulse warhead.
#[derive(Component, Debug, Clone)]
pub struct JadBomb {
    pub owner: Entity,
    pub slot: usize,
}

/// Glathriel missile that bursts into a laser fan near a ship.
#[derive(Component, Debug, Clone)]
pub struct GladsMissile {
    pub age: f32,
    pub speed: f32,
}

/// Visual of a Glathriel burst (flash + laser lines).
#[derive(Component, Debug, Clone)]
pub struct GladsSpot {
    pub age: f32,
    pub origin: Vec2,
    pub ends: Vec<Vec2>,
}

/// Gluta marker beacon.
#[derive(Component, Debug, Clone)]
pub struct GluseMarker;

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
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
fn dir_angle(v: Vec2) -> f32 {
    v.y.atan2(v.x)
}
fn unit(a: f32) -> Vec2 {
    Vec2::new(a.cos(), a.sin())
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
fn sp(code: &str, file: &str) -> String {
    format!("ships/{code}/sprites/{file}")
}
fn pos_bits(p: Vec2) -> (u32, u32) {
    (p.x.to_bits(), p.y.to_bits())
}

/// `SpaceLocation::_accelerate`: add `dv`, but past `max` only let the
/// speed creep up (the TW soft cap).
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

fn gate(held: bool, cd: f32, batt: i32, drain: i32) -> bool {
    held && cd <= 0.0 && batt >= drain
}

fn hurt(crew: &mut Crew, shield: Option<&ShieldActive>, dmg: i32) {
    let f = shield.map_or(1.0, |s| s.damage_factor);
    let d = ((dmg as f32) * f).round() as i32;
    crew.current = (crew.current - d.max(0)).max(0);
}

/// Stop the generic battery recharge this tick.
fn hold_recharge(timer: &mut RechargeTimer, ship: &Ship) {
    timer.remaining_s = ship.stats.recharge_rate * 0.05 + 1.0;
}

fn load_frames(assets: &AssetServer, code: &str, names: impl Iterator<Item = String>) -> Vec<Handle<Image>> {
    names.map(|n| assets.load(sp(code, &n))).collect()
}

/// Spawn a sprite projectile (copied from `crate::sc3::shot`, sans facing).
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

/// A self-managed moving body: kinematic, no collider (all its contacts
/// are distance checks in this module), so the generic projectile code
/// never sees it.
fn body(commands: &mut Commands, image: Handle<Image>, size: f32, at: Vec2, rot: Rotation, vel: Vec2) -> Entity {
    commands
        .spawn((
            Sprite { image, custom_size: Some(Vec2::splat(size)), ..default() },
            Transform::from_translation(at.extend(0.5)).with_rotation(Quat::from_rotation_z(rot.as_radians())),
            RigidBody::Kinematic,
            Position(at),
            rot,
            LinearVelocity(vel),
            AngularVelocity::ZERO,
        ))
        .id()
}

fn spawn_fx(commands: &mut Commands, frames: Vec<Handle<Image>>, frame_s: f32, life: Option<f32>, at: Vec2, follow: Option<Entity>, size: f32) {
    let n = frames.len().max(1) as f32;
    let first = frames.first().cloned().unwrap_or_default();
    commands.spawn((
        B3Fx { frames, frame_s, age: 0.0, life: life.unwrap_or(n * frame_s), follow },
        Sprite { image: first, custom_size: Some(Vec2::splat(size)), ..default() },
        Transform::from_translation(at.extend(0.7)),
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
    q.iter()
        .map(|(e, s, p, v, r, c, inv)| ShipInfo {
            e,
            slot: s.player_slot,
            pos: p.0,
            vel: v.0,
            angle: r.sin.atan2(r.cos),
            radius: crate::ship::physics_spec(*c).collider_radius,
            mass: s.stats.mass,
            invisible: inv,
        })
        .collect()
}

fn nearest_enemy(ships: &[ShipInfo], slot: usize, from: Vec2, within: f32) -> Option<ShipInfo> {
    let mut best: Option<(ShipInfo, f32)> = None;
    for s in ships {
        if !crate::ship::hostile(s.slot, slot) || s.invisible {
            continue;
        }
        let d = md(from, s.pos).length();
        if d < within && best.map_or(true, |(_, bd)| d < bd) {
            best = Some((*s, d));
        }
    }
    best.map(|(s, _)| s)
}

fn pick_target(ships: &[ShipInfo], me: &Ship, from: Vec2) -> Option<ShipInfo> {
    if let Some(t) = me.target {
        if let Some(s) = ships.iter().find(|s| s.e == t && !s.invisible) {
            return Some(*s);
        }
    }
    nearest_enemy(ships, me.player_slot, from, f32::INFINITY)
}

/// Collect enemy projectiles as (entity, position, damage).
fn enemy_shots(
    shots: &Query<(Entity, &Projectile, &Position), Without<Ship>>,
    owners: &Query<&Ship>,
    slot: usize,
) -> Vec<(Entity, Vec2, i32)> {
    let mut v: Vec<(Entity, Vec2, i32)> = shots
        .iter()
        .filter(|(_, p, _)| owners.get(p.owner).map_or(true, |o| crate::ship::hostile(o.player_slot, slot)))
        .map(|(e, p, sp)| (e, sp.0, p.damage))
        .collect();
    v.sort_by_key(|s| pos_bits(s.1));
    v
}

// ---------------------------------------------------------------------
// Earthling Cruiser Mk III
// ---------------------------------------------------------------------

const MK3_BEAM_RANGE: f32 = 7.0 * RANGE;
const MK3_BEAM_TIME: f32 = 0.7;

#[derive(Clone, Copy, PartialEq)]
enum BeamKind {
    Ship,
    Shot,
    Rock,
}

/// Mk III: a fast plasma shot from a gun that tracks (±16.5°, lead
/// aimed) the nearest enemy ahead; the special is a 0.7 s point-defence
/// laser that locks the nearest enemy ship, shot or asteroid within 280.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_earc3(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    info: ShipInfoQuery,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    asteroids: Query<(Entity, &Position), (With<Asteroid>, Without<Ship>)>,
    owners: Query<&Ship>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B3State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let speed = 80.0 * VEL;
    let range = 33.0 * RANGE;
    let track_max = 16.5_f32.to_radians();
    let track_rate = sc2_turning(7.0);
    let mut killed: Vec<Entity> = Vec::new();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Earc3 {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        // Gun tracking (`EarthlingCruiserMk3::calculate`).
        let muzzle = local(pos.0, rot, Vec2::new(0.0, 28.0));
        let nose = dir_angle(fwd(rot));
        let mut track = 0.0_f32;
        let mut best = f32::INFINITY;
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot) && !t.invisible) {
            let d = md(muzzle, t.pos);
            if d.length() > 1.2 * (range + vel.0.length()) || d.length_squared() == 0.0 {
                continue;
            }
            let dn = d.normalize();
            let sn = dn.perp().dot(t.vel - vel.0) / speed;
            if sn.abs() > 0.99 {
                track = 0.0;
                continue;
            }
            let rel = wrap_pi(sn.asin() + dir_angle(d) - nose);
            if rel.abs() <= track_max {
                if ship.target == Some(t.e) {
                    track = rel;
                    break;
                }
                if (rel - st.launch_angle).abs() < best {
                    track = rel;
                    best = (rel - st.launch_angle).abs();
                }
            }
        }
        let da = track - st.launch_angle;
        st.launch_angle += da.clamp(-track_rate * dt, track_rate * dt);

        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, batt.current, s.weapon_drain) {
            let mut rng = rand.keyed(crate::rng::salt("earc3"), crate::rng::ship_key(slot, pos.0));
            let spread = rng.signed_unit() * 3.7_f32.to_radians();
            let life = range / speed;
            let m = shot(&mut commands, &assets, e, muzzle, turn(fwd(rot), st.launch_angle + spread), vel.0, speed, 4, life, sp("earc3", "shot_a0_00_tga.png"), 32.0);
            commands.entity(m).insert(B3LifeAnim {
                frames: load_frames(&assets, "earc3", (0..32).map(|i| format!("shot_a0_{i:02}_tga.png"))),
                total: life,
            });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }

        // Point-defence laser.
        let origin = local(pos.0, rot, Vec2::new(0.0, -6.0));
        let foes = enemy_shots(&shots, &owners, slot);
        let find = |from: Vec2| -> Option<(Entity, BeamKind)> {
            let mut c: Vec<(f32, (u32, u32), Entity, BeamKind)> = Vec::new();
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot) && !t.invisible) {
                c.push((md(from, t.pos).length(), pos_bits(t.pos), t.e, BeamKind::Ship));
            }
            for (se, spos, _) in &foes {
                c.push((md(from, *spos).length(), pos_bits(*spos), *se, BeamKind::Shot));
            }
            for (ae, ap) in &asteroids {
                c.push((md(from, ap.0).length(), pos_bits(ap.0), ae, BeamKind::Rock));
            }
            c.into_iter()
                .filter(|x| x.0 < MK3_BEAM_RANGE)
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                .map(|x| (x.2, x.3))
        };
        if st.beam.is_none() && gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, batt.current, s.special_drain) {
            if let Some((t, _)) = find(origin) {
                st.beam = Some(Mk3Beam { target: Some(t), age: 0.0, accum: 0.0 });
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
            }
        }
        let Some(mut beam) = st.beam.take() else { continue };
        beam.age += dt;
        if beam.age >= MK3_BEAM_TIME {
            continue;
        }
        // Resolve the current target (it may have died or left range).
        let locate = |t: Entity| -> Option<(Vec2, BeamKind)> {
            if let Some(s) = ships.iter().find(|s| s.e == t) {
                return Some((s.pos, BeamKind::Ship));
            }
            if let Some(f) = foes.iter().find(|f| f.0 == t) {
                return Some((f.1, BeamKind::Shot));
            }
            asteroids.get(t).ok().map(|(_, p)| (p.0, BeamKind::Rock))
        };
        let mut cur = beam.target.filter(|t| !killed.contains(t)).and_then(|t| locate(t).map(|l| (t, l)));
        if cur.is_some_and(|(_, (p, _))| md(origin, p).length() > MK3_BEAM_RANGE) {
            cur = None;
        }
        if cur.is_none() {
            beam.accum = 0.0;
            cur = find(origin).filter(|(t, _)| !killed.contains(t)).and_then(|(t, _)| locate(t).map(|l| (t, l)));
        }
        beam.target = cur.map(|c| c.0);
        if let Some((t, (_, kind))) = cur {
            match kind {
                BeamKind::Ship => {
                    beam.accum += 6.0 * dt / MK3_BEAM_TIME;
                    while beam.accum >= 1.0 {
                        beam.accum -= 1.0;
                        if let Ok((mut crew, sh)) = crews.get_mut(t) {
                            hurt(&mut crew, sh, 1);
                        }
                    }
                }
                BeamKind::Shot | BeamKind::Rock => {
                    // 12 damage over the beam's life against shots; one
                    // point of armour assumed (projectiles carry none here).
                    beam.accum += 12.0 * dt / MK3_BEAM_TIME;
                    if beam.accum >= 1.0 {
                        beam.accum = 0.0;
                        killed.push(t);
                        if kind == BeamKind::Rock {
                            if let Some((p, _)) = locate(t) {
                                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, p, 24.0);
                            }
                        }
                        commands.entity(t).sim_despawn();
                        beam.target = None;
                    }
                }
            }
        }
        st.beam = Some(beam);
    }
}

fn draw_earc3_beams(time: Res<Time>, mut gizmos: Gizmos, q: Query<(&B3State, &Position, &Rotation)>, targets: Query<&Position>) {
    for (st, pos, rot) in &q {
        let Some(b) = &st.beam else { continue };
        let Some(t) = b.target.and_then(|t| targets.get(t).ok()) else { continue };
        let o = local(pos.0, rot, Vec2::new(0.0, -6.0));
        let end = o + md(o, t.0);
        let k = (time.elapsed_secs() * 37.0).sin() * 0.5 + 0.5;
        let c = Color::srgb(0.4 + 0.4 * k, 0.4 + 0.4 * (1.0 - k), 1.0);
        gizmos.line_2d(o, end, c);
        gizmos.circle_2d(Isometry2d::from_translation(end), 4.0 + 3.0 * k, c);
    }
}

// ---------------------------------------------------------------------
// Estion Gunner
// ---------------------------------------------------------------------

const EST_PLATFORM_R: f32 = 22.0;

/// Estion: light shots; the special drops a drifting relay platform (up
/// to six). A shot passing through one of its own platforms has its
/// range renewed and is re-aimed (with lead) at the target, or at a
/// platform nearer the target.
#[allow(clippy::type_complexity)]
fn tick_estgu(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    platforms: Query<(Entity, &EstPlatform)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B3State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let speed = 75.0 * VEL;
    let life = 20.0 * RANGE / speed;
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Estgu {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, batt.current, s.weapon_drain) {
            st.gfx += 1;
            if st.gfx == 4 {
                st.gfx = -2;
            }
            let idx = st.gfx.unsigned_abs() as usize + 1;
            let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 95.0 / 4.0)), fwd(rot), vel.0, speed, 1, life, sp("estgu", &format!("shot_a{idx:02}.png")), 20.0);
            commands.entity(m).insert(EstRelay { slot, last: None, full_life: life });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, batt.current, s.special_drain) {
            let mine: Vec<(Entity, u32)> = platforms.iter().filter(|(_, p)| p.owner == e).map(|(pe, p)| (pe, p.seq)).collect();
            if mine.len() >= 6 {
                if let Some((old, _)) = mine.iter().min_by_key(|m| m.1) {
                    commands.entity(*old).sim_despawn();
                }
            }
            let mut rng = rand.keyed(crate::rng::salt("estgu"), crate::rng::ship_key(slot, pos.0));
            let spin = if rng.bool() { 1 } else { -1 };
            st.seq += 1;
            let own_proj = 1u32 << (5 + slot.min(3) as u32);
            let p = body(&mut commands, assets.load(sp("estgu", "shot_b01_bmp.png")), 72.0, pos.0, *rot, vel.0 + fwd(rot) * 300.0);
            commands.entity(p).insert((
                EstPlatform { owner: e, slot, hp: 8, seq: st.seq, spin, blink: 0.0, age: 0.0 },
                Collider::circle(EST_PLATFORM_R),
                Sensor,
                // Enemy shots hit it; our own pass through (relayed by distance).
                CollisionLayers::from_bits(1, 0xffff_ffff & !own_proj),
                CollisionEventsEnabled,
            ));
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Enemy shots that touch a platform chip its armour (the generic hit
/// handler then pops the shot). Summing is order-independent.
fn est_platform_hits(
    mut reader: MessageReader<CollisionStart>,
    shots: Query<&Projectile>,
    owners: Query<&Ship>,
    mut platforms: Query<&mut EstPlatform>,
) {
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            let (Ok(p), Ok(mut plat)) = (shots.get(a), platforms.get_mut(b)) else { continue };
            if owners.get(p.owner).is_ok_and(|o| !crate::ship::hostile(o.player_slot, plat.slot)) {
                continue;
            }
            plat.hp -= p.damage.max(0);
        }
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_est_platforms(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    mut plats: Query<(Entity, &mut EstPlatform, &Position, &mut LinearVelocity), (Without<Ship>, Without<EstRelay>)>,
    mut shots: Query<(&mut Projectile, &mut EstRelay, &Position, &mut LinearVelocity), (Without<Ship>, Without<EstPlatform>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let speed = 75.0 * VEL;
    let range = 20.0 * RANGE;
    for (pe, mut p, ppos, mut pv) in &mut plats {
        if !ships.iter().any(|s| s.e == p.owner) || p.hp < 0 {
            if p.hp < 0 {
                let frames = load_frames(&assets, "estgu", (1..=27).map(|i| format!("shot_be{i:02}.png")));
                spawn_fx(&mut commands, frames, 0.05 / 0.75, None, ppos.0, None, 144.0);
            }
            commands.entity(pe).sim_despawn();
            continue;
        }
        p.age += dt;
        p.blink = (p.blink - dt).max(0.0);
        pv.0 *= (-0.5 * dt).exp();
        // Ships shove it aside (mass 3 vs a ship).
        for t in ships.iter() {
            let to = md(t.pos, ppos.0);
            let d = to.length();
            if d > 0.0 && d < t.radius + EST_PLATFORM_R {
                let n = to / d;
                let rel = (pv.0 - t.vel).dot(n);
                if rel < 0.0 {
                    pv.0 -= 2.0 * rel * n;
                }
            }
        }
    }
    // Relays.
    let plist: Vec<(Entity, usize, Vec2, Vec2)> = plats.iter().map(|(e, p, pos, v)| (e, p.slot, pos.0, v.0)).collect();
    for (mut proj, mut relay, spos, mut svel) in &mut shots {
        let Some(hit) = plist
            .iter()
            .filter(|(pe, slot, pp, _)| *slot == relay.slot && Some(*pe) != relay.last && md(spos.0, *pp).length() < EST_PLATFORM_R + 6.0)
            .min_by_key(|p| pos_bits(p.2))
            .copied()
        else {
            continue;
        };
        let Ok(owner) = owners.get(proj.owner) else { continue };
        let Some(t) = pick_target(&ships, owner, spos.0) else { continue };
        relay.last = Some(hit.0);
        proj.lifetime = relay.full_life;
        let mut aim_pos = t.pos;
        let mut aim_vel = t.vel;
        let mut mr = md(spos.0, t.pos).length();
        for (pe, slot, pp, pv) in &plist {
            if *slot != relay.slot || *pe == hit.0 {
                continue;
            }
            let r = md(*pp, t.pos).length();
            if r < mr && md(spos.0, *pp).length() < range {
                aim_pos = *pp;
                aim_vel = *pv;
                mr = r;
            }
        }
        let to = md(spos.0, aim_pos);
        let rr = to.length() / speed;
        let aim = to + aim_vel * rr;
        if aim.length_squared() > 0.0 {
            svel.0 = aim.normalize() * speed;
        }
        if let Ok((_, mut p, _, _)) = plats.get_mut(hit.0) {
            p.blink = 0.1;
        }
    }
}

fn animate_est_platforms(
    assets: Res<AssetServer>,
    mut cache: Local<Vec<Handle<Image>>>,
    mut q: Query<(&EstPlatform, &mut Sprite)>,
) {
    if cache.is_empty() {
        *cache = load_frames(&assets, "estgu", (1..=64).map(|i| format!("shot_b{i:02}_bmp.png")));
        cache.extend(load_frames(&assets, "estgu", (1..=64).map(|i| format!("shot_c{i:02}.png"))));
    }
    for (p, mut s) in &mut q {
        let idx = (((p.age / 0.05) as i32) * p.spin).rem_euclid(64) as usize;
        let base = if p.blink > 0.0 { 64 } else { 0 };
        s.image = cache[base + idx].clone();
    }
}

// ---------------------------------------------------------------------
// Fieras Arbiter
// ---------------------------------------------------------------------

const FIEAR_REP_MAX: f32 = 6.0 * RANGE;

/// Fieras: one missile per trigger pull that flies along the ship's
/// heading for as long as fire is held (its range is renewed while
/// guided); the special is an expanding repulsor ring that shoves
/// everything out of its way and turns shots back.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_fiear(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut heroes: Query<(Entity, &Ship, &ShipClass, &mut B3State, &mut Battery)>,
    mut set: ParamSet<(
        Query<(Entity, &Position, &Rotation, &LinearVelocity)>,
        Query<(Entity, &mut Position, &mut LinearVelocity, Option<&Ship>, Option<&mut Projectile>, Option<&Mass>, Has<Asteroid>)>,
        Query<(&Position, &Planet)>,
    )>,
) {
    let dt = time.delta_secs();
    let speed = 50.0 * VEL;
    let life = 30.0 * RANGE / speed;
    let rep_v = 60.0 * VEL;
    let planets: Vec<(Vec2, f32)> = set.p2().iter().map(|(p, pl)| (p.0, pl.radius)).collect();
    // (slot, entity, pos, radius) — pushes applied in slot order.
    let mut pushes: Vec<(usize, Entity, Vec2, f32)> = Vec::new();
    let mut guides: Vec<(Entity, Vec2)> = Vec::new();
    for (e, ship, class, mut st, mut batt) in &mut heroes {
        if *class != ShipClass::Fiear {
            continue;
        }
        let Ok((_, pos, rot, vel)) = set.p0().get(e).map(|(a, b, c, d)| (a, *b, *c, *d)) else { continue };
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        let held = inputs.pressed(slot, input::INPUT_FIRE);
        if st.linked.is_some_and(|m| set.p0().get(m).is_err()) {
            st.linked = None;
        }
        if !held {
            st.fire_latch = false;
            st.linked = None;
        }
        if let Some(m) = st.linked {
            guides.push((m, fwd(&rot)));
        }
        if !st.fire_latch && gate(held, st.weapon_cd, batt.current, s.weapon_drain) {
            let m = shot(&mut commands, &assets, e, local(pos.0, &rot, Vec2::new(0.0, 48.0)), fwd(&rot), vel.0, speed, 6, life, sp("fiear", "shot_a0_0000_bmp.png"), 40.0);
            commands.entity(m).insert(B3Face);
            st.linked = Some(m);
            st.fire_latch = true;
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, batt.current, s.special_drain) {
            st.repulsor = 1.0 * RANGE;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.repulsor > 0.0 {
            pushes.push((slot, e, pos.0, st.repulsor));
            st.repulsor += rep_v * dt;
            if st.repulsor > FIEAR_REP_MAX {
                st.repulsor = -1.0;
            }
        }
    }
    let mut bodies = set.p1();
    for (m, dir) in guides {
        if let Ok((_, _, mut v, _, Some(mut p), ..)) = bodies.get_mut(m) {
            v.0 = dir * speed;
            p.lifetime = life;
        }
    }
    pushes.sort_by_key(|p| p.0);
    for (slot, me, centre, r_rep) in pushes {
        let Ok((_, _, my_v, Some(my_ship), ..)) = bodies.get(me) else { continue };
        let my_mass = my_ship.stats.mass;
        let mut my_vel = my_v.0;
        let mut my_shift = Vec2::ZERO;
        let rc = 1.0 - (r_rep / FIEAR_REP_MAX).powi(3);
        // Planets push the Arbiter instead.
        for (pp, _) in &planets {
            let to = md(centre, *pp);
            let r = to.length();
            if r <= 0.0 || r >= r_rep {
                continue;
            }
            let tv = to / r;
            my_shift += tv * (r - r_rep);
            let nv = -my_vel.dot(tv) - rep_v * 0.1 * rc;
            if nv < 0.0 {
                my_vel = tw_accel(my_vel, 2.0 * tv * nv, TW_MAX_SPEED);
            }
        }
        // Objects in reach, in position order.
        let mut objs: Vec<((u32, u32), Entity)> = bodies
            .iter()
            .filter(|(oe, opos, _, oship, oproj, _, rock)| {
                if *oe == me || md(centre, opos.0).length() >= r_rep {
                    return false;
                }
                if let Some(s) = oship {
                    return crate::ship::hostile(s.player_slot, slot);
                }
                if let Some(p) = oproj {
                    return p.owner != me;
                }
                *rock
            })
            .map(|(oe, opos, ..)| (pos_bits(opos.0), oe))
            .collect();
        objs.sort_by_key(|o| o.0);
        for (_, oe) in objs {
            let Ok((_, mut opos, mut ov, oship, oproj, omass, _)) = bodies.get_mut(oe) else { continue };
            let to = md(centre, opos.0);
            let r = to.length();
            if r <= 0.0 {
                continue;
            }
            let tv = to / r;
            opos.0 += tv * (r_rep - r);
            let ov0 = ov.0;
            let nv = ov0.dot(tv) - rep_v * rc;
            if nv >= 0.0 {
                continue;
            }
            if oproj.is_some() {
                // Shots: reflected, keeping their speed.
                let spd = ov0.length();
                let mut dir = (ov0 + my_vel - 2.0 * nv * tv).normalize_or_zero();
                if (dir * spd).dot(tv) - rep_v * rc < 0.0 {
                    dir = tv;
                }
                ov.0 = dir * spd;
                continue;
            }
            let o_mass = oship.map(|s| s.stats.mass).or(omass.map(|m| m.0)).unwrap_or(1.0);
            let k = o_mass / (my_mass * 4.0);
            ov.0 = tw_accel(ov0, -2.0 * tv * nv / (k + 1.0), TW_MAX_SPEED);
            my_vel = tw_accel(my_vel, 2.0 * tv * nv * k / (k + 1.0), TW_MAX_SPEED);
            if oship.is_some() {
                commands.entity(oe).try_insert(OverspeedAllowance(ov.0.length()));
            }
        }
        if let Ok((_, mut p, mut v, ..)) = bodies.get_mut(me) {
            p.0 += my_shift;
            v.0 = my_vel;
            commands.entity(me).try_insert(OverspeedAllowance(my_vel.length()));
        }
    }
}

fn draw_fiear_repulsor(mut gizmos: Gizmos, q: Query<(&B3State, &Position, &ShipClass)>) {
    for (st, pos, class) in &q {
        if *class != ShipClass::Fiear || st.repulsor <= 0.0 {
            continue;
        }
        let rc = 1.0 - (st.repulsor / FIEAR_REP_MAX).powi(3);
        for i in -4..=0 {
            let a = rc * (5 + i) as f32 / 5.0;
            gizmos.circle_2d(Isometry2d::from_translation(pos.0), st.repulsor + 4.0 * i as f32, Color::srgba(0.4, 0.4, 1.0, a));
        }
    }
}

// ---------------------------------------------------------------------
// Fop Vob
// ---------------------------------------------------------------------

const FOP_R: f32 = 50.0;
const FOP_PERIOD: f32 = 1.0;

/// Fop Vob: fire queues a shot (max 15) that oscillates along the hull;
/// while the special is held the queue is kept, otherwise each shot is
/// released when it swings forward, adding its swing speed to its own.
fn tick_fopsl(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    orbs: Query<&FopOrb>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B3State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Fopsl {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        let n = orbs.iter().filter(|o| o.owner == e).count();
        if n < 15 && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, batt.current, s.weapon_drain) {
            commands.spawn((
                FopOrb { owner: e, age: 0.0 },
                Sprite { image: assets.load(sp("fopsl", "shot_a01.png")), custom_size: Some(Vec2::splat(20.0)), ..default() },
                Transform::from_translation(pos.0.extend(0.6)),
                Position(pos.0),
                *rot,
            ));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
    }
}

#[allow(clippy::type_complexity)]
fn tick_fop_orbs(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    ships: Query<(&Ship, &Position, &Rotation, &LinearVelocity), Without<FopOrb>>,
    mut orbs: Query<(Entity, &mut FopOrb, &mut Position, &mut Rotation, &mut Transform), Without<Ship>>,
) {
    let dt = time.delta_secs();
    let vmin = 10.0 * VEL;
    let range = 45.0 * RANGE;
    for (oe, mut orb, mut opos, mut orot, mut tf) in &mut orbs {
        let Ok((ship, spos, srot, svel)) = ships.get(orb.owner) else {
            commands.entity(oe).sim_despawn();
            continue;
        };
        orb.age += dt;
        let ph = TAU * orb.age / FOP_PERIOD;
        let y = FOP_R * ph.sin();
        let v = FOP_R * TAU / FOP_PERIOD * ph.cos();
        opos.0 = spos.0 + fwd(srot) * y;
        *orot = *srot;
        tf.translation.x = opos.0.x;
        tf.translation.y = opos.0.y;
        let hold = inputs.pressed(ship.player_slot, input::INPUT_SPECIAL);
        if !hold && y > 0.0 && v > 0.0 {
            let vt = fwd(srot) * v + svel.0;
            let speed = vt.length().max(vmin);
            let m = shot(&mut commands, &assets, orb.owner, local(spos.0, srot, Vec2::new(0.0, y)), vt, Vec2::ZERO, speed, 1, range / speed, sp("fopsl", "shot_a01.png"), 20.0);
            commands.entity(m).insert(B3Face);
            commands.entity(oe).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Forevian Shocker
// ---------------------------------------------------------------------

const FORSH_BOLT_RANGE: f32 = 35.0 * RANGE;
const FORSH_BOLT_SPEED: f32 = 110.0 * VEL;

/// Forevian: twin bolts; the special charges for ~1 s (no battery
/// recharge meanwhile) then looses a lightning shockwave that chains
/// from object to object, losing one damage per jump.
#[allow(clippy::type_complexity)]
fn tick_forsh(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B3State, &mut Battery, &mut RechargeTimer)>,
) {
    let dt = time.delta_secs();
    let speed = 70.0 * VEL;
    let life = 20.0 * RANGE / speed;
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut timer) in &mut q {
        if *class != ShipClass::Forsh {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, batt.current, s.weapon_drain) {
            let mut rng = rand.keyed(crate::rng::salt("forsh"), crate::rng::ship_key(slot, pos.0));
            for x in [27.0, -27.0] {
                let alt = rng.bool();
                let frames = if alt {
                    load_frames(&assets, "forsh", (1..=32).map(|i| format!("shot_er_primary{i:04}_bmp.png")))
                } else {
                    load_frames(&assets, "forsh", (1..=32).map(|i| format!("shot_ar_primary_{i:04}_bmp.png")))
                };
                let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(x, 20.0)), fwd(rot), vel.0, speed, 2, life, String::new(), 32.0);
                commands.entity(m).insert((Sprite { image: frames[0].clone(), custom_size: Some(Vec2::splat(32.0)), ..default() }, B3LifeAnim { frames, total: life }));
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        // `activate_special` returns true even mid-charge, so a held
        // special keeps draining (faithful to the original).
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, batt.current, s.special_drain) {
            if st.charge <= 0.0 {
                st.charge = 1.0;
                st.charge_flash = false;
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.charge > 0.0 {
            hold_recharge(&mut timer, ship);
            st.charge -= dt;
            if !st.charge_flash && st.charge <= 0.5 {
                st.charge_flash = true;
                spawn_fx(&mut commands, load_frames(&assets, "forsh", (1..=6).map(|i| format!("shot_b{i:02}.png"))), 0.03, None, pos.0, Some(e), 200.0);
            }
            if st.charge <= 0.05 {
                st.charge = 0.0;
                let at = local(pos.0, rot, Vec2::new(0.0, 70.0));
                let b = body(&mut commands, assets.load(sp("forsh", "shot_fr_lightning0000_bmp.png")), 60.0, at, *rot, fwd(rot) * FORSH_BOLT_SPEED);
                commands.entity(b).insert(ForshBolt { owner: e, slot, power: 6, last_hit: Some(e), traveled: 0.0 });
            }
        }
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_forsh_bolts(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    asteroids: Query<(Entity, &Position, &Asteroid), Without<Ship>>,
    planets: Query<(Entity, &Position, &Planet), Without<Ship>>,
    mut bolts: Query<(Entity, &mut ForshBolt, &Position, &mut LinearVelocity, &mut Rotation), (Without<Ship>, Without<Asteroid>, Without<Planet>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let mut gone: Vec<Entity> = Vec::new();
    for (be, mut b, bpos, mut bvel, mut brot) in &mut bolts {
        b.traveled += FORSH_BOLT_SPEED * dt;
        if b.traveled >= FORSH_BOLT_RANGE {
            commands.entity(be).sim_despawn();
            continue;
        }
        // (dist, bits, entity, radius, kind 0 ship / 1 rock / 2 planet)
        let mut objs: Vec<(f32, (u32, u32), Entity, f32, u8, Vec2)> = Vec::new();
        for s in &ships {
            objs.push((md(bpos.0, s.pos).length(), pos_bits(s.pos), s.e, s.radius, 0, s.pos));
        }
        for (ae, ap, a) in &asteroids {
            if !gone.contains(&ae) {
                objs.push((md(bpos.0, ap.0).length(), pos_bits(ap.0), ae, a.radius, 1, ap.0));
            }
        }
        for (pe, pp, pl) in &planets {
            objs.push((md(bpos.0, pp.0).length(), pos_bits(pp.0), pe, pl.radius, 2, pp.0));
        }
        let hit = objs
            .iter()
            .filter(|o| Some(o.2) != b.last_hit && o.0 < o.3 + 12.0)
            .min_by(|a, c| a.0.total_cmp(&c.0).then(a.1.cmp(&c.1)))
            .copied();
        let Some((_, _, he, _, kind, hpos)) = hit else { continue };
        match kind {
            0 => {
                if ships.iter().any(|s| s.e == he && crate::ship::hostile(s.slot, b.slot)) {
                    if let Ok((mut crew, sh)) = crews.get_mut(he) {
                        hurt(&mut crew, sh, b.power);
                    }
                }
            }
            1 => {
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, hpos, 24.0);
                commands.entity(he).sim_despawn();
                gone.push(he);
            }
            _ => {}
        }
        spawn_fx(&mut commands, load_frames(&assets, "forsh", (1..=6).map(|i| format!("shot_b{i:02}.png"))), 0.03, None, bpos.0, None, 120.0);
        b.power -= 1;
        if b.power <= 0 {
            commands.entity(be).sim_despawn();
            continue;
        }
        b.last_hit = Some(he);
        let reach = FORSH_BOLT_RANGE - b.traveled;
        let next = objs
            .iter()
            .filter(|o| o.2 != he && o.4 != 2 && !gone.contains(&o.2) && o.0 < reach)
            .min_by(|a, c| a.0.total_cmp(&c.0).then(a.1.cmp(&c.1)));
        if let Some(n) = next {
            let d = md(bpos.0, n.5).normalize_or_zero();
            if d != Vec2::ZERO {
                bvel.0 = d * FORSH_BOLT_SPEED;
                *brot = rotation_for(d);
            }
        }
    }
}

fn animate_forsh_bolts(assets: Res<AssetServer>, mut cache: Local<Vec<Handle<Image>>>, mut q: Query<(&ForshBolt, &mut Sprite)>) {
    if cache.is_empty() {
        *cache = load_frames(&assets, "forsh", (0..32).map(|i| format!("shot_fr_lightning{i:04}_bmp.png")));
    }
    for (b, mut s) in &mut q {
        let i = ((b.traveled / FORSH_BOLT_RANGE * 32.0) as usize).min(31);
        s.image = cache[i].clone();
    }
}

// ---------------------------------------------------------------------
// Fweiks Avian
// ---------------------------------------------------------------------

/// Fweiks: a crystal that ricochets off whatever it hits (damaging each
/// time) for 2 s; the special drops two feathers astern that flutter
/// about like pendulums for 10 s, hurting a ship that touches them.
fn tick_fweav(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B3State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Fweav {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, batt.current, s.weapon_drain) {
            let at = local(pos.0, rot, Vec2::new(0.0, 65.0 / 1.5));
            let c = body(&mut commands, assets.load(sp("fweav", "shot_a01.png")), 20.0, at, *rot, fwd(rot) * 80.0 * VEL);
            // `FweiksCrystal` is a TimedShot (damage 1, armour 1): enemy
            // shots / lasers destroy it; a planet's 1 direct damage too.
            commands.entity(c).insert((FwCrystal { owner: e, slot, life: 2.0 }, B3Face, super::TwlHittable::shot(slot, 8.0, 1, 1)));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, batt.current, s.special_drain) {
            for i in [-1.0_f32, 1.0] {
                let dir0 = turn(fwd(rot), -PI * (1.0 + 0.1 * i));
                let at = local(pos.0, rot, Vec2::new(0.0, -65.0 / 1.5));
                let f = shot(&mut commands, &assets, e, at, dir0, Vec2::ZERO, 40.0 * VEL * 0.1, 1, 10.0, sp("fweav", "shot_s01.png"), 20.0);
                commands.entity(f).insert((FwFeather { alpha: i * 0.4 * PI, dalpha: 0.0, dir0 }, B3Face));
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// `FweiksFeather::calculate` (pendulum, g/R = 10).
fn tick_fw_feathers(time: Res<Time<Physics>>, mut q: Query<(&mut FwFeather, &mut LinearVelocity)>) {
    let dt = time.delta_secs();
    let vref = 40.0 * VEL;
    for (mut f, mut v) in &mut q {
        f.dalpha += 10.0 * f.alpha.sin() * dt;
        f.alpha += f.dalpha * dt;
        let a = f.alpha - FRAC_PI_2;
        let vl = Vec2::new(0.1 + 0.1 * f.dalpha * a.cos(), 0.1 * f.dalpha * a.sin());
        // TW (y-down) local frame mirrored into ours.
        v.0 = vref * (f.dir0 * vl.x - f.dir0.perp() * vl.y);
    }
}

#[allow(clippy::type_complexity)]
fn tick_fw_crystals(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    asteroids: Query<(Entity, &Position, &Asteroid), Without<Ship>>,
    planets: Query<(&Position, &Planet), Without<Ship>>,
    mut crystals: Query<(Entity, &mut FwCrystal, &Position, &mut LinearVelocity), (Without<Ship>, Without<Asteroid>, Without<Planet>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let mut gone: Vec<Entity> = Vec::new();
    let bounce = |v: &mut Vec2, n: Vec2, other_v: Vec2| -> bool {
        let rel = *v - other_v;
        let vn = rel.dot(n);
        if vn < 0.0 {
            *v = other_v + rel - 2.0 * vn * n;
            true
        } else {
            false
        }
    };
    for (ce, mut c, cpos, mut cvel) in &mut crystals {
        c.life -= dt;
        if c.life <= 0.0 || !ships.iter().any(|s| s.e == c.owner) {
            commands.entity(ce).sim_despawn();
            continue;
        }
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, c.slot)) {
            let to = md(t.pos, cpos.0);
            let d = to.length();
            if d > 0.0 && d < t.radius + 6.0 && bounce(&mut cvel.0, to / d, t.vel) {
                if let Ok((mut crew, sh)) = crews.get_mut(t.e) {
                    hurt(&mut crew, sh, 1);
                }
            }
        }
        for (ae, ap, a) in &asteroids {
            let to = md(ap.0, cpos.0);
            let d = to.length();
            if !gone.contains(&ae) && d > 0.0 && d < a.radius + 6.0 && bounce(&mut cvel.0, to / d, Vec2::ZERO) {
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ap.0, 24.0);
                commands.entity(ae).sim_despawn();
                gone.push(ae);
            }
        }
        for (pp, pl) in &planets {
            let to = md(pp.0, cpos.0);
            let d = to.length();
            if d > 0.0 && d < pl.radius + 6.0 {
                bounce(&mut cvel.0, to / d, Vec2::ZERO);
            }
        }
    }
}

// ---------------------------------------------------------------------
// Garash Tyrant
// ---------------------------------------------------------------------

const GAR_MIN_T: f32 = 153.0 * 0.05;
const GAR_MAX_T: f32 = 431.0 * 0.05;

/// Garash: hold fire to charge a shot at the bow (fizzles if released
/// within 7.65 s; +3 damage every 7.5 s; launched at the latest after
/// 21.55 s). The special is a 360-unit repulsar: 4 damage, a violent
/// shove and a 2 s helm stun on every enemy in reach.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_garty(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    shots_q: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    asteroids: Query<(Entity, &Position), (With<Asteroid>, Without<Ship>)>,
    owners: Query<&Ship>,
    gshots: Query<(), With<GarShot>>,
    mut set: ParamSet<(
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B3State, &mut Battery)>,
        Query<(Entity, &Ship, &Position, &mut LinearVelocity, &mut Crew, Option<&ShieldActive>)>,
    )>,
) {
    let dt = time.delta_secs();
    let range = 9.0 * RANGE;
    let mut repulses: Vec<(usize, Entity, Vec2)> = Vec::new();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut set.p0() {
        if *class != ShipClass::Garty {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        let held = inputs.pressed(slot, input::INPUT_FIRE);
        if st.linked.is_some_and(|l| gshots.get(l).is_err()) || !held {
            st.linked = None;
        }
        if st.linked.is_none() && gate(held, st.weapon_cd, batt.current, s.weapon_drain) {
            let at = local(pos.0, rot, Vec2::new(0.0, 150.0 / 2.6));
            let g = body(&mut commands, assets.load(sp("garty", "shot_a01.png")), 100.0, at, *rot, vel.0);
            commands.entity(g).insert(GarShot {
                owner: e, slot, timer: 0.0, step: 0.0, frame: 0, charge_frame: 0, phase: 0, damage: 8,
                range: 54.0 * RANGE, traveled: 0.0, released: false, ship_hit: false, start: at,
            });
            // `GarashShot`: its `handle_damage` refunds all damage (never
            // dies to shots, lasers or planets), and `inflict_damage` kills
            // any non-ship object it touches — enemy shots included. Lasers
            // stop at it.
            commands.entity(g).insert(super::TwlHittable {
                slot,
                radius: 30.0,
                armour: i32::MAX / 2,
                damage: 1_000_000,
                blocks: true,
                shots: true,
                planet: false,
                despawn: false,
                boom: 0.0,
            });
            st.linked = Some(g);
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, batt.current, s.special_drain) {
            repulses.push((slot, e, pos.0));
            spawn_fx(&mut commands, load_frames(&assets, "garty", (1..=7).map(|i| format!("shot_c{i:02}.png"))), 0.07, None, pos.0, Some(e), 2.0 * range);
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
    repulses.sort_by_key(|r| r.0);
    let mut killed: Vec<Entity> = Vec::new();
    let stun = frames_s(40.0);
    let mut victims = set.p1();
    for (slot, _, centre) in repulses {
        let mut list: Vec<((u32, u32), Entity)> = victims
            .iter()
            .filter(|(_, s, p, ..)| crate::ship::hostile(s.player_slot, slot) && md(centre, p.0).length() < range)
            .map(|(ve, _, p, ..)| (pos_bits(p.0), ve))
            .collect();
        list.sort_by_key(|l| l.0);
        for (_, ve) in list {
            let Ok((_, vs, vp, mut vv, mut crew, sh)) = victims.get_mut(ve) else { continue };
            if crew.current > 1 {
                commands.entity(ve).try_insert(ControlJam {
                    mask: input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST | input::INPUT_SPECIAL,
                    remaining: stun,
                });
                spawn_fx(&mut commands, vec![assets.load(sp("garty", "shot_d01.png"))], stun, Some(stun), vp.0, Some(ve), 100.0);
            }
            let dir = md(centre, vp.0).normalize_or_zero();
            let mass = vs.stats.mass.max(0.1);
            vv.0 = tw_accel(vv.0, dir * 80.0 * 1000.0 / mass, TW_MAX_SPEED);
            commands.entity(ve).try_insert(OverspeedAllowance(vv.0.length()));
            hurt(&mut crew, sh, 4);
        }
        // Shots and rocks in reach take 4 damage (enough to pop them).
        for (se, spos, _) in enemy_shots(&shots_q, &owners, slot) {
            if md(centre, spos).length() < range && !killed.contains(&se) {
                killed.push(se);
                commands.entity(se).sim_despawn();
            }
        }
        for (ae, ap) in &asteroids {
            if md(centre, ap.0).length() < range && !killed.contains(&ae) {
                killed.push(ae);
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ap.0, 24.0);
                commands.entity(ae).sim_despawn();
            }
        }
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_gar_shots(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    asteroids: Query<(Entity, &Position, &Asteroid), Without<Ship>>,
    mut gs: Query<(Entity, &mut GarShot, &mut Position, &mut LinearVelocity, &mut Rotation), (Without<Ship>, Without<Asteroid>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let speed = 200.0 * VEL;
    let mut gone: Vec<Entity> = Vec::new();
    for (ge, mut g, mut gpos, mut gvel, mut grot) in &mut gs {
        g.step += dt;
        while g.step >= 0.15 {
            g.step -= 0.15;
            g.frame += 1;
            if g.frame == 10 {
                g.frame = 0;
                if !g.released {
                    g.charge_frame += 1;
                    if g.charge_frame == 5 {
                        g.charge_frame = 0;
                        g.phase += 1;
                        g.damage += 3;
                        g.range += 3.0 * RANGE;
                    }
                }
            }
        }
        let owner = ships.iter().find(|s| s.e == g.owner).copied();
        if !g.released {
            let held = owner.is_some_and(|o| inputs.pressed(o.slot, input::INPUT_FIRE));
            if !held || g.timer > GAR_MAX_T {
                g.released = true;
                gvel.0 = fwd(&grot) * speed;
                g.start = gpos.0;
                if g.timer < GAR_MIN_T {
                    // Released too early: the charge fizzles.
                    commands.entity(ge).sim_despawn();
                    continue;
                }
            } else if let Some(o) = owner {
                let r = Rotation::radians(o.angle);
                *grot = r;
                gpos.0 = o.pos + fwd(&r) * (150.0 / 2.6);
                gvel.0 = o.vel;
            }
            g.timer += dt;
        } else {
            g.traveled += speed * dt;
            if g.traveled >= g.range {
                commands.entity(ge).sim_despawn();
                continue;
            }
        }
        const R: f32 = 30.0;
        let mut dead = false;
        let gslot = g.slot;
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, gslot)) {
            if md(gpos.0, t.pos).length() >= t.radius + R {
                continue;
            }
            if !g.ship_hit || !g.released {
                let add = (md(g.start, t.pos).length() / (9.0 * RANGE)).round() as i32;
                if let Ok((mut crew, sh)) = crews.get_mut(t.e) {
                    hurt(&mut crew, sh, g.damage + add);
                }
                let frames = load_frames(&assets, "garty", (1..=7).map(|i| format!("shot_b{i:02}.png")));
                spawn_fx(&mut commands, frames, 0.035, None, t.pos, Some(t.e), 75.0);
            }
            g.ship_hit = true;
            if t.mass > 20.0 || !g.released {
                dead = true;
            }
        }
        for (ae, ap, a) in &asteroids {
            if !gone.contains(&ae) && md(gpos.0, ap.0).length() < a.radius + R {
                gone.push(ae);
                g.ship_hit = false;
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ap.0, 24.0);
                commands.entity(ae).sim_despawn();
            }
        }
        if dead {
            commands.entity(ge).sim_despawn();
        }
    }
}

fn animate_gar_shots(assets: Res<AssetServer>, mut q: Query<(&GarShot, &mut Sprite)>) {
    for (g, mut s) in &mut q {
        let i = g.phase.min(2) + 1;
        s.image = assets.load(sp("garty", &format!("shot_a{i:02}.png")));
    }
}

// ---------------------------------------------------------------------
// Gerl Hero
// ---------------------------------------------------------------------

const GER_HERO_R: f32 = 8.0;
const GER_RECHARGE_RANGE: f32 = 200.0;

/// Gerl: the player flies a tiny, fragile (2 armour) hero craft. Its
/// slow, invulnerable carrier (the "morons") trails it and refuels it
/// within 200 units; thrusting burns 1 fuel per second and an empty tank
/// kills the hero. Ramming an enemy (or asteroid) makes the hero crawl
/// aboard; while latched, fire hits for 4 (10 fuel each), thrust drags
/// the victim, special lets go, fire+special detonates the hero for 1.
/// Near the carrier, special parks the hero on the carrier's bow and
/// catapults it at 1250 u/s. A lost hero is rebuilt for 2 crew.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_gerhe(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut reader: MessageReader<CollisionStart>,
    mut heroes: Query<(Entity, &Ship, &ShipClass, &mut B3State, &mut Battery, &mut RechargeTimer, Has<ColliderDisabled>)>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(&mut Position, &mut Rotation, &mut LinearVelocity)>,
        Query<(&mut Crew, Option<&ShieldActive>)>,
        Query<(Entity, &Position, &Asteroid)>,
        Query<(&Position, &Planet)>,
        Query<(Entity, &GerMorons, &Position, &Rotation, &LinearVelocity)>,
    )>,
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    let ships = gather(&set.p0());
    let rocks: Vec<(Entity, Vec2, f32)> = set.p3().iter().map(|(e, p, a)| (e, p.0, a.radius)).collect();
    let planets: Vec<(Vec2, f32)> = set.p4().iter().map(|(p, pl)| (p.0, pl.radius)).collect();
    let morons: Vec<(Entity, Entity, Vec2, f32, Vec2)> = set
        .p5()
        .iter()
        .map(|(e, m, p, r, v)| (e, m.owner, p.0, dir_angle(fwd(r)), v.0))
        .collect();
    // Orphaned carriers go with their hero.
    for (me, owner, ..) in &morons {
        if !ships.iter().any(|s| s.e == *owner) {
            commands.entity(*me).sim_despawn();
        }
    }
    let contacts: Vec<(Entity, Entity)> = reader.read().map(|ev| (ev.collider1, ev.collider2)).collect();
    let mut order: Vec<(usize, Entity)> = heroes
        .iter()
        .filter(|h| *h.2 == ShipClass::Gerhe)
        .map(|h| (h.1.player_slot, h.0))
        .collect();
    order.sort_by_key(|o| o.0);
    let speed_max = 40.0 * VEL;
    for (_, he) in order {
        let Ok((e, ship, _, mut st, mut batt, mut timer, disabled)) = heroes.get_mut(he) else { continue };
        let Some(me) = ships.iter().find(|s| s.e == e).copied() else { continue };
        let slot = ship.player_slot;
        let mut g = st.gerhe.take().unwrap_or_default();
        let mut crew = set.p2().get(e).map(|c| c.0.current).unwrap_or(0);
        let hrot = Rotation::radians(me.angle);
        let mut hero_fwd = fwd(&hrot);
        let mut hpos = me.pos;
        let mut hvel = me.vel;
        let mut hangle: Option<f32> = None;
        let mut overspeed = false;
        if !g.init {
            g.init = true;
            g.fuel = batt.current as f32;
            g.armour = 2.0;
            g.last_crew = crew;
            let at = me.pos - hero_fwd * 60.0;
            let m = body(&mut commands, assets.load(sp("gerhe", "ship_s01.png")), 80.0, at, hrot, me.vel);
            let own_proj = 1u32 << (5 + slot.min(3) as u32);
            commands.entity(m).insert((
                GerMorons { owner: e },
                Collider::circle(28.0),
                Sensor,
                CollisionLayers::from_bits(1, 0xffff_ffff & !own_proj),
                CollisionEventsEnabled,
            ));
            g.morons = Some(m);
        }
        hold_recharge(&mut timer, ship);
        let moron = morons.iter().find(|m| Some(m.0) == g.morons).copied();
        // Damage lands on the hero's armour, not the crew.
        if crew < g.last_crew {
            let d = g.last_crew - crew;
            g.armour -= d as f32;
            crew += d;
        }
        if planets.iter().any(|(pp, r)| md(hpos, *pp).length() < r + GER_HERO_R) {
            g.armour = 0.0;
        }
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        let thrust = inputs.pressed(slot, input::INPUT_THRUST);
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        // Locate the boarded object (ship or rock): (pos, vel, angle, radius).
        let locate = |t: Entity| -> Option<(Vec2, Vec2, f32, f32)> {
            if let Some(s) = ships.iter().find(|s| s.e == t) {
                return Some((s.pos, s.vel, s.angle, s.radius));
            }
            rocks.iter().find(|r| r.0 == t).map(|r| (r.1, Vec2::ZERO, 0.0, r.2))
        };
        if g.mode != GerMode::Free && g.target.and_then(locate).is_none() {
            g.mode = GerMode::Free;
            g.target = None;
        }
        let mut target_vel: Option<(Entity, Vec2)> = None;
        // Suicide: fire + special while latched on.
        let mut dead = g.armour <= 0.0;
        if dead {
            crew -= 1;
        }
        if !dead && g.fuel <= 0.0 {
            dead = true;
        }
        if !dead && fire && special && g.mode == GerMode::Attached {
            if let Some(t) = g.target {
                if let Ok((mut c, sh)) = set.p2().get_mut(t) {
                    hurt(&mut c, sh, 1);
                }
            }
            let frames = load_frames(&assets, "gerhe", (0..=4).map(|i| format!("shot_b{i:02}.png")));
            spawn_fx(&mut commands, frames, 0.05, None, hpos, None, 100.0);
            dead = true;
        }
        if dead {
            spawn_fx(&mut commands, load_frames(&assets, "gerhe", (0..=4).map(|i| format!("shot_b{i:02}.png"))), 0.05, None, hpos, None, 60.0);
            if crew >= 2 {
                if let Some((_, _, mpos, mang, mvel)) = moron {
                    let dir = pick_target(&ships, ship, hpos).map(|t| md(mpos, t.pos).normalize_or_zero()).filter(|d| *d != Vec2::ZERO).unwrap_or(unit(mang));
                    hpos = mpos - dir * 100.0;
                    hvel = mvel;
                }
                crew -= 1;
                g.fuel = batt.max as f32;
                g.armour = 2.0;
                g.mode = GerMode::Free;
                g.target = None;
                g.movetotip = false;
            } else {
                crew = 0;
            }
        } else {
            // Fuel: thrusting costs 1/s; the carrier refuels 8/s nearby.
            if thrust {
                g.fuel = (g.fuel - dt).max(0.0);
                if g.mode == GerMode::Attached {
                    if let Some((t, (_, tv, _, _))) = g.target.and_then(|t| locate(t).map(|l| (t, l))) {
                        if ships.iter().any(|s| s.e == t) {
                            target_vel = Some((t, tw_accel(tv, hero_fwd * speed_max * dt, speed_max)));
                        }
                    }
                }
            }
            if let Some((_, _, mpos, ..)) = moron {
                if md(hpos, mpos).length() <= GER_RECHARGE_RANGE {
                    g.fuel = (g.fuel + 8.0 * dt).min(batt.max as f32);
                }
            }
            // Activations (`GerlVirtualship::activate_*`).
            let mut act_special = false;
            if special && st.special_cd <= 0.0 {
                act_special = true;
                st.special_cd += frames_s(ship.stats.special_rate as f32);
            }
            let mut act_weapon = false;
            if g.mode == GerMode::Attached && gate(fire, st.weapon_cd, g.fuel as i32, ship.stats.weapon_drain) {
                act_weapon = true;
                st.weapon_cd += frames_s(ship.stats.weapon_rate as f32);
            }
            // Shaken off by a hard jolt of the victim.
            if g.mode == GerMode::Attached {
                if let Some((_, tv, _, _)) = g.target.and_then(locate) {
                    if (tv - g.lastvel).length() > 500.0 {
                        g.mode = GerMode::Leaving;
                    }
                    g.lastvel = tv;
                }
            }
            if let Some((tpos, tv, tang, trad)) = g.target.and_then(locate) {
                match g.mode {
                    GerMode::Boarding => {
                        hpos += md(g.vb, tpos);
                        g.vb = tpos;
                        let d = md(hpos, tpos);
                        let step = 80.0 * dt;
                        hpos += Vec2::new(d.x.clamp(-step, step), d.y.clamp(-step, step));
                        hvel = tv;
                        if md(hpos, tpos).length() < 0.5 {
                            g.mode = GerMode::Attached;
                            g.lastvel = tv;
                            g.atot = 0.0;
                            g.prevangle = tang;
                        }
                    }
                    GerMode::Attached => {
                        hpos = tpos;
                        hvel = tv;
                        let da = wrap_pi(tang - g.prevangle);
                        g.prevangle = tang;
                        g.atot += da.abs() * 0.2 * (1.0 + tv.length() / 1000.0) * 25.0;
                        if g.atot > TAU {
                            g.fuel -= 1.0;
                            g.atot = 0.0;
                        }
                        if act_weapon && g.fuel >= ship.stats.weapon_drain as f32 {
                            if let Some(t) = g.target {
                                if let Ok((mut c, sh)) = set.p2().get_mut(t) {
                                    hurt(&mut c, sh, 4);
                                }
                            }
                            g.fuel -= ship.stats.weapon_drain as f32;
                            spawn_fx(&mut commands, load_frames(&assets, "gerhe", (0..=4).map(|i| format!("shot_b{i:02}.png"))), 0.05, None, hpos, Some(e), 40.0);
                        }
                        if act_special {
                            g.mode = GerMode::Leaving;
                        }
                    }
                    GerMode::Leaving => {
                        hvel = tv + hero_fwd * 100.0;
                        if md(hpos, tpos).length() > trad + GER_HERO_R {
                            g.mode = GerMode::Free;
                            g.target = None;
                        }
                    }
                    GerMode::Free => {}
                }
            }
            // Park on the carrier's bow and launch.
            if (act_special && g.mode != GerMode::Attached && g.mode != GerMode::Leaving) || g.movetotip {
                if act_special && g.mode != GerMode::Attached && g.movetotip {
                    g.movetotip = false;
                }
                if let Some((_, _, mpos, mang, mvel)) = moron {
                    let vd = md(mpos, hpos);
                    let a1 = dir_angle(vd);
                    let r1 = vd.length();
                    g.movetotip = r1 < GER_RECHARGE_RANGE;
                    let mut cur_angle = hangle.unwrap_or(dir_angle(hero_fwd));
                    if g.movetotip {
                        let dda = wrap_pi(mang - a1);
                        let davel = 20.0_f32.to_radians() * dt;
                        let da = (if dda > 0.0 { davel } else { -davel }).clamp(-dda.abs(), dda.abs());
                        let mut r = if da.abs() > 1e-3 { r1 + (100.0 - r1) * da / dda } else { 100.0 };
                        let dr = 50.0 * dt;
                        r = r.clamp(r1 - dr, r1 + dr);
                        hpos = mpos + unit(a1 + da) * r;
                        hvel = mvel;
                        let dda2 = wrap_pi(mang - cur_angle);
                        let dav2 = 180.0_f32.to_radians() * dt;
                        cur_angle += (if dda2 > 0.0 { dav2 } else { -dav2 }).clamp(-dda2.abs(), dda2.abs());
                        hangle = Some(cur_angle);
                    }
                    let tip = mpos + unit(mang) * 100.0;
                    if md(tip, hpos).length() < 1.0 && wrap_pi(cur_angle - mang).abs() < 1.0_f32.to_radians() {
                        hvel = mvel + unit(cur_angle) * 1250.0;
                        if let Some(mid) = g.morons {
                            target_vel = target_vel.or(Some((Entity::PLACEHOLDER, Vec2::ZERO)));
                            let recoil = mvel - unit(cur_angle) * 625.0;
                            if let Ok((_, _, mut v)) = set.p1().get_mut(mid) {
                                v.0 = recoil;
                            }
                        }
                        overspeed = true;
                        g.movetotip = false;
                    }
                }
            }
            if g.mode == GerMode::Attached {
                g.movetotip = false;
            }
            // Ramming something: crawl aboard.
            if g.mode == GerMode::Free && !g.movetotip {
                let mut cands: Vec<(f32, (u32, u32), Entity, Vec2, Vec2)> = Vec::new();
                for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                    let d = md(hpos, t.pos).length();
                    let touching = contacts.iter().any(|c| (c.0 == e && c.1 == t.e) || (c.1 == e && c.0 == t.e));
                    if touching || d < t.radius + GER_HERO_R + 4.0 {
                        cands.push((d, pos_bits(t.pos), t.e, t.pos, t.vel));
                    }
                }
                for (re, rp, rr) in &rocks {
                    let d = md(hpos, *rp).length();
                    if d < rr + GER_HERO_R + 2.0 {
                        cands.push((d, pos_bits(*rp), *re, *rp, Vec2::ZERO));
                    }
                }
                if let Some(c) = cands.into_iter().min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))) {
                    g.mode = GerMode::Boarding;
                    g.target = Some(c.2);
                    g.vb = c.3;
                    if ships.iter().any(|s| s.e == c.2) {
                        target_vel = Some((c.2, 0.5 * (c.4 + hvel)));
                    }
                    hvel = c.4;
                }
            }
        }
        hero_fwd = hangle.map(unit).unwrap_or(hero_fwd);
        let _ = hero_fwd;
        // Write back.
        let want_off = g.mode != GerMode::Free;
        if want_off && !disabled {
            commands.entity(e).try_insert(ColliderDisabled);
        } else if !want_off && disabled {
            commands.entity(e).try_remove::<ColliderDisabled>();
        }
        if let Some((t, v)) = target_vel {
            if t != Entity::PLACEHOLDER {
                if let Ok((_, _, mut tv)) = set.p1().get_mut(t) {
                    tv.0 = v;
                }
            }
        }
        if let Ok((mut p, mut r, mut v)) = set.p1().get_mut(e) {
            p.0 = hpos;
            v.0 = hvel;
            if let Some(a) = hangle {
                *r = Rotation::radians(a - FRAC_PI_2);
            }
        }
        if overspeed {
            commands.entity(e).try_insert(OverspeedAllowance(hvel.length()));
        }
        if let Ok((mut c, _)) = set.p2().get_mut(e) {
            c.current = crew.max(0);
        }
        g.last_crew = crew.max(0);
        batt.current = (g.fuel.max(0.0).floor() as i32).clamp(0, batt.max);
        // Carrier: follows the hero at 80 u/s, turning 45°/s, shy of planets.
        if let Some((mid, _, mpos, mang, _)) = moron {
            let da_max = 45.0_f32.to_radians() * dt;
            let mut a = mang;
            let near_planet = planets.iter().find(|(pp, r)| md(mpos, *pp).length() < 8.0 * r);
            if let Some((pp, _)) = near_planet {
                let da = wrap_pi(dir_angle(md(mpos, *pp)) - a);
                if da.abs() < 0.5 * PI {
                    a -= da.signum() * da_max;
                } else if da.abs() > 0.7 * PI {
                    a += da.signum() * da_max;
                }
            } else {
                a += wrap_pi(dir_angle(md(mpos, hpos)) - a).clamp(-da_max, da_max);
            }
            if let Ok((_, mut r, mut v)) = set.p1().get_mut(mid) {
                let mut nv = tw_accel(v.0, unit(a) * 100.0 * dt, 80.0);
                if nv.length() > 80.0 {
                    nv *= 1.0 - 0.1 * dt;
                }
                v.0 = nv;
                *r = Rotation::radians(a - FRAC_PI_2);
            }
        }
        st.gerhe = Some(g);
    }
}

// ---------------------------------------------------------------------
// Gerbillian Orion
// ---------------------------------------------------------------------

const JAD_BLAST: f32 = 6.0 * RANGE;

/// Gerbillian Orion: six missiles eased out sideways that ignite after 0.2 s
/// and burn forward with a wiggle; the special drops a warhead astern
/// that detonates (once 80 units clear) when the special is released —
/// it hurts everything in 240 units except the Orion itself when the
/// blast is behind it, and kicks everything away (an Orion drive).
fn tick_geror(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    bombs: Query<(), With<JadBomb>>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B3State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Geror {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if st.linked.is_some_and(|b| bombs.get(b).is_err()) {
            st.linked = None;
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, batt.current, s.weapon_drain) {
            for i in 1..=3 {
                for side in [-1.0_f32, 1.0] {
                    let mut a = 10.0 * i as f32;
                    if side > 0.0 {
                        a = -a + 290.0;
                    } else {
                        a += 70.0;
                    }
                    let launch = turn(fwd(rot), -a.to_radians());
                    let m = shot(&mut commands, &assets, e, pos.0, launch, vel.0, 4.0 * VEL * i as f32, 1, 10.0, sp("geror", "shot_a0_00_bmp.png"), 44.0);
                    commands.entity(m).insert((
                        rotation_for(fwd(rot)),
                        OrionMissile { side, launch, age: 0.0, stage: 0, stage_t: 0.2, facing: fwd(rot), wiggle_t: 0.0 },
                    ));
                }
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if st.linked.is_none() && gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, batt.current, s.special_drain) {
            let at = local(pos.0, rot, Vec2::new(0.0, -40.0));
            let b = body(&mut commands, assets.load(sp("geror", "shot_c0_00_bmp.png")), 32.0, at, rotation_for(-fwd(rot)), vel.0 - fwd(rot) * 20.0 * VEL);
            // `JadWarhead` is a Missile ([Special] Armour 3, no contact
            // damage); killing it detonates it (`animateExplosion`).
            commands.entity(b).insert((JadBomb { owner: e, slot }, super::TwlHittable { planet: false, despawn: false, ..super::TwlHittable::shot(slot, 10.0, 3, 0) }));
            st.linked = Some(b);
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

fn tick_orion_missiles(mut commands: Commands, time: Res<Time<Physics>>, mut q: Query<(Entity, &mut OrionMissile, &mut Projectile, &mut LinearVelocity)>) {
    let dt = time.delta_secs();
    let accel = 15.0 * 0.48 / 1.5 / 2500.0 * 1.0e6;
    let max = 75.0 * VEL;
    // scale_acceleration(7) in world units, per unit of speed.
    let wiggle = 7.0 * 0.48 / 2500.0 * 1000.0;
    for (e, mut m, mut p, mut v) in &mut q {
        m.age += dt;
        p.lifetime = 10.0;
        match m.stage {
            0 => {
                m.stage_t -= dt;
                if m.stage_t < 0.0 {
                    m.stage = 1;
                    m.stage_t = 0.6;
                    v.0 = turn(m.launch, -FRAC_PI_2 * m.side) * 500.0;
                }
                continue;
            }
            1 => {
                v.0 = tw_accel(v.0, m.facing * accel * dt, max);
                m.stage_t -= dt;
                if m.stage_t < 0.0 {
                    m.stage = 2;
                    m.stage_t = 1.05;
                }
            }
            _ => {
                m.stage_t -= dt;
                if m.stage_t <= 0.0 {
                    commands.entity(e).sim_despawn();
                    continue;
                }
            }
        }
        m.wiggle_t += dt;
        let a = (TAU * m.wiggle_t + FRAC_PI_2 * m.side).sin();
        let n = Vec2::new(v.0.y, -v.0.x);
        v.0 += wiggle * a * n * dt;
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_jad_bombs(
    mut commands: Commands,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    bombs: Query<(Entity, &JadBomb, &Position, Has<super::TwlDestroyed>), Without<Ship>>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    owners: Query<&Ship>,
    asteroids: Query<(Entity, &Position, &Asteroid), Without<Ship>>,
    planets: Query<(&Position, &Planet), Without<Ship>>,
    mut set: ParamSet<(ShipInfoQuery, Query<(&mut LinearVelocity, &mut Crew, Option<&ShieldActive>), With<Ship>>)>,
) {
    let ships = gather(&set.p0());
    let mut blasts: Vec<((u32, u32), Entity, usize, Vec2)> = Vec::new();
    for (be, b, bp, shot_down) in &bombs {
        let owner = ships.iter().find(|s| s.e == b.owner);
        let release = shot_down || match owner {
            None => true,
            Some(o) => md(bp.0, o.pos).length() > 2.0 * RANGE && !inputs.pressed(o.slot, input::INPUT_SPECIAL),
        };
        let contact = ships.iter().any(|s| crate::ship::hostile(s.slot, b.slot) && md(bp.0, s.pos).length() < s.radius + 10.0)
            || asteroids.iter().any(|(_, ap, a)| md(bp.0, ap.0).length() < a.radius + 10.0)
            || planets.iter().any(|(pp, pl)| md(bp.0, pp.0).length() < pl.radius + 10.0);
        if release || contact {
            blasts.push((pos_bits(bp.0), be, b.slot, bp.0));
        }
    }
    blasts.sort_by_key(|b| b.0);
    let kick = 60.0 * VEL;
    let boost_max = 70.0 * VEL;
    let mut killed: Vec<Entity> = Vec::new();
    let mut bodies = set.p1();
    for (_, be, slot, centre) in blasts {
        commands.entity(be).sim_despawn();
        let frames = load_frames(&assets, "geror", (0..10).map(|i| format!("shot_d_{i:02}_tga.png")));
        spawn_fx(&mut commands, frames, 0.05, None, centre, None, 2.0 * JAD_BLAST * 0.6);
        let mut hit: Vec<&ShipInfo> = ships.iter().filter(|s| md(centre, s.pos).length() < JAD_BLAST).collect();
        hit.sort_by_key(|s| pos_bits(s.pos));
        for s in hit {
            let to = md(centre, s.pos);
            let r = (JAD_BLAST - to.length()) / JAD_BLAST;
            let dir = to.normalize_or_zero();
            let Ok((mut v, mut crew, sh)) = bodies.get_mut(s.e) else { continue };
            // The Orion's own pusher plate shrugs off a blast from astern
            // (TW compares `iround` radians, i.e. a ±0.5 rad cone).
            let heading = dir_angle(fwd(&Rotation::radians(s.angle)));
            let safe = !crate::ship::hostile(s.slot, slot) && wrap_pi(dir_angle(dir) - heading).abs() < 0.5;
            if !safe {
                hurt(&mut crew, sh, (r * 5.0).ceil() as i32);
            }
            v.0 = tw_accel(v.0, dir * kick * r / s.mass.max(1.0).sqrt(), boost_max);
            commands.entity(s.e).try_insert(OverspeedAllowance(v.0.length()));
        }
        for (se, sp_, _) in enemy_shots(&shots, &owners, slot) {
            if md(centre, sp_).length() < JAD_BLAST && !killed.contains(&se) {
                killed.push(se);
                commands.entity(se).sim_despawn();
            }
        }
        for (ae, ap, _) in &asteroids {
            if md(centre, ap.0).length() < JAD_BLAST && !killed.contains(&ae) {
                killed.push(ae);
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ap.0, 24.0);
                commands.entity(ae).sim_despawn();
            }
        }
    }
}

fn animate_orion(assets: Res<AssetServer>, mut q: Query<(&OrionMissile, &mut Sprite)>) {
    for (m, mut s) in &mut q {
        let f = if m.stage == 1 { "shot_a1_00_bmp.png" } else { "shot_a0_00_bmp.png" };
        s.image = assets.load(sp("geror", f));
    }
}

/// Visual-only smoke puff (never part of the simulation).
#[derive(Component)]
struct B3Smoke {
    age: f32,
}

fn orion_smoke(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut last: Local<i64>,
    missiles: Query<(&OrionMissile, &Position, &LinearVelocity)>,
    mut puffs: Query<(Entity, &mut B3Smoke, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (pe, mut p, mut s) in &mut puffs {
        p.age += dt;
        let i = (p.age / 0.1) as usize;
        if i >= 10 {
            commands.entity(pe).despawn();
            continue;
        }
        s.image = assets.load(sp("geror", &format!("shot_e{i:04}_bmp.png")));
    }
    let k = (time.elapsed_secs_f64() / 0.075) as i64;
    if k == *last {
        return;
    }
    *last = k;
    for (m, pos, v) in &missiles {
        if m.stage == 0 {
            continue;
        }
        let back = -v.0.normalize_or_zero();
        let side = back.perp() * (((k as f32) * 1.7 + m.side * 3.1).sin() * 5.0);
        let at = pos.0 + back * 40.0 + side;
        commands.spawn((
            B3Smoke { age: 0.0 },
            Sprite { image: assets.load(sp("geror", "shot_e0000_bmp.png")), custom_size: Some(Vec2::splat(14.0)), ..default() },
            Transform::from_translation(at.extend(0.4)),
        ));
    }
}

// ---------------------------------------------------------------------
// Glathriel Destroyer
// ---------------------------------------------------------------------

/// Glathriel: a missile that, once 400 units out, bursts into a fan of
/// five short lasers (2 damage each) when a ship is within 256 units and
/// ±30° ahead of it; the special sprays two fast short-range missiles.
#[allow(clippy::type_complexity)]
fn tick_glads(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B3State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Glads {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, batt.current, s.weapon_drain) {
            let speed = 80.0 * VEL;
            let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 14.0)), fwd(rot), vel.0, speed, 2, 48.0 * RANGE / speed, sp("glads", "shot_a00_bmp.png"), 30.0);
            commands.entity(m).insert((B3Face, GladsMissile { age: 0.0, speed }));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, batt.current, s.special_drain) {
            let mut rng = rand.keyed(crate::rng::salt("glads"), crate::rng::ship_key(slot, pos.0));
            let speed = 110.0 * VEL;
            for _ in 0..2 {
                let a = rng.signed_unit() * 30.0_f32.to_radians();
                let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 26.0)), turn(fwd(rot), a), vel.0, speed, 1, 10.0 * RANGE / speed, sp("glads", "shot_c00_bmp.png"), 18.0);
                commands.entity(m).insert(B3Face);
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Distance along a ray (unit `d`) to a circle, if it hits within `len`.
fn ray_circle(o: Vec2, d: Vec2, c: Vec2, r: f32, len: f32) -> Option<f32> {
    let oc = md(o, c);
    let t = oc.dot(d);
    let perp2 = oc.length_squared() - t * t;
    if perp2 > r * r {
        return None;
    }
    let th = t - (r * r - perp2).sqrt();
    let th = if oc.length() < r { 0.0 } else { th };
    (th >= 0.0 && th <= len).then_some(th)
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_glads_missiles(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    mut missiles: Query<(Entity, &Projectile, &mut GladsMissile, &Position, &LinearVelocity), (Without<Ship>, Without<Asteroid>)>,
    mut spots: Query<(Entity, &mut GladsSpot)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
    mut lw: ResMut<super::LaserWorld>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let laser_range = 8.0 * RANGE;
    let sweep = 30.0_f32.to_radians();
    for (se, mut s) in &mut spots {
        s.age += dt;
        if s.age >= 0.5 {
            commands.entity(se).sim_despawn();
        }
    }
    for (me, p, mut m, mpos, mvel) in &mut missiles {
        m.age += dt;
        if m.age * m.speed <= 10.0 * RANGE {
            continue;
        }
        let Ok(owner) = owners.get(p.owner) else { continue };
        let slot = owner.player_slot;
        let heading = mvel.0.normalize_or_zero();
        let trigger = ships.iter().any(|t| {
            let to = md(mpos.0, t.pos);
            crate::ship::hostile(t.slot, slot) && !t.invisible && to.length() < laser_range * 0.8 && wrap_pi(dir_angle(to) - dir_angle(heading)).abs() < sweep
        });
        if !trigger {
            continue;
        }
        commands.entity(me).sim_despawn();
        let mut ends = Vec::new();
        for k in 0..5 {
            let d = turn(heading, 2.0 * sweep * (-2.0 + k as f32) / 5.0);
            // Nearest enemy ship; then the shared laser obstacles (enemy
            // shots, asteroids, planets) may cut the beam first.
            let mut best: Option<(f32, Entity)> = None;
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                if let Some(h) = ray_circle(mpos.0, d, t.pos, t.radius, laser_range) {
                    if best.map_or(true, |b| h < b.0) {
                        best = Some((h, t.e));
                    }
                }
            }
            let (len, ship_hit) = lw.trace(&mut commands, &assets, mpos.0, d, laser_range, slot, best.map(|b| b.0), 2);
            ends.push(mpos.0 + d * len);
            if let (true, Some((_, t))) = (ship_hit, best) {
                if let Ok((mut crew, sh)) = crews.get_mut(t) {
                    hurt(&mut crew, sh, 2);
                }
            }
        }
        commands.spawn((GladsSpot { age: 0.0, origin: mpos.0, ends }, Transform::from_translation(mpos.0.extend(0.6))));
    }
}

fn draw_glads_spots(mut gizmos: Gizmos, q: Query<&GladsSpot>) {
    for s in &q {
        let r = s.age / 0.5;
        let a = (1.0 - r) * (1.0 - r);
        gizmos.circle_2d(Isometry2d::from_translation(s.origin), (80.0 * r).max(1.0), Color::srgba(1.0, 1.0, 1.0 - r, a));
        if s.age < 0.1 {
            for e in &s.ends {
                gizmos.line_2d(s.origin, *e, Color::srgb(1.0, 1.0, 1.0));
            }
        }
    }
}

// ---------------------------------------------------------------------
// Gluta Sensor
// ---------------------------------------------------------------------

const GLUSE_TAG_S: f32 = 15.0;

/// Gluta: the special fans out seven marker beacons; a beacon that hits
/// a ship tags it for 15 s (up to three tags). Each shot of the primary
/// sends one homing missile at every tagged ship (or a straight one when
/// nothing is tagged).
#[allow(clippy::type_complexity)]
fn tick_gluse(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    alive: Query<(), With<Ship>>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B3State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Gluse {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        for tag in st.tags.iter_mut() {
            if let Some(t) = tag.0 {
                if alive.get(t).is_err() || tag.1 >= GLUSE_TAG_S {
                    *tag = (None, 0.0);
                } else {
                    tag.1 += dt;
                }
            }
        }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, batt.current, s.weapon_drain) {
            let speed = 100.0 * VEL;
            let a = rot.sin.atan2(rot.cos);
            let xpos = 10.0 * (a + 51.42_f32.to_radians()).cos();
            let at = local(pos.0, rot, Vec2::new(xpos, 75.0));
            let targets: Vec<Entity> = st.tags.iter().filter_map(|t| t.0).collect();
            let spawn = |commands: &mut Commands, target: Option<Entity>| {
                let m = shot(commands, &assets, e, at, fwd(rot), Vec2::ZERO, speed, 1, 25.0 * RANGE / speed, sp("gluse", "shot_a01.png"), 16.0);
                commands.entity(m).insert(B3Face);
                if target.is_some() {
                    commands.entity(m).insert(Homing { target, turn_rate: sc2_turning(2.0) });
                }
            };
            if targets.is_empty() {
                spawn(&mut commands, None);
            }
            for t in targets {
                spawn(&mut commands, Some(t));
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, batt.current, s.special_drain) {
            let speed = 85.0 * VEL;
            let life = 16.0 * RANGE / speed;
            for k in 0..7 {
                let off = (-30.0 + k as f32 * 60.0 / 7.0).to_radians();
                let m = shot(&mut commands, &assets, e, pos.0, turn(fwd(rot), -off), vel.0, speed, 0, life, sp("gluse", "shot_c01.png"), 16.0);
                commands.entity(m).insert((
                    GluseMarker,
                    B3LifeAnim { frames: load_frames(&assets, "gluse", (1..=5).map(|i| format!("shot_c{i:02}.png"))), total: life },
                ));
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Beacons that hit an enemy ship tag it (applied in slot order).
fn gluse_marker_hits(
    mut reader: MessageReader<CollisionStart>,
    markers: Query<&Projectile, With<GluseMarker>>,
    ships: Query<&Ship>,
    mut states: Query<&mut B3State>,
) {
    let mut hits: Vec<(usize, usize, Entity, Entity)> = Vec::new();
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            let Ok(p) = markers.get(a) else { continue };
            let (Ok(victim), Ok(firer)) = (ships.get(b), ships.get(p.owner)) else { continue };
            if !crate::ship::hostile(victim.player_slot, firer.player_slot) {
                continue;
            }
            hits.push((firer.player_slot, victim.player_slot, p.owner, b));
        }
    }
    hits.sort_by_key(|h| (h.0, h.1));
    hits.dedup_by_key(|h| (h.2, h.3));
    for (_, _, owner, victim) in hits {
        let Ok(mut st) = states.get_mut(owner) else { continue };
        if let Some(t) = st.tags.iter_mut().find(|t| t.0 == Some(victim)) {
            t.1 = 0.0;
            continue;
        }
        let mut idx = 0;
        for n in 0..st.tags.len() {
            if st.tags[idx].0.is_none() {
                continue;
            }
            if st.tags[n].0.is_none() {
                idx = n;
                continue;
            }
            if st.tags[n].1 >= st.tags[idx].1 {
                idx = n;
            }
        }
        st.tags[idx] = (Some(victim), 0.0);
    }
}

fn draw_gluse_tags(time: Res<Time>, mut gizmos: Gizmos, q: Query<(&B3State, &ShipClass)>, ships: Query<(&Position, &ShipClass), With<Ship>>) {
    let blink = (time.elapsed_secs() * 8.0).sin() * 0.5 + 0.5;
    for (st, class) in &q {
        if *class != ShipClass::Gluse {
            continue;
        }
        for (t, _) in st.tags.iter() {
            if let Some((p, c)) = t.and_then(|t| ships.get(t).ok()) {
                let r = crate::ship::physics_spec(*c).collider_radius + 6.0;
                gizmos.circle_2d(Isometry2d::from_translation(p.0), r, Color::srgba(1.0, 0.15, 0.1, 0.4 + 0.6 * blink));
            }
        }
    }
}

// ---------------------------------------------------------------------
// Shared upkeep + visuals
// ---------------------------------------------------------------------

fn face_velocity(mut q: Query<(&LinearVelocity, &mut Rotation), With<B3Face>>) {
    for (v, mut r) in &mut q {
        if v.0.length_squared() > 1.0 {
            *r = rotation_for(v.0);
        }
    }
}

fn tick_fx(mut commands: Commands, time: Res<Time<Physics>>, follow: Query<&Position>, mut q: Query<(Entity, &mut B3Fx, &mut Transform)>) {
    let dt = time.delta_secs();
    for (e, mut fx, mut tf) in &mut q {
        fx.age += dt;
        if fx.age >= fx.life {
            commands.entity(e).sim_despawn();
            continue;
        }
        if let Some(p) = fx.follow.and_then(|f| follow.get(f).ok()) {
            tf.translation.x = p.0.x;
            tf.translation.y = p.0.y;
        }
    }
}

fn animate_fx(mut q: Query<(&B3Fx, &mut Sprite)>) {
    for (fx, mut s) in &mut q {
        if fx.frames.is_empty() {
            continue;
        }
        let i = (fx.age / fx.frame_s.max(1e-3)) as usize % fx.frames.len();
        s.image = fx.frames[i].clone();
    }
}

fn animate_life(mut q: Query<(&Projectile, &B3LifeAnim, &mut Sprite)>) {
    for (p, a, mut s) in &mut q {
        let n = a.frames.len();
        if n == 0 {
            continue;
        }
        let f = (1.0 - p.lifetime / a.total.max(1e-3)).clamp(0.0, 0.9999);
        s.image = a.frames[(f * n as f32) as usize].clone();
    }
}

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            ((
                (
                    tick_earc3,
                    tick_estgu,
                    est_platform_hits.before(crate::ship::handle_projectile_hits),
                    tick_est_platforms,
                    tick_fiear,
                    tick_fopsl,
                    tick_fop_orbs.after(tick_fopsl),
                    tick_forsh,
                    tick_forsh_bolts,
                    tick_fweav,
                    tick_fw_feathers,
                    tick_fw_crystals,
                ),
                (
                    tick_garty,
                    tick_gar_shots,
                    tick_gerhe,
                    tick_geror,
                    tick_orion_missiles,
                    tick_jad_bombs,
                    tick_glads,
                    tick_glads_missiles,
                    tick_gluse,
                    gluse_marker_hits.before(crate::ship::handle_projectile_hits),
                    face_velocity,
                    tick_fx,
                ),
            )
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(
            Update,
            (
                draw_earc3_beams,
                animate_est_platforms,
                draw_fiear_repulsor,
                animate_forsh_bolts,
                animate_gar_shots,
                animate_orion,
                orion_smoke,
                draw_glads_spots,
                draw_gluse_tags,
                animate_fx,
                animate_life,
            ),
        );
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B3State>()
        .rollback_component::<B3Face>()
        .rollback_component::<B3Fx>()
        .rollback_component::<B3LifeAnim>()
        .rollback_component::<EstPlatform>()
        .rollback_component::<EstRelay>()
        .rollback_component::<FopOrb>()
        .rollback_component::<ForshBolt>()
        .rollback_component::<FwCrystal>()
        .rollback_component::<FwFeather>()
        .rollback_component::<GarShot>()
        .rollback_component::<GerMorons>()
        .rollback_component::<OrionMissile>()
        .rollback_component::<JadBomb>()
        .rollback_component::<GladsMissile>()
        .rollback_component::<GladsSpot>()
        .rollback_component::<GluseMarker>();
}
