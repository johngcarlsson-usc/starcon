//! Hasegawa Dervish (`hadrv`): an original ship that never stops
//! tumbling, and its hyper combo, Too Slow.
//!
//! Special always dodges: nothing can hit the ship while it is in the air.
//! What is held with it picks the move, and it is read against the enemy
//! (thrust = toward, back = away, a touch stick = where it points):
//!
//! | held | move | with Fire (2 battery) |
//! |---|---|---|
//! | nothing | barrel roll out of the nearest shot's way | spray |
//! | toward | front flip over the enemy, landing behind and facing it | a body slam, 3 damage |
//! | away | backflip | fan of three bolts |
//! | left, right | barrel roll | spray of five bolts |
//! | toward + side | corkscrew round the enemy, three bolts | six bolts |
//! | away + side | cartwheel that leaves a spinning star | the star is thrown |
//!
//! The ship turns to the enemy during every move. Special again in the air
//! chains into the next one, three at most, for 3, 4 and 5 battery.
//!
//! A move bends the way the ship flies already and keeps its speed at the end:
//! it glides on, nose on the enemy, down to its top speed. For the first 0.35 s
//! of that it can't dodge again.
//!
//! Special held on after a move rolls the ship round the enemy, facing it and
//! free to fire (`Ring`): left and right pick the way round, toward and away
//! the distance. It eats a battery every 0.2 s, and the ship can be hit each
//! time it comes upright.
//!
//! Hyper combo (4.6 s after a 0.5 s run-up): the ship bounces off the enemy
//! seven times, 2 damage each, then glides off. Enemies fly at 70 % and shots at 50 % speed.
//!
//! Every blow, and the body slam's, shoves the enemy and turns its nose away
//! (`Knock`); it can steer against that.
//!
//! Counterplay: each strike goes to a point fixed when the ship leaps, marked
//! by its shadow. A ship that
//! turns, brakes or speeds up meanwhile gets off that point; one that just
//! flies on doesn't.
//!
//! Sim (rolled back): `Hadrv` on the ship, `DrvShot` on its shots. Render:
//! the frames in `assets/ships_hd/hadrv/{flip,roll,tumble}`.

use avian2d::prelude::*;
use bevy::prelude::*;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::stage::{Look, Pool, Quad, Stage, COMET, FLARE};
use super::{UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::input::{SlotInputs, INPUT_ABSOLUTE, INPUT_BACKWARD, INPUT_FIRE, INPUT_LEFT, INPUT_RIGHT, INPUT_SPECIAL, INPUT_THRUST};
use crate::ship::{hostile, Asteroid, Battery, Crew, Planet, Projectile, ShieldActive, Ship, ShipClass, ShipFrames, ShotArmour, ThrustForce};

const HULL_R: f32 = 24.0;
/// The guns fire in turn. Their bolts lean inwards to meet the ship's line of
/// flight at `GUN_AIM`.
const GUNS: [Vec2; 2] = [Vec2::new(10.0, 16.0), Vec2::new(-10.0, 16.0)];
const GUN_AIM: f32 = 420.0;
const GUN_REST: f32 = 0.2;
const MOVE_COST: [i32; 3] = [3, 4, 5];
const ATTACK_COST: i32 = 2;
const CHAIN: usize = 3;
const WOBBLE_S: f32 = 0.35;
/// A move that would end inside something goes on for this long at most.
const CLEAR_S: f32 = 0.8;
const SLAM: i32 = 3;
/// A blow shoves the enemy (for a ship of mass 10) and turns it off course.
const SHOVE: f32 = 150.0;
const SHOVE_TOP: f32 = 340.0;
const DAZE: f32 = 6.0;
const DAZE_S: f32 = 0.24;
const TURN: f32 = 14.0;
/// How far off an enemy can be for a front flip to go over it.
const OVER: f32 = 600.0;
/// Where in that flip the ship, upside down and pointing back at the enemy,
/// starts the half roll that brings it upright.
const TWIST: f32 = 0.62;
/// The ship's own top speed: a glide out of a move eases down to it.
const CRUISE: f32 = 288.0;
const GLIDE_S: f32 = 1.5;
/// The circle: speed round the enemy, seconds per roll, seconds per battery.
const RING_SPEED: f32 = 400.0;
const RING_ROLL_S: f32 = 0.7;
const RING_DRAIN_S: f32 = 0.2;

/// Ease `v` toward `want`, most of the way in `tau` seconds.
fn ease_to(v: Vec2, want: Vec2, tau: f32) -> Vec2 {
    want + (v - want) * (-DT / tau).exp()
}
// ---- combo ----
pub(super) const HAD_WIND_S: f32 = 0.5;
pub(super) const HAD_BOUNCE_S: f32 = 4.62;
const STRIKE_S: f32 = 0.4;
const REBOUND_S: f32 = 0.26;
const PERCH: f32 = 230.0;
const STRIKE_DAMAGE: i32 = 2;
/// How much of the enemy's flight a strike allows for.
const LEAD: f32 = 0.8;
const SLOW_SHIP: f32 = 0.3;
const SLOW_SHOT: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Front,
    Back,
    Barrel,
    Corkscrew,
    Cartwheel,
}

impl Kind {
    fn len(self) -> f32 {
        match self {
            Kind::Front => 0.75,
            Kind::Back => 0.7,
            Kind::Barrel => 0.7,
            Kind::Corkscrew => 0.9,
            Kind::Cartwheel => 0.8,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Move {
    pub kind: Kind,
    /// +1 = to the left of the line to the enemy, -1 = to the right.
    pub side: f32,
    pub age: f32,
    pub len: f32,
    /// Velocity when it began.
    pub from: Vec2,
    /// Toward the enemy when it began, and how far that was.
    pub line: Vec2,
    pub far: f32,
    /// A front flip that goes right over the enemy and comes down facing it.
    pub over: bool,
    pub attack: bool,
    pub hit: bool,
    pub shots: u32,
}

/// Rolling round the enemy for as long as Special is held.
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub age: f32,
    pub side: f32,
    /// Which way it rolls: the same for as long as it goes on, without a gap.
    pub spin: f32,
    /// Rolls made (signed), and the distance to keep.
    pub turns: f32,
    pub r: f32,
    pub drain: f32,
    /// Let go: finish this roll, then stop.
    pub out: bool,
}

/// What a blow does to the enemy: a push, once, and a spin that dies away. It
/// can steer against the spin.
#[derive(Clone, Copy, Debug)]
pub struct Knock {
    pub foe: Entity,
    pub push: Vec2,
    pub spin: f32,
}

/// The combo's current leap.
#[derive(Clone, Copy, Debug)]
pub struct Leap {
    pub from: Vec2,
    pub to: Vec2,
    pub age: f32,
    pub strike: bool,
    pub n: u32,
}

#[derive(Component, Clone, Debug, Default)]
pub struct Hadrv {
    pub cd: f32,
    pub gun: bool,
    pub fire: bool,
    pub special: bool,
    pub act: Option<Move>,
    /// The move that follows this one.
    pub next: Option<(Kind, f32)>,
    /// Moves in this chain.
    pub chain: usize,
    pub wobble: f32,
    /// Which way the next idle roll goes.
    pub other: bool,
    /// Moves made so far.
    pub tricks: u32,
    pub leap: Option<Leap>,
    pub ring: Option<Ring>,
    pub knock: Option<Knock>,
    /// Seconds left of the glide out of a move.
    pub glide: f32,
    /// This component put the ship's shield up.
    pub cover: bool,
    pub shots: u32,
    /// Sound counters, see `SOUNDS`.
    pub heard: [u32; 7],
}

const GUN_SND: usize = 0;
const FLIP_SND: usize = 1;
const ROLL_SND: usize = 2;
const LAND_SND: usize = 3;
const SLAM_SND: usize = 4;
const STAR_SND: usize = 5;
const SPRAY_SND: usize = 6;

impl Hadrv {
    /// In the air for some ticks already (for tests).
    pub fn airborne(&self) -> bool {
        self.act.is_some_and(|m| m.age > 3.0 * DT) || self.leap.is_some_and(|l| l.n > 0)
    }
    fn dodging(&self) -> bool {
        // On the ring it can be hit each time it comes upright.
        self.act.is_some() || self.leap.is_some() || self.ring.is_some_and(|r| (r.turns - r.turns.round()).abs() > 0.14)
    }
    fn tumbling(&self) -> bool {
        self.act.is_some() || self.leap.is_some() || self.ring.is_some()
    }
    /// The AI keeps Special down: the keys to hold with it.
    pub fn ai_hold(&self, distance: f32, batt: i32) -> Option<u8> {
        if !self.special || distance > 700.0 {
            return None;
        }
        match &self.ring {
            Some(r) if !r.out && batt >= 4 => Some(if (r.age / 3.0) as u32 % 2 == self.tricks % 2 { INPUT_LEFT } else { INPUT_RIGHT }),
            None if self.act.is_some() && batt >= 8 => Some(0),
            _ => None,
        }
    }
    fn start(&mut self, kind: Kind, side: f32, line: Vec2, far: f32, from: Vec2) {
        let len = match kind {
            Kind::Front if far < OVER => ((far + 130.0) / 750.0).clamp(0.7, 0.95),
            _ => kind.len(),
        };
        self.act = Some(Move { kind, side, age: 0.0, len, from, line, far, over: false, attack: false, hit: false, shots: 0 });
        self.next = None;
        self.chain += 1;
        self.heard[if matches!(kind, Kind::Front | Kind::Back) { FLIP_SND } else { ROLL_SND }] += 1;
    }
    /// The AI's Special: the keys to press with it, or None. It waits for
    /// a shot that is about to hit, then goes round, over or away from it,
    /// another way each time; facing the enemy's guns it leaps behind them.
    /// `hit_in`: seconds until the first shot hits; `faced`: the enemy's nose
    /// is on this ship.
    pub fn ai_moves(&self, distance: f32, batt: i32, hit_in: Option<f32>, faced: bool) -> Option<u8> {
        use Kind::*;
        if self.special || self.wobble > 0.0 || self.leap.is_some() || self.ring.is_some() {
            return None;
        }
        const T: u8 = INPUT_THRUST;
        const B: u8 = INPUT_BACKWARD;
        const L: u8 = INPUT_LEFT;
        const R: u8 = INPUT_RIGHT;
        const NEAR: [u8; 8] = [T, 0, T | L, 0, T | R, B | L, T, B | R];
        const FAR: [u8; 6] = [0, T | R, 0, T | L, B | R, 0];
        let ways: &[u8] = if distance < OVER { &NEAR } else { &FAR };
        let keys = ways[self.tricks as usize % ways.len()];
        if let Some(m) = &self.act {
            // One more if a shot would meet it where it comes down.
            let left = m.len - m.age;
            let go = self.next.is_none() && self.chain < CHAIN && left < 0.25 && batt >= MOVE_COST[self.chain];
            let met = hit_in.is_some_and(|t| t < left + WOBBLE_S);
            // Not back over the enemy it has just gone behind.
            let keys = if matches!(m.kind, Front | Corkscrew) && keys & T != 0 { 0 } else { keys };
            return (go && met).then_some(keys);
        }
        if hit_in.is_some_and(|t| t < 0.3) && batt >= MOVE_COST[0] {
            return Some(keys);
        }
        if distance < 520.0 && batt >= 15 {
            // Plenty of battery: roll round the enemy (`ai_hold`).
            return Some(if self.tricks % 2 == 0 { L } else { R });
        }
        (faced && distance < 420.0 && batt >= 10).then_some(T)
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub struct DrvShot {
    pub star: bool,
    pub n: u32,
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (acrobatics, bounce, shove, hush, cover)
            .chain()
            .in_set(crate::twl::TwlSimSet)
            .after(crate::ship::apply_player_input)
            .before(crate::ship::handle_projectile_hits)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(
        Update,
        (draw.after(super::sync_ultimate_fx), dress.after(crate::ship::swap_rotation_frame).after(super::sync_ultimate_fx))
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(OnExit(crate::AppState::InMatch), clear);
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<Hadrv>().rollback_component::<DrvShot>();
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}
fn to(a: Vec2, b: Vec2) -> Vec2 {
    crate::physics::min_image(b - a)
}
fn turned(rot: &Rotation, v: Vec2) -> Vec2 {
    Vec2::new(rot.cos * v.x - rot.sin * v.y, rot.sin * v.x + rot.cos * v.y)
}
fn in_combo(state: &UltimateState, me: Entity) -> bool {
    state.variant == UltimateVariant::Hasegawa
        && state.player_entity == Some(me)
        && matches!(state.phase, UltimatePhase::HadWind | UltimatePhase::HadBounce)
}
/// Turn the nose toward `dir`.
fn face(rot: &mut Rotation, dir: Vec2, rate: f32) {
    if dir != Vec2::ZERO {
        let off = rot.angle_between(Rotation::radians(dir.to_angle() - FRAC_PI_2));
        *rot = Rotation::radians(rot.as_radians() + off.clamp(-rate * DT, rate * DT));
    }
}

/// Which move a push asks for: `toward` the enemy and to its `left`.
fn pick(toward: f32, left: f32) -> Option<(Kind, f32)> {
    if toward.hypot(left) < 0.25 {
        return None;
    }
    let side = if left >= 0.0 { 1.0 } else { -1.0 };
    let eighth = (left.abs().atan2(toward) / (PI / 4.0)).round() as i32;
    Some((
        match eighth {
            0 => Kind::Front,
            1 => Kind::Corkscrew,
            2 => Kind::Barrel,
            3 => Kind::Cartwheel,
            _ => Kind::Back,
        },
        side,
    ))
}

/// What the pilot pushes, against the line to the enemy.
fn push(held: &crate::input::PlayerInput, line: Vec2) -> (f32, f32) {
    let stick = held.aim_vec();
    if held.pressed(INPUT_ABSOLUTE) && stick.length() > 0.25 {
        return (stick.dot(line), stick.dot(line.perp()));
    }
    let k = |m: u8| held.pressed(m) as i32 as f32;
    let turn = held.turn_f32();
    let left = if turn.abs() > 0.25 { turn.signum() } else { k(INPUT_LEFT) - k(INPUT_RIGHT) };
    (k(INPUT_THRUST) - k(INPUT_BACKWARD), left)
}

/// The side to roll to, away from the path of the nearest shot coming in.
fn away_from_shots(me: Vec2, line: Vec2, shots: impl Iterator<Item = (Vec2, Vec2)>) -> Option<f32> {
    shots
        .filter_map(|(p, v)| {
            let d = to(p, me);
            let dir = v.normalize_or_zero();
            (d.length() < 520.0 && dir.dot(d.normalize_or_zero()) > 0.7).then(|| (d.length(), crate::rng::pos_key(p), dir, d))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, _, dir, d)| {
            let out = if dir.perp().dot(d) >= 0.0 { dir.perp() } else { -dir.perp() };
            if out.dot(line.perp()) >= 0.0 { 1.0 } else { -1.0 }
        })
}

fn shoot(commands: &mut Commands, owner: Entity, slot: usize, at: Vec2, dir: Vec2, vel: Vec2, star: bool, n: u32) {
    let (life, damage, size) = if star { (if vel.length() > 100.0 { 1.2 } else { 5.0 }, 2, 13.0) } else { (0.5, 1, 6.0) };
    commands.spawn((
        Projectile { owner, damage, lifetime: life },
        ShotArmour(damage),
        DrvShot { star, n },
        Transform::from_translation(at.extend(0.5)),
        RigidBody::Dynamic,
        Collider::circle(size),
        (Sensor, crate::ship::projectile_layers(slot)),
        Mass(0.3),
        Position(wrap_pos(at)),
        Rotation::radians(dir.to_angle() - FRAC_PI_2),
        LinearVelocity(vel),
        AngularVelocity::ZERO,
        (LinearDamping(0.0), AngularDamping(0.0), CollisionEventsEnabled),
    ));
}
const BOLT_SPEED: f32 = 860.0;

/// Everything the ship must not end a move inside of.
#[derive(Clone, Copy)]
struct Body {
    e: Entity,
    at: Vec2,
    vel: Vec2,
    r: f32,
    /// Its slot, if it is a ship.
    slot: Option<usize>,
}

type Things<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Position, &'static LinearVelocity, Option<(&'static Ship, &'static ShipClass)>, Option<&'static Asteroid>),
    (Or<(With<Ship>, With<Asteroid>)>, Without<Hadrv>),
>;

fn nearest(bodies: &[Body], slot: usize, at: Vec2) -> Option<Body> {
    bodies
        .iter()
        .filter(|b| b.slot.is_some_and(|s| hostile(s, slot)))
        .min_by(|a, b| to(at, a.at).length().total_cmp(&to(at, b.at).length()).then(a.slot.cmp(&b.slot)))
        .copied()
}

type Me<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Ship,
        &'static Position,
        &'static mut Rotation,
        &'static mut LinearVelocity,
        &'static mut AngularVelocity,
        &'static mut Battery,
        &'static mut Hadrv,
        &'static mut ThrustForce,
        Has<super::HyperActive>,
    ),
>;

/// Ships (these ones too) and asteroids; `planets` are added separately.
fn gather(things: &Things, mine: &Me, planets: &Query<(Entity, &Position, &Planet)>) -> Vec<Body> {
    let mut out: Vec<Body> = things
        .iter()
        .filter_map(|(e, p, v, ship, rock)| {
            let (r, slot) = match (ship, rock) {
                (Some((s, c)), _) => (crate::ship::physics_spec(*c).collider_radius, Some(s.player_slot)),
                (_, Some(a)) => (a.radius, None),
                _ => return None,
            };
            Some(Body { e, at: p.0, vel: v.0, r, slot })
        })
        .collect();
    out.extend(mine.iter().map(|m| Body { e: m.0, at: m.2 .0, vel: m.4 .0, r: HULL_R, slot: Some(m.1.player_slot) }));
    out.extend(planets.iter().map(|(e, p, pl)| Body { e, at: p.0, vel: Vec2::ZERO, r: pl.radius, slot: None }));
    out
}

/// The ship's velocity this tick: the move bends the way it flies already, and
/// lets go of it at speed.
fn path(m: &Move, k: f32, at: Vec2, vel: Vec2, foe: Option<Body>) -> Vec2 {
    let left = m.line.perp() * m.side;
    if let Some(f) = foe.filter(|_| m.over) {
        // A smooth curve to a spot behind the enemy, still flying away there.
        // In the last ticks it aims past that spot, so as not to brake there.
        let rest = m.len - m.age;
        let t = rest.max(6.0 * DT);
        let out = m.line * 420.0 + f.vel * 0.5;
        let d = to(at, f.at + m.line * (f.r + 110.0)) + f.vel * rest + out * (t - rest);
        let a = d * 6.0 / (t * t) - (vel * 4.0 + out * 2.0) / t;
        return (vel + a * DT).clamp_length_max(1500.0);
    }
    let carry = m.from.clamp_length_max(CRUISE) * 0.4;
    let want = match m.kind {
        Kind::Front => m.line * 460.0 + carry,
        Kind::Back => -m.line * 440.0 + left * 50.0 + carry,
        Kind::Barrel => left * 420.0 + carry,
        Kind::Corkscrew => match foe.filter(|_| m.far < 620.0) {
            Some(f) => {
                let off = to(at, f.at);
                let line = off.normalize_or(m.line);
                line.perp() * m.side * 470.0 + line * ((off.length() - 200.0) * 2.5).clamp(-300.0, 300.0) + f.vel * 0.6
            }
            None => Vec2::from_angle(m.side * (0.9 - 1.8 * k)).rotate(m.line) * 480.0 + carry,
        },
        Kind::Cartwheel => Vec2::from_angle(m.side * (PI * 0.62 + 0.55 * k)).rotate(m.line) * 450.0 + carry,
    };
    ease_to(vel, want, 0.11)
}

/// The guns and the moves.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn acrobatics(
    mut commands: Commands,
    inputs: Res<SlotInputs>,
    state: Res<UltimateState>,
    mut ships: Me,
    things: Things,
    planets: Query<(Entity, &Position, &Planet)>,
    slots: Query<&Ship>,
    shots: Query<(&Position, &LinearVelocity, &Projectile), Without<Ship>>,
    shields: Query<&ShieldActive>,
    mut crews: Query<&mut Crew>,
) {
    let mut order: Vec<(usize, Entity)> = ships.iter().map(|s| (s.1.player_slot, s.0)).collect();
    if order.is_empty() {
        return;
    }
    order.sort();
    let bodies = gather(&things, &ships, &planets);
    for (slot, me) in order {
        let Ok((_, _, pos, mut rot, mut vel, mut spin, mut batt, mut j, mut thrust, locked)) = ships.get_mut(me) else { continue };
        let j = &mut *j;
        let at = pos.0;
        let (fire, special) = (inputs.pressed(slot, INPUT_FIRE), inputs.pressed(slot, INPUT_SPECIAL));
        let tap = special && !j.special;
        (j.fire, j.special) = (fire, special);
        j.cd = (j.cd - DT).max(0.0);
        j.wobble = (j.wobble - DT).max(0.0);
        if in_combo(&state, me) {
            j.act = None;
            j.next = None;
            j.chain = 0;
            (j.ring, j.glide) = (None, 0.0);
            continue;
        }
        if j.leap.take().is_some() {
            j.wobble = WOBBLE_S;
            j.glide = GLIDE_S;
            vel.0 = vel.0.clamp_length_max(480.0);
        }
        if locked {
            (j.act, j.ring) = (None, None);
            j.chain = 0;
            continue;
        }
        let nose = turned(&rot, Vec2::Y);
        let foe = nearest(&bodies, slot, at);
        let line = foe.map_or(nose, |f| to(at, f.at).normalize_or(nose));
        let far = foe.map_or(9999.0, |f| to(at, f.at).length());
        if j.wobble > 0.0 || j.tumbling() {
            // The keys that picked the move don't stop its glide.
            thrust.0 = Vec2::ZERO;
        }
        if j.glide > 0.0 && !j.tumbling() {
            j.glide -= DT;
            let speed = vel.0.length();
            if speed > CRUISE {
                vel.0 *= (CRUISE + (speed - CRUISE) * (-DT / 0.35).exp()) / speed;
            }
            let held = &inputs.held[slot.min(3)];
            let steers = held.turn_f32().abs() > 0.1 || held.pressed(INPUT_LEFT) || held.pressed(INPUT_RIGHT) || held.pressed(INPUT_ABSOLUTE);
            if j.wobble > 0.0 || !steers {
                spin.0 = 0.0;
                face(&mut rot, line, TURN * 0.6);
            }
        }
        if let Some(mut r) = j.ring {
            let (toward, left) = push(&inputs.held[slot.min(3)], line);
            r.age += DT;
            if left.abs() > 0.25 && !r.out {
                r.side = left.signum();
            }
            r.r = (r.r - toward * 260.0 * DT).clamp(150.0, 480.0);
            r.drain += DT;
            if r.drain >= RING_DRAIN_S && !r.out {
                r.drain -= RING_DRAIN_S;
                batt.current -= 1;
            }
            r.out |= !special || batt.current <= 0 || foe.is_none();
            batt.current = batt.current.max(0);
            let drift = foe.map_or(Vec2::ZERO, |f| f.vel * 0.6);
            let want = line.perp() * r.side * RING_SPEED + line * ((far - r.r) * 3.0).clamp(-300.0, 300.0) + drift;
            vel.0 = ease_to(vel.0, want, 0.18);
            spin.0 = 0.0;
            face(&mut rot, line, TURN);
            let was = r.turns;
            r.turns += r.spin * DT / RING_ROLL_S;
            // Rolled upright again: whole turns lie at the integers.
            if r.out && was.floor() != r.turns.floor() {
                j.ring = None;
                j.wobble = WOBBLE_S;
                j.glide = GLIDE_S;
            } else {
                if was.floor() != r.turns.floor() {
                    j.heard[ROLL_SND] += 1;
                }
                j.ring = Some(r);
            }
        }
        if tap && j.ring.is_none() && j.wobble <= 0.0 && j.chain < CHAIN && j.next.is_none() && batt.current >= MOVE_COST[j.chain] {
            let (toward, left) = push(&inputs.held[slot.min(3)], line);
            let (kind, side) = pick(toward, left).unwrap_or_else(|| {
                let incoming = shots
                    .iter()
                    .filter(|(_, _, s)| slots.get(s.owner).is_ok_and(|o| hostile(o.player_slot, slot)))
                    .map(|(p, v, _)| (p.0, v.0));
                (Kind::Barrel, away_from_shots(at, line, incoming).unwrap_or(if j.other { 1.0 } else { -1.0 }))
            });
            batt.current -= MOVE_COST[j.chain];
            j.other = !j.other;
            j.tricks = j.tricks.wrapping_add(1);
            if j.act.is_some() {
                j.next = Some((kind, side));
            } else {
                j.start(kind, side, line, far, vel.0);
            }
        }
        let Some(mut m) = j.act else {
            if fire && j.cd <= 0.0 && batt.current >= 1 {
                batt.current -= 1;
                j.cd = GUN_REST;
                j.gun = !j.gun;
                j.shots += 1;
                j.heard[GUN_SND] += 1;
                let gun = GUNS[j.gun as usize];
                let from = at + turned(&rot, gun);
                let dir = turned(&rot, (Vec2::new(0.0, GUN_AIM) - gun).normalize());
                shoot(&mut commands, me, slot, from, dir, dir * BOLT_SPEED + vel.0, false, j.shots);
            }
            continue;
        };
        if m.age == 0.0 {
            m.over = m.kind == Kind::Front && m.far < OVER && foe.is_some();
        }
        m.age += DT;
        let k = (m.age / m.len).min(1.0);
        if fire && !m.attack && k < 0.75 && batt.current >= ATTACK_COST {
            m.attack = true;
            batt.current -= ATTACK_COST;
        }
        spin.0 = 0.0;
        if m.age <= m.len {
            vel.0 = path(&m, k, at, vel.0, foe);
        }
        if !m.over {
            face(&mut rot, line, TURN);
        } else if k < TWIST {
            face(&mut rot, m.line, TURN);
        } else {
            // Half a flip has turned the ship round already: `pose` shows it.
            face(&mut rot, if foe.is_some() { line } else { -m.line }, f32::MAX);
        }

        // What the move does to the enemy.
        let (first, every, count): (f32, f32, u32) = match (m.kind, m.attack) {
            (Kind::Corkscrew, false) => (0.25, 0.25, 3),
            (Kind::Corkscrew, true) => (0.2, 0.12, 6),
            (Kind::Barrel, true) => (0.2, 0.15, 5),
            (Kind::Back, true) => (0.45, 0.0, 3),
            (Kind::Cartwheel, _) => (0.15, 0.0, 1),
            _ => (0.0, 0.0, 0),
        };
        while m.shots < count && k >= first + every * m.shots as f32 {
            let i = m.shots as f32;
            m.shots += 1;
            j.shots += 1;
            let (dir, star) = match m.kind {
                Kind::Barrel => (Vec2::from_angle(m.side * 0.16 * (2.0 - i)).rotate(line), false),
                Kind::Back => (Vec2::from_angle(0.2 * (i - 1.0)).rotate(line), false),
                Kind::Cartwheel => (line, true),
                _ => (line, false),
            };
            j.heard[if star { STAR_SND } else { SPRAY_SND }] += (every > 0.0 || i == 0.0) as u32;
            let v = if !star {
                dir * BOLT_SPEED
            } else if m.attack {
                dir * 640.0
            } else {
                Vec2::ZERO
            };
            shoot(&mut commands, me, slot, at + if star { Vec2::ZERO } else { dir * 30.0 }, dir, v, star, j.shots);
        }
        if m.kind == Kind::Front && m.attack && !m.hit {
            if let Some(f) = foe.filter(|f| to(at, f.at).length() < f.r + HULL_R + 6.0) {
                m.hit = true;
                j.heard[SLAM_SND] += 1;
                strike(&mut crews, &shields, f.e, SLAM);
                j.knock = blow(&shields, &f, at, m.line, j.shots + j.tricks);
            }
        }

        if let Some((kind, side)) = j.next.filter(|_| k >= 1.0) {
            j.start(kind, side, line, far, vel.0);
            continue;
        }
        if m.age >= m.len {
            // Not on top of something: slide off it first.
            let under = bodies
                .iter()
                .filter(|b| b.e != me)
                .map(|b| (to(b.at, at), b.r + HULL_R + 6.0, b.vel))
                .filter(|(d, r, _)| d.length() < *r)
                .min_by(|a, b| (a.0.length() - a.1).total_cmp(&(b.0.length() - b.1)));
            if let Some((d, _, v)) = under.filter(|_| m.age < m.len + CLEAR_S) {
                let off = v + d.normalize_or(line) * 480.0;
                vel.0 = ease_to(vel.0, off, 0.08);
            } else if special && batt.current >= 2 && foe.is_some() && far < 900.0 {
                // Special is still down: on round the enemy.
                let side = if vel.0.dot(line.perp()) >= 0.0 { 1.0 } else { -1.0 };
                j.ring = Some(Ring { age: 0.0, side, spin: -side, turns: 0.0, r: far.clamp(180.0, 340.0), drain: 0.0, out: false });
                (j.act, j.next, j.chain) = (None, None, 0);
                continue;
            } else {
                j.glide = GLIDE_S;
                j.act = None;
                j.next = None;
                j.chain = 0;
                j.wobble = WOBBLE_S;
                continue;
            }
        }
        j.act = Some(m);
    }
}

fn strike(crews: &mut Query<&mut Crew>, shields: &Query<&ShieldActive>, foe: Entity, damage: i32) {
    let factor = shields.get(foe).map_or(1.0, |s| s.damage_factor).round() as i32;
    if let Ok(mut c) = crews.get_mut(foe) {
        c.current = (c.current - damage * factor.max(0)).max(0);
    }
}

/// The blow of a ship flying along `dir` from `at`. A shield takes it.
fn blow(shields: &Query<&ShieldActive>, foe: &Body, at: Vec2, dir: Vec2, n: u32) -> Option<Knock> {
    if shields.get(foe.e).is_ok_and(|s| s.damage_factor < 0.5) {
        return None;
    }
    // Hit off its middle it turns that way, and either way by turns if not.
    let off = to(at, foe.at).perp_dot(dir);
    let way = if off.abs() > 6.0 { off.signum() } else if n % 2 == 0 { 1.0 } else { -1.0 };
    Some(Knock { foe: foe.e, push: dir * SHOVE, spin: way * DAZE })
}

/// The push and the spin of a blow.
fn shove(mut ships: Query<(&Ship, &mut Hadrv)>, mut foes: Query<(&Ship, &mut LinearVelocity, &mut Rotation)>) {
    let mut blows: Vec<_> = ships.iter_mut().filter(|(_, j)| j.knock.is_some()).collect();
    blows.sort_by_key(|(s, _)| s.player_slot);
    for (_, mut j) in blows {
        let Some(mut k) = j.knock else { continue };
        let Ok((ship, mut vel, mut rot)) = foes.get_mut(k.foe) else {
            j.knock = None;
            continue;
        };
        let light = (10.0 / ship.stats.mass.max(1.0)).sqrt().clamp(0.4, 1.4);
        if k.push != Vec2::ZERO {
            let top = vel.0.length().max(SHOVE_TOP);
            vel.0 = (vel.0 + k.push * light).clamp_length_max(top);
            k.push = Vec2::ZERO;
        }
        *rot = Rotation::radians(rot.as_radians() + k.spin * light * DT);
        k.spin *= (-DT / DAZE_S).exp();
        j.knock = (k.spin.abs() > 0.2).then_some(k);
    }
}

/// Where the enemy will be when a strike lands, as far as the ship guesses.
fn mark(foe: &Body) -> Vec2 {
    wrap_pos(foe.at + foe.vel * (1.0 - SLOW_SHIP) * STRIKE_S * LEAD)
}

/// The combo: leap at the enemy, bounce off it, and round again.
fn bounce(
    state: Res<UltimateState>,
    mut ships: Me,
    things: Things,
    planets: Query<(Entity, &Position, &Planet)>,
    shields: Query<&ShieldActive>,
    mut crews: Query<&mut Crew>,
) {
    if state.variant != UltimateVariant::Hasegawa || state.phase != UltimatePhase::HadBounce {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let bodies = gather(&things, &ships, &planets);
    let Ok((_, ship, pos, mut rot, mut vel, mut spin, _, mut j, _, _)) = ships.get_mut(p1) else { return };
    let at = pos.0;
    let nose = turned(&rot, Vec2::Y);
    // With nobody left it bounces on the spot.
    let foe = nearest(&bodies, ship.player_slot, at).unwrap_or(Body { e: p1, at: wrap_pos(at + nose * 60.0), vel: Vec2::ZERO, r: 0.0, slot: None });
    let mut l = match j.leap {
        Some(l) => l,
        None => {
            j.heard[FLIP_SND] += 1;
            Leap { from: at, to: mark(&foe), age: 0.0, strike: true, n: 0 }
        }
    };
    let len = if l.strike { STRIKE_S } else { REBOUND_S };
    l.age += DT;
    if l.age >= len {
        if l.strike {
            if foe.slot.is_some() && to(at, foe.at).length() < foe.r + HULL_R + 8.0 {
                strike(&mut crews, &shields, foe.e, STRIKE_DAMAGE);
                j.knock = blow(&shields, &foe, at, to(l.from, l.to).normalize_or(nose), l.n);
                j.heard[SLAM_SND] += 1;
            } else {
                j.heard[LAND_SND] += 1;
            }
            // Off to another side every time.
            let side = Vec2::from_angle(2.4 * (l.n + 1) as f32).rotate(to(l.from, l.to).normalize_or(nose));
            l = Leap { from: at, to: wrap_pos(at + side * PERCH), age: 0.0, strike: false, n: l.n + 1 };
        } else {
            l = Leap { from: at, to: mark(&foe), age: 0.0, strike: true, n: l.n };
            j.heard[if l.n % 2 == 0 { FLIP_SND } else { ROLL_SND }] += 1;
        }
    }
    let len = if l.strike { STRIKE_S } else { REBOUND_S };
    let k = ((l.age + DT) / len).min(1.0);
    let k = if l.strike {
        k.powf(1.7)
    } else if l.n as usize == BOUNCES.len() {
        // The last one flies on into the glide.
        1.5 * k - 0.5 * k * k
    } else {
        1.0 - (1.0 - k).powi(2)
    };
    let spot = l.from + to(l.from, l.to) * k;
    vel.0 = (to(at, spot) / DT).clamp_length_max(1800.0);
    spin.0 = 0.0;
    face(&mut rot, to(at, foe.at).normalize_or_zero(), TURN);
    j.leap = Some(l);
}

/// The combo slows its enemies and their shots.
#[allow(clippy::type_complexity)]
fn hush(
    state: Res<UltimateState>,
    slots: Query<&Ship>,
    mut bodies: Query<(&mut Position, &mut Rotation, &LinearVelocity, &AngularVelocity, Option<&Ship>, Option<&mut Projectile>), Or<(With<Ship>, With<Projectile>)>>,
) {
    if state.variant != UltimateVariant::Hasegawa || state.phase != UltimatePhase::HadBounce {
        return;
    }
    let Some(slot) = state.player_entity.and_then(|p| slots.get(p).ok()).map(|s| s.player_slot) else { return };
    for (mut pos, mut rot, vel, spin, ship, shot) in &mut bodies {
        let owner = match (ship, &shot) {
            (Some(s), _) => Some(s.player_slot),
            (_, Some(p)) => slots.get(p.owner).ok().map(|s| s.player_slot),
            _ => None,
        };
        if !owner.is_some_and(|o| hostile(o, slot)) {
            continue;
        }
        // Taken off before the physics step, so it moves less far.
        let off = if ship.is_some() { SLOW_SHIP } else { SLOW_SHOT };
        pos.0 -= vel.0 * off * DT;
        *rot = Rotation::radians(rot.as_radians() - spin.0 * off * DT);
        if let Some(mut p) = shot {
            p.lifetime += off * DT;
        }
    }
}

/// Nothing touches a tumbling ship: no contacts, no beams, no blasts.
fn cover(mut commands: Commands, mut ships: Query<(Entity, &mut Hadrv, Has<ColliderDisabled>, Option<&ShieldActive>)>) {
    for (e, mut j, off, shield) in &mut ships {
        let want = j.dodging();
        if want != off {
            if want {
                commands.entity(e).try_insert(ColliderDisabled);
            } else {
                commands.entity(e).try_remove::<ColliderDisabled>();
            }
        }
        if want && shield.is_none() {
            commands.entity(e).try_insert(ShieldActive { remaining: f32::INFINITY, damage_factor: 0.0 });
            j.cover = true;
        } else if !want && j.cover {
            j.cover = false;
            if shield.is_some_and(|s| s.remaining == f32::INFINITY) {
                commands.entity(e).try_remove::<ShieldActive>();
            }
        }
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

const fn l(core: [f32; 3], mid: [f32; 3], edge: [f32; 3]) -> Look {
    Look { core: Vec3::from_array(core), mid: Vec3::from_array(mid), edge: Vec3::from_array(edge) }
}
/// Hot exhaust and tracer.
const HOT: Look = l([1.0, 0.93, 0.86], [1.0, 0.3, 0.38], [0.8, 0.06, 0.18]);
/// Sparks off the jets.
const SPARK: Look = l([1.0, 0.94, 0.82], [1.0, 0.46, 0.42], [0.7, 0.1, 0.18]);
/// Jet flames: colour rather than white.
const JET: Look = l([1.0, 0.56, 0.5], [1.0, 0.24, 0.32], [0.65, 0.04, 0.14]);
/// The spinning star.
const STAR_Q: f32 = 27.0;

const FRAMES: usize = 24;
/// Frame sets: one full turn each, and the axis it turns about (x right,
/// y nose, z toward the viewer). Straight moves turn about the ship's own
/// axes, the others about tilted ones; `_l` is the mirror, played backwards.
const SETS: [(&str, Vec3); 8] = [
    ("flip", Vec3::new(-1.0, 0.0, 0.0)),
    ("roll", Vec3::new(0.0, 1.0, 0.0)),
    ("tumble", Vec3::new(-1.0, 1.0, 0.0)),
    ("tumble_l", Vec3::new(1.0, 1.0, 0.0)),
    ("cork", Vec3::new(0.45, 0.8, 0.4)),
    ("cork_l", Vec3::new(-0.45, 0.8, 0.4)),
    ("wheel", Vec3::new(0.5, 0.35, 0.79)),
    ("wheel_l", Vec3::new(-0.5, 0.35, 0.79)),
];
const FLIP: usize = 0;
const ROLL: usize = 1;
const TUMBLE: usize = 2;
const TUMBLE_L: usize = 3;
const CORK: usize = 4;
const CORK_L: usize = 5;
const WHEEL: usize = 6;
const WHEEL_L: usize = 7;
/// The combo's bounces, a different spin each.
const BOUNCES: [usize; 7] = [TUMBLE, WHEEL_L, CORK, TUMBLE_L, FLIP, WHEEL, CORK_L];
const SIZE: f32 = 72.0;
/// How much larger the ship looks at the top of a move: less in a roll,
/// where the hull growing narrow and wide again is what shows the turn.
fn grow(j: &Hadrv) -> f32 {
    if j.act.is_some_and(|m| m.kind == Kind::Barrel) || j.ring.is_some() {
        0.25
    } else {
        0.6
    }
}
/// The two jets, and the way each one blows.
const JETS: [(Vec2, Vec2); 2] =
    [(Vec2::new(-13.4, -28.0), Vec2::NEG_Y), (Vec2::new(13.4, -28.0), Vec2::NEG_Y)];

const SOUNDS: [&str; 7] = [
    "ultimate/hadrv_gun.wav",
    "ultimate/hadrv_flip.wav",
    "ultimate/hadrv_roll.wav",
    "ultimate/hadrv_land.wav",
    "ultimate/hadrv_slam.wav",
    "ultimate/hadrv_star.wav",
    "ultimate/hadrv_spray.wav",
];

/// How a tumbling ship looks: frame set, turns made (signed), height 0..1.
fn pose(j: &Hadrv, frac: f32, wind: Option<f32>) -> Option<(usize, f32, f32)> {
    if let Some(t) = wind {
        // Rocks harder and harder on the spot before the first leap.
        return Some((ROLL, 0.07 * t * (t * 60.0).sin(), 0.1 * t));
    }
    if let Some(l) = &j.leap {
        let len = if l.strike { STRIKE_S } else { REBOUND_S };
        let k = ((l.age + frac) / len).clamp(0.0, 1.0);
        // One turn from hit to hit; the first leap makes a whole one.
        let done = match (l.strike, l.n) {
            (true, 0) => k,
            (true, _) => 0.5 * k + 0.5,
            // The last one comes out upright.
            (false, n) if n as usize == BOUNCES.len() => k,
            _ => 0.5 * k,
        };
        let up = if l.strike { (FRAC_PI_2 * k).cos() } else { (FRAC_PI_2 * k).sin() };
        let dir = if l.n % 2 == 0 { 1.0 } else { -1.0 };
        return Some((BOUNCES[l.n as usize % BOUNCES.len()], dir * done, up));
    }
    if let Some(m) = &j.act {
        let k = ((m.age + frac) / m.len).clamp(0.0, 1.0);
        // One turn a move, chained or not: a second one is too fast to read.
        if m.over {
            // Half a flip carries it over, upside down; half a roll rights it.
            // (Half a roll the other way round is the same picture.)
            let up = (PI * k).sin();
            return Some(if m.age / m.len < TWIST {
                (FLIP, 0.5 * (k / TWIST).min(1.0), up)
            } else {
                (ROLL, 0.5 + 0.5 * ((k - TWIST) / (1.0 - TWIST)).clamp(0.0, 1.0), up)
            });
        }
        let (set, turns) = match m.kind {
            Kind::Front => (FLIP, 1.0),
            Kind::Back => (FLIP, -1.0),
            Kind::Barrel => (ROLL, -m.side),
            // Chained, the slanting moves tumble about the diagonal they fly along.
            Kind::Corkscrew if j.chain > 1 => (if m.side > 0.0 { TUMBLE_L } else { TUMBLE }, -m.side),
            Kind::Cartwheel if j.chain > 1 => (if m.side > 0.0 { TUMBLE } else { TUMBLE_L }, -m.side),
            Kind::Corkscrew => (if m.side > 0.0 { CORK_L } else { CORK }, -m.side),
            Kind::Cartwheel => (if m.side > 0.0 { WHEEL_L } else { WHEEL }, m.side),
        };
        // At a steady speed, so that one roll runs on into the next.
        return Some((set, turns * k, (PI * k).sin()));
    }
    if let Some(r) = &j.ring {
        return Some((ROLL, r.turns, 0.45 * (r.age / 0.4).min(1.0) * if r.out { (2.0 * (r.turns - r.turns.round()).abs()).min(1.0) } else { 1.0 }));
    }
    None
}

#[derive(Default)]
struct Fx {
    pool: Pool,
    heard: [(Option<Entity>, [u32; 7]); 4],
}

#[allow(clippy::type_complexity)]
fn draw(
    mut stage: Stage,
    mut fx: Local<Fx>,
    assets: Res<AssetServer>,
    ships: Query<(Entity, &Ship, &Hadrv, &Position, &Rotation, &LinearVelocity)>,
    shots: Query<(&DrvShot, &Position, &LinearVelocity)>,
) {
    let fx = &mut *fx;
    let frac = stage.frac();
    let mut id = 200;
    for (s, p, v) in &shots {
        let at = stage.place(p.0 + v.0 * frac);
        let dir = v.0.normalize_or_zero();
        if s.star {
            stage.quad(&mut fx.pool, id, &HOT, Quad { seed: s.n as f32, ..Quad::round(at, 0.44, 78.0, STAR_Q, 1.1) });
            if dir != Vec2::ZERO {
                stage.quad(&mut fx.pool, id + 1, &SPARK, Quad::between(at, at - dir * 80.0, 0.43, 30.0, COMET, 0.7));
            }
        } else {
            stage.quad(&mut fx.pool, id, &HOT, Quad::round(at, 0.5, 30.0, FLARE, 0.9));
            stage.quad(&mut fx.pool, id + 1, &HOT, Quad::between(at + dir * 8.0, at - dir * 40.0, 0.49, 15.0, COMET, 1.0));
        }
        id += 2;
    }
    let wind = stage.state.phase == UltimatePhase::HadWind;
    for (e, ship, j, pos, rot, vel) in &ships {
        let slot = ship.player_slot.min(3);
        let base = slot as u32 * 20;
        let at = stage.place(pos.0 + vel.0 * frac);
        if fx.heard[slot].0 != Some(e) {
            fx.heard[slot] = (Some(e), j.heard);
        }
        for k in 0..SOUNDS.len() {
            if j.heard[k] <= fx.heard[slot].1[k] {
                continue;
            }
            fx.heard[slot].1[k] = j.heard[k];
            stage.commands.spawn((AudioPlayer::<AudioSource>(assets.load(SOUNDS[k])), PlaybackSettings::DESPAWN));
            let seed = j.heard[k] * 17 + k as u32;
            match k {
                LAND_SND => stage.burst(at, 5, 190.0, &SPARK, seed),
                SLAM_SND => {
                    stage.burst(at, 34, 520.0, &HOT, seed);
                    stage.warp.shock(at, 170.0, 0.35, 18.0);
                    stage.light(at, HOT.mid, 420.0, 2.6, 0.2);
                    stage.shake(0.25);
                }
                _ => {}
            }
        }
        let on = in_combo(&stage.state, e);
        let Some((set, turns, up)) = pose(j, frac, None).filter(|_| j.tumbling()) else {
            if on && wind {
                // Revving: fire out of the back, sparks all round.
                let back = turned(rot, -Vec2::Y);
                let t = (stage.t() / HAD_WIND_S).min(1.0);
                stage.quad(&mut fx.pool, base, &HOT, Quad::between(at + back * 24.0, at + back * (60.0 + 90.0 * t), 0.2, 42.0, COMET, 0.7 + t));
                stage.shake(0.12 * t);
            }
            continue;
        };
        // Short flames out of both jets, turning with the ship.
        let size = 1.0 + grow(j) * up;
        let spin = Quat::from_axis_angle(SETS[set].1.normalize(), turns * TAU);
        let seen = |v: Vec2| (spin * v.extend(0.0)).truncate();
        let speed = vel.0.length();
        for (i, (jet, blow)) in JETS.into_iter().enumerate() {
            let from = at + turned(rot, seen(jet) * size);
            let long = 16.0 + (speed * 0.03).min(18.0);
            let out = turned(rot, seen(blow)) * long * 0.8 - vel.0.normalize_or_zero() * long * 0.4;
            stage.quad(&mut fx.pool, base + 1 + i as u32, &JET, Quad::between(from, from + out, 0.24, 10.0, COMET, 0.3));
        }
        // One soft streak along the way it came, under the ship.
        if speed > 60.0 {
            let back = vel.0 / speed;
            stage.quad(&mut fx.pool, base + 3, &JET, Quad::between(at - back * 8.0, at - back * (30.0 + speed * 0.16), 0.2, 20.0, COMET, 0.07 * up));
        }
        if on {
            stage.warp.grade(Vec3::new(1.12, 1.0, 0.86), 0.18, 0.28);
        }
    }
    stage.sweep(&mut fx.pool);
}

/// The ship's shadow.
#[derive(Component)]
struct Shade;

#[allow(clippy::type_complexity)]
fn clear(mut commands: Commands, q: Query<Entity, With<Shade>>) {
    for e in &q {
        commands.entity(e).try_despawn();
    }
}

#[derive(Default)]
struct Wear {
    art: Option<([Vec<Handle<Image>>; SETS.len()], Handle<Image>)>,
    /// Ships drawn larger last frame.
    big: HashMap<Entity, f32>,
    shades: Vec<Entity>,
}

/// Put the tumbling frames on the ship, with its shadow.
#[allow(clippy::type_complexity)]
fn dress(
    stage: Stage,
    mut commands: Commands,
    assets: Res<AssetServer>,
    images: Res<Assets<Image>>,
    mut wear: Local<Wear>,
    mut ships: Query<(Entity, &Hadrv, &ShipFrames, &Rotation, &mut Sprite, &mut Transform), (With<Ship>, Without<Shade>, Without<crate::starfield::PrimaryCamera>)>,
    mut shades: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<Shade>, Without<Ship>, Without<crate::starfield::PrimaryCamera>)>,
) {
    let wear = &mut *wear;
    if ships.is_empty() {
        for e in wear.shades.drain(..) {
            commands.entity(e).try_despawn();
        }
        wear.big.clear();
        return;
    }
    let (sets, shade) = wear.art.get_or_insert_with(|| {
        let set = |dir: &str, n: usize| (0..n).map(|i| assets.load(format!("ships_hd/hadrv/{dir}/r{i:02}.png"))).collect::<Vec<_>>();
        (SETS.map(|(s, _)| set(s, FRAMES)), assets.load("ultimate/hadrv_shadow.png"))
    });
    let frac = stage.frac();
    let mut shadows: Vec<(Vec2, f32, f32)> = Vec::new();
    for (e, j, frames, rot, mut sprite, mut xf) in &mut ships {
        let on = in_combo(&stage.state, e);
        let wind = (on && stage.state.phase == UltimatePhase::HadWind).then(|| (stage.t() / HAD_WIND_S).min(1.0));
        let posed = pose(j, frac, wind).and_then(|(set, turns, up)| {
            let i = (turns * FRAMES as f32).round().rem_euclid(FRAMES as f32) as usize % FRAMES;
            let image = &sets[set][i];
            images.contains(image).then(|| (image.clone(), up))
        });
        let Some((image, up)) = posed else {
            if let Some(z) = wear.big.remove(&e) {
                xf.translation.z = z;
                if frames.scale == 1.0 {
                    sprite.custom_size = None;
                }
            }
            continue;
        };
        wear.big.entry(e).or_insert(xf.translation.z);
        // Toward the camera: larger, and above everything it leaps over.
        sprite.image = image;
        sprite.custom_size = Some(Vec2::splat(SIZE * (1.0 + grow(j) * up)));
        xf.rotation = Quat::from_rotation_z(rot.as_radians());
        xf.translation.z = 0.3 + 0.1 * up;
        if !j.tumbling() {
            continue;
        }
        let at = xf.translation.truncate();
        shadows.push((at + Vec2::new(26.0, -34.0) * up, SIZE * (1.0 + 0.25 * up), 0.6 * up.sqrt()));
        if let Some(l) = j.leap.filter(|l| l.strike) {
            // Where it will come down.
            let k = (l.age / STRIKE_S).min(1.0);
            shadows.push((stage.place(l.to), SIZE * (2.1 - 0.9 * k), 0.75 * k.sqrt()));
        }
    }
    while wear.shades.len() < shadows.len() {
        wear.shades.push(commands.spawn((Shade, Sprite::from_image(shade.clone()), Transform::default(), Visibility::Hidden)).id());
    }
    for (i, e) in wear.shades.iter().enumerate() {
        let Ok((mut s, mut xf, mut vis)) = shades.get_mut(*e) else { continue };
        let Some((at, size, dark)) = shadows.get(i) else {
            *vis = Visibility::Hidden;
            continue;
        };
        *vis = Visibility::Visible;
        s.custom_size = Some(Vec2::splat(*size));
        s.color = Color::srgba(1.0, 1.0, 1.0, dark.clamp(0.0, 0.8));
        xf.translation = at.extend(0.21);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_have_no_conflicting_queries() {
        fn check<M>(s: impl IntoSystem<(), (), M>) {
            IntoSystem::into_system(s).initialize(&mut World::new());
        }
        check(acrobatics);
        check(bounce);
        check(shove);
        check(hush);
        check(cover);
        check(draw);
        check(dress);
        check(clear);
    }

    #[test]
    fn every_direction_has_its_move() {
        let kind = |t, l| pick(t, l).map(|p| p.0);
        assert_eq!(kind(0.0, 0.0), None);
        assert_eq!(kind(1.0, 0.0), Some(Kind::Front));
        assert_eq!(kind(-1.0, 0.0), Some(Kind::Back));
        for side in [1.0, -1.0] {
            assert_eq!(pick(0.0, side), Some((Kind::Barrel, side)));
            assert_eq!(pick(1.0, side), Some((Kind::Corkscrew, side)));
            assert_eq!(pick(-1.0, side), Some((Kind::Cartwheel, side)));
        }
    }

    #[test]
    fn rolls_away_from_the_path_of_a_shot() {
        // The shot flies up and passes on the ship's left (-x): go right.
        let line = Vec2::NEG_Y;
        let side = away_from_shots(Vec2::ZERO, line, [(Vec2::new(-20.0, -200.0), Vec2::Y * 500.0)].into_iter()).unwrap();
        assert!((line.perp() * side).x > 0.0);
        // One that has gone by doesn't count.
        assert_eq!(away_from_shots(Vec2::ZERO, line, [(Vec2::new(0.0, 200.0), Vec2::Y * 500.0)].into_iter()), None);
    }

    #[test]
    fn a_front_flip_lands_behind_the_enemy() {
        let foe = Body { e: Entity::PLACEHOLDER, at: Vec2::new(0.0, 300.0), vel: Vec2::ZERO, r: 30.0, slot: Some(1) };
        let mut m = Move { kind: Kind::Front, side: 1.0, age: 0.0, len: Kind::Front.len(), from: Vec2::ZERO, line: Vec2::Y, far: 300.0, over: true, attack: false, hit: false, shots: 0 };
        // Flying sideways as it begins.
        let (mut at, mut vel) = (Vec2::ZERO, Vec2::X * 250.0);
        while m.age < m.len {
            m.age += DT;
            vel = path(&m, m.age / m.len, at, vel, Some(foe));
            at += vel * DT;
        }
        assert!(at.y > 380.0 && at.x.abs() < 40.0, "{at}");
        // And it flies on, away from the enemy.
        assert!(vel.y > 300.0, "{vel}");
    }
}
