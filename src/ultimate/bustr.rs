//! Kitamura Variable (`bustr`): an original ship with nine weapons on one
//! gun, and its hyper combo, All Eight.
//!
//! Special rolls the ship once round its nose and moves on to the next
//! weapon (1 battery, 0.4 s in which it can't fire); the paint changes with
//! it. The order never changes. Fire, by weapon:
//!
//! | mode | shot | damage | battery |
//! |---|---|---|---|
//! | 0 buster | quick pellets | 1 | 1 |
//! | 1 metal | saw blades in 8 directions | 1 | 1 |
//! | 2 air | three tornadoes, slow and then fast | 2 each | 5 |
//! | 3 bubble | slow bubble, drawn to planets | 3 | 3 |
//! | 4 quick | three boomerangs that come back | 1 each | 3 |
//! | 5 crash | bomb that sticks, then bursts; hurts its owner too | 5 | 7 |
//! | 6 flash | needs a full battery: for 6 s enemies and their shots near the ship move at half speed, whatever weapon it goes on to; pellets meanwhile | 1 | 10, then 1 |
//! | 7 heat | held: charges; let go: fireball | 1, 3, 6 | 1, 3, 6 |
//! | 8 wood | four leaves that each stop a shot; Fire or thrust throws them | 1 each | 6 |
//!
//! The slowed field goes with the ship and outlasts a switch of weapons.
//!
//! Metal: while Fire is held the direction keys aim instead of steering
//! (left, right, back, thrust = ahead, and the diagonals). A tap is enough:
//! the direction holds until Fire is let go. A touch stick aims freely.
//!
//! Hyper combo (4.5 s): time stops for 0.7 s while the ship splits into its
//! eight weapons, itself (metal) and seven copies that keep formation with it.
//! Fire fires them all (1 damage a shot, 24 shots at most), Special changes
//! the formation. The flash copy also halves the speed of enemy shots
//! near it.
//!
//! Counterplay: a copy dies to 2 damage of shots, and its weapon then stays
//! offline for 5 s after the combo. The real ship is one of the eight and
//! can be hit all the time.
//!
//! Sim (rolled back): `Bustr` on the ship, `BusShot` on its shots and
//! `UltimateState::bus`. Render: `paint` recolours the ship's frames with the
//! paint masks from `assets/ships_hd/bustr/{mask,roll_mask}` on the CPU, once
//! per frame and weapon; shots are `hyper_beam.wgsl` styles 20-26.

use avian2d::prelude::*;
use bevy::prelude::*;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, TAU};

use super::stage::{Look, Pool, Quad, Stage, COMET, FIREBALL, FLARE};
use super::warp::Kind;
use super::{UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::input::{SlotInputs, INPUT_ABSOLUTE, INPUT_BACKWARD, INPUT_FIRE, INPUT_LEFT, INPUT_RIGHT, INPUT_SPECIAL, INPUT_THRUST};
use crate::rollback::SimDespawnExt;
use crate::ship::{hostile, Asteroid, Battery, Crew, Planet, Projectile, Ship, ShipClass, ShipFrames, ShotArmour};

pub const MODES: usize = 9;
const BUSTER: usize = 0;
const METAL: usize = 1;
const AIR: usize = 2;
const BUBBLE: usize = 3;
const QUICK: usize = 4;
const CRASH: usize = 5;
const FLASH: usize = 6;
const HEAT: usize = 7;
const WOOD: usize = 8;

/// The arm cannon's muzzle.
const MUZZLE: Vec2 = Vec2::new(16.0, 30.0);
const HULL_R: f32 = 25.0;
const ROLL_S: f32 = 0.4;
/// Battery and rest (s) per weapon. Heat pays its own way.
const COST: [i32; MODES] = [1, 1, 5, 3, 3, 7, 1, 1, 6];
const REST: [f32; MODES] = [0.2, 0.2, 0.8, 0.5, 0.6, 0.6, 0.25, 0.25, 0.4];
const QUICK_OUT: f32 = 0.6;
const BOMB_SPEED: f32 = 560.0;
const BOMB_FLY: f32 = 1.1;
const BOMB_FUSE: f32 = 0.9;
const BOMB_R: f32 = 105.0;
const FLASH_R: f32 = 430.0;
/// The field takes a full battery to start and half of it to run, which
/// leaves something to attack with.
const FLASH_COST: i32 = 10;
const FLASH_S: f32 = 6.0;
const CHARGE_AT: [f32; 2] = [0.35, 0.95];
const CHARGE_MAX: f32 = 2.4;
const LEAF_R: f32 = 50.0;
const LEAF_S: f32 = 6.0;
// ---- combo ----
pub(super) const BUS_SPLIT_S: f32 = 0.7;
pub(super) const BUS_FLEET_S: f32 = 4.5;
const FOLD_S: f32 = 0.35;
const COPY_HP: i32 = 2;
const COPY_REST: u32 = 80;
const MAX_SHOTS: u32 = 24;
const OFFLINE_S: f32 = 5.0;
/// Where the seven copies fly, the leader at the origin, nose up.
const FORMATIONS: [[Vec2; 7]; 4] = [
    // Arrowhead.
    [v(-60., -48.), v(60., -48.), v(-120., -96.), v(120., -96.), v(-180., -144.), v(180., -144.), v(0., -100.)],
    // Line abreast.
    [v(-68., 0.), v(68., 0.), v(-136., 0.), v(136., 0.), v(-204., 0.), v(204., 0.), v(0., -72.)],
    // Ring.
    [v(0., 110.), v(86., 69.), v(107., -24.), v(48., -99.), v(-48., -99.), v(-107., -24.), v(-86., 69.)],
    // Two columns.
    [v(-46., 74.), v(46., 74.), v(-62., 0.), v(62., 0.), v(-46., -74.), v(46., -74.), v(0., -120.)],
];
const fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

#[derive(Clone, Copy, Debug)]
pub struct Bomb {
    pub pos: Vec2,
    pub vel: Vec2,
    pub left: f32,
    /// What it sticks to, and where in that body's frame.
    pub on: Option<(Entity, Vec2)>,
}

#[derive(Component, Clone, Debug)]
pub struct Bustr {
    pub mode: usize,
    pub was: usize,
    /// Seconds of the barrel roll left.
    pub roll: f32,
    pub cd: f32,
    pub charge: f32,
    /// Flash: seconds of slowed time left.
    pub field: f32,
    /// Metal: where blades go, in the ship's frame (nose = up).
    pub aim: Vec2,
    pub aiming: bool,
    pub fire: bool,
    pub special: bool,
    pub bomb: Option<Bomb>,
    /// Leaves still up (a bit each), and their age.
    pub leaves: u8,
    pub leaf_age: f32,
    pub offline: [f32; MODES],
    /// In the combo, and the copies lost there (a bit per weapon).
    pub fleet: bool,
    pub lost: u16,
    pub shots: u32,
    /// `shots` when this weapon was loaded.
    pub loaded: u32,
    /// Sound counters: a shot of each weapon, then roll, burst, leaf.
    pub heard: [u32; 12],
}

const ROLL_SND: usize = 9;
const BURST_SND: usize = 10;
const LEAF_SND: usize = 11;

impl Default for Bustr {
    fn default() -> Self {
        Self {
            mode: 0,
            was: 0,
            roll: 0.0,
            cd: 0.0,
            charge: 0.0,
            field: 0.0,
            aim: Vec2::Y,
            aiming: false,
            fire: false,
            special: false,
            bomb: None,
            leaves: 0,
            leaf_age: 0.0,
            offline: [0.0; MODES],
            fleet: false,
            lost: 0,
            shots: 0,
            loaded: 0,
            heard: [0; 12],
        }
    }
}

impl Bustr {
    /// The next weapon that works.
    fn next(&self) -> usize {
        (1..MODES).map(|k| (self.mode + k) % MODES).find(|&m| self.offline[m] <= 0.0).unwrap_or(BUSTER)
    }
    /// Whether the AI presses Special now: it skips the weapons it can't use
    /// well, and otherwise moves on after some shots when it has room to.
    pub fn ai_switches(&self, distance: f32, batt: i32) -> bool {
        if self.special || self.roll > 0.0 || self.fleet || batt < 1 {
            return false;
        }
        let n = self.shots.wrapping_sub(self.loaded);
        match self.mode {
            METAL | WOOD => true,
            FLASH => self.field > 0.0 || distance < 500.0 && batt < 20,
            BUBBLE => n >= 2 || distance > 500.0,
            AIR | CRASH | HEAT => n >= 3 && distance > 200.0,
            QUICK => n >= 5 || distance > 600.0,
            _ => n >= 14 && distance > 320.0 && batt >= 10,
        }
    }
    fn put_away(&mut self) {
        self.charge = 0.0;
        self.leaves = 0;
        self.aiming = false;
    }
}

/// A shot of weapon `kind`; `fly` moves it.
#[derive(Component, Clone, Copy, Debug)]
pub struct BusShot {
    pub kind: usize,
    pub age: f32,
    pub dir: Vec2,
    pub size: f32,
    pub n: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Copy8 {
    pub mode: usize,
    pub pos: Vec2,
    pub vel: Vec2,
    pub face: f32,
    pub hp: i32,
    pub next: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Fleet {
    pub copies: Vec<Copy8>,
    pub form: usize,
    pub shots: u32,
    pub next: u32,
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        aim_blades
            .after(crate::input::SlotInputProducerSet)
            .after(super::SignalFilter)
            .before(crate::twl::TwlSimSet)
            .before(crate::ship::apply_player_input)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(
        FixedUpdate,
        (arsenal, bombs, shield, fleet, fly, slow)
            .chain()
            .in_set(crate::twl::TwlSimSet)
            .after(crate::ship::apply_player_input)
            .before(crate::ship::handle_projectile_hits)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(
        super::UltimateSim,
        split
            .after(super::advance_ultimate)
            .run_if(in_state(crate::AppState::InMatch))
            .run_if(crate::netcode::role_is_authoritative),
    )
    .add_systems(
        Update,
        (draw.after(super::sync_ultimate_fx), paint.after(crate::ship::swap_rotation_frame).after(super::sync_ultimate_fx))
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(OnExit(crate::AppState::InMatch), clear);
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<Bustr>().rollback_component::<BusShot>();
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
    state.variant == UltimateVariant::Kitamura
        && state.player_entity == Some(me)
        && matches!(state.phase, UltimatePhase::BusSplit | UltimatePhase::BusFleet)
}

/// Fire a shot of `kind`: speed, life, damage and size.
#[allow(clippy::too_many_arguments)]
fn shoot(commands: &mut Commands, owner: Entity, slot: usize, at: Vec2, dir: Vec2, carry: Vec2, kind: usize, stats: (f32, f32, i32, f32), n: u32) {
    let (speed, life, damage, size) = stats;
    commands.spawn((
        Projectile { owner, damage, lifetime: life },
        ShotArmour(damage.max(1)),
        BusShot { kind, age: 0.0, dir, size, n },
        Transform::from_translation(at.extend(0.5)),
        RigidBody::Dynamic,
        Collider::circle(size),
        (Sensor, crate::ship::projectile_layers(slot)),
        Mass(0.3),
        Position(wrap_pos(at)),
        Rotation::radians(dir.to_angle() - FRAC_PI_2),
        LinearVelocity(dir * speed + carry),
        AngularVelocity::ZERO,
        (LinearDamping(0.0), AngularDamping(0.0), CollisionEventsEnabled),
    ));
}

/// Metal: while Fire is held, the direction keys aim the blades and don't
/// turn the ship.
fn aim_blades(mut inputs: ResMut<SlotInputs>, state: Res<UltimateState>, mut ships: Query<(Entity, &Ship, &Rotation, &mut Bustr), Without<crate::ai::AiControlled>>) {
    for (e, ship, rot, mut j) in &mut ships {
        let slot = ship.player_slot.min(3);
        let held = inputs.held[slot];
        let on = j.mode == METAL && held.pressed(INPUT_FIRE) && j.roll <= 0.0 && !in_combo(&state, e);
        if !on {
            if j.aiming {
                j.aiming = false;
                j.aim = Vec2::Y;
            }
            continue;
        }
        j.aiming = true;
        let stick = held.aim_vec();
        if held.pressed(INPUT_ABSOLUTE) {
            if stick.length() > 0.25 {
                j.aim = turned(&rot.inverse(), stick.normalize());
            }
            let p = &mut inputs.held[slot];
            (p.aim_x, p.aim_y) = (0, 0);
            p.buttons &= !INPUT_THRUST;
            continue;
        }
        // A new press sets the direction; letting go keeps it.
        const KEYS: u8 = INPUT_LEFT | INPUT_RIGHT | INPUT_BACKWARD | INPUT_THRUST;
        if inputs.just_pressed[slot].buttons & KEYS != 0 {
            let k = |m: u8| held.pressed(m) as i32 as f32;
            let d = Vec2::new(k(INPUT_RIGHT) - k(INPUT_LEFT), k(INPUT_THRUST) - k(INPUT_BACKWARD));
            if d != Vec2::ZERO {
                j.aim = d.normalize();
            }
        }
        let p = &mut inputs.held[slot];
        p.turn = 0;
        p.buttons &= !(INPUT_LEFT | INPUT_RIGHT);
    }
}

/// Switching weapons, and firing them.
#[allow(clippy::type_complexity)]
fn arsenal(
    mut commands: Commands,
    inputs: Res<SlotInputs>,
    state: Res<UltimateState>,
    mut ships: Query<(Entity, &Ship, &Position, &Rotation, &LinearVelocity, &mut Battery, &mut Bustr, Has<super::HyperActive>)>,
) {
    let mut order: Vec<(usize, Entity)> = ships.iter().map(|s| (s.1.player_slot, s.0)).collect();
    order.sort();
    for (slot, me) in order {
        let Ok((_, _, pos, rot, vel, mut batt, mut j, locked)) = ships.get_mut(me) else { continue };
        let j = &mut *j;
        let (fire, special) = (inputs.pressed(slot, INPUT_FIRE), inputs.pressed(slot, INPUT_SPECIAL));
        let (tap, tap_special) = (fire && !j.fire, special && !j.special);
        let let_go = !fire && j.fire;
        (j.fire, j.special) = (fire, special);
        j.cd -= DT;
        j.roll = (j.roll - DT).max(0.0);
        j.field = (j.field - DT).max(0.0);
        for o in &mut j.offline {
            *o = (*o - DT).max(0.0);
        }
        if in_combo(&state, me) {
            if !j.fleet {
                j.fleet = true;
                j.lost = 0;
                j.put_away();
                j.bomb = None;
                (j.was, j.mode, j.roll) = (j.mode, METAL, 0.0);
            }
            continue;
        }
        if j.fleet {
            // Back to one ship, without the weapons that were shot down.
            j.fleet = false;
            for m in 1..MODES {
                if j.lost & (1 << m) != 0 {
                    j.offline[m] = OFFLINE_S;
                }
            }
            (j.was, j.mode, j.roll) = (METAL, BUSTER, ROLL_S);
            j.heard[ROLL_SND] += 1;
        }
        if locked {
            j.charge = 0.0;
            continue;
        }
        if tap_special && j.roll <= 0.0 && batt.current >= 1 {
            batt.current -= 1;
            let next = j.next();
            j.put_away();
            (j.was, j.mode, j.roll) = (j.mode, next, ROLL_S);
            j.loaded = j.shots;
            j.heard[ROLL_SND] += 1;
        }
        if j.roll > 0.0 {
            continue;
        }
        let fwd = turned(rot, Vec2::Y);
        let at = pos.0 + turned(rot, MUZZLE);
        let m = j.mode;
        if m == FLASH {
            if fire && j.field <= 0.0 && batt.current >= batt.max {
                batt.current -= FLASH_COST;
                j.field = FLASH_S;
                j.cd = 0.3;
                j.heard[m] += 1;
            } else if fire && j.field > 0.0 && j.cd <= 0.0 && batt.current >= COST[m] {
                batt.current -= COST[m];
                j.cd = REST[m];
                j.shots += 1;
                j.heard[BUSTER] += 1;
                shoot(&mut commands, me, slot, at, fwd, vel.0, m, (1000.0, 0.62, 1, 6.0), j.shots);
            }
            continue;
        }
        if m == HEAT {
            if fire && j.cd <= 0.0 {
                j.charge += DT;
            }
            if j.charge > 0.0 && (let_go || !fire || j.charge > CHARGE_MAX) {
                let level = CHARGE_AT.iter().filter(|&&t| j.charge >= t).count();
                j.charge = 0.0;
                const LEVELS: [(i32, f32); 3] = [(1, 6.0), (3, 10.0), (6, 16.0)];
                if let Some(&(power, size)) = LEVELS[..=level].iter().rev().find(|l| l.0 <= batt.current) {
                    batt.current -= power;
                    j.cd = REST[m];
                    j.shots += 1;
                    j.heard[m] += 1;
                    shoot(&mut commands, me, slot, at, fwd, vel.0, m, (780.0, 0.8, power, size), j.shots);
                }
            }
            continue;
        }
        if m == WOOD && j.leaves != 0 {
            continue; // `shield` throws them
        }
        if !fire || j.cd > 0.0 || batt.current < COST[m] || (m == CRASH && j.bomb.is_some()) || (m == WOOD && !tap) {
            continue;
        }
        batt.current -= COST[m];
        j.cd = REST[m];
        j.shots += 1;
        j.heard[m] += 1;
        match m {
            METAL => {
                let dir = turned(rot, j.aim);
                shoot(&mut commands, me, slot, pos.0 + dir * 34.0, dir, vel.0, m, (700.0, 0.75, 1, 9.0), j.shots);
            }
            AIR => {
                for k in [-1.0, 0.0, 1.0f32] {
                    let dir = Vec2::from_angle(0.2 * k).rotate(fwd);
                    let from = pos.0 + fwd * 36.0 + fwd.perp() * 30.0 * k;
                    shoot(&mut commands, me, slot, from, dir, Vec2::ZERO, m, (90.0, 1.25, 2, 15.0), j.shots * 3 + (k + 1.0) as u32);
                }
            }
            BUBBLE => shoot(&mut commands, me, slot, at, fwd, vel.0 * 0.5, m, (190.0, 4.0, 3, 15.0), j.shots),
            QUICK => {
                for k in [-1.0, 0.0, 1.0f32] {
                    let dir = Vec2::from_angle(0.32 * k).rotate(fwd);
                    shoot(&mut commands, me, slot, at, dir, Vec2::ZERO, m, (1000.0, 2.4, 1, 9.0), j.shots * 3 + (k + 1.0) as u32);
                }
            }
            CRASH => j.bomb = Some(Bomb { pos: at, vel: fwd * BOMB_SPEED + vel.0, left: BOMB_FLY, on: None }),
            WOOD => {
                j.leaves = 0b1111;
                j.leaf_age = 0.0;
            }
            _ => shoot(&mut commands, me, slot, at, fwd, vel.0, BUSTER, (1000.0, 0.62, 1, 6.0), j.shots),
        }
    }
}

type Bodies<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Position, &'static Rotation, Option<(&'static Ship, &'static ShipClass)>, Option<&'static Asteroid>, Option<&'static Planet>),
    Or<(With<Ship>, With<Asteroid>, With<Planet>)>,
>;

/// The bomb: flies, sticks, and bursts.
fn bombs(
    mut ships: Query<(Entity, &Ship, &mut Bustr)>,
    bodies: Bodies,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut Crew>,
) {
    let mut order: Vec<(usize, Entity)> = ships.iter().map(|s| (s.1.player_slot, s.0)).collect();
    order.sort();
    for (slot, me) in order {
        let Ok((_, _, mut j)) = ships.get_mut(me) else { continue };
        let Some(mut b) = j.bomb.take() else { continue };
        b.left -= DT;
        let mut lost = false;
        match b.on {
            Some((e, off)) => match bodies.get(e) {
                Ok((_, p, r, ..)) => b.pos = wrap_pos(p.0 + turned(r, off)),
                Err(_) => lost = true,
            },
            None => {
                b.pos = wrap_pos(b.pos + b.vel * DT);
                let hit = bodies
                    .iter()
                    .filter(|x| x.0 != me && x.3.is_none_or(|(s, _)| hostile(s.player_slot, slot)))
                    .filter_map(|(e, p, r, ship, rock, planet)| {
                        let radius = match (ship, rock, planet) {
                            (Some((_, c)), ..) => crate::ship::physics_spec(*c).collider_radius,
                            (_, Some(a), _) => a.radius,
                            (.., Some(p)) => p.radius,
                            _ => return None,
                        };
                        let d = to(p.0, b.pos);
                        (d.length() < radius + 8.0).then_some((d.length() - radius, crate::rng::pos_key(p.0), e, turned(&r.inverse(), d)))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                if let Some((_, _, e, off)) = hit {
                    b.on = Some((e, off));
                    b.left = BOMB_FUSE;
                }
            }
        }
        if b.left > 0.0 && !lost {
            j.bomb = Some(b);
            continue;
        }
        j.heard[BURST_SND] += 1;
        let mut hits: Vec<(usize, u64, Entity, f32)> = bodies
            .iter()
            .filter_map(|(e, p, _, ship, ..)| {
                let (s, _) = ship?;
                let d = to(b.pos, p.0).length() - HULL_R;
                (d < BOMB_R && (e == me || hostile(s.player_slot, slot))).then_some((s.player_slot, crate::rng::pos_key(p.0), e, d))
            })
            .collect();
        hits.sort_by_key(|h| (h.0, h.1));
        for (_, _, e, d) in hits {
            let damage = if d < BOMB_R * 0.5 { 5 } else { 3 };
            let factor = shields.get(e).map_or(1.0, |s| s.damage_factor).round() as i32;
            if let Ok(mut c) = crews.get_mut(e) {
                c.current = (c.current - damage * factor.max(0)).max(0);
            }
        }
    }
}

fn leaf_at(pos: Vec2, age: f32, i: usize) -> (Vec2, f32) {
    let a = age * 4.2 + i as f32 * FRAC_PI_2;
    let r = LEAF_R * (1.0 - (1.0 - (age / 0.25).min(1.0)).powi(2));
    (pos + Vec2::from_angle(a) * r, a)
}

/// The leaves: each stops one enemy shot. Fire or thrust throws them.
fn shield(
    mut commands: Commands,
    inputs: Res<SlotInputs>,
    mut ships: Query<(Entity, &Ship, &Position, &Rotation, &LinearVelocity, &mut Bustr)>,
    slots: Query<&Ship>,
    shots: Query<(Entity, &Position, &Projectile)>,
) {
    let mut order: Vec<(usize, Entity)> = ships.iter().map(|s| (s.1.player_slot, s.0)).collect();
    order.sort();
    let mut gone: Vec<Entity> = Vec::new();
    for (slot, me) in order {
        let Ok((_, _, pos, rot, vel, mut j)) = ships.get_mut(me) else { continue };
        if j.leaves == 0 {
            continue;
        }
        j.leaf_age += DT;
        let mut near: Vec<(u64, Entity)> = shots
            .iter()
            .filter(|(e, p, s)| {
                !gone.contains(e)
                    && to(pos.0, p.0).length() < LEAF_R + 12.0
                    && slots.get(s.owner).is_ok_and(|o| hostile(o.player_slot, slot))
            })
            .map(|(e, p, _)| (crate::rng::pos_key(p.0), e))
            .collect();
        near.sort_by_key(|n| n.0);
        for (_, e) in near {
            if j.leaves == 0 {
                break;
            }
            j.leaves &= j.leaves - 1;
            j.heard[LEAF_SND] += 1;
            gone.push(e);
            commands.entity(e).sim_despawn();
        }
        if j.leaf_age > LEAF_S {
            j.leaves = 0;
        }
        let throw = inputs.just_pressed(slot, INPUT_FIRE) || inputs.pressed(slot, INPUT_THRUST);
        if j.leaves != 0 && throw && j.leaf_age > 0.3 {
            let fwd = turned(rot, Vec2::Y);
            for i in (0..4).filter(|i| j.leaves & (1 << i) != 0) {
                let (at, _) = leaf_at(pos.0, j.leaf_age, i);
                shoot(&mut commands, me, slot, at, fwd, vel.0, WOOD, (640.0, 0.95, 1, 9.0), i as u32);
            }
            j.leaves = 0;
            j.cd = REST[WOOD];
            j.heard[WOOD] += 1;
        }
    }
}

/// How each weapon's shots move.
fn fly(
    mut commands: Commands,
    mut shots: Query<(Entity, &mut BusShot, &Position, &mut LinearVelocity, &Projectile)>,
    planets: Query<(&Position, &Planet)>,
    ships: Query<&Position, With<Ship>>,
) {
    let planet = planets.iter().map(|(p, _)| p.0).min_by_key(|p| crate::rng::pos_key(*p));
    for (e, mut s, pos, mut vel, shot) in &mut shots {
        s.age += DT;
        match s.kind {
            AIR => vel.0 = s.dir * (90.0 + 1000.0 * s.age * s.age).min(1200.0),
            BUBBLE => {
                if let Some(p) = planet {
                    let d = to(pos.0, p);
                    if d.length() < 1300.0 {
                        vel.0 = (vel.0 + d.normalize_or_zero() * 230.0 * DT).clamp_length_max(280.0);
                    }
                }
            }
            QUICK => {
                let k = s.age / QUICK_OUT;
                if k < 1.0 {
                    vel.0 = s.dir * 1000.0 * (1.0 - k);
                } else if let Ok(home) = ships.get(shot.owner) {
                    let d = to(pos.0, home.0);
                    vel.0 = d.normalize_or_zero() * (1000.0 * (k - 1.0)).min(900.0);
                    if d.length() < 30.0 {
                        commands.entity(e).sim_despawn();
                    }
                }
            }
            _ => {}
        }
    }
}

/// Flash: enemies near the ship move at half speed. The combo's flash copy
/// only slows shots.
#[allow(clippy::type_complexity)]
fn slow(
    state: Res<UltimateState>,
    ships: Query<(Entity, &Ship, &Bustr)>,
    slots: Query<&Ship>,
    mut bodies: Query<(Entity, &mut Position, &mut Rotation, &LinearVelocity, &AngularVelocity, Option<&Ship>, Option<&mut Projectile>), Or<(With<Ship>, With<Projectile>)>>,
) {
    let mut fields: Vec<(usize, Vec2, f32, bool)> = Vec::new();
    for (e, s, j) in &ships {
        if j.field > 0.0 {
            if let Ok(b) = bodies.get(e) {
                fields.push((s.player_slot, b.1 .0, FLASH_R, true));
            }
        }
        if in_combo(&state, e) && state.phase == UltimatePhase::BusFleet {
            if let Some(c) = state.bus.copies.iter().find(|c| c.mode == FLASH && c.hp > 0) {
                fields.push((s.player_slot, c.pos, 300.0, false));
            }
        }
    }
    if fields.is_empty() {
        return;
    }
    for (_, mut pos, mut rot, vel, spin, ship, shot) in &mut bodies {
        let owner = match (ship, &shot) {
            (Some(s), _) => Some(s.player_slot),
            (_, Some(p)) => slots.get(p.owner).ok().map(|s| s.player_slot),
            _ => None,
        };
        let Some(owner) = owner else { continue };
        let held = fields.iter().any(|f| hostile(f.0, owner) && (f.3 || ship.is_none()) && to(f.1, pos.0).length() < f.2);
        if !held {
            continue;
        }
        // Taken off before the physics step, so it moves half as far.
        pos.0 -= vel.0 * 0.5 * DT;
        *rot = Rotation::radians(rot.as_radians() - spin.0 * 0.5 * DT);
        if let Some(mut p) = shot {
            p.lifetime += 0.5 * DT;
        }
    }
}

// ----------------------------------------------------------------
// Hyper combo.
// ----------------------------------------------------------------

/// Time stands still: the copies slide out of the ship into formation.
fn split(mut state: ResMut<UltimateState>, ships: Query<(&Position, &Rotation)>) {
    if state.variant != UltimateVariant::Kitamura || state.phase != UltimatePhase::BusSplit {
        return;
    }
    let Some((pos, rot)) = state.player_entity.and_then(|p| ships.get(p).ok()) else { return };
    if state.phase_ticks == 0 {
        state.bus = Fleet::default();
        state.bus.copies = (AIR..MODES)
            .map(|mode| Copy8 { mode, pos: pos.0, vel: Vec2::ZERO, face: rot.as_radians(), hp: COPY_HP, next: 10 + mode as u32 * 9 })
            .collect();
    }
    let k = (state.phase_ticks as f32 * DT / (BUS_SPLIT_S * 0.8)).min(1.0);
    let k = 1.0 - (1.0 - k).powi(3);
    for (i, c) in state.bus.copies.iter_mut().enumerate() {
        c.pos = wrap_pos(pos.0 + turned(rot, FORMATIONS[0][i]) * k);
    }
}

/// The formation flies, shoots, and is shot at.
#[allow(clippy::type_complexity)]
fn fleet(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    inputs: Res<SlotInputs>,
    mut ships: Query<(Entity, &Ship, &Position, &Rotation, &LinearVelocity, &mut Bustr)>,
    slots: Query<&Ship>,
    shots: Query<(Entity, &Position, &Projectile)>,
) {
    if state.variant != UltimateVariant::Kitamura || state.phase != UltimatePhase::BusFleet {
        return;
    }
    let tick = state.phase_ticks;
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, pos, rot, vel, mut j)) = ships.get_mut(p1) else { return };
    let slot = me.player_slot;
    let folding = (tick as f32 * DT - (BUS_FLEET_S - FOLD_S)).max(0.0) / FOLD_S;
    let f = &mut state.bus;
    if inputs.just_pressed(slot, INPUT_SPECIAL) && folding <= 0.0 {
        f.form = (f.form + 1) % FORMATIONS.len();
        j.heard[ROLL_SND] += 1;
    }
    let mut incoming: Vec<(u64, Entity, Vec2, i32)> = shots
        .iter()
        .filter(|(_, _, s)| slots.get(s.owner).is_ok_and(|o| hostile(o.player_slot, slot)))
        .map(|(e, p, s)| (crate::rng::pos_key(p.0), e, p.0, s.damage))
        .collect();
    incoming.sort_by_key(|i| i.0);
    for (_, shot, p, damage) in incoming {
        if let Some(c) = f.copies.iter_mut().find(|c| c.hp > 0 && to(c.pos, p).length() < HULL_R + 3.0) {
            c.hp -= damage.max(1);
            if c.hp <= 0 {
                j.lost |= 1 << c.mode;
            }
            commands.entity(shot).sim_despawn();
        }
    }
    let form = &FORMATIONS[f.form];
    for (i, c) in f.copies.iter_mut().enumerate() {
        let goal = to(c.pos, pos.0) + turned(rot, form[i]) * (1.0 - folding * folding);
        c.vel = vel.0 + (goal * if folding > 0.0 { 14.0 } else { 6.0 }).clamp_length_max(900.0);
        c.pos = wrap_pos(c.pos + c.vel * DT);
        let off = Rotation::radians(c.face).angle_between(*rot);
        c.face += off.clamp(-9.0 * DT, 9.0 * DT);
    }
    if !inputs.pressed(slot, INPUT_FIRE) || folding > 0.0 {
        return;
    }
    let mut firing: Vec<(usize, Vec2, f32)> = Vec::new();
    if tick >= f.next {
        f.next = tick + COPY_REST;
        firing.push((METAL, pos.0, rot.as_radians()));
    }
    for c in f.copies.iter_mut().filter(|c| c.hp > 0 && tick >= c.next) {
        c.next = tick + COPY_REST;
        firing.push((c.mode, c.pos, c.face));
    }
    for (kind, at, face) in firing {
        if f.shots >= MAX_SHOTS {
            break;
        }
        f.shots += 1;
        j.heard[if kind == FLASH { BUSTER } else { kind }] += 1;
        let r = Rotation::radians(face);
        // One damage each, whatever the weapon.
        let stats = match kind {
            AIR => (90.0, 1.2, 1, 13.0),
            BUBBLE => (330.0, 2.2, 1, 12.0),
            QUICK => (1000.0, 1.3, 1, 9.0),
            HEAT => (780.0, 0.8, 1, 9.0),
            _ => (700.0, 0.85, 1, 9.0),
        };
        let carry = if matches!(kind, AIR | QUICK) { Vec2::ZERO } else { vel.0 };
        shoot(&mut commands, p1, slot, at + turned(&r, MUZZLE), turned(&r, Vec2::Y), carry, kind, stats, f.shots);
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

/// Main and secondary paint (sRGB) per weapon. The first is the art's own.
const PAINT: [[[f32; 3]; 2]; MODES] = [
    [[30., 68., 205.], [70., 214., 240.]],
    [[138., 142., 158.], [226., 184., 84.]],
    [[222., 232., 248.], [66., 132., 240.]],
    [[16., 142., 122.], [186., 246., 226.]],
    [[206., 28., 58.], [250., 206., 84.]],
    [[236., 108., 22.], [250., 236., 214.]],
    [[124., 56., 212.], [236., 168., 255.]],
    [[250., 190., 34.], [214., 42., 24.]],
    [[54., 146., 44.], [220., 176., 104.]],
];

const fn l(core: [f32; 3], mid: [f32; 3], edge: [f32; 3]) -> Look {
    Look { core: Vec3::from_array(core), mid: Vec3::from_array(mid), edge: Vec3::from_array(edge) }
}
const LOOKS: [Look; MODES] = [
    l([0.9, 1.0, 1.0], [0.25, 0.8, 1.0], [0.08, 0.25, 1.0]),
    l([1.0, 1.0, 1.0], [0.62, 0.68, 0.8], [0.75, 0.55, 0.2]),
    l([1.0, 1.0, 1.0], [0.55, 0.78, 1.0], [0.15, 0.38, 1.0]),
    l([0.9, 1.0, 0.97], [0.2, 0.9, 0.72], [0.04, 0.4, 0.5]),
    l([1.0, 0.95, 0.75], [1.0, 0.3, 0.25], [0.8, 0.04, 0.16]),
    l([1.0, 0.92, 0.75], [1.0, 0.48, 0.1], [0.75, 0.16, 0.02]),
    l([1.0, 0.92, 1.0], [0.72, 0.42, 1.0], [0.32, 0.1, 0.85]),
    l([1.0, 0.93, 0.62], [1.0, 0.55, 0.1], [0.9, 0.14, 0.02]),
    l([0.94, 1.0, 0.75], [0.42, 0.88, 0.24], [0.1, 0.42, 0.08]),
];
const BLADE: f32 = 20.0;
const TORNADO: f32 = 21.0;
const BUBBLE_Q: f32 = 22.0;
const BOOMERANG: f32 = 23.0;
const LEAF: f32 = 24.0;
const BOMB: f32 = 25.0;
const FIELD: f32 = 26.0;

#[derive(Default)]
struct Fx {
    pool: Pool,
    heard: [(Option<Entity>, [u32; 12]); 4],
    bomb: [Option<Vec2>; 4],
    combo: Option<(Entity, u64)>,
    alive: Vec<bool>,
}

fn draw_shot(stage: &mut Stage, pool: &mut Pool, id: u32, s: &BusShot, at: Vec2, vel: Vec2) {
    let look = &LOOKS[s.kind.min(MODES - 1)];
    let dir = vel.normalize_or(s.dir);
    let rot = dir.to_angle() - FRAC_PI_2;
    let seed = (s.n % 32) as f32 * 1.7;
    let q = |size: f32, style: f32, glow: f32| Quad { rot, seed, ..Quad::round(at, 0.5, size, style, glow) };
    match s.kind {
        METAL => {
            stage.quad(pool, id, look, q(46.0, BLADE, 1.15));
            stage.quad(pool, id + 1, look, Quad::between(at, at - dir * 60.0, 0.49, 20.0, COMET, 0.35));
        }
        AIR => {
            let k = (s.age / 0.3).min(1.0);
            stage.quad(pool, id, look, q((56.0 + 34.0 * s.age) * k, TORNADO, 1.0));
            if s.age > 0.55 {
                stage.quad(pool, id + 1, look, Quad::between(at, at - dir * 110.0 * s.age, 0.48, 42.0, COMET, 0.3));
            }
        }
        BUBBLE => {
            let wob = 1.0 + 0.06 * (s.age * 7.0 + seed).sin();
            let grow = (s.age / 0.2).min(1.0);
            stage.quad(pool, id, look, Quad { size: Vec2::new(wob, 2.0 - wob) * s.size * 3.1 * grow, ..q(1.0, BUBBLE_Q, 1.0) });
        }
        QUICK => {
            stage.quad(pool, id, look, q(44.0, BOOMERANG, 1.2));
            stage.quad(pool, id + 1, look, Quad::between(at, at - dir * 56.0, 0.49, 22.0, COMET, 0.3));
        }
        CRASH => stage.quad(pool, id, look, Quad { p: Vec2::new(0.5, 0.0), ..q(38.0, BOMB, 1.1) }),
        HEAT => {
            let r = s.size;
            stage.quad(pool, id, look, Quad { p: Vec2::ZERO, ..q(r * 5.2, FIREBALL, 1.15) });
            stage.quad(pool, id + 1, look, Quad::between(at + dir * r, at - dir * r * 8.0, 0.49, r * 3.4, COMET, 0.8));
        }
        WOOD => {
            let spin = s.age * 9.0 + s.n as f32 * FRAC_PI_2;
            stage.quad(pool, id, look, Quad { rot: rot + spin.sin() * 0.7, ..q(40.0, LEAF, 1.1) });
        }
        _ => {
            stage.quad(pool, id, look, Quad::round(at, 0.5, 40.0, FLARE, 1.0));
            stage.quad(pool, id + 1, look, Quad::between(at + dir * 8.0, at - dir * 38.0, 0.49, 20.0, COMET, 1.0));
        }
    }
}

const SOUNDS: [&str; 12] = [
    "ultimate/bustr_pellet.wav",
    "ultimate/bustr_blade.wav",
    "ultimate/bustr_air.wav",
    "ultimate/bustr_bubble.wav",
    "ultimate/bustr_quick.wav",
    "ultimate/bustr_bomb.wav",
    "ultimate/bustr_flash.wav",
    "ultimate/bustr_heat.wav",
    "ultimate/bustr_leaf.wav",
    "ultimate/bustr_roll.wav",
    "ultimate/bustr_burst.wav",
    "ultimate/bustr_block.wav",
];

fn draw(
    mut stage: Stage,
    mut fx: Local<Fx>,
    assets: Res<AssetServer>,
    ships: Query<(Entity, &Ship, &Bustr, &Position, &Rotation)>,
    shots: Query<(&BusShot, &Position, &LinearVelocity)>,
) {
    let fx = &mut *fx;
    let frac = stage.frac();
    let now = stage.now();
    let mut id = 200;
    for (s, p, v) in &shots {
        let at = stage.place(p.0 + v.0 * frac);
        draw_shot(&mut stage, &mut fx.pool, id, s, at, v.0);
        id += 2;
    }
    for (e, ship, j, pos, rot) in &ships {
        let slot = ship.player_slot.min(3);
        let base = slot as u32 * 20;
        let at = stage.place(pos.0);
        let look = &LOOKS[j.mode];
        if fx.heard[slot].0 != Some(e) {
            fx.heard[slot] = (Some(e), j.heard);
            fx.bomb[slot] = None;
        }
        for k in 0..12 {
            if j.heard[k] > fx.heard[slot].1[k] {
                fx.heard[slot].1[k] = j.heard[k];
                stage.commands.spawn((AudioPlayer::<AudioSource>(assets.load(SOUNDS[k])), PlaybackSettings::DESPAWN));
                if k == ROLL_SND && !j.fleet {
                    stage.burst(at, 14, 210.0, look, j.heard[k] * 13);
                    stage.light(at, look.mid, 260.0, 1.3, 0.2);
                }
            }
        }
        if let Some(b) = &j.bomb {
            let p = stage.place(b.pos + if b.on.is_some() { Vec2::ZERO } else { b.vel * frac });
            // Blinks faster and faster once it sticks.
            let t = if b.on.is_some() { BOMB_FUSE - b.left } else { 0.0 };
            let blink = 0.5 + 0.5 * (t * (14.0 + 26.0 * t)).sin();
            let turn = b.vel.to_angle() - FRAC_PI_2;
            stage.quad(&mut fx.pool, base, &LOOKS[CRASH], Quad { rot: turn, p: Vec2::new(blink, 0.0), ..Quad::round(p, 0.52, 42.0, BOMB, 1.2) });
            stage.quad(&mut fx.pool, base + 1, &LOOKS[CRASH], Quad::round(p, 0.51, 70.0, FLARE, 0.25 + 0.7 * blink * t));
            fx.bomb[slot] = Some(b.pos);
        } else if let Some(p) = fx.bomb[slot].take() {
            let p = stage.place(p);
            stage.burst(p, 46, 620.0, &LOOKS[CRASH], j.heard[BURST_SND] * 7);
            stage.warp.shock(p, BOMB_R * 1.7, 0.45, 26.0);
            stage.light(p, LOOKS[CRASH].mid, 620.0, 3.4, 0.25);
            stage.shake(0.3);
        }
        for i in (0..4).filter(|i| j.leaves & (1 << i) != 0) {
            let (p, a) = leaf_at(pos.0, j.leaf_age + frac, i);
            let p = stage.place(p);
            let fade = ((LEAF_S - j.leaf_age) / 0.6).clamp(0.0, 1.0);
            stage.quad(&mut fx.pool, base + 2 + i as u32, &LOOKS[WOOD], Quad { rot: a + 0.5, seed: i as f32, ..Quad::round(p, 0.52, 46.0, LEAF, 1.15 * fade) });
        }
        if j.charge > 0.0 {
            let k = (j.charge / CHARGE_AT[1]).min(1.0);
            let p = stage.place(pos.0 + turned(rot, MUZZLE));
            let full = if k >= 1.0 { 0.35 * (now * 34.0).sin() } else { 0.0 };
            stage.quad(&mut fx.pool, base + 6, &LOOKS[HEAT], Quad::round(p, 0.53, 26.0 + 66.0 * k, FIREBALL, 0.6 + 0.7 * k + full));
            stage.quad(&mut fx.pool, base + 7, &LOOKS[HEAT], Quad::round(p, 0.52, 60.0 + 90.0 * k, FLARE, 0.25 + 0.5 * k + full));
        }
        if j.field > 0.0 {
            // Spreads out, and closes in on the ship as it runs out.
            let open = 1.0 - (1.0 - ((FLASH_S - j.field) / 0.35).min(1.0)).powi(3);
            let left = (j.field / 0.8).min(1.0);
            let r = FLASH_R * open * (0.35 + 0.65 * left);
            stage.quad(&mut fx.pool, base + 8, &LOOKS[FLASH], Quad::round(at, 0.2, r * 2.1, FIELD, 0.17 * left.sqrt()));
            stage.warp.lens(Kind::Haze, at, r, 2.0 * left, 0.0);
        }
        if j.aiming {
            // A short glint where the next blade goes.
            let dir = turned(rot, j.aim);
            stage.quad(&mut fx.pool, base + 9, &LOOKS[METAL], Quad::between(at + dir * 30.0, at + dir * 74.0, 0.3, 22.0, COMET, 0.35));
        }
    }
    let on = stage.state.variant == UltimateVariant::Kitamura && matches!(stage.state.phase, UltimatePhase::BusSplit | UltimatePhase::BusFleet);
    if on {
        let key = stage.state.key();
        if fx.combo != key {
            fx.combo = key;
            fx.alive.clear();
        }
        let copies = stage.state.bus.copies.clone();
        let opening = stage.state.phase == UltimatePhase::BusSplit;
        let t = stage.t();
        stage.warp.grade(Vec3::new(0.95, 1.0, 1.12), 0.16, 0.25);
        if opening {
            stage.shake(0.2);
        }
        for (i, c) in copies.iter().enumerate() {
            let at = stage.place(c.pos + c.vel * frac);
            let look = &LOOKS[c.mode];
            if fx.alive.len() <= i {
                fx.alive.push(true);
                stage.burst(at, 20, 480.0, look, i as u32 * 41);
                if i == 0 {
                    stage.warp.shock(at, 330.0, 0.6, 30.0);
                    stage.light(at, Vec3::new(0.6, 0.85, 1.0), 900.0, 3.2, 0.3);
                }
            }
            if c.hp <= 0 {
                if fx.alive[i] {
                    fx.alive[i] = false;
                    stage.burst(at, 34, 480.0, look, i as u32 * 71 + 3);
                    stage.warp.shock(at, 150.0, 0.35, 18.0);
                    stage.light(at, look.mid, 420.0, 2.4, 0.25);
                }
                continue;
            }
            // Each trails its own colour while it slides out, and glows after.
            let k = if opening { 1.0 - (t / BUS_SPLIT_S).min(1.0) } else { 0.0 };
            stage.quad(&mut fx.pool, 100 + i as u32 * 2, look, Quad::round(at, 0.3, 130.0 + 90.0 * k, FLARE, 0.28 + 0.9 * k));
            if c.mode == FLASH && !opening {
                stage.quad(&mut fx.pool, 101 + i as u32 * 2, look, Quad::round(at, 0.2, 620.0, FIELD, 0.1));
            }
        }
    }
    stage.sweep(&mut fx.pool);
}

#[derive(Component)]
struct CopySprite;

fn clear(mut commands: Commands, q: Query<Entity, With<CopySprite>>) {
    for e in &q {
        commands.entity(e).try_despawn();
    }
}

#[derive(Default)]
struct Paint {
    /// Hull masks, roll frames, roll masks.
    art: Option<[Vec<Handle<Image>>; 3]>,
    /// (rolling, HD, frame, weapon) → painted frame.
    done: HashMap<(bool, bool, usize, usize), Handle<Image>>,
    copies: Vec<Entity>,
}

/// Repaint one pixel: `cover` = how much is main and secondary paint.
fn repaint(px: [f32; 3], cover: [f32; 2], mode: usize) -> [f32; 3] {
    let lum = |c: [f32; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let mut out = px;
    for k in 0..2 {
        let r = lum(px) / lum(PAINT[0][k]);
        for ch in 0..3 {
            let new = PAINT[mode][k][ch];
            // Past its own brightness, paint shines white.
            let c = if r <= 1.0 { new * r } else { new + (255.0 - new) * ((r - 1.0) * 0.6).min(0.85) };
            out[ch] += (c - px[ch]) * cover[k];
        }
    }
    out.map(|c| c.clamp(0.0, 255.0))
}

fn painted(images: &mut Assets<Image>, frame: &Handle<Image>, mask: &Handle<Image>, mode: usize) -> Option<Handle<Image>> {
    let (img, m) = (images.get(frame)?, images.get(mask)?);
    let (w, h) = (img.width() as usize, img.height() as usize);
    let (mw, mh) = (m.width() as usize, m.height() as usize);
    let cover = m.data.as_ref().filter(|d| d.len() == mw * mh * 4)?;
    let mut new = img.clone();
    let data = new.data.as_mut().filter(|d| d.len() == w * h * 4)?;
    for y in 0..h {
        for x in 0..w {
            let o = (y * w + x) * 4;
            let q = ((y * mh + mh / 2) / h * mw + (x * mw + mw / 2) / w) * 4;
            let c = repaint([0, 1, 2].map(|k| data[o + k] as f32), [cover[q] as f32 / 255.0, cover[q + 1] as f32 / 255.0], mode);
            for k in 0..3 {
                data[o + k] = c[k] as u8;
            }
        }
    }
    Some(images.add(new))
}

/// The frame for a heading, or for `roll` (0..1 through the barrel roll),
/// painted for `mode`; with the sprite's turn and size.
fn dressed(paint: &mut Paint, images: &mut Assets<Image>, frames: &ShipFrames, angle: f32, roll: Option<f32>, mode: usize) -> Option<(Handle<Image>, f32, Option<Vec2>)> {
    let art = paint.art.as_ref()?;
    let hd = frames.scale != 1.0;
    let (idx, src, mask, turn, size) = match roll {
        Some(k) => {
            let i = ((k * 16.0) as usize).min(15);
            (i, art[1].get(i)?, art[2].get(i)?, angle, Some(Vec2::splat(72.0)))
        }
        None => {
            let n = frames.frames.len();
            if n == 0 {
                return None;
            }
            let i = (-angle / TAU * n as f32).rem_euclid(n as f32).round() as usize % n;
            let turn = angle + i as f32 * TAU / n as f32;
            (i, &frames.frames[i], art[0].get(i)?, turn, hd.then_some(Vec2::splat(72.0)))
        }
    };
    if mode == BUSTER {
        return Some((src.clone(), turn, size));
    }
    let key = (roll.is_some(), hd, idx, mode);
    if let Some(h) = paint.done.get(&key) {
        return Some((h.clone(), turn, size));
    }
    let new = painted(images, src, mask, mode)?;
    paint.done.insert(key, new.clone());
    Some((new, turn, size))
}

#[allow(clippy::type_complexity)]
fn paint(
    stage: Stage,
    assets: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut paint: Local<Paint>,
    mut commands: Commands,
    mut ships: Query<(&Bustr, &ShipFrames, &Rotation, &mut Sprite, &mut Transform), (With<Ship>, Without<CopySprite>, Without<crate::starfield::PrimaryCamera>)>,
    mut copies: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<CopySprite>, Without<Ship>, Without<crate::starfield::PrimaryCamera>)>,
) {
    let paint = &mut *paint;
    if ships.is_empty() {
        for e in paint.copies.drain(..) {
            commands.entity(e).try_despawn();
        }
        return;
    }
    if paint.art.is_none() {
        let set = |dir: &str, n: usize| (0..n).map(|i| assets.load(format!("ships_hd/bustr/{dir}/r{i:02}.png"))).collect::<Vec<_>>();
        paint.art = Some([set("mask", 64), set("roll", 16), set("roll_mask", 16)]);
    }
    let on = stage.state.variant == UltimateVariant::Kitamura && matches!(stage.state.phase, UltimatePhase::BusSplit | UltimatePhase::BusFleet);
    let opening = on && stage.state.phase == UltimatePhase::BusSplit;
    let t = stage.t();
    for (j, frames, rot, mut sprite, mut xf) in &mut ships {
        let split = opening.then_some((t / BUS_SPLIT_S).min(0.999));
        let roll = if j.roll > 0.0 { Some(1.0 - (j.roll - stage.frac()).max(0.0) / ROLL_S) } else { split };
        let mode = match roll {
            Some(k) if k < 0.5 && !on => j.was,
            _ if on => METAL,
            _ => j.mode,
        };
        if let Some((image, turn, size)) = dressed(paint, &mut images, frames, rot.as_radians(), roll, mode) {
            sprite.image = image;
            sprite.custom_size = size;
            xf.rotation = Quat::from_rotation_z(turn);
        }
    }
    let look = stage.state.player_entity.filter(|_| on).and_then(|p| ships.get(p).ok());
    let Some((_, frames, ..)) = look else {
        for e in paint.copies.drain(..) {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let fleet = &stage.state.bus.copies;
    while paint.copies.len() < fleet.len() {
        paint.copies.push(commands.spawn((CopySprite, Sprite::default(), Transform::default(), Visibility::Hidden)).id());
    }
    for (i, e) in paint.copies.clone().into_iter().enumerate() {
        let Ok((mut sprite, mut xf, mut vis)) = copies.get_mut(e) else { continue };
        let Some(c) = fleet.get(i).filter(|c| c.hp > 0) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let roll = opening.then_some((t / BUS_SPLIT_S + i as f32 * 0.04).min(0.999));
        let Some((image, turn, size)) = dressed(paint, &mut images, frames, c.face, roll, c.mode) else { continue };
        sprite.image = image;
        sprite.custom_size = size;
        let at = stage.place(c.pos + c.vel * stage.frac());
        xf.translation = at.extend(0.41);
        xf.rotation = Quat::from_rotation_z(turn);
        *vis = Visibility::Visible;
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
        check(aim_blades);
        check(arsenal);
        check(bombs);
        check(shield);
        check(fleet);
        check(fly);
        check(slow);
        check(split);
        check(draw);
        check(paint);
        check(clear);
    }

    #[test]
    fn switching_goes_round_and_skips_what_is_offline() {
        let mut j = Bustr::default();
        let mut seen = vec![];
        for _ in 0..MODES {
            j.mode = j.next();
            seen.push(j.mode);
        }
        assert_eq!(seen, [1, 2, 3, 4, 5, 6, 7, 8, 0]);
        j.offline[1] = 2.0;
        j.offline[2] = 2.0;
        assert_eq!(j.next(), 3);
    }

    #[test]
    fn paint_changes_only_painted_pixels() {
        let grey = [120.0, 120.0, 120.0];
        assert_eq!(repaint(grey, [0.0, 0.0], HEAT), grey);
        let c = repaint(PAINT[0][0], [1.0, 0.0], HEAT);
        for k in 0..3 {
            assert!((c[k] - PAINT[HEAT][0][k]).abs() < 1.0, "{c:?}");
        }
    }
}
