//! Star Control 3 ships, ported from the TW-Light sources
//! (`reference/tw-light/src/ships/shp<code>.cpp` + `shp<code>.ini`).
//!
//! Daktaklakpak Vivisector (dakvi), Ploxis Plunderer (plopl), K'tang
//! Crippler (ktacr), Vyro-Ingo Invader (vyrin), Exquivan Enigma (exqen),
//! Doog Constructor (dooco), Clairconctlar Pinnacle (clapi), Xchagger
//! Exclave (xchex), Harika/Yorn Ravager (harra), Lk Sanctorum (lk_sa) and
//! Owa Voyager (owavo).
//!
//! Unit conversions follow `mhelpers.cpp`: velocity ×9.6
//! (`SC2_VEL_SCALE`), range ×40 (`SC2_RANGE_SCALE`), `scale_frames(f)` =
//! (f+1)·50 ms, weapon/special rates likewise (f+1)·50 ms. A TW local
//! offset `(x, y)` is `x` across the hull, `y` along the nose.
//!
//! Netplay: everything here runs inside the rollback simulation. Any
//! randomness goes through `SimRand` keyed on entity state, and any
//! cross-entity mutation that could race is applied in an order derived
//! from the entities' own state (never query order, which differs
//! between peers).

use std::f32::consts::{FRAC_PI_2, TAU};

use avian2d::prelude::*;
use bevy::prelude::*;

use crate::input;
use crate::rollback::SimDespawnExt;
use crate::ship::{
    sc2_turning, Asteroid, Battery, ControlJam, ControlScramble, Crew, Homing, Invisible,
    OverspeedAllowance, Planet, Projectile, ShieldActive, Ship, ShipClass, SC2_RANGE_SCALE,
    SC2_VEL_SCALE,
};

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;

/// TW `scale_frames` / weapon & special rates: (frames + 1) × 50 ms.
fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn is_sc3(class: ShipClass) -> bool {
    matches!(
        class,
        ShipClass::Dakvi
            | ShipClass::Plopl
            | ShipClass::Ktacr
            | ShipClass::Vyrin
            | ShipClass::Exqen
            | ShipClass::Dooco
            | ShipClass::Clapi
            | ShipClass::Xchex
            | ShipClass::Harra
            | ShipClass::LkSa
            | ShipClass::Owavo
    )
}

/// Collider radius for the circle fallback (the polygon collider is
/// extracted from the sprite when it has loaded).
pub fn collider_radius(class: ShipClass) -> f32 {
    match class {
        ShipClass::Dakvi => 26.0,
        ShipClass::Plopl => 22.0,
        ShipClass::Ktacr => 40.0,
        ShipClass::Vyrin => 24.0,
        ShipClass::Exqen => 28.0,
        ShipClass::Dooco => 34.0,
        ShipClass::Clapi => 32.0,
        ShipClass::Xchex => 24.0,
        ShipClass::Harra => 26.0,
        ShipClass::LkSa => 22.0,
        ShipClass::Owavo => 26.0,
        _ => 22.0,
    }
}

/// Per-ship runtime state shared by every SC3 class. The generic slots
/// are documented per class at the systems that use them.
#[derive(Component, Debug, Default, Clone)]
pub struct Sc3State {
    pub weapon_cd: f32,
    /// `weapon_cd` as last seen by `ship::recharge_reset_on_fire`; a rise
    /// since then means the weapon fired.
    pub cd_seen: f32,
    pub special_cd: f32,
    /// Class timer A (Ploxis shield, Harika boost, Daktaklakpak drill,
    /// Vyro-Ingo shield time left).
    pub timer_a: f32,
    /// Class timer B (Harika crew regeneration).
    pub timer_b: f32,
    /// Ploxis: battery ceiling while the shield blocks recharge.
    pub batt_lock: i32,
    /// Clairconctlar: the warp beacon in flight.
    pub linked: Option<Entity>,
    /// Clairconctlar: special pressed and not yet released.
    pub latch_held: bool,
    /// Vyro-Ingo: shield entity while the primary is held.
    pub shield: Option<Entity>,
    /// Harika: crew regeneration armed.
    pub regen: bool,
    /// Vyro-Ingo shield hit list: (victim, seconds until it can be hit again).
    pub hits: Vec<(Entity, f32)>,
}

/// Daktaklakpak drill latch (`DaktaklakpakVivisector::inflict_damage`).
#[derive(Component, Debug, Clone)]
pub struct DrillLatch {
    pub target: Entity,
    pub grab_angle: f32,
    pub grab_dist: f32,
    pub grab_ship_angle: f32,
    pub dmg_left: i32,
    pub dmg_period: f32,
    pub dmg_timer: f32,
}

/// Visual-only: alternate 64-frame hull art (Ploxis shield, Daktaklakpak
/// drill, Harika burn) and the Lk phase flicker. `on` / `flicker` are set
/// by the simulation; the swap happens in `apply_alt_look`.
#[derive(Component, Debug, Clone, Default)]
pub struct AltLook {
    pub frames: Vec<Handle<Image>>,
    pub on: bool,
    pub flicker: bool,
}

/// Turns a shot's sprite to face its velocity (homing shots curve).
#[derive(Component, Debug, Clone, Copy)]
pub struct FaceVelocity;

/// A launched mine: drifts for `arm_s`, stops, then fires `spread`
/// missiles at the first enemy ship inside `trigger_r` and pops
/// (`KtangMine` / `DaktaklakpakMine`).
#[derive(Component, Debug, Clone)]
pub struct Sc3Mine {
    pub owner: Entity,
    pub slot: usize,
    pub age: f32,
    pub arm_s: f32,
    pub trigger_r: f32,
    /// Missile angles relative to the target bearing, in degrees.
    pub spread: &'static [f32],
    pub missile_speed: f32,
    pub missile_damage: i32,
    pub missile_life: f32,
    pub missile_sprite: &'static str,
    pub missile_size: f32,
}

/// Owa missile: homes, arms, then bursts into eight shrapnel missiles
/// when close to its target or at the end of its range (`OwaMissile`).
#[derive(Component, Debug, Clone)]
pub struct OwaMissile {
    pub arm_s: f32,
}

/// Homing that only switches on after `arm_s` (Owa shrapnel).
#[derive(Component, Debug, Clone)]
pub struct DelayedHoming {
    pub arm_s: f32,
    pub turn_rate: f32,
}

/// What a disabling shot does to a ship it hits.
#[derive(Component, Debug, Clone)]
pub enum DisableOnHit {
    /// Owa: left/right/thrust frozen.
    Jam { seconds: f32 },
    /// Xchagger: left and right swapped.
    Reverse { seconds: f32 },
}

/// Exquivan barrier (`ExquivanBarrier`): steered every tick to screen the
/// ship from its target; soaks enemy shots (armour 2).
#[derive(Component, Debug, Clone)]
pub struct Barrier {
    pub owner: Entity,
    pub slot: usize,
    pub age: f32,
    pub hp: i32,
}

/// Harika/Yorn lasso: two missiles joined by a laser. When the laser
/// touches an enemy ship, or one missile dies, they snap inward 90°.
#[derive(Component, Debug, Clone)]
pub struct Lasso {
    pub partner: Entity,
    /// +1 turns counter-clockwise when closing, −1 clockwise.
    pub inward: f32,
    pub closed: bool,
    pub owner_slot: usize,
}

/// Vyro-Ingo shield visual, glued to its ship.
#[derive(Component, Debug, Clone)]
pub struct FollowShip(pub Entity);

/// Vyro-Ingo wake: a stationary hazard that plays start/mid/end
/// animations (60+20+64 frames at 30 ms) and damages ships it touches.
#[derive(Component, Debug, Clone)]
#[allow(dead_code)]
pub struct Wake {
    pub owner: Entity,
    pub slot: usize,
    pub age: f32,
    pub hits: Vec<(Entity, f32)>,
}

pub const WAKE_FRAME_S: f32 = 0.030;
pub const WAKE_FRAMES: usize = 60 + 20 + 64;
const WAKE_RADIUS: f32 = 26.0;

fn sprite_path(code: &str, set: char, frame: usize) -> String {
    format!("ships/{code}/sprites/shot_{set}{frame:02}.png")
}

fn rot_frames(assets: &AssetServer, code: &str, set: char) -> Vec<Handle<Image>> {
    (1..=64).map(|i| assets.load(sprite_path(code, set, i))).collect()
}

/// Insert the SC3 components on a freshly spawned ship.
pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    if !is_sc3(class) {
        return;
    }
    ec.insert(Sc3State::default());
    let alt = match class {
        ShipClass::Plopl => Some(rot_frames(assets, "plopl", 'b')),
        ShipClass::Dakvi => Some(rot_frames(assets, "dakvi", 'a')),
        ShipClass::Harra => Some(rot_frames(assets, "harra", 'b')),
        ShipClass::LkSa => Some(Vec::new()),
        _ => None,
    };
    if let Some(frames) = alt {
        ec.insert(AltLook { frames, on: false, flicker: false });
    }
}

// ---------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------

fn fwd(rot: &Rotation) -> Vec2 {
    Vec2::new(-rot.sin, rot.cos)
}
fn right(rot: &Rotation) -> Vec2 {
    Vec2::new(rot.cos, rot.sin)
}
/// World position of a ship-local offset (x across, y along the nose).
fn local(pos: Vec2, rot: &Rotation, off: Vec2) -> Vec2 {
    pos + right(rot) * off.x + fwd(rot) * off.y
}
fn turn(v: Vec2, rad: f32) -> Vec2 {
    let (s, c) = rad.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}
/// Rotation whose nose points along `dir`.
fn rotation_for(dir: Vec2) -> Rotation {
    Rotation::radians(dir.y.atan2(dir.x) - FRAC_PI_2)
}
fn angle_of(rot: &Rotation) -> f32 {
    rot.sin.atan2(rot.cos)
}
fn md(a: Vec2, b: Vec2) -> Vec2 {
    crate::physics::min_image(b - a)
}

/// Spawn a sprite projectile. Shots inherit the firer's velocity, like
/// the rest of the roster.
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
            FaceVelocity,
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

#[derive(Clone, Copy)]
struct ShipInfo {
    e: Entity,
    slot: usize,
    pos: Vec2,
    vel: Vec2,
    angle: f32,
    radius: f32,
    invisible: bool,
    rot: Rotation,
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
            invisible: inv,
            rot: *r,
        })
        .collect()
}

/// The ship's chosen target (manual lock) or else the nearest visible enemy.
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

/// Hull-to-hull gap from ship `me` (shape `mine` at `pos`/`rot`) to `t`,
/// or `None` when either hull can't be measured.
fn gap_to(hulls: &Query<&Collider, With<Ship>>, mine: &Collider, pos: Vec2, rot: Rotation, t: &ShipInfo) -> Option<f32> {
    let theirs = hulls.get(t.e).ok()?;
    crate::physics::hull_gap(mine, pos, rot, theirs, t.pos, t.rot)
}

fn hurt(crew: &mut Crew, shield: Option<&ShieldActive>, dmg: i32) {
    let f = shield.map_or(1.0, |s| s.damage_factor);
    let d = ((dmg as f32) * f).round() as i32;
    crew.current = (crew.current - d.max(0)).max(0);
}

/// Common fire gate: held, off cooldown, enough battery.
fn gate(held: bool, cd: f32, batt: &Battery, drain: i32) -> bool {
    held && cd <= 0.0 && batt.current >= drain
}

// ---------------------------------------------------------------------
// Doog Constructor
// ---------------------------------------------------------------------

/// Doog: primary is a missile aimed with lead at the target
/// (`DoogConstructor::activate_weapon`); special builds one crew when
/// below max.
fn tick_dooco(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut Sc3State, &mut Battery, &mut Crew)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let speed = 110.0 * VEL;
    let life = 11.0 * RANGE / speed;
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut crew) in &mut q {
        if *class != ShipClass::Dooco {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let muzzle = local(pos.0, rot, Vec2::new(0.0, 55.0));
            let mut dir = fwd(rot);
            if let Some(t) = pick_target(&ships, ship, pos.0) {
                let to = md(muzzle, t.pos);
                let r = to.length() / speed;
                let aim = to - (vel.0 - t.vel) * r;
                if aim.length_squared() > 1.0 {
                    dir = aim.normalize();
                }
            }
            shot(&mut commands, &assets, e, muzzle, dir, vel.0, speed, 1, life, sprite_path("dooco", 'a', 1), 13.0);
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain)
            && crew.current < crew.max
        {
            crew.current += 1;
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

// ---------------------------------------------------------------------
// Lk Sanctorum
// ---------------------------------------------------------------------

/// Lk: rapid missiles with a ±6° random jitter; the special phases the
/// ship out of the physical world (collides with nothing) until the
/// special recharges — hold it to stay phased.
fn tick_lk_sa(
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
        &mut Sc3State,
        &mut Battery,
        &mut AltLook,
        Has<ColliderDisabled>,
    )>,
) {
    let dt = time.delta_secs();
    let speed = 100.0 * VEL;
    let life = 8.0 * RANGE / speed;
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut look, phased) in &mut q {
        if *class != ShipClass::LkSa {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let mut rng = rand.keyed(crate::rng::salt("lk_sa"), crate::rng::ship_key(slot, pos.0));
            let jitter = (rng.0.i32(0..5) - 2) as f32 * 3.0_f32.to_radians();
            let muzzle = local(pos.0, rot, Vec2::new(0.0, 41.0));
            shot(&mut commands, &assets, e, muzzle, turn(fwd(rot), jitter), vel.0, speed, 1, life, sprite_path("lk_sa", 'a', 1), 16.0);
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        let want = st.special_cd > 0.0;
        if want && !phased {
            commands.entity(e).try_insert(ColliderDisabled);
        } else if !want && phased {
            commands.entity(e).try_remove::<ColliderDisabled>();
        }
        look.flicker = want;
    }
}

// ---------------------------------------------------------------------
// Ploxis Plunderer
// ---------------------------------------------------------------------

/// Ploxis: long-range homing missile; the special raises a 1 s shield
/// that blocks all damage and battery recharge and bounces enemy shots
/// back at their owners (`PloxisPlunderer::calculate`).
#[allow(clippy::type_complexity)]
fn tick_plopl(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut Sc3State, &mut Battery, &mut AltLook), Without<Projectile>>,
    shots: Query<
        (Entity, &Projectile, &Position, &LinearVelocity, &Sprite, &Collider, Option<&Homing>),
        (Without<Ship>, Without<Barrier>, Without<Sc3Mine>),
    >,
    owners: Query<&Ship, Without<Projectile>>,
) {
    let dt = time.delta_secs();
    let speed = 80.0 * VEL;
    let life = 50.0 * RANGE / speed;
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut look) in &mut q {
        if *class != ShipClass::Plopl {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let muzzle = local(pos.0, rot, Vec2::new(0.0, 35.0));
            let m = shot(&mut commands, &assets, e, muzzle, fwd(rot), vel.0, speed, 2, life, sprite_path("plopl", 'a', 1), 15.0);
            commands.entity(m).insert(Homing { target: ship.target, turn_rate: sc2_turning(2.0) });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
            st.timer_a = 1.0;
            st.batt_lock = batt.current;
            commands.entity(e).try_insert(ShieldActive { remaining: 1.0, damage_factor: 0.0 });
        }
        if st.timer_a > 0.0 {
            st.timer_a -= dt;
            batt.current = batt.current.min(st.batt_lock);
            st.batt_lock = batt.current;
            // Reflect: any enemy shot about to touch the shield bounces
            // off it and becomes ours. The shot is replaced by a copy we
            // own, so its collision layers are stamped for the new owner
            // (layers can't be rolled back in place).
            for (se, p, sp, sv, sprite, collider, homing) in &shots {
                let theirs = owners.get(p.owner).map(|o| o.player_slot).unwrap_or(usize::MAX);
                if theirs == slot {
                    continue;
                }
                let to = md(pos.0, sp.0);
                let d = to.length();
                let n = if d > 0.0 { to / d } else { continue };
                let vn = sv.0.dot(n);
                if vn < 0.0 && d < 32.0 + 6.0 + sv.0.length() * 0.05 {
                    let v = sv.0 - 2.0 * vn * n;
                    commands.entity(se).sim_despawn();
                    let mut copy = commands.spawn((
                        Projectile { owner: e, damage: p.damage, lifetime: p.lifetime },
                        FaceVelocity,
                        sprite.clone(),
                        Transform::from_translation(sp.0.extend(0.5)),
                        RigidBody::Dynamic,
                        collider.clone(),
                        Sensor,
                        Mass(0.3),
                        Position(sp.0),
                        rotation_for(v),
                        LinearVelocity(v),
                        AngularVelocity::ZERO,
                        LinearDamping(0.0),
                        AngularDamping(0.0),
                        CollisionEventsEnabled,
                    ));
                    if let Some(h) = homing {
                        copy.insert(Homing { target: ship.target, turn_rate: h.turn_rate });
                    }
                }
            }
        }
        look.on = st.timer_a > 0.0;
    }
}

// ---------------------------------------------------------------------
// Clairconctlar Pinnacle
// ---------------------------------------------------------------------

/// Clairconctlar: a five-way burst (nose + two broadsides each side);
/// the special drops a warp beacon astern on press and jumps the ship
/// onto it (position, velocity and heading) on release. Jumping into a
/// planet is fatal; jumping into the target shoves the ship clear.
#[allow(clippy::type_complexity)]
fn tick_clapi(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    planets: Query<(&Position, &Planet), Without<Ship>>,
    beacons: Query<(&Position, &LinearVelocity, &Rotation), (With<Projectile>, Without<Ship>)>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<
            (Entity, &Ship, &ShipClass, &mut Position, &mut Rotation, &mut LinearVelocity, &mut Sc3State, &mut Battery, &mut Crew),
            Without<Projectile>,
        >,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let mut q = set.p1();
    let speed = 95.0 * VEL;
    let life = 10.0 * RANGE / speed;
    for (e, ship, class, mut pos, mut rot, mut vel, mut st, mut batt, mut crew) in &mut q {
        if *class != ShipClass::Clapi {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let (w, h) = (110.0_f32, 110.0_f32);
            let f = fwd(&rot);
            let r = right(&rot);
            let barrels = [
                (Vec2::new(0.0, h / 2.0), f),
                (Vec2::new(-w / 3.0, h / 20.0), -r),
                (Vec2::new(w / 3.0, -h / 8.0), r),
                (Vec2::new(-w / 3.0, -h / 8.0), -r),
                (Vec2::new(w / 3.0, h / 20.0), r),
            ];
            for (off, dir) in barrels {
                shot(&mut commands, &assets, e, local(pos.0, &rot, off), dir, vel.0, speed, 5, life, sprite_path("clapi", 'a', 1), 11.0);
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        // The beacon may have been shot down.
        if st.linked.is_some_and(|b| beacons.get(b).is_err()) {
            st.linked = None;
        }
        let held = inputs.pressed(slot, input::INPUT_SPECIAL);
        if held && !st.latch_held && st.linked.is_none() && gate(true, st.special_cd, &batt, s.special_drain) {
            st.latch_held = true;
            let at = local(pos.0, &rot, Vec2::new(0.0, -55.0));
            let b = shot(&mut commands, &assets, e, at, -fwd(&rot), vel.0, 25.0 * VEL, 0, f32::INFINITY, sprite_path("clapi", 'b', 1), 16.0);
            st.linked = Some(b);
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if !held {
            st.latch_held = false;
            if let Some(b) = st.linked.take() {
                if let Ok((bp, bv, br)) = beacons.get(b) {
                    pos.0 = bp.0;
                    vel.0 = bv.0;
                    *rot = *br;
                    commands.entity(b).sim_despawn();
                    let me_r = crate::ship::physics_spec(*class).collider_radius;
                    let into_planet = planets.iter().any(|(pp, pl)| md(pos.0, pp.0).length() < pl.radius + me_r);
                    if into_planet {
                        crew.current = 0;
                    } else if let Some(t) = pick_target(&ships, ship, pos.0) {
                        let to = md(pos.0, t.pos);
                        let overlap = me_r + t.radius - to.length();
                        if overlap > 0.0 {
                            let away = if to.length_squared() > 0.0 { -to.normalize() } else { -fwd(&rot) };
                            pos.0 += away * overlap.max(10.0);
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Mines (K'tang Crippler, Daktaklakpak Vivisector)
// ---------------------------------------------------------------------

const KTANG_SPREAD: [f32; 8] = [5.0, 15.0, 25.0, 35.0, -5.0, -15.0, -25.0, -35.0];
const DAKVI_SPREAD: [f32; 1] = [0.0];

#[allow(clippy::too_many_arguments)]
fn lay_mine(
    commands: &mut Commands,
    assets: &AssetServer,
    owner: Entity,
    slot: usize,
    pos: Vec2,
    rot: &Rotation,
    vel: Vec2,
    back: f32,
    launch: f32,
    mine_damage: i32,
    mine_sprite: String,
    mine_size: f32,
    mine: Sc3Mine,
    existing: &[(Entity, usize, f32)],
) {
    // At most eight per ship: the oldest is removed.
    let mine_count = existing.iter().filter(|(_, o, _)| *o == slot).count();
    if mine_count >= 8 {
        if let Some((old, _, _)) = existing
            .iter()
            .filter(|(_, o, _)| *o == slot)
            .max_by(|a, b| a.2.total_cmp(&b.2))
        {
            commands.entity(*old).sim_despawn();
        }
    }
    let at = local(pos, rot, Vec2::new(0.0, -back));
    let m = shot(commands, assets, owner, at, -fwd(rot), vel, launch, mine_damage, f32::INFINITY, mine_sprite, mine_size);
    commands.entity(m).remove::<FaceVelocity>().insert(Sc3Mine { slot, ..mine });
}

/// K'tang: four forward cannons; special lays a proximity mine that
/// fires an eight-missile fan at a ship that comes near.
#[allow(clippy::type_complexity)]
fn tick_ktacr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mines: Query<(Entity, &Sc3Mine)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut Sc3State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let speed = 80.0 * VEL;
    let life = 8.0 * RANGE / speed;
    let existing: Vec<(Entity, usize, f32)> = mines.iter().map(|(e, m)| (e, m.slot, m.age)).collect();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Ktacr {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            for off in [Vec2::new(23.0, 75.0), Vec2::new(-23.0, 75.0), Vec2::new(26.0, 60.0), Vec2::new(-26.0, 60.0)] {
                shot(&mut commands, &assets, e, local(pos.0, rot, off), fwd(rot), vel.0, speed, 2, life, sprite_path("ktacr", 'a', 1), 6.0);
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let mrange = 4.0 * RANGE;
            let mspeed = 100.0 * VEL;
            lay_mine(
                &mut commands, &assets, e, slot, pos.0, rot, vel.0, 65.0, 70.0 * VEL, 4,
                sprite_path("ktacr", 'b', 1), 29.0,
                Sc3Mine {
                    owner: e, slot, age: 0.0, arm_s: 0.150, trigger_r: mrange * 0.9, spread: &KTANG_SPREAD,
                    missile_speed: mspeed, missile_damage: 1, missile_life: mrange / mspeed,
                    missile_sprite: "ktacr", missile_size: 12.0,
                },
                &existing,
            );
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// Arm, stop and trigger mines.
fn tick_mines(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    mut mines: Query<(Entity, &mut Sc3Mine, &Position, &mut LinearVelocity), Without<Ship>>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (me, mut m, pos, mut vel) in &mut mines {
        if !ships.iter().any(|s| s.e == m.owner) {
            commands.entity(me).sim_despawn();
            continue;
        }
        m.age += dt;
        if m.age < m.arm_s {
            continue;
        }
        vel.0 = Vec2::ZERO;
        let Some(t) = nearest_enemy(&ships, m.slot, pos.0, m.trigger_r) else { continue };
        let bearing = md(pos.0, t.pos).normalize_or_zero();
        for deg in m.spread {
            shot(
                &mut commands, &assets, m.owner, pos.0, turn(bearing, deg.to_radians()), Vec2::ZERO,
                m.missile_speed, m.missile_damage, m.missile_life,
                sprite_path(m.missile_sprite, 'c', 1), m.missile_size,
            );
        }
        commands.entity(me).sim_despawn();
    }
}

// ---------------------------------------------------------------------
// Daktaklakpak Vivisector
// ---------------------------------------------------------------------

/// Daktaklakpak: the primary spins up the drill for 2.5 s; ramming an
/// enemy while drilling latches on, riding the victim and grinding 6
/// damage out over what's left of the drill time. The special lays a
/// mine that shoots one missile at a ship that comes near.
#[allow(clippy::type_complexity)]
fn tick_dakvi(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mines: Query<(Entity, &Sc3Mine)>,
    info: ShipInfoQuery,
    mut q: Query<
        (Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut Sc3State, &mut Battery, &mut AltLook, Option<&mut DrillLatch>),
    >,
    hulls: Query<&Collider, With<Ship>>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let existing: Vec<(Entity, usize, f32)> = mines.iter().map(|(e, m)| (e, m.slot, m.age)).collect();
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut look, latch) in &mut q {
        if *class != ShipClass::Dakvi {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if st.timer_a <= 0.0 && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            st.timer_a = 2.5;
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let mrange = 6.0 * RANGE;
            let mspeed = 100.0 * VEL;
            lay_mine(
                &mut commands, &assets, e, slot, pos.0, rot, vel.0, 40.0, 70.0 * VEL, 2,
                sprite_path("dakvi", 'b', 1), 15.0,
                Sc3Mine {
                    owner: e, slot, age: 0.0, arm_s: 0.100, trigger_r: mrange * 0.9, spread: &DAKVI_SPREAD,
                    missile_speed: mspeed, missile_damage: 2, missile_life: mrange / mspeed,
                    missile_sprite: "dakvi", missile_size: 15.0,
                },
                &existing,
            );
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.timer_a > 0.0 {
            st.timer_a -= dt;
        }
        look.on = st.timer_a > 0.0;
        if st.timer_a <= 0.0 {
            if latch.is_some() {
                commands.entity(e).try_remove::<DrillLatch>();
            }
            continue;
        }
        if latch.is_none() {
            let me_r = crate::ship::physics_spec(*class).collider_radius;
            let mine = hulls.get(e).ok();
            let hit = ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)).find(|t| {
                mine.and_then(|m| gap_to(&hulls, m, pos.0, *rot, t))
                    .map_or(md(pos.0, t.pos).length() < me_r + t.radius + 6.0, |g| g <= 6.0)
            });
            if let Some(t) = hit {
                let to = md(pos.0, t.pos);
                let period = st.timer_a / 6.0;
                commands.entity(e).try_insert(DrillLatch {
                    target: t.e,
                    grab_angle: to.y.atan2(to.x),
                    grab_dist: to.length() * 1.1,
                    grab_ship_angle: t.angle,
                    dmg_left: 6,
                    dmg_period: period,
                    dmg_timer: period,
                });
            }
        }
    }
}

/// Ride and grind the latched victim. Runs after `tick_dakvi`.
#[allow(clippy::type_complexity)]
fn tick_drill_latch(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut drillers: Query<(Entity, &mut DrillLatch, Option<&ControlJam>)>,
    mut set: ParamSet<(ShipInfoQuery, Query<(&mut Position, &mut Rotation, &mut LinearVelocity), With<Ship>>)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let mut bodies = set.p1();
    for (e, mut l, jam) in &mut drillers {
        let Some(t) = ships.iter().find(|s| s.e == l.target).copied() else {
            commands.entity(e).try_remove::<DrillLatch>();
            continue;
        };
        l.dmg_timer -= dt;
        if l.dmg_timer <= 0.0 && l.dmg_left > 0 {
            l.dmg_timer += l.dmg_period;
            l.dmg_left -= 1;
            if let Ok((mut crew, sh)) = crews.get_mut(l.target) {
                hurt(&mut crew, sh, 1);
            }
        }
        l.grab_angle += t.angle - l.grab_ship_angle;
        l.grab_ship_angle = t.angle;
        let dir = Vec2::from_angle(l.grab_angle);
        if let Ok((mut p, mut r, mut v)) = bodies.get_mut(e) {
            p.0 = t.pos - dir * l.grab_dist;
            *r = rotation_for(dir);
            v.0 = t.vel;
        }
        // Helm locked while riding (don't shorten a longer jam).
        if jam.map_or(true, |j| j.remaining < 0.05) {
            commands.entity(e).try_insert(ControlJam {
                mask: input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST,
                remaining: 0.05,
            });
        }
    }
}

// ---------------------------------------------------------------------
// Owa Voyager
// ---------------------------------------------------------------------

/// Owa: a slow homing missile that bursts into an eight-missile homing
/// shrapnel fan near its target; the special fires a dart astern that
/// locks a ship's helm (no turning or thrust) for 9 s.
fn tick_owavo(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut Sc3State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let speed = 45.0 * VEL;
    let life = 30.0 * RANGE / speed;
    let sspeed = 100.0 * VEL;
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Owavo {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let m = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 42.0)), fwd(rot), vel.0, speed, 4, life, sprite_path("owavo", 'a', 1), 28.0);
            commands.entity(m).insert((
                Homing { target: ship.target, turn_rate: sc2_turning(0.05) },
                OwaMissile { arm_s: frames_s(10.0) },
            ));
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let d = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, -42.0)), -fwd(rot), vel.0, sspeed, 0, 25.0 * RANGE / sspeed, sprite_path("owavo", 'b', 1), 22.0);
            commands.entity(d).insert(DisableOnHit::Jam { seconds: frames_s(180.0) });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

fn tick_owa_missiles(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Projectile, &mut OwaMissile, &Homing, &Position, &LinearVelocity)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let sspeed = 80.0 * VEL;
    let slife = 19.0 * RANGE / sspeed;
    for (e, p, mut m, h, pos, vel) in &mut q {
        m.arm_s -= dt;
        if m.arm_s > 0.0 {
            continue;
        }
        let Some(t) = h.target.and_then(|t| ships.iter().find(|s| s.e == t)) else { continue };
        let near = md(pos.0, t.pos).length() < 8.0 * RANGE;
        let spent = p.lifetime <= dt * 1.5;
        if !(near || spent) {
            continue;
        }
        let heading = vel.0.normalize_or_zero();
        for i in 0..8 {
            let deg = 35.0 - 10.0 * i as f32;
            let sh = shot(&mut commands, &assets, p.owner, pos.0, turn(heading, deg.to_radians()), Vec2::ZERO, sspeed, 1, slife, sprite_path("owavo", 'c', 1), 12.0);
            commands.entity(sh).insert((
                Homing { target: Some(t.e), turn_rate: 0.0 },
                DelayedHoming { arm_s: frames_s(5.0), turn_rate: sc2_turning(1.5) },
            ));
        }
        commands.entity(e).sim_despawn();
    }
}

fn tick_delayed_homing(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut q: Query<(Entity, &mut DelayedHoming, &mut Homing)>,
) {
    let dt = time.delta_secs();
    for (e, mut d, mut h) in &mut q {
        d.arm_s -= dt;
        if d.arm_s <= 0.0 {
            h.turn_rate = d.turn_rate;
            commands.entity(e).try_remove::<DelayedHoming>();
        }
    }
}

/// Owa / Xchagger disabling darts. Inserting the same component value is
/// order-independent, so event order can't desync this.
fn handle_disable_hits(
    mut commands: Commands,
    mut reader: MessageReader<CollisionStart>,
    darts: Query<(&Projectile, &DisableOnHit)>,
    ships: Query<&Ship>,
) {
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            let Ok((p, kind)) = darts.get(a) else { continue };
            let (Ok(victim), Ok(firer)) = (ships.get(b), ships.get(p.owner)) else { continue };
            if !crate::ship::hostile(victim.player_slot, firer.player_slot) {
                continue;
            }
            match kind {
                DisableOnHit::Jam { seconds } => {
                    commands.entity(b).try_insert(ControlJam {
                        mask: input::INPUT_LEFT | input::INPUT_RIGHT | input::INPUT_THRUST,
                        remaining: *seconds,
                    });
                }
                DisableOnHit::Reverse { seconds } => {
                    commands.entity(b).try_insert(ControlScramble { order: [1, 0, 2, 3, 4], remaining: *seconds });
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Xchagger Exclave
// ---------------------------------------------------------------------

/// Xchagger: twin rapid missiles; the special fires a dart astern that
/// swaps a ship's left and right for 7.5 s.
fn tick_xchex(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut Sc3State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let speed = 70.0 * VEL;
    let life = 12.0 * RANGE / speed;
    let sspeed = 100.0 * VEL;
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Xchex {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            for x in [20.0, -20.0] {
                shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(x, 28.0)), fwd(rot), vel.0, speed, 1, life, sprite_path("xchex", 'a', 1), 17.0);
            }
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let d = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, -36.0)), -fwd(rot), vel.0, sspeed, 0, 20.0 * RANGE / sspeed, sprite_path("xchex", 'b', 1), 28.0);
            commands.entity(d).insert(DisableOnHit::Reverse { seconds: frames_s(150.0) });
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

// ---------------------------------------------------------------------
// Harika/Yorn Ravager
// ---------------------------------------------------------------------

/// Harika/Yorn: a lasso of two missiles joined by a laser; the special
/// burns a crewman for a burst of speed past the normal limit. Crew
/// regenerates one every 4 s.
fn tick_harra(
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
        &mut Sc3State,
        &mut Battery,
        &mut Crew,
        &mut AltLook,
    )>,
) {
    let dt = time.delta_secs();
    let speed = 60.0 * VEL;
    let life = 15.0 * RANGE / speed;
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt, mut crew, mut look) in &mut q {
        if *class != ShipClass::Harra {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let mut pair = [Entity::PLACEHOLDER; 2];
            for (i, side) in [-1.0_f32, 1.0].into_iter().enumerate() {
                let at = local(pos.0, rot, Vec2::new(9.0 * side, 85.0 / 2.0 + 12.0));
                // Diverge outward 10°, so the laser between them sweeps wide.
                let dir = turn(fwd(rot), -side * 10.0_f32.to_radians());
                pair[i] = shot(&mut commands, &assets, e, at, dir, vel.0, speed, 2, life, sprite_path("harra", 'a', 1), 22.0);
            }
            // Closing turns each missile back toward the other.
            commands.entity(pair[0]).insert(Lasso { partner: pair[1], inward: -1.0, closed: false, owner_slot: slot });
            commands.entity(pair[1]).insert(Lasso { partner: pair[0], inward: 1.0, closed: false, owner_slot: slot });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) && crew.current > 1 {
            vel.0 += fwd(rot) * 22.0 * VEL;
            crew.current -= 1;
            st.timer_a = 0.4;
            commands.entity(e).try_insert(OverspeedAllowance(vel.0.length()));
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
        if st.timer_a > 0.0 {
            st.timer_a -= dt;
        }
        look.on = st.timer_a > 0.0;
        // `HarikaYornRavager::calculate`: once below max, one crew every 4 s.
        if crew.current < crew.max {
            if !st.regen {
                st.regen = true;
                st.timer_b = 4.0;
            } else {
                st.timer_b -= dt;
                if st.timer_b < 0.0 {
                    crew.current += 1;
                    st.timer_b = 4.0;
                }
            }
        } else {
            st.regen = false;
        }
    }
}

/// Lasso pairs: close on laser contact or when a partner is lost.
fn tick_lassos(
    info: ShipInfoQuery,
    mut q: Query<(Entity, &mut Lasso, &Position, &mut LinearVelocity), Without<Ship>>,
    positions: Query<&Position, With<Lasso>>,
) {
    let ships = gather(&info);
    for (_, mut l, pos, mut vel) in &mut q {
        if l.closed {
            continue;
        }
        let close = match positions.get(l.partner) {
            Err(_) => true,
            Ok(pp) => {
                let ab = md(pos.0, pp.0);
                ships.iter().filter(|s| crate::ship::hostile(s.slot, l.owner_slot)).any(|s| {
                    let ap = md(pos.0, s.pos);
                    let t = (ap.dot(ab) / ab.length_squared().max(1e-3)).clamp(0.0, 1.0);
                    (ap - ab * t).length() < s.radius
                })
            }
        };
        if close {
            l.closed = true;
            vel.0 = turn(vel.0, l.inward * FRAC_PI_2);
        }
    }
}

/// Both missiles of a pair see the same laser, so a pair closes together.
/// (Contact is tested symmetrically from either end.)
fn draw_lassos(mut gizmos: Gizmos, q: Query<(&Lasso, &Position)>, positions: Query<&Position, With<Lasso>>) {
    for (l, pos) in &q {
        if l.inward > 0.0 {
            continue; // draw each pair once
        }
        if let Ok(pp) = positions.get(l.partner) {
            let b = pos.0 + md(pos.0, pp.0);
            gizmos.line_2d(pos.0, b, Color::srgba(1.0, 0.35, 0.3, 0.85));
        }
    }
}

// ---------------------------------------------------------------------
// Exquivan Enigma
// ---------------------------------------------------------------------

const BARRIER_MAX: usize = 16;

/// Exquivan: each shot adds a barrier (up to 16) that screens the ship;
/// the special flings every enemy within range further away.
#[allow(clippy::type_complexity)]
fn tick_exqen(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    barriers: Query<&Barrier>,
    mut set: ParamSet<(
        Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut Sc3State, &mut Battery)>,
        Query<(Entity, &Ship, &mut Position)>,
    )>,
) {
    let dt = time.delta_secs();
    let range = 15.0 * RANGE;
    let others: Vec<(Entity, usize, Vec2)> = set.p1().iter().map(|(e, s, p)| (e, s.player_slot, p.0)).collect();
    // (pusher slot, centre, multiplier, victims)
    let mut pushes: Vec<(usize, Vec2, f32, Vec<Entity>)> = Vec::new();
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut set.p0() {
        if *class != ShipClass::Exqen {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        let mine = barriers.iter().filter(|b| b.owner == e).count();
        if mine < BARRIER_MAX && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, s.weapon_drain) {
            let b = shot(&mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 44.0)), fwd(rot), vel.0, 80.0 * VEL, 1, f32::INFINITY, sprite_path("exqen", 'a', 1), 26.0);
            commands.entity(b).insert(Barrier { owner: e, slot, age: 0.0, hp: 2 });
            batt.current -= s.weapon_drain;
            st.weapon_cd += frames_s(s.weapon_rate as f32);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let mut rng = rand.keyed(crate::rng::salt("exqen"), crate::rng::ship_key(slot, pos.0));
            let multi = (rng.0.u32(0..20) + 10) as f32 / 10.0;
            let hit: Vec<Entity> = others
                .iter()
                .filter(|(_, vs, vp)| crate::ship::hostile(*vs, slot) && md(pos.0, *vp).length() < range)
                .map(|(ve, ..)| *ve)
                .collect();
            if !hit.is_empty() {
                pushes.push((slot, pos.0, multi, hit));
                batt.current -= s.special_drain;
                st.special_cd += frames_s(s.special_rate as f32);
            }
        }
    }
    // `o->translate(unit_vector(a) * distance * multi)`, applied in
    // pusher-slot order so two Exquivans can't race.
    pushes.sort_by_key(|p| p.0);
    let mut bodies = set.p1();
    for (_, centre, multi, hit) in pushes {
        for ve in hit {
            if let Ok((_, _, mut vp)) = bodies.get_mut(ve) {
                let to = md(centre, vp.0);
                vp.0 += to * multi;
            }
        }
    }
}

/// Steer barriers (`ExquivanBarrier::calculate`) and let them soak shots.
#[allow(clippy::type_complexity)]
fn tick_barriers(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    mut barriers: Query<(Entity, &mut Barrier, &mut Position, &mut LinearVelocity, &mut Rotation), Without<Ship>>,
    shots: Query<(Entity, &Projectile, &Position), (Without<Barrier>, Without<Ship>)>,
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    let ships = gather(&info);
    let speed = 80.0 * VEL;
    let outer = 15.0 * RANGE;
    let ring = 4.0 * RANGE;
    let enemy_shots: Vec<(Entity, usize, Vec2, i32)> = shots
        .iter()
        .filter_map(|(e, p, sp)| {
            let slot = owners.get(p.owner).ok()?.player_slot;
            Some((e, slot, sp.0, p.damage))
        })
        .collect();
    // Formation number = rank among the owner's barriers, oldest first.
    let roster: Vec<(Entity, Entity, f32)> = barriers.iter().map(|(e, b, ..)| (e, b.owner, b.age)).collect();
    for (e, mut b, mut pos, mut vel, mut rot) in &mut barriers {
        let Some(me) = ships.iter().find(|s| s.e == b.owner).copied() else {
            commands.entity(e).sim_despawn();
            continue;
        };
        let my_age = b.age;
        b.age += dt;
        let number = roster.iter().filter(|(_, o, age)| *o == b.owner && *age > my_age).count();
        let theirs = |slot: usize| slot != b.slot;
        let target = owners.get(b.owner).ok().and_then(|s| pick_target(&ships, s, me.pos));
        let (goal, face) = if let Some(t) = target {
            let reach = md(pos.0, t.pos).length();
            let guard = me.radius * 0.66;
            let chase = enemy_shots
                .iter()
                .filter(|(_, sl, sp, _)| {
                    theirs(*sl) && {
                        let off = md(me.pos, *sp);
                        !(off.x.abs() <= guard && off.y.abs() <= guard)
                    }
                })
                .map(|(_, _, sp, _)| (*sp, md(pos.0, *sp).length()))
                .filter(|(_, d)| *d < reach)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(sp, _)| sp)
                .unwrap_or(t.pos);
            if md(me.pos, chase).length() < outer {
                (pos.0 + md(pos.0, chase), md(pos.0, chase))
            } else {
                let sign = if number % 2 == 1 { -1.0 } else { 1.0 };
                let units = ((number + 1) / 2) as f32;
                let along = md(me.pos, t.pos).normalize_or_zero();
                let side = turn(along, sign * FRAC_PI_2);
                (me.pos + along * outer + side * units * 25.0, along)
            }
        } else {
            let near = enemy_shots
                .iter()
                .filter(|(_, sl, ..)| theirs(*sl))
                .map(|(_, _, sp, _)| (*sp, md(pos.0, *sp).length()))
                .filter(|(_, d)| *d < ring * 2.5)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((sp, _)) = near {
                (pos.0 + md(pos.0, sp), md(pos.0, sp))
            } else {
                let a = me.angle + FRAC_PI_2 + number as f32 * TAU / BARRIER_MAX as f32;
                let dir = Vec2::from_angle(a);
                (me.pos + dir * ring, dir)
            }
        };
        let to = md(pos.0, goal);
        if to.length() > speed * dt {
            vel.0 = to.normalize() * speed;
            *rot = rotation_for(to);
        } else {
            pos.0 = goal;
            vel.0 = Vec2::ZERO;
            if face.length_squared() > 0.0 {
                *rot = rotation_for(face);
            }
        }
    }
    // Soak: an enemy shot touching a barrier dies and chips its armour.
    // Resolved in (shot position) order, never query order.
    let mut contacts: Vec<([u32; 2], Entity, Entity, i32)> = Vec::new();
    for (be, b, bp, ..) in barriers.iter() {
        for (se, sl, sp, dmg) in &enemy_shots {
            if crate::ship::hostile(*sl, b.slot) && md(bp.0, *sp).length() < 13.0 + 5.0 {
                contacts.push(([sp.x.to_bits(), sp.y.to_bits()], *se, be, *dmg));
            }
        }
    }
    contacts.sort_by_key(|c| c.0);
    let mut gone: Vec<Entity> = Vec::new();
    for (_, se, be, dmg) in contacts {
        if gone.contains(&se) || gone.contains(&be) {
            continue;
        }
        gone.push(se);
        commands.entity(se).sim_despawn();
        if let Ok((_, mut b, ..)) = barriers.get_mut(be) {
            b.hp -= dmg.max(1);
            if b.hp <= 0 {
                gone.push(be);
                commands.entity(be).sim_despawn();
            }
        }
    }
}

// ---------------------------------------------------------------------
// Vyro-Ingo Invader
// ---------------------------------------------------------------------

/// Vyro-Ingo: hold fire for a contact shield that hits anything it
/// touches for 4 (each victim once per 250 ms) and blocks shots; the
/// special leaves a heavy, damaging wake behind the ship.
#[allow(clippy::type_complexity)]
fn tick_vyrin(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<&Ship>,
    shots: Query<(Entity, &Projectile, &Position), Without<Ship>>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut Sc3State, &mut Battery)>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>)>,
    hulls: Query<&Collider, With<Ship>>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    const SHIELD_R: f32 = 40.0;
    let shield_shape = Collider::circle(SHIELD_R);
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Vyrin {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        let rate = frames_s(s.weapon_rate as f32);
        let held = inputs.pressed(slot, input::INPUT_FIRE);
        // Canon `VyroIngoSheild`: each paid activation keeps the shield
        // up for `weapon_rate` frames, so on a dry battery it flickers
        // and drops instead of staying up for free.
        if st.shield.is_some() {
            st.timer_a -= dt;
        }
        if gate(held, st.weapon_cd, &batt, s.weapon_drain) {
            batt.current -= s.weapon_drain;
            st.weapon_cd += rate;
            st.timer_a = rate;
            if st.shield.is_none() {
                let fx = commands
                    .spawn((
                        FollowShip(e),
                        Sprite {
                            image: assets.load(sprite_path("vyrin", 'a', 1)),
                            custom_size: Some(Vec2::splat(85.0)),
                            ..default()
                        },
                        Transform::from_translation(pos.0.extend(0.6)),
                    ))
                    .id();
                st.shield = Some(fx);
            }
        }
        if !held || (st.shield.is_some() && st.timer_a <= 0.0) {
            if let Some(fx) = st.shield.take() {
                commands.entity(fx).sim_despawn();
            }
            st.hits.clear();
        }
        for h in st.hits.iter_mut() {
            h.1 -= dt;
        }
        st.hits.retain(|h| h.1 > 0.0);
        if st.shield.is_some() {
            for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, slot)) {
                // The shield (85 px sprite) touches whatever hull comes
                // within SHIELD_R of the ship's centre.
                let touching = gap_to(&hulls, &shield_shape, pos.0, *rot, t)
                    .map_or(md(pos.0, t.pos).length() < SHIELD_R + t.radius, |g| g <= 0.0);
                if touching && !st.hits.iter().any(|h| h.0 == t.e) {
                    st.hits.push((t.e, rate));
                    if let Ok((mut crew, sh)) = crews.get_mut(t.e) {
                        hurt(&mut crew, sh, 4);
                    }
                }
            }
            for (se, p, sp) in &shots {
                let theirs = owners.get(p.owner).map(|o| crate::ship::hostile(o.player_slot, slot)).unwrap_or(true);
                if theirs && md(pos.0, sp.0).length() < SHIELD_R {
                    commands.entity(se).sim_despawn();
                }
            }
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, s.special_drain) {
            let at = local(pos.0, rot, Vec2::new(0.0, -(75.0 / 2.0 + 32.0)));
            commands.spawn((
                Wake { owner: e, slot, age: 0.0, hits: Vec::new() },
                Sprite {
                    image: assets.load(sprite_path("vyrin", 'c', 1)),
                    custom_size: Some(Vec2::splat(65.0)),
                    ..default()
                },
                Transform::from_translation(at.extend(0.4)),
                Position(at),
            ));
            batt.current -= s.special_drain;
            st.special_cd += frames_s(s.special_rate as f32);
        }
    }
}

/// The wake: damages (6) and repels ships that touch it, smashes
/// asteroids, then fades after its three animations.
#[allow(clippy::type_complexity)]
fn tick_wakes(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    mut wakes: Query<(Entity, &mut Wake, &Position), Without<Ship>>,
    asteroids: Query<(Entity, &Position), (With<Asteroid>, Without<Wake>)>,
    mut set: ParamSet<(ShipInfoQuery, Query<(&mut LinearVelocity, &mut Crew, Option<&ShieldActive>), With<Ship>>)>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let mut bodies = set.p1();
    for (we, mut w, wp) in &mut wakes {
        w.age += dt;
        if w.age >= WAKE_FRAMES as f32 * WAKE_FRAME_S {
            commands.entity(we).sim_despawn();
            continue;
        }
        for h in w.hits.iter_mut() {
            h.1 -= dt;
        }
        w.hits.retain(|h| h.1 > 0.0);
        let wslot = w.slot;
        for t in ships.iter().filter(|t| crate::ship::hostile(t.slot, wslot)) {
            let to = md(wp.0, t.pos);
            let d = to.length();
            if d >= WAKE_RADIUS + t.radius || d <= 0.0 {
                continue;
            }
            if let Ok((mut v, mut crew, sh)) = bodies.get_mut(t.e) {
                // Mass 1000: the ship bounces off.
                let n = to / d;
                let vn = v.0.dot(n);
                if vn < 0.0 {
                    v.0 -= 2.0 * vn * n;
                }
                if !w.hits.iter().any(|h| h.0 == t.e) {
                    w.hits.push((t.e, 0.5));
                    hurt(&mut crew, sh, 6);
                }
            }
        }
        for (ae, ap) in &asteroids {
            if md(wp.0, ap.0).length() < WAKE_RADIUS + 12.0 {
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ap.0, 24.0);
                commands.entity(ae).sim_despawn();
            }
        }
    }
}

// ---------------------------------------------------------------------
// Shared upkeep + visuals
// ---------------------------------------------------------------------

fn face_velocity(mut q: Query<(&LinearVelocity, &mut Rotation), (With<FaceVelocity>, Without<Sc3Mine>)>) {
    for (v, mut r) in &mut q {
        if v.0.length_squared() > 1.0 {
            *r = rotation_for(v.0);
        }
    }
}

/// Swap in the alternate hull art / flicker. Runs after the rotation
/// frame has been chosen.
fn apply_alt_look(time: Res<Time>, mut q: Query<(&Rotation, &AltLook, &mut Sprite)>) {
    for (rot, look, mut sprite) in &mut q {
        if look.on && look.frames.len() == 64 {
            let n = 64.0;
            let a = angle_of(rot);
            let idx = (((-a) / TAU * n).rem_euclid(n).round() as usize) % 64;
            sprite.image = look.frames[idx].clone();
        }
        let alpha = if look.flicker && (time.elapsed_secs() * 16.0) as i32 % 2 == 0 { 0.3 } else { 1.0 };
        sprite.color.set_alpha(alpha);
    }
}

fn follow_ships(ships: Query<&Position, With<Ship>>, mut fx: Query<(&FollowShip, &mut Transform)>) {
    for (f, mut t) in &mut fx {
        if let Ok(p) = ships.get(f.0) {
            t.translation.x = p.0.x;
            t.translation.y = p.0.y;
        }
    }
}

fn animate_wakes(
    assets: Res<AssetServer>,
    mut cache: Local<Vec<Handle<Image>>>,
    mut q: Query<(&Wake, &Position, &mut Sprite, &mut Transform)>,
) {
    if cache.is_empty() {
        let mut v = Vec::with_capacity(WAKE_FRAMES);
        v.extend((1..=60).map(|i| assets.load(sprite_path("vyrin", 'c', i))));
        v.extend((1..=20).map(|i| assets.load(sprite_path("vyrin", 'b', i))));
        v.extend((1..=64).map(|i| assets.load(sprite_path("vyrin", 'd', i))));
        *cache = v;
    }
    for (w, p, mut s, mut t) in &mut q {
        let i = ((w.age / WAKE_FRAME_S) as usize).min(WAKE_FRAMES - 1);
        s.image = cache[i].clone();
        t.translation.x = p.0.x;
        t.translation.y = p.0.y;
    }
}

pub struct Sc3Plugin;

impl Plugin for Sc3Plugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                (
                    tick_dooco,
                    tick_lk_sa,
                    tick_plopl,
                    tick_clapi,
                    tick_ktacr,
                    tick_dakvi,
                    tick_drill_latch.after(tick_dakvi),
                    tick_mines,
                    tick_owavo,
                    tick_owa_missiles,
                    tick_delayed_homing,
                ),
                (
                    handle_disable_hits.before(crate::ship::handle_projectile_hits),
                    tick_xchex,
                    tick_harra,
                    tick_lassos,
                    tick_exqen,
                    tick_barriers,
                    tick_vyrin,
                    tick_wakes,
                    face_velocity,
                ),
            )
                .run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(
            Update,
            (
                apply_alt_look.after(crate::ship::swap_rotation_frame),
                follow_ships,
                animate_wakes,
                draw_lassos,
            ),
        );
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<Sc3State>()
        .rollback_component::<DrillLatch>()
        .rollback_component::<AltLook>()
        .rollback_component::<FaceVelocity>()
        .rollback_component::<Sc3Mine>()
        .rollback_component::<OwaMissile>()
        .rollback_component::<DelayedHoming>()
        .rollback_component::<DisableOnHit>()
        .rollback_component::<Barrier>()
        .rollback_component::<Lasso>()
        .rollback_component::<FollowShip>()
        .rollback_component::<Wake>();
}
