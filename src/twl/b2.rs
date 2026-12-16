//! TW-Light ports, batch b2: choex, clofl, conca, conho, crapl, crore, deees, djila, dragr, ducla, earc2.
//! Ported from `reference/tw-light/src/ships/shp<code>.cpp` + `.ini`.
//!
//! Chorali Extractor (choex), Clowan Flurry (clofl), Confed Cargotran
//! (conca), Confederation Hornet (conho), Crash Planetoid (crapl), Crome
//! Revenant (crore), Deep Space Essence (deees), Djinni Lancer (djila),
//! Drax Gryphon (dragr), Ducly Lanternjaws (ducla) and Earthling Crusader
//! (earc2).
//!
//! Unit conversions follow `mhelpers.cpp` (see `crate::sc3`): velocity
//! ×9.6, range ×40, rates (f+1)·50 ms. One TW pixel is one world unit, so
//! a TW velocity in px/ms is ×1000 u/s and TW `MAX_SPEED` (1 px/ms) is
//! 1000 u/s. TW angles grow clockwise on screen; ours grow
//! counter-clockwise, which only flips the handedness of symmetric
//! effects. Mechanics that the original evaluates once per TW game frame
//! with a random draw (Chorali tractor beams, Ducly lantern) run on a
//! 25 ms accumulator so their rates match.
//!
//! Netplay: all state lives in rollback-registered components; random
//! draws use `SimRand` keyed on entity state; anything that touches
//! another entity is either commutative (crew loss) or collected and
//! applied in an order derived from component state.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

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
    ShipClass::Choex,
    ShipClass::Clofl,
    ShipClass::Conca,
    ShipClass::Conho,
    ShipClass::Crapl,
    ShipClass::Crore,
    ShipClass::Deees,
    ShipClass::Djila,
    ShipClass::Dragr,
    ShipClass::Ducla,
    ShipClass::Earc2,
];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// TW `MAX_SPEED` = 1 px/ms.
const MAX_SPEED: f32 = 1000.0;
/// TW game frame (TicRate 40).
const TW_FRAME: f32 = 0.025;
/// `scale_acceleration(a)` in u/s².
const ACC: f32 = 0.48 / 0.05 / 0.05;

fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    let r = match class {
        ShipClass::Choex => 30.0,
        ShipClass::Clofl => 24.0,
        ShipClass::Conca => 15.0,
        ShipClass::Conho => 14.0,
        ShipClass::Crapl => 24.0,
        ShipClass::Crore => 26.0,
        ShipClass::Deees => 32.0,
        ShipClass::Djila => 18.0,
        ShipClass::Dragr => 22.0,
        ShipClass::Ducla => 26.0,
        ShipClass::Earc2 => 26.0,
        _ => return None,
    };
    Some(r)
}

pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    // Every ship here is driven by this module's own systems.
    None
}

/// conca: 64 frames `ship_xNN_bmp.png`, 0 = north but numbered
/// clockwise. crore: `ship_sNN_bmp.png`, 0 = north, counter-clockwise.
/// The single-image ships (clofl crapl deees djila ducla) are handled by
/// the shared single-sprite support.
pub fn rotation_frame_filename(class: ShipClass, frame: usize) -> Option<String> {
    match class {
        ShipClass::Conca => Some(format!("ship_x{:02}_bmp.png", (64 - frame % 64) % 64)),
        ShipClass::Crore => Some(format!("ship_s{:02}_bmp.png", frame % 64)),
        _ => None,
    }
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    let mut st = B2State::default();
    match class {
        // Hornet: crew = 1 + shield (Thickness 8).
        ShipClass::Conho => {
            ec.insert(Crew { current: 9, max: 9 });
        }
        // Djinni: 6 real crew + 6 shield; regen waits 5 s.
        ShipClass::Djila => {
            ec.insert(Crew { current: 12, max: 12 });
            st.value = 6.0;
            st.timer_a = 5.0;
            st.timer_b = 5.0;
        }
        ShipClass::Ducla => {
            st.value = 0.2; // lantern intensity
            ec.with_children(|c| {
                for (i, size) in [(2usize, 110.0), (3, 110.0), (4, 24.0), (5, 24.0)] {
                    c.spawn((
                        DuclaPart(i as u8 - 2),
                        Sprite {
                            image: assets.load(format!("ships/ducla/sprites/ship_s{:02}.png", i)),
                            custom_size: Some(Vec2::splat(size)),
                            ..default()
                        },
                        Transform::from_xyz(0.0, 0.0, -0.01),
                    ));
                }
            });
        }
        ShipClass::Crore => {
            let frames = (0..64).map(|i| assets.load(format!("ships/crore/sprites/shot_c{:02}_bmp.png", i))).collect();
            ec.insert(crate::sc3::AltLook { frames, on: false, flicker: false });
        }
        _ => {}
    }
    ec.insert(st);
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// A short-lived line drawn by `draw_b2` (lasers, tractor beams).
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
pub struct B2State {
    pub weapon_cd: f32,
    /// `weapon_cd` as last seen by `ship::recharge_reset_on_fire`; a rise
    /// since then means the weapon fired.
    pub cd_seen: f32,
    pub special_cd: f32,
    pub timer_a: f32,
    pub timer_b: f32,
    pub timer_c: f32,
    /// 25 ms TW-frame accumulator.
    pub acc: f32,
    pub count: u32,
    pub flag: bool,
    pub flag2: bool,
    pub batt_lock: i32,
    pub value: f32,
    pub arm: f32,
    pub ent: Option<Entity>,
    pub grab_ship: bool,
    pub grab_dist: f32,
    pub old_heading: f32,
    pub dir: Vec2,
    pub fx: Vec<LineFx>,
    /// (entity, accumulator / rehit timer)
    pub hits: Vec<(Entity, f32)>,
    pub hits2: Vec<(Entity, f32)>,
}

/// Chorali asteroid missile (draws a cosmetic tractor line home).
#[derive(Component, Debug, Clone)]
pub struct ChoexRock {
    pub owner: Entity,
}

/// Asteroid mined out of a planet by the Chorali tractor.
#[derive(Component, Debug, Clone)]
pub struct ChoexDebris {
    pub owner: Entity,
}

/// Clowan homing mass shot (`MassShot`).
#[derive(Component, Debug, Clone)]
pub struct MassShot {
    pub target: Entity,
    pub angle: f32,
    pub max_speed: f32,
    pub turn: f32,
    pub exist: f32,
    pub accel: bool,
}

/// Clowan gravity shot in flight (becomes a well on release).
#[derive(Component, Debug, Clone)]
pub struct GravShotTag;

/// Clowan gravity well.
#[derive(Component, Debug, Clone)]
pub struct GravWell {
    pub owner: Entity,
    pub age: f32,
}

/// Cargotran crate: attached links form the towed train, free ones are
/// mines that explode when damaged.
#[derive(Component, Debug, Clone)]
pub struct CargoLink {
    pub owner: Entity,
    pub slot: usize,
    pub index: u32,
    pub attached: bool,
    pub angle: f32,
}

/// Crash Planetoid asteroid under guidance.
#[derive(Component, Debug, Clone)]
pub struct CrashRock {
    pub owner: Entity,
    pub angle: f32,
}

/// Crome charged shot: explodes at the end of its range or on a hit.
#[derive(Component, Debug, Clone)]
pub struct CromeShot {
    pub life: f32,
    pub total: f32,
    pub exploded: bool,
}

/// Deep Space warrior: crew sent out to drain enemies, flies home.
#[derive(Component, Debug, Clone)]
pub struct Warrior {
    pub owner: Entity,
    pub slot: usize,
    pub target: Option<Entity>,
    pub traveled: f32,
    pub heading: f32,
    pub drain: f32,
    pub age: f32,
}

/// Drax mine: anti-missile decoy.
#[derive(Component, Debug, Clone)]
pub struct DraxMine {
    pub owner: Entity,
    pub slot: usize,
    pub moving: f32,
    pub hp: i32,
    pub age: f32,
}

/// An enemy homing shot lured onto a Drax mine.
#[derive(Component, Debug, Clone)]
pub struct MineLure {
    pub mine: Entity,
    pub turn: f32,
}

/// Earthling Crusader fusion blast with focus-limited homing.
#[derive(Component, Debug, Clone)]
pub struct FusionBlast {
    pub target: Option<Entity>,
    pub angle: f32,
    pub traveled: f32,
    pub age: f32,
}

/// Visual: frame animation spawned by the simulation (explosions, sparks).
#[derive(Component, Debug, Clone)]
pub struct B2Fx {
    pub frames: Vec<Handle<Image>>,
    pub frame_s: f32,
    pub age: f32,
}

/// Visual: Ducly arm / jaw child sprite (0 left arm, 1 right arm, 2 left jaw, 3 right jaw).
#[derive(Component, Debug, Clone)]
pub struct DuclaPart(pub u8);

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

/// Let a ship keep a speed above its cap (TW `accelerate(..., MAX_SPEED)`).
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

/// Segment (a→b, b given relative to a) against a circle.
fn seg_circle(a: Vec2, ab: Vec2, c: Vec2, r: f32) -> bool {
    let ac = md(a, c);
    let t = (ac.dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    (ac - ab * t).length_squared() < r * r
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

fn spawn_fx(commands: &mut Commands, assets: &AssetServer, at: Vec2, vel: Vec2, paths: Vec<String>, frame_s: f32, size: f32) {
    let frames: Vec<Handle<Image>> = paths.into_iter().map(|p| assets.load(p)).collect();
    commands.spawn((
        Sprite { image: frames.first().cloned().unwrap_or_default(), custom_size: Some(Vec2::splat(size)), ..default() },
        B2Fx { frames, frame_s, age: 0.0 },
        Transform::from_translation(at.extend(0.7)),
        RigidBody::Kinematic,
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
    class: ShipClass,
    lock: Option<Entity>,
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
            angle: angle_of(r),
            radius: crate::ship::physics_spec(*c).collider_radius,
            mass: s.stats.mass,
            class: *c,
            lock: s.target,
            invisible: inv,
        })
        .collect()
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

fn hurt(crew: &mut Crew, shield: Option<&ShieldActive>, dmg: i32) {
    let f = shield.map_or(1.0, |s| s.damage_factor);
    let d = ((dmg as f32) * f).round() as i32;
    crew.current = (crew.current - d.max(0)).max(0);
}

fn gate(held: bool, cd: f32, batt: &Battery, drain: i32) -> bool {
    held && cd <= 0.0 && batt.current >= drain
}

fn tick_cds(st: &mut B2State, dt: f32) {
    if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
    if st.special_cd > 0.0 { st.special_cd -= dt; }
}

fn my_radius(class: ShipClass) -> f32 {
    crate::ship::physics_spec(class).collider_radius
}

/// `PointLaser` volley (Djinni / Crusader specials): 1 damage to every
/// enemy ship, shot and asteroid in range. Returns whether anything was hit.
#[allow(clippy::too_many_arguments)]
fn point_lasers(
    commands: &mut Commands,
    assets: &AssetServer,
    st: &mut B2State,
    origin: Vec2,
    slot: usize,
    range: f32,
    color: [f32; 3],
    ships: &[ShipInfo],
    shots: &[(Entity, usize, Vec2, i32)],
    rocks: &[(Entity, Vec2, f32)],
    crews: &mut Query<(&mut Crew, Option<&ShieldActive>)>,
) -> bool {
    let mut any = false;
    for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot) && !t.invisible) {
        if md(origin, t.pos).length() < range + t.radius {
            any = true;
            if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                hurt(&mut c, sh, 1);
            }
            st.fx.push(LineFx { a: origin, b: origin + md(origin, t.pos), life: 0.1, color });
        }
    }
    for (se, sl, sp, _) in shots {
        if crate::ship::hostile(*sl, slot) && md(origin, *sp).length() < range {
            any = true;
            commands.entity(*se).sim_despawn();
            st.fx.push(LineFx { a: origin, b: origin + md(origin, *sp), life: 0.1, color });
        }
    }
    for (re, rp, rr) in rocks {
        if md(origin, *rp).length() < range + rr {
            any = true;
            crate::ship::spawn_asteroid_explosion(commands, assets, *rp, 24.0);
            commands.entity(*re).sim_despawn();
            st.fx.push(LineFx { a: origin, b: origin + md(origin, *rp), life: 0.1, color });
        }
    }
    any
}

fn enemy_shots(shots: &Query<(Entity, &Projectile, &Position), Without<Ship>>, owners: &Query<&Ship>) -> Vec<(Entity, usize, Vec2, i32)> {
    let mut v: Vec<(Entity, usize, Vec2, i32)> = shots
        .iter()
        .map(|(e, p, sp)| (e, owners.get(p.owner).map(|o| o.player_slot).unwrap_or(usize::MAX), sp.0, p.damage))
        .collect();
    v.sort_by_key(|s| bits(s.2));
    v
}

// ---------------------------------------------------------------------
// Chorali Extractor
// ---------------------------------------------------------------------

enum ChoOp {
    Vel(Entity, Vec2, f32),
    Turn(Entity, f32),
    Place(Entity, Vec2, Vec2),
}

/// Fire toggles a 6 s tractor drill (fan of 1-3 random beams that reel
/// in ships and asteroids, twist ships, repel shots and mine asteroids
/// out of planets). Touching a ship or asteroid while drilling grabs it
/// and carries it in front of the nose (a grabbed ship's helm is
/// locked). Fire again releases a ship, or turns a grabbed asteroid into
/// a homing missile. Special hurls the ship (and its catch) toward the
/// nearest planet.
#[allow(clippy::type_complexity)]
fn tick_choex(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    planets: Query<(&Position, &Planet), (Without<Ship>, Without<Asteroid>, Without<Projectile>)>,
    mut rocks: Query<(Entity, &Asteroid, &Position, &mut LinearVelocity, &Mass), (Without<Ship>, Without<Projectile>)>,
    mut shots: Query<(&Projectile, &Position, &mut LinearVelocity), (Without<Ship>, Without<Asteroid>)>,
    owners: Query<&Ship>,
    debris: Query<&ChoexDebris>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B2State, &mut Battery)>,
        Query<(Entity, &mut Position, &mut Rotation, &mut LinearVelocity, Option<&mut OverspeedAllowance>, &ShipPhysicsDerived), With<Ship>>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let mut ops: Vec<(usize, ChoOp)> = Vec::new();
    let mut rock_ops: Vec<(usize, Entity, Vec2, f32, Option<(Vec2, Vec2)>)> = Vec::new();
    let tractor_range = 6.0 * RANGE;
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut set.p1() {
        if *class != ShipClass::Choex {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let h = heading(rot);
        let me_r = my_radius(*class);
        if let Some(g) = st.ent {
            let alive = if st.grab_ship { ships.iter().any(|t| t.e == g) } else { rocks.get(g).is_ok() };
            if !alive {
                st.ent = None;
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
            if st.timer_a > 0.0 {
                match st.ent {
                    Some(g) if !st.grab_ship => {
                        if let Ok((_, ast, _, _, _)) = rocks.get(g) {
                            let speed = 55.0 * VEL;
                            let m = shot(
                                &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 120.0)), fwd(rot), vel.0, speed, 2,
                                40.0 * RANGE / speed, format!("asteroids/astero{:02}.png", ast.frame_idx), ast.radius * 2.2,
                            );
                            let target = pick_target(&ships, ship, pos.0).map(|t| t.e);
                            commands.entity(m).insert((Homing { target, turn_rate: sc2_turning(2.0) }, ChoexRock { owner: e }));
                            commands.entity(g).sim_despawn();
                        }
                        st.ent = None;
                    }
                    _ => {
                        st.timer_a = 0.0;
                    }
                }
            } else {
                st.timer_a = 6.0;
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
            let planet = planets.iter().min_by(|a, b| md(pos.0, a.0 .0).length().total_cmp(&md(pos.0, b.0 .0).length()));
            if let Some((pp, _)) = planet {
                let dir = md(pos.0, pp.0).normalize_or_zero();
                let force = 255.0 * VEL;
                let grab_mass = match st.ent {
                    Some(g) if st.grab_ship => ships.iter().find(|t| t.e == g).map(|t| (g, t.mass)),
                    Some(g) => rocks.get(g).ok().map(|r| (g, r.4 .0)),
                    None => None,
                };
                match grab_mass {
                    Some((g, gm)) if gm > 0.0 => {
                        let dv = dir * force / (gm + s.mass);
                        if st.grab_ship {
                            ops.push((slot, ChoOp::Vel(g, dv, MAX_SPEED)));
                        } else {
                            rock_ops.push((slot, g, dv, MAX_SPEED, None));
                        }
                        ops.push((slot, ChoOp::Vel(e, dv, MAX_SPEED)));
                    }
                    _ => ops.push((slot, ChoOp::Vel(e, dir * force / s.mass.max(0.1), MAX_SPEED))),
                }
            }
        }
        if st.timer_a > 0.0 {
            if st.ent.is_none() {
                st.acc += dt;
                let mut k = 0u64;
                while st.acc >= TW_FRAME {
                    st.acc -= TW_FRAME;
                    k += 1;
                    let mut rng = rand.keyed(salt("choex"), ship_key(slot, pos.0) ^ k.wrapping_mul(0x9e37_79b9));
                    let n = rng.i32(1..=3);
                    for _ in 0..n {
                        let deg = (rng.i32(0..=59) - 30) as f32;
                        let dir = unit(h + deg.to_radians());
                        let color = [0.0, rng.i32(0..=160) as f32 / 255.0, rng.i32(160..=255) as f32 / 255.0];
                        // First thing along the beam.
                        #[derive(Clone, Copy)]
                        enum Hit {
                            Ship(ShipInfo),
                            Rock(Entity, f32),
                            Shot,
                            Planet(Vec2),
                        }
                        let mut best: Option<(f32, Hit)> = None;
                        let mut consider = |d: Option<f32>, hit: Hit| {
                            if let Some(d) = d {
                                if best.map_or(true, |(bd, _)| d < bd) {
                                    best = Some((d, hit));
                                }
                            }
                        };
                        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                            consider(ray_circle(pos.0, dir, tractor_range, t.pos, t.radius), Hit::Ship(*t));
                        }
                        for (re, ra, rp, _, rm) in rocks.iter() {
                            consider(ray_circle(pos.0, dir, tractor_range, rp.0, ra.radius), Hit::Rock(re, rm.0));
                        }
                        for (pp, pl) in planets.iter() {
                            consider(ray_circle(pos.0, dir, tractor_range, pp.0, pl.radius), Hit::Planet(pp.0));
                        }
                        // Shots: pick the closest by distance then position so the pick is order-free.
                        let mut cands: Vec<(f32, (u32, u32))> = Vec::new();
                        for (p, sp, _) in shots.iter() {
                            if owners.get(p.owner).map_or(false, |o| !crate::ship::hostile(o.player_slot, slot)) {
                                continue;
                            }
                            if let Some(d) = ray_circle(pos.0, dir, tractor_range, sp.0, 5.0) {
                                cands.push((d, bits(sp.0)));
                            }
                        }
                        cands.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                        if let Some((d, key)) = cands.first().copied() {
                            if best.map_or(true, |(bd, _)| d < bd) {
                                for (_, sp, mut sv) in shots.iter_mut() {
                                    if bits(sp.0) == key {
                                        let away = md(pos.0, sp.0).normalize_or_zero();
                                        sv.0 = tw_accel(sv.0, away * (14.0 / 20.0) * 1000.0, MAX_SPEED);
                                        break;
                                    }
                                }
                                best = Some((d, Hit::Shot));
                            }
                        }
                        let len = best.map_or(tractor_range, |(d, _)| d);
                        st.fx.push(LineFx { a: pos.0, b: pos.0 + dir * len, life: 0.05, color });
                        match best.map(|b| b.1) {
                            Some(Hit::Ship(t)) if t.mass > 0.0 => {
                                let to_src = md(t.pos, pos.0).normalize_or_zero();
                                ops.push((slot, ChoOp::Vel(t.e, to_src * 1.5 / (t.mass * 4.0) * 1000.0, 2000.0)));
                                let d = wrap_pi(t.angle + FRAC_PI_2 - atan(to_src));
                                let tw = 0.03 * PI;
                                ops.push((slot, ChoOp::Turn(t.e, if d >= 0.0 { tw } else { -tw })));
                            }
                            Some(Hit::Rock(re, m)) => {
                                if let Ok((_, _, rp, _, _)) = rocks.get(re) {
                                    let to_src = md(rp.0, pos.0).normalize_or_zero();
                                    rock_ops.push((slot, re, to_src * 1.5 / (m.max(0.1) * 4.0) * 1000.0, 2000.0, None));
                                }
                            }
                            Some(Hit::Planet(pp)) => {
                                let mine = debris.iter().filter(|d| d.owner == e).count();
                                if rng.i32(0..=99) <= 20 && mine < 16 {
                                    let at = pos.0 - md(pp, pos.0) * 0.5;
                                    let radius = 22.0 + rng.f32() * 16.0;
                                    let mass = 4.0 + rng.f32() * 3.0;
                                    let frame_idx = (1 + rng.usize_range(0..crate::ship::ASTEROID_FRAMES)) as u8;
                                    let pull = md(at, pos.0).normalize_or_zero() * (1.5 / (mass * 2.0) * 1000.0).min(6000.0);
                                    commands.spawn((
                                        Asteroid { radius, frame_idx },
                                        ChoexDebris { owner: e },
                                        Sprite {
                                            image: assets.load(format!("asteroids/astero{:02}.png", frame_idx)),
                                            custom_size: Some(Vec2::splat(radius * 2.2)),
                                            ..default()
                                        },
                                        Transform::from_translation(at.extend(0.1)),
                                        RigidBody::Dynamic,
                                        Collider::circle(radius),
                                        Mass(mass),
                                        Position(at),
                                        Restitution::new(0.7),
                                        Friction::new(0.0),
                                        LinearVelocity(pull),
                                        AngularVelocity(0.0),
                                        LinearDamping(0.0),
                                        AngularDamping(0.0),
                                        CollisionEventsEnabled,
                                    ));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                // Grab whatever the hull touches.
                if let Some(t) = ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)).find(|t| md(pos.0, t.pos).length() < me_r + t.radius + 4.0) {
                    st.ent = Some(t.e);
                    st.grab_ship = true;
                    st.grab_dist = md(pos.0, t.pos).length() * 1.1;
                } else {
                    let mut near: Vec<(Entity, f32, (u32, u32))> = rocks
                        .iter()
                        .filter_map(|(re, ra, rp, _, _)| {
                            let d = md(pos.0, rp.0).length();
                            (d < me_r + ra.radius + 4.0).then_some((re, d, bits(rp.0)))
                        })
                        .collect();
                    near.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
                    if let Some((re, d, _)) = near.first().copied() {
                        st.ent = Some(re);
                        st.grab_ship = false;
                        st.grab_dist = d * 1.1;
                    }
                }
            }
            st.timer_a -= dt;
        } else {
            st.ent = None;
            st.acc = 0.0;
        }
        // Carry the catch in front of the nose.
        if let Some(g) = st.ent {
            let at = pos.0 + unit(h) * st.grab_dist;
            if st.grab_ship {
                if let Some(t) = ships.iter().find(|t| t.e == g) {
                    commands.entity(g).try_insert(ControlJam {
                        mask: input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST,
                        remaining: 0.05,
                    });
                    let to_src = md(t.pos, pos.0);
                    let d = wrap_pi(t.angle + FRAC_PI_2 - atan(to_src));
                    let tw = 0.03 * PI * dt / TW_FRAME;
                    let follow = wrap_pi(h - st.old_heading);
                    ops.push((slot, ChoOp::Turn(g, follow + if d >= 0.0 { tw } else { -tw })));
                    ops.push((slot, ChoOp::Place(g, at, vel.0)));
                }
            } else {
                rock_ops.push((slot, g, Vec2::ZERO, MAX_SPEED, Some((at, vel.0))));
            }
        }
        st.old_heading = h;
    }
    ops.sort_by_key(|o| o.0);
    rock_ops.sort_by_key(|o| o.0);
    let mut bodies = set.p2();
    for (_, op) in ops {
        match op {
            ChoOp::Vel(t, dv, max) => {
                if let Ok((te, _, _, mut v, allow, d)) = bodies.get_mut(t) {
                    v.0 = tw_accel(v.0, dv, max);
                    let sp = v.0.length();
                    allow_overspeed(&mut commands, te, allow, sp, d.speed_max);
                }
            }
            ChoOp::Turn(t, da) => {
                if let Ok((_, _, mut r, ..)) = bodies.get_mut(t) {
                    *r = Rotation::radians(angle_of(&r) + da);
                }
            }
            ChoOp::Place(t, p, v) => {
                if let Ok((_, mut tp, _, mut tv, ..)) = bodies.get_mut(t) {
                    tp.0 = p;
                    tv.0 = v;
                }
            }
        }
    }
    for (_, re, dv, max, place) in rock_ops {
        if let Ok((_, _, _, mut v, _)) = rocks.get_mut(re) {
            v.0 = tw_accel(v.0, dv, max);
            if let Some((_, pv)) = place {
                v.0 = pv;
            }
        }
        if let Some((p, _)) = place {
            commands.entity(re).try_insert(Position(p));
        }
    }
}

// ---------------------------------------------------------------------
// Clowan Flurry
// ---------------------------------------------------------------------

const CLOFL_FAN: [f32; 5] = [-0.6 * PI, -0.3 * PI, 0.0, 0.3 * PI, 0.6 * PI];

/// Fire: five homing mass shots fanned around the nose (needs a target).
/// Fire with special held: a cheap defensive fan of straight shots.
/// Special: launch a gravity shot; releasing special turns it into a
/// gravity well that pulls everything for 20 s.
#[allow(clippy::type_complexity)]
fn tick_clofl(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    gshots: Query<&Position, With<GravShotTag>>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B2State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let v0 = 20.0 * VEL;
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Clofl {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        let spec = inputs.pressed(slot, input::INPUT_SPECIAL);
        let rate = frames_s(s.weapon_rate as f32);
        let target = pick_target(&ships, ship, pos.0);
        if gate(fire, st.weapon_cd, &batt, s.weapon_drain) {
            if spec {
                // Defensive mode: costs 1 and a quarter of the reload.
                batt.current -= 1;
                st.weapon_cd += 0.25 * rate;
                if target.is_some() {
                    for a in CLOFL_FAN {
                        let off = Vec2::new(0.0, 25.0) + turn(Vec2::Y, a) * 22.0;
                        shot(&mut commands, &assets, e, local(pos.0, rot, off), turn(fwd(rot), a), Vec2::ZERO, v0, 1, 800.0 / v0, sprite_path("clofl", "shot_a01"), 8.0);
                    }
                }
            } else if let Some(t) = target {
                batt.current -= s.weapon_drain;
                st.weapon_cd += rate;
                for a in CLOFL_FAN {
                    let off = Vec2::new(0.0, 25.0) + turn(Vec2::Y, a) * 22.0;
                    let dir = turn(fwd(rot), a);
                    let m = shot(&mut commands, &assets, e, local(pos.0, rot, off), dir, vel.0, v0, 1, f32::INFINITY, sprite_path("clofl", "shot_a01"), 8.0);
                    commands.entity(m).insert(MassShot { target: t.e, angle: atan(dir), max_speed: v0, turn: sc2_turning(3.0), exist: 0.0, accel: false });
                }
            }
        }
        if st.ent.is_some_and(|g| gshots.get(g).is_err()) {
            st.ent = None;
        }
        if !fire && st.ent.is_none() && gate(spec, st.special_cd, &batt, s.special_drain) {
            let g = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 50.0)), fwd(rot), vel.0, 60.0 * VEL, 1, f32::INFINITY, sprite_path("clofl", "shot_d01"), 16.0);
            commands.entity(g).insert(GravShotTag);
            st.ent = Some(g);
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if let Some(g) = st.ent {
            if !spec {
                if let Ok(gp) = gshots.get(g) {
                    commands.spawn((GravWell { owner: e, age: 0.0 }, Position(gp.0), Transform::from_translation(gp.0.extend(0.2))));
                    commands.entity(g).sim_despawn();
                }
                st.ent = None;
            }
        }
    }
}

/// Gravity wells pull every ship, shot and asteroid; mass shots steer,
/// accelerate and get whipped faster inside wells and planet gravity.
#[allow(clippy::type_complexity)]
fn tick_clofl_fields(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    planets: Query<(&Position, &Planet), (Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut wells: Query<(Entity, &mut GravWell, &Position), (Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<
            (Entity, &Position, &mut LinearVelocity, Option<&mut MassShot>, Option<&Ship>, Option<&ShipPhysicsDerived>, Option<&mut OverspeedAllowance>, Option<&Rotation>),
            Or<(With<Ship>, With<Projectile>, With<Asteroid>)>,
        >,
    )>,
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    let mut active: Vec<(Vec2, Entity, f32)> = Vec::new();
    for (we, mut w, wp) in &mut wells {
        w.age += dt;
        if w.age > 20.0 {
            commands.entity(we).sim_despawn();
        } else {
            active.push((wp.0, w.owner, w.age));
        }
    }
    active.sort_by(|a, b| b.2.total_cmp(&a.2).then(bits(a.0).cmp(&bits(b.0))));
    let ships = gather(&set.p0());
    let mut msq = set.p1();
    let (gr, gmin, gforce) = (20.0 * RANGE, 6.0 * RANGE, 1.5 * ACC);
    let v0 = 20.0 * VEL;
    let t0 = sc2_turning(3.0);
    let whip_turn = sc2_turning(0.1);
    for (e, pos, mut vel, mut ms, ship, derived, allow, rot) in &mut msq {
        for (wp, owner, _) in &active {
            let to = md(pos.0, *wp);
            let d = to.length();
            if d >= gr || d <= 0.0 {
                continue;
            }
            let vadd = gforce * (1.0 - d.max(gmin) / gr) * dt;
            let tmp = d / gr;
            let cap = MAX_SPEED * (0.5 * tmp + 1.0) + tmp * 250.0;
            let dir = to / d;
            if let Some(m) = ms.as_mut() {
                m.max_speed += 20.0 * VEL * dt;
                m.turn += whip_turn * dt;
                vel.0 = tw_accel(vel.0, dir * vadd, m.max_speed);
                m.accel = true;
            } else {
                vel.0 = tw_accel(vel.0, dir * vadd, cap);
            }
            if let (Some(sh), Some(r)) = (ship, rot) {
                if e == *owner && inputs.pressed(sh.player_slot, input::INPUT_THRUST) {
                    vel.0 = tw_accel(vel.0, fwd(r) * crate::ship::sc2_accel(sh.stats.accel_rate, sh.stats.hotspot_rate) * 0.3 * dt, cap);
                }
            }
        }
        if let (Some(d), true) = (derived, ship.is_some()) {
            let sp = vel.0.length();
            allow_overspeed(&mut commands, e, allow, sp, d.speed_max);
        }
        let Some(mut m) = ms else { continue };
        let Some(t) = ships.iter().find(|s| s.e == m.target).copied() else {
            commands.entity(e).sim_despawn();
            continue;
        };
        if m.exist > 4.0 {
            commands.entity(e).sim_despawn();
            continue;
        }
        if !t.invisible {
            let to = md(pos.0, t.pos);
            let sp = vel.0.length().max(1.0);
            let aim = to + (t.vel - vel.0 * 0.0) * (to.length() / sp);
            let da = wrap_pi(atan(aim) - m.angle).clamp(-m.turn * dt, m.turn * dt);
            m.angle += da;
        }
        let planet = planets.iter().min_by(|a, b| md(pos.0, a.0 .0).length().total_cmp(&md(pos.0, b.0 .0).length()));
        if let Some((pp, pl)) = planet {
            let to = md(pos.0, pp.0);
            let d = to.length();
            if d < pl.radius {
                commands.entity(e).sim_despawn();
                continue;
            }
            if d < 1.1 * pl.radius * 2.0 {
                let ta = atan(to);
                let d_a = wrap_pi(ta - m.angle);
                if d_a.abs() < FRAC_PI_2 {
                    m.angle = if d_a > 0.0 { ta - FRAC_PI_2 } else { ta + FRAC_PI_2 };
                }
            }
            if d < pl.gravity_range {
                let vadd = pl.gravity_accel * (1.0 - d / pl.gravity_range) * dt;
                m.max_speed += 20.0 * VEL * dt;
                m.turn += whip_turn * dt;
                vel.0 = tw_accel(vel.0, to / d * vadd, m.max_speed);
                m.accel = true;
            }
        }
        vel.0 = tw_accel(vel.0, unit(m.angle) * 10.0 * ACC * dt, m.max_speed);
        if !m.accel {
            let a = 1.0 - 0.5 * dt.min(1.0);
            m.max_speed = v0 + (m.max_speed - v0) * a;
            m.turn = t0 + (m.turn - t0) * a;
            let sp = vel.0.length();
            if sp > m.max_speed {
                vel.0 *= m.max_speed / sp;
            }
            m.exist += dt;
        } else {
            m.accel = false;
        }
    }
}

// ---------------------------------------------------------------------
// Confed Cargotran
// ---------------------------------------------------------------------

const LINK_DIST: f32 = 36.0;
const LINK_R: f32 = 15.0;

fn spawn_link(commands: &mut Commands, assets: &AssetServer, owner: Entity, slot: usize, index: u32, at: Vec2, angle: f32, vel: Vec2) {
    commands.spawn((
        CargoLink { owner, slot, index, attached: true, angle },
        Sprite { image: assets.load(sprite_path("conca", "shot_a01")), custom_size: Some(Vec2::splat(36.0)), ..default() },
        Transform::from_translation(at.extend(0.4)),
        RigidBody::Kinematic,
        Position(at),
        Rotation::radians(angle - FRAC_PI_2),
        LinearVelocity(vel),
    ));
}

struct Node {
    pos: Vec2,
    vel: Vec2,
    angle: f32,
    mass: f32,
}

/// `Chain::ChainRecur` + `ChainPhysics`, ported literally (including the
/// head-angle quirks): node 0 is the ship, 1.. the attached links.
fn chain_physics(n: &mut [Node], dt: f32) -> bool {
    let mut ship_turned = false;
    let ft = dt * 1000.0;
    let mut head_angle = n.get(1).map_or(0.0, |h| h.angle);
    for k in (1..n.len()).rev() {
        let (fi, si) = (k - 1, k);
        if fi == 1 {
            n[1].angle = head_angle;
        }
        let a0 = atan(md(n[si].pos, n[fi].pos));
        let b = n[fi].angle;
        let mut da = wrap_pi(b - a0);
        let max = 30.0_f32.to_radians();
        da = if da > max {
            da - max
        } else if da < -max {
            da + max
        } else {
            0.0
        };
        let a = a0 + da * 0.1;
        head_angle = a; // `angle = a` writes the head (Chain object)
        n[fi].pos = n[si].pos + unit(a) * LINK_DIST;
        n[si].angle = a - 0.5 * da;
        n[fi].angle = b - 0.5 * da;
        if si == 1 {
            head_angle = n[1].angle;
        }
        if fi == 0 && da != 0.0 {
            ship_turned = true;
        }
        let l = unit(a);
        let v1 = l.dot(n[fi].vel);
        let v2 = l.dot(n[si].vel);
        let vf = (n[fi].mass * v1 + n[si].mass * v2) / (n[fi].mass + n[si].mass);
        n[fi].vel += (vf - v1) * l;
        n[si].vel += (vf - v2) * l;
        // Centripetal terms, in px/ms then back to u/s.
        let perp = |v: Vec2, l: Vec2| (v - l * v.dot(l)).length() / 1000.0;
        let mut accel = l * (n[fi].mass / n[si].mass) * perp(n[fi].vel, l).powi(2) / LINK_DIST;
        if n.len() > 2 {
            let l2 = unit(n[2].angle);
            accel -= l2 * (n[2].mass / n[si].mass) * perp(n[2].vel, l2).powi(2) / LINK_DIST;
        }
        n[si].vel += accel * 1e-3 * ft * 1000.0;
        let pv = n[si].vel - l * n[si].vel.dot(l);
        n[si].vel -= pv * 0.2 * dt;
    }
    if n.len() > 1 {
        n[1].angle = head_angle;
    }
    ship_turned
}

/// Tows a train of 14 cargo crates. Fire: short laser (special not
/// held). Special: brake the last crate; with fire held, cut the whole
/// train loose (free crates explode when damaged).
#[allow(clippy::type_complexity)]
fn tick_conca(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<CargoLink>)>,
    mut links: Query<(Entity, &mut CargoLink, &mut Position, &mut LinearVelocity, &mut Rotation), (Without<Ship>, Without<Asteroid>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(Entity, &Ship, &ShipClass, &mut Position, &mut Rotation, &mut LinearVelocity, &mut B2State, &mut Battery), Without<CargoLink>>,
    )>,
    mut lw: ResMut<super::LaserWorld>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let mut explode: Vec<Entity> = Vec::new();
    for (e, ship, class, mut pos, mut rot, mut vel, mut st, mut batt) in &mut set.p1() {
        if *class != ShipClass::Conca {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        st.timer_c += dt;
        if !st.flag && st.timer_c >= 0.1 {
            st.flag = true;
            st.flag2 = true;
            let h = heading(&rot);
            for k in 1..=14u32 {
                spawn_link(&mut commands, &assets, e, slot, k, pos.0 - unit(h) * LINK_DIST * k as f32, h, vel.0);
            }
            st.count = 15;
        }
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        let spec = inputs.pressed(slot, input::INPUT_SPECIAL);
        if !spec && gate(fire, st.weapon_cd, &batt, s.weapon_drain) {
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
            let origin = local(pos.0, &rot, Vec2::new(0.0, 36.0 / 2.07));
            let dir = fwd(&rot);
            let range = 100.0;
            enum Hit {
                Ship(Entity),
                Link(Entity, bool, Entity),
                Rock(Entity, Vec2),
                Blocked,
            }
            let mut best: Option<(f32, Hit)> = None;
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                if let Some(d) = ray_circle(origin, dir, range, t.pos, t.radius) {
                    if best.as_ref().map_or(true, |b| d < b.0) {
                        best = Some((d, Hit::Ship(t.e)));
                    }
                }
            }
            for (le, l, lp, ..) in links.iter() {
                if l.attached && l.slot == slot {
                    continue;
                }
                if let Some(d) = ray_circle(origin, dir, range, lp.0, LINK_R) {
                    if best.as_ref().map_or(true, |b| d < b.0) {
                        best = Some((d, Hit::Link(le, l.attached, l.owner)));
                    }
                }
            }
            for (re, rp, ra) in rocks.iter() {
                if let Some(d) = ray_circle(origin, dir, range, rp.0, ra.radius) {
                    if best.as_ref().map_or(true, |b| d < b.0) {
                        best = Some((d, Hit::Rock(re, rp.0)));
                    }
                }
            }
            // Enemy shots and planets (shared laser obstacles) nearer
            // than anything above cut the beam first.
            if let Some(h) = lw.cast(origin, dir, best.as_ref().map_or(range, |b| b.0), slot) {
                if best.as_ref().is_none_or(|b| h.t < b.0) {
                    lw.strike(&mut commands, &assets, &h, origin + dir * h.t, 1);
                    best = Some((h.t, Hit::Blocked));
                }
            }
            let len = best.as_ref().map_or(range, |b| b.0);
            st.fx.push(LineFx { a: origin, b: origin + dir * len, life: 0.06, color: [34.0 / 255.0, 34.0 / 255.0, 1.0] });
            match best.map(|b| b.1) {
                Some(Hit::Blocked) => {}
                Some(Hit::Ship(t)) => {
                    if let Ok((mut c, sh)) = crews.get_mut(t) {
                        hurt(&mut c, sh, 1);
                    }
                }
                Some(Hit::Link(le, attached, owner)) => {
                    if attached {
                        if let Ok((mut c, sh)) = crews.get_mut(owner) {
                            hurt(&mut c, sh, 1);
                        }
                    } else {
                        explode.push(le);
                    }
                }
                Some(Hit::Rock(re, rp)) => {
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, rp, 24.0);
                    commands.entity(re).sim_despawn();
                }
                None => {}
            }
        }
        if spec && st.flag2 {
            if fire && gate(true, st.special_cd, &batt, s.special_drain) {
                for (_, mut l, ..) in links.iter_mut() {
                    if l.owner == e {
                        l.attached = false;
                    }
                }
                st.flag2 = false;
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
            } else if !fire {
                // `Pull_Last_Link`, every TW frame while held.
                let last = links.iter().filter(|(_, l, ..)| l.owner == e && l.attached).max_by_key(|(_, l, ..)| l.index).map(|(le, ..)| le);
                if let Some(le) = last {
                    if let Ok((_, _, _, mut lv, _)) = links.get_mut(le) {
                        lv.0 *= 0.8_f32.powf(dt / TW_FRAME);
                    }
                }
            }
        }
        // Train physics.
        let mut train: Vec<(u32, Entity)> = links.iter().filter(|(_, l, ..)| l.owner == e && l.attached).map(|(le, l, ..)| (l.index, le)).collect();
        if train.is_empty() {
            st.flag2 = st.flag2 && !st.flag;
            continue;
        }
        st.flag2 = true;
        train.sort_by_key(|t| t.0);
        let mut nodes = vec![Node { pos: pos.0, vel: vel.0, angle: heading(&rot), mass: s.mass.max(0.1) }];
        for (_, le) in &train {
            let (_, l, lp, lv, _) = links.get(*le).unwrap();
            nodes.push(Node { pos: lp.0, vel: lv.0, angle: l.angle, mass: 1.0 });
        }
        let turned = chain_physics(&mut nodes, dt);
        pos.0 = nodes[0].pos;
        vel.0 = nodes[0].vel;
        if turned {
            *rot = Rotation::radians(nodes[0].angle - FRAC_PI_2);
        }
        for (i, (_, le)) in train.iter().enumerate() {
            if let Ok((_, mut l, mut lp, mut lv, mut lr)) = links.get_mut(*le) {
                let n = &nodes[i + 1];
                lp.0 = n.pos;
                lv.0 = n.vel;
                l.angle = n.angle;
                *lr = Rotation::radians(n.angle - FRAC_PI_2);
            }
        }
    }
    if !explode.is_empty() {
        commands.queue(move |w: &mut World| {
            for le in explode {
                if let Some(mut l) = w.get_mut::<CargoLink>(le) {
                    // Picked up by `tick_cargo_hits` next tick.
                    l.index = u32::MAX;
                }
            }
        });
    }
}

/// Crate contacts and explosions: enemy shots on an attached crate hurt
/// its ship, anything damaging a free crate blows it up (4 damage at the
/// centre, falling off over 400 px, chaining into other free crates);
/// the Cargotran picks its own free crates back up by touching them.
#[allow(clippy::type_complexity)]
fn tick_cargo_hits(
    mut commands: Commands,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    mut states: Query<&mut B2State>,
    mut links: Query<(Entity, &mut CargoLink, &mut Position, &mut LinearVelocity, &mut Rotation), (Without<Ship>, Without<Projectile>)>,
    shots: Query<(Entity, &Projectile, &Position), (Without<Ship>, Without<CargoLink>)>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<CargoLink>, Without<Projectile>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    if links.is_empty() {
        return;
    }
    let ships = gather(&info);
    let mut list: Vec<(Entity, usize, Entity, bool, Vec2, u32)> =
        links.iter().map(|(le, l, lp, ..)| (le, l.slot, l.owner, l.attached, lp.0, l.index)).collect();
    list.sort_by_key(|l| bits(l.4));
    let mut queue: Vec<Entity> = Vec::new();
    for l in &list {
        if !ships.iter().any(|s| s.e == l.2) && l.3 {
            if let Ok((_, mut cl, ..)) = links.get_mut(l.0) {
                cl.attached = false;
            }
        }
        if l.5 == u32::MAX {
            queue.push(l.0);
        }
    }
    // Shots touching crates.
    let mut shot_list: Vec<(Entity, usize, Vec2, i32)> = shots
        .iter()
        .map(|(se, p, sp)| (se, owners.get(p.owner).map(|o| o.player_slot).unwrap_or(usize::MAX), sp.0, p.damage))
        .collect();
    shot_list.sort_by_key(|s| bits(s.2));
    let mut used: Vec<Entity> = Vec::new();
    for (se, sl, sp, dmg) in &shot_list {
        for l in &list {
            if l.3 && *sl == l.1 {
                continue;
            }
            if md(l.4, *sp).length() < LINK_R + 4.0 {
                used.push(*se);
                commands.entity(*se).sim_despawn();
                if l.3 {
                    if let Ok((mut c, sh)) = crews.get_mut(l.2) {
                        hurt(&mut c, sh, *dmg);
                    }
                } else {
                    queue.push(l.0);
                }
                break;
            }
        }
    }
    // Ships touching free crates: owner reattaches, enemies bump them.
    for l in list.iter().filter(|l| !l.3 && l.5 != u32::MAX) {
        for s in &ships {
            let to = md(s.pos, l.4);
            if to.length() >= s.radius + LINK_R {
                continue;
            }
            if s.e == l.2 && s.class == ShipClass::Conca {
                if let Ok(mut st) = states.get_mut(s.e) {
                    // Place it behind the current tail, like `Chain::addlink`.
                    let tail = list.iter().filter(|t| t.2 == s.e && t.3).max_by_key(|t| t.5).map(|t| t.4);
                    let behind = -unit(s.angle + FRAC_PI_2) * LINK_DIST;
                    let at = tail.unwrap_or(s.pos) + behind;
                    let idx = st.count.max(1);
                    st.count = idx + 1;
                    st.flag2 = true;
                    if let Ok((_, mut cl, mut lp, mut lv, _)) = links.get_mut(l.0) {
                        cl.attached = true;
                        cl.index = idx;
                        cl.angle = s.angle + FRAC_PI_2;
                        lp.0 = at;
                        lv.0 = s.vel;
                    }
                }
                break;
            } else if let Ok((_, _, _, mut lv, _)) = links.get_mut(l.0) {
                let n = to.normalize_or_zero();
                let vn = (lv.0 - s.vel).dot(n);
                if vn < 0.0 {
                    lv.0 -= 2.0 * vn * n;
                }
            }
        }
    }
    // Explosions (breadth-first, in position order).
    let mut gone: Vec<Entity> = Vec::new();
    let mut i = 0;
    while i < queue.len() {
        let le = queue[i];
        i += 1;
        if gone.contains(&le) {
            continue;
        }
        let Some(me) = list.iter().find(|l| l.0 == le).copied() else { continue };
        gone.push(le);
        commands.entity(le).sim_despawn();
        crate::ship::spawn_asteroid_explosion(&mut commands, &assets, me.4, 40.0);
        let r = 400.0;
        let dmg = |d: f32| (((r - d) / r) * 4.0).ceil() as i32;
        for s in &ships {
            let d = md(me.4, s.pos).length();
            if d < r {
                if let Ok((mut c, sh)) = crews.get_mut(s.e) {
                    hurt(&mut c, sh, dmg(d));
                }
            }
        }
        for o in &list {
            if o.0 == le || gone.contains(&o.0) {
                continue;
            }
            let d = md(me.4, o.4).length();
            if d >= r {
                continue;
            }
            if o.3 {
                if let Ok((mut c, sh)) = crews.get_mut(o.2) {
                    hurt(&mut c, sh, dmg(d));
                }
            } else {
                queue.push(o.0);
            }
        }
        for (re, rp, _) in rocks.iter() {
            if md(me.4, rp.0).length() < r && !gone.contains(&re) {
                gone.push(re);
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, rp.0, 24.0);
                commands.entity(re).sim_despawn();
            }
        }
        for (se, _, sp, _) in &shot_list {
            if !used.contains(se) && md(me.4, *sp).length() < r {
                used.push(*se);
                commands.entity(*se).sim_despawn();
            }
        }
    }
}

// ---------------------------------------------------------------------
// Confederation Hornet
// ---------------------------------------------------------------------

/// Twin missiles; special fires a homing torpedo (1 + 1 direct damage).
/// The 8-point shield regenerates one point every 4 s.
fn tick_conho(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B2State, &mut Battery, &mut Crew)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut crew) in &mut q {
        if *class != ShipClass::Conho {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 96.0 * VEL;
            for x in [7.0, -7.0] {
                shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(x, 35.0)), fwd(rot), vel.0, speed, 1, 12.0 * RANGE / speed, sprite_path("conho", "shot_a01"), 6.0);
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let speed = 64.0 * VEL;
            let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 25.0)), fwd(rot), vel.0, speed, 2, 20.0 * RANGE / speed, sprite_path("conho", "shot_b01"), 15.0);
            let target = pick_target(&ships, ship, pos.0).map(|t| t.e);
            commands.entity(m).insert(Homing { target, turn_rate: sc2_turning(8.0) });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.flag {
            if crew.current < crew.max {
                st.timer_a -= dt;
                if st.timer_a < 0.0 {
                    crew.current += 1;
                    st.timer_a = 4.0;
                }
            } else {
                st.flag = false;
            }
        } else if crew.current < crew.max && crew.current > 0 {
            st.flag = true;
            st.timer_a = 4.0;
        }
    }
}

// ---------------------------------------------------------------------
// Crash Planetoid
// ---------------------------------------------------------------------

fn closest_rock(rocks: &Query<(Entity, &Position, &Asteroid, &LinearVelocity), (Without<Ship>, Without<Projectile>)>, from: Vec2, within: f32) -> Option<(Entity, Vec2, Asteroid, Vec2)> {
    let mut best: Option<(f32, (u32, u32), (Entity, Vec2, Asteroid, Vec2))> = None;
    for (re, rp, ra, rv) in rocks.iter() {
        let d = md(from, rp.0).length();
        if d < within && best.as_ref().map_or(true, |b| (d, bits(rp.0)) < (b.0, b.1)) {
            best = Some((d, bits(rp.0), (re, rp.0, ra.clone(), rv.0)));
        }
    }
    best.map(|b| b.2)
}

/// Fire: blow the nearest asteroid (within 500) into 16 shards flying on
/// away from the ship. Special: take control of an asteroid within 120
/// and steer it into the target.
#[allow(clippy::type_complexity)]
fn tick_crapl(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rocks: Query<(Entity, &Position, &Asteroid, &LinearVelocity), (Without<Ship>, Without<Projectile>)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &mut B2State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, mut st, mut batt) in &mut q {
        if *class != ShipClass::Crapl {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            if let Some((re, rp, _, _)) = closest_rock(&rocks, pos.0, 500.0) {
                let a0 = atan(md(pos.0, rp));
                let n = 16;
                let da = 50.0_f32.to_radians() / n as f32;
                let speed = 90.0 * VEL;
                for i in 0..n {
                    let a = a0 + (i as f32 - 0.5 * n as f32) * da;
                    shot(&mut commands, &assets, e, rp, unit(a), Vec2::ZERO, speed, 2, 22.0 * RANGE / speed, sprite_path("crapl", "shot_a01"), 10.0);
                }
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, rp, 24.0);
                commands.entity(re).sim_despawn();
                batt.current -= s.weapon_drain;
                st.weapon_cd += frames_s(s.weapon_rate as f32);
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            if let Some((re, rp, ra, rv)) = closest_rock(&rocks, pos.0, 120.0) {
                let dir = if rv.length_squared() > 0.0 { rv.normalize() } else { Vec2::Y };
                let m = shot(&mut commands, &assets, e, rp, dir, Vec2::ZERO, rv.length(), 2, f32::INFINITY, format!("asteroids/astero{:02}.png", ra.frame_idx), ra.radius * 2.2);
                commands.entity(m).insert(CrashRock { owner: e, angle: atan(dir) });
                commands.entity(re).sim_despawn();
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
            }
        }
    }
}

fn tick_crash_rocks(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    mut q: Query<(Entity, &mut CrashRock, &Position, &mut LinearVelocity), Without<Ship>>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, mut c, pos, mut vel) in &mut q {
        let Ok(owner) = owners.get(c.owner) else {
            commands.entity(e).sim_despawn();
            continue;
        };
        let Some(t) = pick_target(&ships, owner, pos.0) else { continue };
        let da = wrap_pi(atan(md(pos.0, t.pos)) - c.angle);
        let max = 90.0_f32.to_radians() * dt;
        c.angle += da.clamp(-max, max);
        vel.0 = unit(c.angle) * 80.0 * VEL;
    }
}

/// Crash turns right faster than left (`TurnRateRight = 2` vs 3).
fn crapl_turn_right(inputs: Res<input::SlotInputs>, mut q: Query<(&Ship, &ShipClass, &ShipPhysicsDerived, &mut AngularVelocity)>) {
    for (ship, class, d, mut w) in &mut q {
        if *class != ShipClass::Crapl {
            continue;
        }
        let slot = ship.player_slot;
        if inputs.pressed(slot, input::INPUT_RIGHT) && !inputs.pressed(slot, input::INPUT_LEFT) && (w.0.abs() - d.target_omega).abs() < 1e-3 {
            w.0 *= sc2_turning(2.0) / sc2_turning(3.0);
        }
    }
}

// ---------------------------------------------------------------------
// Crome Revenant
// ---------------------------------------------------------------------

/// Hold fire to charge (up to 2 s, battery stops recharging meanwhile);
/// release to fire a shell whose range grows with the charge and which
/// explodes at the end of its flight. Firing kicks the ship back.
/// Special: a short repulsor field that hurls nearby ships, asteroids
/// and the Crome itself apart.
#[allow(clippy::type_complexity)]
fn tick_crore(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &mut Position, &Rotation, &LinearVelocity, &mut B2State, &mut Battery, &mut crate::sc3::AltLook)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, mut pos, rot, vel, mut st, mut batt, mut look) in &mut q {
        if *class != ShipClass::Crore {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        if !st.flag && st.timer_b <= 0.0 && gate(fire, st.weapon_cd, &batt, s.weapon_drain) {
            st.flag = true;
            st.value = 0.0;
            batt.current -= s.weapon_drain;
            st.batt_lock = batt.current;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if st.flag && st.value < 2.0 {
            st.value += dt;
            if st.value >= 2.0 || !fire {
                let speed = 110.0 * VEL;
                let range = 40.0 * RANGE * st.value.min(2.0) / 2.0;
                let life = range / speed;
                let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 10.0)), fwd(rot), vel.0, speed, 6, 999.0, sprite_path("crore", "shot_a00_bmp"), 14.0);
                commands.entity(m).insert(CromeShot { life, total: life, exploded: false });
                st.timer_b = 0.25;
                st.dir = fwd(rot);
                st.value = 2.0;
            } else {
                batt.current = batt.current.min(st.batt_lock);
                st.batt_lock = batt.current;
            }
        }
        if !fire {
            st.flag = false;
        }
        if st.timer_b > 0.0 {
            pos.0 -= st.dir * 30.0 * VEL * (st.timer_b / 0.25) * dt;
            st.timer_b -= dt;
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        look.on = st.special_cd > 0.0;
    }
}

/// The Crome repulsor (`Crome::calculate` while `special_recharge > 0`).
#[allow(clippy::type_complexity)]
fn tick_crore_field(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    planets: Query<&Position, (With<Planet>, Without<Ship>, Without<Projectile>, Without<Asteroid>)>,
    mut others: Query<(Entity, &mut Position, &mut LinearVelocity, Option<&Mass>, Has<Projectile>), (Without<Ship>, Or<(With<Projectile>, With<Asteroid>)>)>,
    mut ships: Query<(Entity, &Ship, &ShipClass, &mut Position, &mut LinearVelocity, Option<&mut OverspeedAllowance>, &ShipPhysicsDerived, &B2State), Without<Projectile>>,
) {
    let dt = time.delta_secs();
    let ft = dt * 1000.0;
    let mut cromes: Vec<(usize, Entity, Vec2, f32)> = ships
        .iter()
        .filter(|(_, _, c, .., st)| **c == ShipClass::Crore && st.special_cd > 0.0)
        .map(|(e, s, _, p, ..)| (s.player_slot, e, p.0, s.stats.mass))
        .collect();
    if cromes.is_empty() {
        return;
    }
    cromes.sort_by_key(|c| c.0);
    let range = 9.0 * RANGE;
    let repulse = 3800.0 * 0.48 / 50.0 / 1000.0; // px/ms per ms
    let translate = 45.0 * RANGE / 1000.0; // px per ms
    let ship_list: Vec<(Entity, Vec2, f32)> = ships.iter().map(|(e, s, _, p, ..)| (e, p.0, s.stats.mass)).collect();
    // (target, dv u/s, dpos)
    let mut ship_ops: Vec<(Entity, Vec2, Vec2)> = Vec::new();
    for (_, ce, cpos, cmass) in &cromes {
        let mut self_dv = Vec2::ZERO;
        let mut self_dp = Vec2::ZERO;
        let mut push = |other_pos: Vec2, other_mass: f32, is_shot: bool, is_planet: bool| -> Option<(Vec2, Vec2)> {
            let to = md(*cpos, other_pos);
            let d = to.length();
            if d >= range || d <= 0.0 {
                return None;
            }
            if other_mass <= 0.0 && !is_shot {
                return None;
            }
            let r = (d / range).sqrt().sqrt();
            let mut p = repulse * (1.0 - r) * ft;
            let mut t = translate * (1.0 - r) * ft;
            let (mut xp, mut xt) = (p, t);
            if is_planet {
                if *cmass >= 1.0 {
                    xp = p / cmass.sqrt();
                    xt = t / cmass.sqrt();
                }
            } else if other_mass > 1.0 && *cmass > 1.0 {
                xp = (p / cmass.sqrt()) * (1.0 - 1.0 / other_mass.sqrt());
                xt = (t / cmass.sqrt()) * (1.0 - 1.0 / other_mass.sqrt());
                p /= other_mass.sqrt();
                t /= other_mass.sqrt();
            }
            let _ = t;
            let n = to / d;
            self_dv -= n * xp * 1000.0;
            self_dp -= n * xt;
            if is_planet {
                return None;
            }
            // Others: pushed by `p` and nudged 1 px per TW frame.
            Some((n * p * 1000.0, n * (dt / TW_FRAME)))
        };
        for (oe, op, om) in &ship_list {
            if oe == ce {
                continue;
            }
            if let Some((dv, dp)) = push(*op, *om, false, false) {
                ship_ops.push((*oe, dv, dp));
            }
        }
        for pp in planets.iter() {
            push(pp.0, 1.0e9, false, true);
        }
        for (_, mut op, mut ov, om, is_shot) in others.iter_mut() {
            let m = if is_shot { 0.0 } else { om.map_or(1.0, |m| m.0) };
            if let Some((dv, dp)) = push(op.0, m, is_shot, false) {
                if !is_shot {
                    ov.0 = tw_accel(ov.0, dv, MAX_SPEED);
                }
                op.0 += dp;
            }
        }
        ship_ops.push((*ce, self_dv, self_dp));
    }
    for (t, dv, dp) in ship_ops {
        if let Ok((e, .., mut p, mut v, allow, d, _)) = ships.get_mut(t) {
            v.0 = tw_accel(v.0, dv, MAX_SPEED);
            p.0 += dp;
            let sp = v.0.length();
            allow_overspeed(&mut commands, e, allow, sp, d.speed_max);
        }
    }
}

/// Crome shells: explode on a hit or at the end of their range.
/// Runs before `handle_projectile_hits` (which applies the direct 6).
#[allow(clippy::type_complexity)]
fn tick_crome_shots(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    mut reader: MessageReader<CollisionStart>,
    info: ShipInfoQuery,
    mut shells: Query<(Entity, &Projectile, &mut CromeShot, &Position)>,
    shots: Query<(Entity, &Projectile, &Position), (Without<Ship>, Without<CromeShot>)>,
    rocks: Query<(Entity, &Position), (With<Asteroid>, Without<Projectile>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    // (shell position key, shell, direct hit)
    let mut blasts: Vec<((u32, u32), Entity, Option<Entity>)> = Vec::new();
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            let Ok((_, p, cs, sp)) = shells.get(a) else { continue };
            if cs.exploded {
                continue;
            }
            let shooter = ships.iter().find(|s| s.e == p.owner).map(|s| s.slot);
            let enemy_ship = ships.iter().any(|s| s.e == b && shooter.is_none_or(|sh| crate::ship::hostile(s.slot, sh)));
            if enemy_ship || rocks.get(b).is_ok() {
                blasts.push((bits(sp.0), a, Some(b)));
            }
        }
    }
    for (e, _, mut cs, sp) in &mut shells {
        cs.life -= dt;
        if cs.life <= 0.0 && !cs.exploded {
            blasts.push((bits(sp.0), e, None));
            commands.entity(e).sim_despawn();
        }
    }
    blasts.sort_by_key(|b| b.0);
    let range = 10.0 * RANGE;
    for (_, se, direct) in blasts {
        let Ok((_, p, mut cs, sp)) = shells.get_mut(se) else { continue };
        if cs.exploded {
            continue;
        }
        cs.exploded = true;
        let at = sp.0;
        let owner = p.owner;
        let my_slot = ships.iter().find(|s| s.e == owner).map(|s| s.slot);
        spawn_fx(&mut commands, &assets, at, Vec2::ZERO, (0..8).map(|i| sprite_path("crore", &format!("shot_b{:02}_bmp", i))).collect(), 0.05, 44.0);
        spawn_fx(&mut commands, &assets, at, Vec2::ZERO, (0..12).map(|i| sprite_path("crore", &format!("shot_f{:02}_bmp", i))).collect(), 0.05, 110.0);
        for t in &ships {
            if Some(t.e) == direct {
                continue;
            }
            let mut r = md(at, t.pos).length() / range;
            if my_slot.is_some_and(|m| !crate::ship::hostile(t.slot, m)) {
                r *= 2.0;
            }
            if r > 1.0 {
                continue;
            }
            if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                hurt(&mut c, sh, (4.0 * (1.0 - r.powi(4))).ceil() as i32);
            }
        }
        for (oe, _, op) in shots.iter() {
            if md(at, op.0).length() <= range {
                commands.entity(oe).sim_despawn();
            }
        }
        for (re, rp) in rocks.iter() {
            if Some(re) != direct && md(at, rp.0).length() <= range {
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, rp.0, 24.0);
                commands.entity(re).sim_despawn();
            }
        }
    }
}

// ---------------------------------------------------------------------
// Deep Space Essence
// ---------------------------------------------------------------------

/// Ships whose crew panel isn't bright green (`crewPanelColor().g < 225`)
/// are immune to the Essence's drains.
fn drainable(class: ShipClass) -> bool {
    !matches!(class, ShipClass::Deees | ShipClass::Djila)
}

/// Fire: send one crewman out astern as a homing warrior that drains
/// crew from enemies it passes through, then flies home and rejoins.
/// Special: sacrifice a crewman to take one from every ship within 680.
/// Touching an enemy drains its crew into the Essence (6 per second).
#[allow(clippy::type_complexity)]
fn tick_deees(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B2State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Deees {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let my_crew = crews.get(e).map(|c| c.0.current).unwrap_or(0);
        let mut rng = rand.keyed(salt("deees"), ship_key(slot, pos.0));
        if my_crew >= 2 && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            if let Ok((mut c, _)) = crews.get_mut(e) {
                c.current -= 1;
            }
            let deg = 120.0 + rng.i32(0..=119) as f32;
            let dir = turn(fwd(rot), deg.to_radians());
            let at = local(pos.0, rot, Vec2::new(0.0, -88.0));
            let speed = 43.0 * VEL;
            let target = pick_target(&ships, ship, pos.0).map(|t| t.e);
            commands.spawn((
                Warrior { owner: e, slot, target, traveled: 0.0, heading: atan(dir), drain: 0.0, age: 0.0 },
                // `DeepSpaceWarrior` is a HomingMissile (damage 0, [Weapon]
                // Armour 2): enemy shots and lasers wear it down, planets
                // destroy it (mass 0).
                super::TwlHittable::shot(slot, 12.0, 2, 0),
                Sprite { image: assets.load(sprite_path("deees", "shot_a01")), custom_size: Some(Vec2::splat(30.0)), ..default() },
                Transform::from_translation(at.extend(0.5)),
                RigidBody::Kinematic,
                Position(at),
                rotation_for(dir),
                LinearVelocity(dir * speed),
            ));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        let my_crew = crews.get(e).map(|c| c.0.current).unwrap_or(0);
        if my_crew > 1 && gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            if let Ok((mut c, _)) = crews.get_mut(e) {
                c.current -= 1;
            }
            let range = 17.0 * RANGE;
            for t in ships.iter().filter(|t| t.e != e && drainable(t.class)) {
                if md(pos.0, t.pos).length() < range {
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, 1);
                    }
                }
            }
            let espeed = s.speed_max * 0.48 / 0.05 / 3.0;
            for _ in 0..24 {
                let rnd = rng.f32();
                let er = range * (1.0 - rnd * rnd);
                let ea = rng.f32() * TAU;
                spawn_fx(&mut commands, &assets, pos.0 + unit(ea) * er, -unit(ea) * espeed, (1..=4).map(|i| sprite_path("deees", &format!("shot_c{:02}", i))).collect(), 0.1, 30.0);
            }
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        // Contact drain.
        let me_r = my_radius(*class);
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot) && drainable(t.class)) {
            if md(pos.0, t.pos).length() >= me_r + t.radius + 2.0 {
                continue;
            }
            st.value += 0.006 * 1000.0 * dt;
            let d = st.value.floor() as i32;
            if d <= 0 {
                continue;
            }
            st.value -= d as f32;
            let mut taken = 0;
            if let Ok((mut c, _)) = crews.get_mut(t.e) {
                taken = d.min(c.current);
                c.current -= taken;
            }
            if let Ok((mut c, _)) = crews.get_mut(e) {
                c.current = (c.current + taken).min(c.max);
            }
        }
    }
}

/// Warriors home on their target, drain it while overlapping (2.5 crew
/// per second), head home once they've flown their range and rejoin
/// the Essence on contact.
#[allow(clippy::type_complexity)]
fn tick_warriors(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    rand: SimRand,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &mut Warrior, &Position, &mut LinearVelocity, &mut Rotation), Without<Ship>>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let speed = 43.0 * VEL;
    let range = 180.0 * RANGE;
    let turn_rate = sc2_turning(1.0);
    for (e, mut w, pos, mut vel, mut rot) in &mut q {
        let Some(mother) = ships.iter().find(|s| s.e == w.owner).copied() else {
            commands.entity(e).sim_despawn();
            continue;
        };
        w.age += dt;
        if w.traveled >= range || w.target.is_none() {
            w.target = Some(w.owner);
        }
        let tgt = w.target.and_then(|t| ships.iter().find(|s| s.e == t && !s.invisible)).copied().unwrap_or(mother);
        let da = wrap_pi(atan(md(pos.0, tgt.pos)) - w.heading).clamp(-turn_rate * dt, turn_rate * dt);
        w.heading += da;
        vel.0 = unit(w.heading) * speed;
        *rot = rotation_for(vel.0);
        w.traveled += speed * dt;
        if w.age > 0.2 && md(pos.0, mother.pos).length() < mother.radius + 12.0 {
            if let Ok((mut c, _)) = crews.get_mut(w.owner) {
                c.current = (c.current + 1).min(c.max);
            }
            commands.entity(e).sim_despawn();
            continue;
        }
        let mut contact = false;
        let wslot = w.slot;
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, wslot)) {
            if md(pos.0, t.pos).length() < t.radius + 12.0 {
                contact = true;
                w.drain += 0.0025 * 1000.0 * dt;
                let d = w.drain.floor() as i32;
                if d > 0 {
                    w.drain -= d as f32;
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, d);
                    }
                }
            }
        }
        if contact && w.traveled < range {
            let mut cands: Vec<ShipInfo> = ships
                .iter()
                .filter(|s| s.lock == Some(w.owner) && md(pos.0, s.pos).length() < range - w.traveled)
                .copied()
                .collect();
            if !cands.is_empty() {
                cands.sort_by_key(|s| (s.slot, bits(s.pos)));
                let mut rng = rand.keyed(salt("deees-warrior"), crate::rng::pos_key(pos.0));
                w.target = Some(cands[rng.usize_range(0..cands.len())].e);
            }
        }
    }
}

// ---------------------------------------------------------------------
// Djinni Lancer
// ---------------------------------------------------------------------

/// Two converging lasers (1 damage each); special: point-laser defence
/// hitting every enemy ship, shot and asteroid within 200. Six shield
/// points sit on top of six crew and regenerate one per 5 s, once the
/// ship hasn't fired for 5 s.
#[allow(clippy::type_complexity)]
fn tick_djila(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B2State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
    mut lw: ResMut<super::LaserWorld>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shot_list = enemy_shots(&shots, &owners);
    let mut rock_list: Vec<(Entity, Vec2, f32)> = rocks.iter().map(|(e, p, a)| (e, p.0, a.radius)).collect();
    rock_list.sort_by_key(|r| bits(r.1));
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Djila {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        let range = 12.0 * RANGE;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let la = (4.0 / range).asin();
            for (x, a) in [(-4.0, -la), (4.0, la)] {
                let origin = local(pos.0, rot, Vec2::new(x, 2.0));
                let dir = turn(fwd(rot), a);
                let mut best: Option<(f32, usize)> = None;
                for (i, t) in ships.iter().enumerate().filter(|(_, t)| crate::ship::hostile(t.slot, slot)) {
                    if let Some(d) = ray_circle(origin, dir, range, t.pos, t.radius) {
                        if best.map_or(true, |b| d < b.0) {
                            best = Some((d, i));
                        }
                    }
                }
                // Nearest of that ship and any enemy shot / asteroid /
                // planet (shared laser obstacles, armour-aware).
                let (len, ship_hit) = lw.trace(&mut commands, &assets, origin, dir, range, slot, best.map(|b| b.0), 1);
                st.fx.push(LineFx { a: origin, b: origin + dir * len, life: frames_s(s.weapon_rate as f32), color: [0.35, 0.35, 1.0] });
                if let (true, Some((_, i))) = (ship_hit, best) {
                    if let Ok((mut c, sh)) = crews.get_mut(ships[i].e) {
                        hurt(&mut c, sh, 1);
                    }
                }
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
            st.timer_a = 5.0;
            st.timer_b = 5.0;
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let origin = local(pos.0, rot, Vec2::new(0.0, 10.0));
            if point_lasers(&mut commands, &assets, &mut st, origin, slot, 5.0 * RANGE, [0.0, 0.0, 0.67], &ships, &shot_list, &rock_list, &mut crews) {
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
                st.timer_a = 5.0;
                st.timer_b = 5.0;
            }
        }
        // Shield bookkeeping: `value` is the real crew.
        if let Ok((mut c, _)) = crews.get_mut(e) {
            st.value = st.value.min(c.current as f32);
            let shield = c.current as f32 - st.value;
            if st.timer_a >= 0.0 {
                st.timer_a -= dt;
            }
            if st.flag {
                if st.timer_a < 0.0 {
                    if shield < 6.0 {
                        st.timer_b -= dt;
                        if st.timer_b < 0.0 {
                            c.current = (c.current + 1).min(c.max);
                            st.timer_b = 5.0;
                        }
                    } else {
                        st.flag = false;
                    }
                }
            } else if shield < 6.0 && c.current > 0 {
                st.flag = true;
                st.timer_b = 5.0;
            }
        }
    }
}

// ---------------------------------------------------------------------
// Drax Gryphon
// ---------------------------------------------------------------------

/// Twin missiles from alternating offsets; special drops an anti-missile
/// mine astern (max 5) that lures enemy homing missiles and rams enemy
/// shots, soaking 10 damage.
#[allow(clippy::type_complexity)]
fn tick_dragr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mines: Query<(Entity, &DraxMine)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B2State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Dragr {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            st.count = (st.count + 1) % 4;
            let off = 70.0 / 4.0 + st.count as f32 * 4.0;
            let speed = 50.0 * VEL;
            for x in [off, -off] {
                shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(x, 70.0 * 0.25)), fwd(rot), vel.0 * 0.75, speed, 1, 10.0 * RANGE / speed, sprite_path("dragr", "shot_a01"), 12.0);
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let mut mine: Vec<(Entity, f32)> = mines.iter().filter(|(_, m)| m.owner == e).map(|(me, m)| (me, m.age)).collect();
            if mine.len() >= 5 {
                mine.sort_by(|a, b| b.1.total_cmp(&a.1));
                commands.entity(mine[0].0).sim_despawn();
            }
            let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, -35.0)), -fwd(rot), Vec2::ZERO, 30.0 * VEL, 0, 13.0, sprite_path("dragr", "shot_b01"), 20.0);
            commands.entity(m).insert(DraxMine { owner: e, slot, moving: 5.0 * RANGE / 1000.0, hp: 10, age: 0.0 });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

#[allow(clippy::type_complexity)]
fn tick_drax_mines(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    owners: Query<&Ship>,
    mut mines: Query<(Entity, &mut DraxMine, &Position, &mut LinearVelocity), Without<Ship>>,
    shots: Query<(Entity, &Projectile, &Position, &LinearVelocity, Option<&Homing>, Has<MineLure>), (Without<DraxMine>, Without<Ship>)>,
) {
    let dt = time.delta_secs();
    if mines.is_empty() {
        return;
    }
    let mut list: Vec<(Entity, usize, Vec2, Vec2, i32, Option<f32>, bool)> = shots
        .iter()
        .map(|(se, p, sp, sv, h, lured)| (se, owners.get(p.owner).map(|o| o.player_slot).unwrap_or(usize::MAX), sp.0, sv.0, p.damage, h.map(|h| h.turn_rate), lured))
        .collect();
    list.sort_by_key(|s| bits(s.2));
    let mut mine_list: Vec<(Entity, Vec2)> = mines.iter().map(|(me, _, mp, _)| (me, mp.0)).collect();
    mine_list.sort_by_key(|m| bits(m.1));
    let mut used: Vec<Entity> = Vec::new();
    let seek_v = 120.0 * VEL;
    for (me, mpos) in &mine_list {
        let Ok((_, mut m, _, mut mv)) = mines.get_mut(*me) else { continue };
        m.age += dt;
        if m.moving > 0.0 {
            m.moving -= dt;
            if m.moving <= 0.0 {
                mv.0 = Vec2::ZERO;
            }
        }
        let slot = m.slot;
        // Lure enemy homing missiles.
        for (se, sl, sp, _, _, h, lured) in &list {
            if crate::ship::hostile(*sl, slot) && !*lured && !used.contains(se) && md(*mpos, *sp).length() < 8.0 * RANGE {
                if let Some(turn_rate) = h {
                    commands.entity(*se).try_remove::<Homing>().try_insert(MineLure { mine: *me, turn: *turn_rate });
                    used.push(*se);
                }
            }
        }
        // Seek the closest enemy shot.
        let seek = list
            .iter()
            .filter(|s| crate::ship::hostile(s.1, slot))
            .map(|s| (s, md(*mpos, s.2).length()))
            .filter(|(_, d)| *d < 5.5 * RANGE)
            .min_by(|a, b| a.1.total_cmp(&b.1).then(bits(a.0 .2).cmp(&bits(b.0 .2))));
        if m.moving <= 0.0 {
            mv.0 = match seek {
                Some((s, d)) => {
                    let t = d / seek_v;
                    let aim = md(*mpos, s.2) + s.3 * t;
                    aim.normalize_or_zero() * seek_v
                }
                None => Vec2::ZERO,
            };
        }
        // Ram enemy shots.
        for (se, sl, sp, _, dmg, _, _) in &list {
            if !crate::ship::hostile(*sl, slot) || md(*mpos, *sp).length() >= 10.0 + 5.0 {
                continue;
            }
            commands.entity(*se).sim_despawn();
            m.hp -= (*dmg).max(1);
            if m.hp <= 0 {
                commands.entity(*me).sim_despawn();
                break;
            }
        }
    }
}

fn tick_mine_lures(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mines: Query<&Position, With<DraxMine>>,
    mut q: Query<(Entity, &MineLure, &Position, &mut LinearVelocity), Without<DraxMine>>,
) {
    let dt = time.delta_secs();
    for (e, l, pos, mut vel) in &mut q {
        let Ok(mp) = mines.get(l.mine) else {
            commands.entity(e).try_remove::<MineLure>().try_insert(Homing { target: None, turn_rate: l.turn });
            continue;
        };
        let sp = vel.0.length();
        if sp <= 0.0 {
            continue;
        }
        let da = wrap_pi(atan(md(pos.0, mp.0)) - atan(vel.0)).clamp(-l.turn * dt, l.turn * dt);
        vel.0 = turn(vel.0, da);
    }
}

// ---------------------------------------------------------------------
// Ducly Lanternjaws
// ---------------------------------------------------------------------

/// Laser arcs for the given arm angle / time: (centre offset along the
/// nose, radius, [min, max] angle for the right arc).
fn ducla_arc(arm: f32, t: f32) -> (f32, f32, f32, f32) {
    let corr = 30.0_f32.to_radians();
    // apos2 = (0,18) + rotate((100,-10), arm) in (forward, right) coords.
    let ax = 100.0 * arm.cos() + 10.0 * arm.sin();
    let ay = 18.0 + 100.0 * arm.sin() - 10.0 * arm.cos();
    let r = ay / (arm - corr).cos();
    let a = arm + FRAC_PI_2 - corr;
    let dx = r * (arm - corr).sin() + ax;
    let b = if t < 6.0 { a * (1.0 - t / 6.0) } else { 0.0 };
    (dx, r, b, a)
}

/// World-space arc segments (both arcs, 25 each).
fn ducla_segments(pos: Vec2, rot: &Rotation, arm: f32, t: f32) -> Vec<(Vec2, Vec2)> {
    let (dx, r, b, a) = ducla_arc(arm, t);
    let c = pos + fwd(rot) * dx;
    let p = |phi: f32| c + (fwd(rot) * phi.cos() + right(rot) * phi.sin()) * r;
    let n = 25;
    let mut v = Vec::with_capacity(2 * n);
    for (lo, hi) in [(b, a), (-a, -b)] {
        let step = (hi - lo) / n as f32;
        for i in 0..n {
            let a1 = lo + i as f32 * step;
            v.push((p(a1), p(a1 + step)));
        }
    }
    v
}

/// Fire: swing the arms open over 10 s (while held and fuelled), growing
/// a laser arc in front that burns whatever it crosses (damage per second
/// = length of the segment touching). Special: the lantern at the back
/// sprays short pulse lasers astern, nudging the ship forward. The jaws
/// bite (1 damage) anything they touch.
#[allow(clippy::type_complexity)]
fn tick_ducla(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    rand: SimRand,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut B2State, &mut Battery)>,
    )>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt) in &mut set.p1() {
        if *class != ShipClass::Ducla {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        st.timer_c += dt;
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        let spec = inputs.pressed(slot, input::INPUT_SPECIAL);
        if gate(fire, st.weapon_cd, &batt, s.weapon_drain) && (st.flag || batt.current >= 4) {
            if !st.flag {
                st.flag = true;
                st.timer_a = 0.0;
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if st.flag {
            if st.timer_a < 10.0 && fire && batt.current > 0 {
                st.timer_a += dt;
                st.arm = (0.5 - 0.5 * (st.timer_a * TAU / 10.0).cos()) * 100.0_f32.to_radians();
                let segs = ducla_segments(pos.0, rot, st.arm, st.timer_a);
                for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                    let mut dmg = 0.0;
                    for (a, b) in &segs {
                        let ab = md(*a, *b);
                        if seg_circle(*a, ab, t.pos, t.radius) {
                            dmg += ab.length() * dt;
                        }
                    }
                    if dmg <= 0.0 {
                        continue;
                    }
                    let slot_i = st.hits.iter().position(|h| h.0 == t.e).unwrap_or_else(|| {
                        st.hits.push((t.e, 0.0));
                        st.hits.len() - 1
                    });
                    st.hits[slot_i].1 += dmg;
                    let whole = st.hits[slot_i].1.floor() as i32;
                    if whole > 0 {
                        st.hits[slot_i].1 -= whole as f32;
                        if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                            hurt(&mut c, sh, whole);
                        }
                    }
                }
            } else {
                st.flag = false;
                st.timer_a = 0.0;
                st.arm = 0.0;
                st.hits.clear();
            }
        }
        // Jaws.
        for h in st.hits2.iter_mut() {
            h.1 -= dt;
        }
        st.hits2.retain(|h| h.1 > 0.0);
        for x in [-10.0, 10.0] {
            let jaw = local(pos.0, rot, Vec2::new(x, 45.0));
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                if md(jaw, t.pos).length() < 12.0 + t.radius && !st.hits2.iter().any(|h| h.0 == t.e) {
                    st.hits2.push((t.e, 0.5));
                    if let Ok((mut c, sh)) = crews.get_mut(t.e) {
                        hurt(&mut c, sh, 1);
                    }
                }
            }
        }
        // Lantern.
        if gate(spec, st.special_cd, &batt, s.special_drain) {
            st.value = if st.value < 0.9 { st.value + 0.1 } else { 1.0 };
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if !spec {
            st.value = 0.0;
        }
        st.acc += dt;
        let mut k = 0u64;
        while st.acc >= TW_FRAME {
            st.acc -= TW_FRAME;
            k += 1;
            if st.value <= 0.0 {
                continue;
            }
            let mut rng = rand.keyed(salt("ducla"), ship_key(slot, pos.0) ^ k.wrapping_mul(0x9e37_79b9));
            if rng.f32() >= TW_FRAME * st.value * 50.0 {
                continue;
            }
            let len = (rng.f32() * st.value * 50.0).max(5.0);
            let add = rng.i32(0..=150) as f32;
            let color = Color::srgb(((150.0 + add).min(255.0)) / 255.0, ((50.0 + add).min(255.0)) / 255.0, ((200.0 + add).min(255.0)) / 255.0);
            let lantern = local(pos.0, rot, Vec2::new(0.0, -40.0));
            if rng.f32() < 0.1 {
                let a = (rng.f32() * 2.0 - 1.0) * 12.5_f32.to_radians();
                let dir = turn(-fwd(rot), a);
                let at = lantern + dir * len * 0.5;
                commands.spawn((
                    Projectile { owner: e, damage: 1, lifetime: 0.5 },
                    Sprite::from_color(color, Vec2::new(2.0, len)),
                    Transform::from_translation(at.extend(0.5)),
                    RigidBody::Dynamic,
                    Collider::circle(3.0),
                    Sensor,
                    Mass(0.1),
                    Position(at),
                    rotation_for(dir),
                    LinearVelocity(dir * 1000.0),
                    AngularVelocity::ZERO,
                    LinearDamping(0.0),
                    AngularDamping(0.0),
                    CollisionEventsEnabled,
                ));
                vel.0 = tw_accel(vel.0, -dir * 50.0 * 0.48 / 2500.0 * 1000.0, MAX_SPEED);
            } else {
                let a = (rng.f32() * 2.0 - 1.0) * PI;
                let l = len * (0.1 + 0.9 * (0.5 * a).cos().abs());
                let c = color.to_srgba();
                st.fx.push(LineFx { a: lantern, b: lantern + turn(-fwd(rot), a) * l, life: 0.5, color: [c.red, c.green, c.blue] });
            }
        }
    }
}

// ---------------------------------------------------------------------
// Earthling Crusader
// ---------------------------------------------------------------------

/// Three fusion blasts (nose ±20°) that home harder the further they've
/// flown; special: point-laser defence within 240.
#[allow(clippy::type_complexity)]
fn tick_earc2(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), (Without<Ship>, Without<Projectile>)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B2State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let mut shot_list: Option<Vec<(Entity, usize, Vec2, i32)>> = None;
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Earc2 {
            continue;
        }
        tick_cds(&mut st, dt);
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let speed = 80.0 * VEL;
            let target = pick_target(&ships, ship, pos.0).map(|t| t.e);
            for a in [0.0_f32, 20.0, -20.0] {
                let dir = turn(fwd(rot), a.to_radians());
                let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 90.0 * 0.45)), dir, vel.0, speed, 2, 30.0 * RANGE / speed, sprite_path("earc2", "shot_c01"), 14.0);
                commands.entity(m).insert(FusionBlast { target, angle: atan(dir), traveled: 0.0, age: 0.0 });
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let list = shot_list.get_or_insert_with(|| enemy_shots(&shots, &owners));
            let mut rock_list: Vec<(Entity, Vec2, f32)> = rocks.iter().map(|(e, p, a)| (e, p.0, a.radius)).collect();
            rock_list.sort_by_key(|r| bits(r.1));
            if point_lasers(&mut commands, &assets, &mut st, pos.0, slot, 6.0 * RANGE, [1.0, 1.0, 1.0], &ships, list, &rock_list, &mut crews) {
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
            }
        }
    }
}

fn tick_fusion(time: Res<Time<Physics>>, info: ShipInfoQuery, mut q: Query<(&mut FusionBlast, &Position, &mut LinearVelocity), Without<Ship>>) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let range = 30.0 * RANGE;
    let focus = 3.0;
    let turn_rate = sc2_turning(3.0);
    for (mut f, pos, mut vel) in &mut q {
        let sp = vel.0.length();
        f.traveled += sp * dt;
        f.age += dt;
        let Some(t) = f.target.and_then(|t| ships.iter().find(|s| s.e == t)) else { continue };
        if t.invisible {
            continue;
        }
        let da = wrap_pi(atan(md(pos.0, t.pos)) - f.angle);
        let man = if f.traveled * focus > range { turn_rate * dt } else { turn_rate * dt * focus * f.traveled / range };
        if da.abs() < man {
            f.angle += da;
        } else {
            f.angle += man * da.signum();
        }
        vel.0 = unit(f.angle) * sp;
    }
}

// ---------------------------------------------------------------------
// Shared upkeep + visuals
// ---------------------------------------------------------------------

fn tick_b2_upkeep(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut states: Query<&mut B2State>,
    mut fx: Query<(Entity, &mut B2Fx)>,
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
}

#[allow(clippy::type_complexity)]
fn draw_b2(
    mut gizmos: Gizmos,
    mut lasers: ResMut<crate::vfx::LaserHits>,
    time: Res<Time>,
    states: Query<(&B2State, &ShipClass, &Position, &Rotation)>,
    rocks: Query<(&ChoexRock, &Position)>,
    ships: Query<&Position, With<Ship>>,
    wells: Query<(&GravWell, &Position)>,
    mass: Query<(&Position, &LinearVelocity), With<MassShot>>,
    asteroids: Query<(&Position, &Asteroid)>,
) {
    for (st, class, pos, rot) in &states {
        for f in &st.fx {
            let b = f.a + md(f.a, f.b);
            let c = Color::srgb(f.color[0], f.color[1], f.color[2]);
            lasers.line(f.a, b, c);
            gizmos.line_2d(f.a, b, c);
        }
        match class {
            ShipClass::Ducla if st.flag => {
                for (a, b) in ducla_segments(pos.0, rot, st.arm, st.timer_a) {
                    gizmos.line_2d(a, a + md(a, b), Color::srgb(1.0, 0.0, 0.0));
                }
            }
            ShipClass::Crapl => {
                let near = |within: f32| {
                    asteroids
                        .iter()
                        .map(|(p, a)| (p.0, a.radius, md(pos.0, p.0).length()))
                        .filter(|r| r.2 < within)
                        .min_by(|a, b| a.2.total_cmp(&b.2))
                };
                if let Some((p, r, _)) = near(120.0) {
                    gizmos.circle_2d(p, r + 4.0, Color::srgb(0.0, 0.5, 0.0));
                } else if let Some((p, r, _)) = near(500.0) {
                    gizmos.circle_2d(p, r + 4.0, Color::srgb(0.5, 0.0, 0.0));
                }
            }
            _ => {}
        }
    }
    for (r, p) in &rocks {
        if let Ok(o) = ships.get(r.owner) {
            gizmos.line_2d(p.0, p.0 + md(p.0, o.0), Color::srgba(0.0, 0.4, 1.0, 0.6));
        }
    }
    let t = time.elapsed_secs();
    for (w, p) in &wells {
        let fade = (1.0 - w.age / 20.0).clamp(0.2, 1.0);
        for i in 0..50u32 {
            let h = crate::rng::mix64(i as u64 * 7919 + 13);
            let r0 = (h % 250) as f32 + 5.0;
            let r = 5.0 + (r0 - 10.0 * t).rem_euclid(245.0);
            let a = (h >> 16) as f32 / 1000.0 + 10.0 * TAU * t / r.max(5.0) * 0.1;
            let q = p.0 + unit(a) * r;
            gizmos.circle_2d(q, 1.0, Color::srgba((250.0 - r) / 250.0, 0.0, 0.0, fade));
        }
    }
    for (p, v) in &mass {
        let sp = v.0.length();
        let red = (sp / 1000.0).min(1.0);
        gizmos.line_2d(p.0, p.0 - v.0 * 0.3, Color::srgb(red, 0.2, 1.0 - red));
    }
}

/// Visual: Deep Space Essence pulsing hull (`sprite_phase` 0..6..0).
fn animate_deees(time: Res<Time>, assets: Res<AssetServer>, mut cache: Local<Vec<Handle<Image>>>, mut q: Query<(&ShipClass, &mut Sprite), With<Ship>>) {
    if cache.is_empty() {
        *cache = (1..=7).map(|i| assets.load(sprite_path("deees", &format!("ship_s{:02}", i)))).collect();
    }
    // Phase durations 90·(1 + 0.3·|3 − phase|) ms.
    let durs: Vec<f32> = (0..14).map(|p| 0.09 * (1.0 + 0.3 * (3 - (p % 7) as i32).abs() as f32)).collect();
    let cycle: f32 = durs.iter().sum();
    let mut t = time.elapsed_secs() % cycle;
    let mut phase = 0;
    for (i, d) in durs.iter().enumerate() {
        if t < *d {
            phase = i;
            break;
        }
        t -= d;
    }
    let idx = if phase < 7 { phase } else { 14 - phase };
    for (class, mut sprite) in &mut q {
        if *class == ShipClass::Deees {
            sprite.image = cache[idx.min(6)].clone();
        }
    }
}

/// Visual: Ducly arms and jaws, posed from the ship state.
fn pose_ducla_parts(time: Res<Time>, states: Query<&B2State>, mut parts: Query<(&DuclaPart, &ChildOf, &mut Transform)>) {
    let t = time.elapsed_secs();
    let jaw = (TAU * (t * TAU / 3.3).sin() + t * TAU / 5.0).sin();
    for (part, parent, mut tf) in &mut parts {
        let arm = states.get(parent.parent()).map_or(0.0, |s| s.arm);
        let (mount, ang, pivot) = match part.0 {
            0 => (Vec2::new(-18.0, 0.0), arm, 50.0),
            1 => (Vec2::new(18.0, 0.0), -arm, 50.0),
            2 => (Vec2::new(-10.0, 40.0), jaw * 0.5, 5.0),
            _ => (Vec2::new(10.0, 40.0), -jaw * 0.5, 5.0),
        };
        let c = mount + turn(Vec2::Y, ang) * pivot;
        tf.translation = c.extend(-0.01);
        tf.rotation = Quat::from_rotation_z(ang);
    }
}

fn animate_b2_sprites(
    mut fx: Query<(&B2Fx, &mut Sprite), (Without<FusionBlast>, Without<CromeShot>, Without<DraxMine>, Without<Warrior>)>,
    assets: Res<AssetServer>,
    mut cache: Local<Option<[Vec<Handle<Image>>; 5]>>,
    mut blasts: Query<(&FusionBlast, &mut Sprite), (Without<B2Fx>, Without<CromeShot>, Without<DraxMine>, Without<Warrior>)>,
    mut shells: Query<(&CromeShot, &mut Sprite), (Without<B2Fx>, Without<FusionBlast>, Without<DraxMine>, Without<Warrior>)>,
    mut mines: Query<(&DraxMine, &mut Sprite), (Without<B2Fx>, Without<FusionBlast>, Without<CromeShot>, Without<Warrior>)>,
    mut warriors: Query<(&Warrior, &mut Sprite), (Without<B2Fx>, Without<FusionBlast>, Without<CromeShot>, Without<DraxMine>)>,
) {
    for (f, mut s) in &mut fx {
        let i = ((f.age / f.frame_s) as usize).min(f.frames.len().saturating_sub(1));
        if let Some(h) = f.frames.get(i) {
            s.image = h.clone();
        }
    }
    let c = cache.get_or_insert_with(|| {
        [
            (1..=6).map(|i| assets.load(sprite_path("earc2", &format!("shot_c{:02}", i)))).collect(),
            (1..=6).map(|i| assets.load(sprite_path("earc2", &format!("shot_a{:02}", i)))).collect(),
            (0..24).map(|i| assets.load(sprite_path("crore", &format!("shot_a{:02}_bmp", i)))).collect(),
            (1..=32).map(|i| assets.load(sprite_path("dragr", &format!("shot_b{:02}", i)))).collect(),
            (1..=5).map(|i| assets.load(sprite_path("deees", &format!("shot_a{:02}", i)))).collect(),
        ]
    });
    for (b, mut s) in &mut blasts {
        let grow = 6.0 * 0.07;
        s.image = if b.age < grow {
            c[0][((b.age / 0.07) as usize).min(5)].clone()
        } else {
            c[1][(((b.age - grow) / 0.15) as usize) % 6].clone()
        };
    }
    for (cs, mut s) in &mut shells {
        let frac = 1.0 - (cs.life / cs.total.max(1e-3)).clamp(0.0, 1.0);
        s.image = c[2][((24.0 * frac) as usize).min(23)].clone();
    }
    for (m, mut s) in &mut mines {
        s.image = c[3][((m.age / 0.02) as usize) % 32].clone();
    }
    for (w, mut s) in &mut warriors {
        s.image = c[4][((w.age / 0.1) as usize) % 5].clone();
    }
}

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            ((
                (
                    tick_choex,
                    tick_clofl,
                    tick_clofl_fields.after(tick_clofl),
                    tick_conca,
                    tick_cargo_hits.after(tick_conca),
                    tick_conho,
                    tick_crapl,
                    tick_crash_rocks,
                    tick_crore,
                    tick_crore_field.after(tick_crore),
                    tick_crome_shots.before(crate::ship::handle_projectile_hits),
                ),
                (
                    tick_deees,
                    tick_warriors,
                    tick_djila,
                    tick_dragr,
                    tick_drax_mines,
                    tick_mine_lures,
                    tick_ducla,
                    tick_earc2,
                    tick_fusion,
                    tick_b2_upkeep,
                ),
            )
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(FixedUpdate, (crapl_turn_right.after(crate::ship::apply_player_input)).in_set(super::TwlSimSet))
        .add_systems(
            Update,
            (draw_b2, animate_deees.after(crate::ship::swap_rotation_frame), pose_ducla_parts, animate_b2_sprites),
        );
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B2State>()
        .rollback_component::<ChoexRock>()
        .rollback_component::<ChoexDebris>()
        .rollback_component::<MassShot>()
        .rollback_component::<GravShotTag>()
        .rollback_component::<GravWell>()
        .rollback_component::<CargoLink>()
        .rollback_component::<CrashRock>()
        .rollback_component::<CromeShot>()
        .rollback_component::<Warrior>()
        .rollback_component::<DraxMine>()
        .rollback_component::<MineLure>()
        .rollback_component::<FusionBlast>()
        .rollback_component::<B2Fx>()
        .rollback_component::<DuclaPart>();
}
