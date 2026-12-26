//! Sigma Gateway (`sigga`): an original ship with a portal gun, and its
//! hyper combo, Every Door at Once.
//!
//! Primary: twin bolts, strong but very short-ranged (240 units).
//! Special: fires a door. Orange first, then blue, then the older one is
//! replaced. A door sticks to the asteroid, ship or planet it hits, or opens
//! in empty space where its bolt runs out (680 units), and lasts 16 s, or as
//! long as what it sticks to. While both are open, ships, shots and asteroids
//! that enter one leave by the other with their speed, turned as the doors
//! are turned. Anyone may use them, except the thing a door is stuck to. A
//! door on an enemy's hull is a way to come out next to them; shots leave it
//! away from the hull and never hit the ship it sits on. The enemy can shoot
//! it off: an enemy shot that reaches either door (or leaves a nose with the
//! door on it) breaks it.
//!
//! Hyper combo (4.9 s): time stops for 0.7 s while doors open on the planet
//! and the asteroids nearest the enemy (and in empty space if there are
//! few). Then for 4.2 s ten echoes of the ship come through them, circle the
//! enemy and shoot (1 damage a shot, 24 shots at most). The pilot keeps
//! flying and firing.
//!
//! Counterplay: any shot destroys an echo, their shots are short-ranged and
//! can be dodged. The ordinary doors work for the enemy too.
//!
//! Sim (rolled back): the `Sigga` component on the ship and
//! `UltimateState::sig`. Render: door rims are `hyper_beam.wgsl` style 17;
//! the view through a door is cut from the finished picture by the screen
//! warp (`Warp::gate`).

use avian2d::prelude::*;
use bevy::prelude::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::hypers::h01;
use super::stage::{rgba, HyperTail, Look, Pool, Quad, Stage, COMET, FLARE, PORTAL, SPILL};
use super::{UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::Ember;
use crate::input::{SlotInputs, INPUT_FIRE, INPUT_SPECIAL};
use crate::rollback::SimDespawnExt;
use crate::ship::{hostile, Asteroid, Battery, Invisible, Planet, Projectile, Ship, ShipFrames, ShotArmour};

// ---- guns ----
const BOLT_SPEED: f32 = 110.0 * crate::ship::SC2_VEL_SCALE;
const BOLT_LIFE: f32 = 6.0 * crate::ship::SC2_RANGE_SCALE / BOLT_SPEED;
const GUNS: [Vec2; 2] = [Vec2::new(-28.0, 5.0), Vec2::new(-24.0, 5.0)];
// ---- doors ----
const SEED_SPEED: f32 = 900.0;
const SEED_RANGE: f32 = 680.0;
const DOOR_LIFE: f32 = 16.0;
const DOOR_OPEN_S: f32 = 0.25;
/// A body whose centre comes this near a door goes through.
const ENTER_R: f32 = 40.0;
/// Seconds before a traveller can use a door again.
const SHIP_WAIT: f32 = 0.6;
const SHOT_WAIT: f32 = 0.25;
/// A ship never leaves a door slower than this.
const MIN_EXIT: f32 = 220.0;
/// How far a door stands off the surface of a ship, an asteroid, a planet.
const STAND: [f32; 3] = [6.0, 20.0, 40.0];
/// Drawn half-width.
const DOOR_R: f32 = 46.0;
// ---- combo ----
pub(super) const SIG_OPEN_S: f32 = 0.7;
pub(super) const SIG_SWARM_S: f32 = 4.2;
const ECHOES: usize = 10;
const SWARM_DOORS: usize = 7;
const MIN_DOORS: usize = 4;
const BIRTH_TICKS: u32 = 7;
const ECHO_SPEED: f32 = 520.0;
const ECHO_RING: f32 = 175.0;
const ECHO_R: f32 = 28.0;
const ECHO_REST: u32 = 60;
const MAX_SHOTS: u32 = 24;

#[derive(Clone, Copy, Debug)]
pub struct Host {
    pub e: Entity,
    /// Where on it, in its own frame, and which way the door faces there.
    pub off: Vec2,
    pub ang: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Door {
    pub at: Vec2,
    /// The way out (world angle).
    pub n: f32,
    pub host: Option<Host>,
    pub on_ship: bool,
    pub age: f32,
}

/// A door on its way.
#[derive(Clone, Copy, Debug)]
pub struct Seed {
    pub pos: Vec2,
    pub dir: Vec2,
    pub left: f32,
    pub which: usize,
}

#[derive(Component, Clone, Debug, Default)]
pub struct Sigga {
    pub weapon_cd: f32,
    pub special_cd: f32,
    pub held: bool,
    pub gun: usize,
    pub next: usize,
    pub seed: Option<Seed>,
    pub doors: [Option<Door>; 2],
    /// Who has just been through, and for how long they must wait.
    pub waiting: Vec<(Entity, f32)>,
    /// Counters for the sounds: shots, seeds, doors opened, trips, doors
    /// shot off.
    pub heard: [u32; 5],
}

#[derive(Clone, Copy, Debug)]
pub struct Echo {
    pub pos: Vec2,
    pub vel: Vec2,
    pub face: f32,
    pub born: u32,
    pub next_shot: u32,
    pub alive: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Swarm {
    pub doors: Vec<Door>,
    pub echoes: Vec<Echo>,
    pub shots: u32,
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (work, travel, swarm)
            .chain()
            .in_set(crate::twl::TwlSimSet)
            .after(crate::ship::apply_player_input)
            .before(crate::ship::handle_projectile_hits)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(
        super::UltimateSim,
        open_everywhere
            .after(super::advance_ultimate)
            .run_if(in_state(crate::AppState::InMatch))
            .run_if(crate::netcode::role_is_authoritative),
    )
    .add_systems(Update, (draw, draw_echoes).after(super::sync_ultimate_fx).run_if(in_state(crate::AppState::InMatch)))
    .add_systems(OnExit(crate::AppState::InMatch), clear);
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<Sigga>();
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

fn fire(commands: &mut Commands, owner: Entity, slot: usize, at: Vec2, dir: Vec2, vel: Vec2, damage: i32, life: f32) {
    commands.spawn((
        Projectile { owner, damage, lifetime: life },
        ShotArmour(1),
        HyperTail { look: 3, len: 62.0, width: 20.0 },
        Transform::from_translation(at.extend(0.5)),
        RigidBody::Dynamic,
        Collider::circle(5.0),
        (Sensor, crate::ship::projectile_layers(slot)),
        Mass(0.3),
        Position(wrap_pos(at)),
        Rotation::radians(dir.to_angle() - FRAC_PI_2),
        LinearVelocity(vel),
        AngularVelocity::ZERO,
        (LinearDamping(0.0), AngularDamping(0.0), CollisionEventsEnabled),
    ));
}

/// What a door can stick to: entity, position, turn, radius, kind (0 ship,
/// 1 asteroid, 2 planet).
type Bodies<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Position, &'static Rotation, Option<&'static crate::ship::ShipClass>, Option<&'static Asteroid>, Option<&'static Planet>, Has<Invisible>),
    Or<(With<Ship>, With<Asteroid>, With<Planet>)>,
>;

/// Guns, the portal gun, and doors riding on what they stick to.
#[allow(clippy::type_complexity)]
fn work(
    mut commands: Commands,
    inputs: Res<SlotInputs>,
    mut ships: Query<(Entity, &Ship, &Position, &Rotation, &LinearVelocity, &mut Battery, &mut Sigga, Has<super::HyperActive>)>,
    bodies: Bodies,
) {
    let mut order: Vec<(usize, Entity)> = ships.iter().map(|s| (s.1.player_slot, s.0)).collect();
    if order.is_empty() {
        return;
    }
    order.sort();
    for (slot, me) in order {
        let Ok((_, ship, pos, rot, vel, mut batt, mut j, locked)) = ships.get_mut(me) else { continue };
        let j = &mut *j;
        j.weapon_cd -= DT;
        j.special_cd -= DT;
        j.waiting.retain_mut(|w| {
            w.1 -= DT;
            w.1 > 0.0
        });
        let fwd = turned(rot, Vec2::Y);
        let s = &ship.stats;
        if inputs.pressed(slot, INPUT_FIRE) && !locked && j.weapon_cd <= 0.0 && batt.current >= s.weapon_drain {
            batt.current -= s.weapon_drain;
            j.weapon_cd = s.weapon_rate as f32 * 0.05;
            let at = pos.0 + turned(rot, GUNS[j.gun]);
            j.gun = 1 - j.gun;
            j.heard[0] += 1;
            fire(&mut commands, me, slot, at, fwd, fwd * BOLT_SPEED + vel.0, 2, BOLT_LIFE);
        }
        // One door a press.
        let special = inputs.pressed(slot, INPUT_SPECIAL);
        if special && !j.held && !locked && j.seed.is_none() && j.special_cd <= 0.0 && batt.current >= s.special_drain {
            batt.current -= s.special_drain;
            j.special_cd = s.special_rate as f32 * 0.05;
            j.seed = Some(Seed { pos: pos.0 + turned(rot, Vec2::new(-21.0, 22.0)), dir: fwd, left: SEED_RANGE, which: j.next });
            // The old door of this colour goes as the new one leaves the gun.
            j.doors[j.next] = None;
            j.next = 1 - j.next;
            j.heard[1] += 1;
        }
        j.held = special;
        if let Some(mut seed) = j.seed.take() {
            seed.pos = wrap_pos(seed.pos + seed.dir * SEED_SPEED * DT);
            seed.left -= SEED_SPEED * DT;
            let hit = bodies
                .iter()
                .filter(|b| b.0 != me && !b.6)
                .filter_map(|(e, p, r, class, rock, planet, _)| {
                    let (radius, kind) = match (class, rock, planet) {
                        (Some(c), ..) => (crate::ship::physics_spec(*c).collider_radius, 0),
                        (_, Some(a), _) => (a.radius, 1),
                        (.., Some(p)) => (p.radius, 2),
                        _ => return None,
                    };
                    let d = to(p.0, seed.pos);
                    (d.length() < radius + 10.0).then_some((d.length() - radius, crate::rng::pos_key(p.0), e, *r, d, radius, kind))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            if let Some((_, _, e, r, d, radius, kind)) = hit {
                let out = d.normalize_or(-seed.dir);
                let back = Rotation::radians(-r.as_radians());
                let off = turned(&back, out * (radius + STAND[kind]));
                j.doors[seed.which] = Some(Door {
                    at: seed.pos,
                    n: out.to_angle(),
                    host: Some(Host { e, off, ang: out.to_angle() - r.as_radians() }),
                    on_ship: kind == 0,
                    age: 0.0,
                });
                j.heard[2] += 1;
            } else if seed.left <= 0.0 {
                j.doors[seed.which] = Some(Door { at: seed.pos, n: seed.dir.to_angle(), host: None, on_ship: false, age: 0.0 });
                j.heard[2] += 1;
            } else {
                j.seed = Some(seed);
            }
        }
        for door in &mut j.doors {
            let Some(d) = door else { continue };
            d.age += DT;
            if !ride(d, &bodies) || d.age > DOOR_LIFE {
                *door = None;
            }
        }
    }
}

/// Keep a door on its host; false if the host is gone.
fn ride(d: &mut Door, bodies: &Bodies) -> bool {
    let Some(h) = d.host else { return true };
    let Ok((_, p, r, ..)) = bodies.get(h.e) else { return false };
    d.at = wrap_pos(p.0 + turned(r, h.off));
    d.n = h.ang + r.as_radians();
    true
}

/// Carry a velocity through: `(turn, way out)`.
fn passage(vel: Vec2, from: &Door, to: &Door) -> (f32, Vec2) {
    let mut n1 = from.n;
    // A door in empty space can be entered from either side.
    if from.host.is_none() && vel.dot(Vec2::from_angle(n1)) > 0.0 {
        n1 += PI;
    }
    (to.n - n1 - PI, Vec2::from_angle(to.n))
}

#[allow(clippy::type_complexity)]
fn travel(
    mut commands: Commands,
    mut owners: Query<(Entity, &Ship, &mut Sigga)>,
    mut movers: Query<
        (Entity, &mut Position, &mut Rotation, &mut LinearVelocity, Option<&Ship>, Option<&mut Projectile>),
        Or<(With<Ship>, With<Projectile>, With<Asteroid>)>,
    >,
    slots: Query<&Ship>,
) {
    let mut order: Vec<(usize, Entity)> = owners.iter().map(|o| (o.1.player_slot, o.0)).collect();
    order.sort();
    for (mine, owner) in order {
        let Ok((_, _, mut j)) = owners.get_mut(owner) else { continue };
        let [Some(a), Some(b)] = j.doors else { continue };
        if a.age < DOOR_OPEN_S || b.age < DOOR_OPEN_S {
            continue;
        }
        let j = &mut *j;
        let foes = |e: Entity| slots.get(e).is_ok_and(|s| hostile(s.player_slot, mine));
        // Doors on an enemy's hull. They break after the loop, so the order
        // of the shots doesn't matter.
        let on_foe = [a, b].map(|d| d.on_ship && d.host.is_some_and(|h| foes(h.e)));
        let mut broken = false;
        for (e, mut pos, mut rot, mut vel, ship, shot) in &mut movers {
            let hosts = [a, b].iter().any(|d| d.host.is_some_and(|h| h.e == e));
            if hosts || j.waiting.iter().any(|w| w.0 == e) {
                continue;
            }
            let near = |d: &Door| {
                let way = to(pos.0, d.at);
                // Still coming, or already right inside.
                way.length() < ENTER_R && (way.dot(vel.0) > 0.0 || way.length() < 14.0)
            };
            let into = if near(&a) {
                0
            } else if near(&b) {
                1
            } else {
                continue;
            };
            if on_foe.contains(&true) && shot.as_ref().is_some_and(|s| foes(s.owner)) {
                broken = true;
                commands.entity(e).sim_despawn();
                continue;
            }
            let (from, dest) = if into == 0 { (a, b) } else { (b, a) };
            let (turn, out) = passage(vel.0, &from, &dest);
            let turn_by = Vec2::from_angle(turn);
            vel.0 = turn_by.rotate(vel.0);
            *rot = Rotation::radians(rot.as_radians() + turn);
            let mut exit = dest.at + out * 8.0;
            if let Some(mut shot) = shot {
                shot.lifetime = shot.lifetime.max(BOLT_LIFE);
                // Off a hull or a rock, never back into it. Long ships reach
                // well past their radius, so a shot starts clear of the
                // hull and goes straight out.
                if dest.host.is_some() {
                    let speed = vel.0.length();
                    if dest.on_ship || vel.0.dot(out) < 0.5 * speed {
                        vel.0 = out * speed;
                        *rot = Rotation::radians(out.to_angle() - FRAC_PI_2);
                    }
                    exit += out * if dest.on_ship { 48.0 } else { 10.0 };
                }
                j.waiting.push((e, SHOT_WAIT));
            } else {
                let away = vel.0.dot(out);
                if away < MIN_EXIT {
                    vel.0 += out * (MIN_EXIT - away);
                }
                if ship.is_some() && dest.host.is_some() {
                    exit += out * 24.0;
                }
                j.waiting.push((e, SHIP_WAIT));
            }
            pos.0 = wrap_pos(exit);
            j.heard[3] += 1;
        }
        if broken {
            for k in (0..2).filter(|&k| on_foe[k]) {
                j.doors[k] = None;
            }
            j.heard[4] += 1;
        }
    }
}

// ----------------------------------------------------------------
// Hyper combo.
// ----------------------------------------------------------------

/// The enemy the swarm is after.
fn prey<'a>(ships: impl Iterator<Item = (Entity, &'a Ship, &'a Position, &'a LinearVelocity)>, me: Entity, slot: usize, at: Vec2) -> Option<(Vec2, Vec2)> {
    ships
        .filter(|(e, s, ..)| *e != me && hostile(s.player_slot, slot))
        .map(|(_, s, p, v)| (to(at, p.0).length_squared(), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), p.0, v.0))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
        .map(|t| (t.3, t.4))
}

/// Doors on the planet, the rocks round the enemy, and empty space to make
/// up the number.
fn open_everywhere(mut state: ResMut<UltimateState>, ships: Query<(Entity, &Ship, &Position, &LinearVelocity)>, bodies: Bodies) {
    if state.variant != UltimateVariant::Sigma || state.phase != UltimatePhase::SigOpen || state.phase_ticks != 0 {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, pos, _)) = ships.get(p1) else { return };
    let centre = prey(ships.iter(), p1, me.player_slot, pos.0).map_or(pos.0, |p| p.0);
    let mut hosts: Vec<(u32, f32, u64, Entity, Vec2, f32, f32)> = bodies
        .iter()
        .filter_map(|(e, p, r, _, rock, planet, _)| {
            let (radius, kind) = match (rock, planet) {
                (Some(a), _) => (a.radius, 1),
                (_, Some(p)) => (p.radius, 2),
                _ => return None,
            };
            let d = to(p.0, centre).length();
            (kind == 2 || d < 1500.0).then_some((2 - kind as u32, d, crate::rng::pos_key(p.0), e, p.0, r.as_radians(), radius + STAND[kind]))
        })
        .collect();
    hosts.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut doors: Vec<Door> = hosts
        .iter()
        .take(SWARM_DOORS)
        .map(|h| {
            let out = to(h.4, centre).normalize_or(Vec2::Y);
            Door {
                at: wrap_pos(h.4 + out * h.6),
                n: out.to_angle(),
                host: Some(Host { e: h.3, off: turned(&Rotation::radians(-h.5), out * h.6), ang: out.to_angle() - h.5 }),
                on_ship: false,
                age: 0.0,
            }
        })
        .collect();
    let first = to(centre, pos.0).to_angle();
    for i in doors.len()..MIN_DOORS {
        let out = Vec2::from_angle(first + 0.6 + i as f32 * TAU / MIN_DOORS as f32);
        doors.push(Door { at: wrap_pos(centre + out * 430.0), n: (-out).to_angle(), host: None, on_ship: false, age: 0.0 });
    }
    state.sig = Swarm { doors, ..default() };
}

/// The echoes: out of the doors, round the enemy, guns blazing.
#[allow(clippy::type_complexity)]
fn swarm(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    ships: Query<(Entity, &Ship, &Position, &LinearVelocity)>,
    shots: Query<(Entity, &Position, &Projectile)>,
    bodies: Bodies,
) {
    if state.variant != UltimateVariant::Sigma || state.phase != UltimatePhase::SigSwarm {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, pos, _)) = ships.get(p1) else { return };
    let (slot, at, tick) = (me.player_slot, pos.0, state.phase_ticks);
    let leaving = tick + 26 > (SIG_SWARM_S / DT) as u32;
    let sw = &mut state.sig;
    sw.doors.retain_mut(|d| {
        d.age += DT;
        ride(d, &bodies)
    });
    if tick % BIRTH_TICKS == 0 && sw.echoes.len() < ECHOES && !sw.doors.is_empty() {
        let d = sw.doors[sw.echoes.len() % sw.doors.len()];
        sw.echoes.push(Echo {
            pos: d.at,
            vel: Vec2::from_angle(d.n) * 420.0,
            face: d.n,
            born: tick,
            next_shot: tick + 24,
            alive: true,
        });
    }
    let Some((foe, foe_vel)) = prey(ships.iter(), p1, slot, at) else { return };
    // Enemy fire kills an echo a shot.
    let mut incoming: Vec<(u64, Entity, Vec2)> = shots
        .iter()
        .filter(|(_, _, s)| s.owner != p1 && ships.get(s.owner).is_ok_and(|o| hostile(o.1.player_slot, slot)))
        .map(|(e, p, _)| (crate::rng::pos_key(p.0), e, p.0))
        .collect();
    incoming.sort_by_key(|i| i.0);
    for (_, shot, p) in incoming {
        if let Some(e) = sw.echoes.iter_mut().find(|e| e.alive && to(e.pos, p).length() < ECHO_R) {
            e.alive = false;
            commands.entity(shot).sim_despawn();
        }
    }
    let mut fired = Vec::new();
    for (i, e) in sw.echoes.iter_mut().enumerate().filter(|(_, e)| e.alive) {
        let age = tick - e.born;
        let ring = Vec2::from_angle(i as f32 * TAU / ECHOES as f32 + tick as f32 * DT * 0.9) * ECHO_RING;
        let goal = to(e.pos, foe) + ring;
        // The first moments carry it clear of its door.
        if age > 12 {
            let want = (goal * 3.0).clamp_length_max(ECHO_SPEED) + foe_vel * 0.6;
            e.vel += (want - e.vel) * (4.0 * DT);
        }
        e.pos = wrap_pos(e.pos + e.vel * DT);
        let d = to(e.pos, foe);
        let aim = d + foe_vel * (d.length() / BOLT_SPEED);
        let off = Vec2::from_angle(e.face).angle_to(aim);
        e.face += off.clamp(-6.0 * DT, 6.0 * DT);
        if !leaving && tick >= e.next_shot && d.length() < 330.0 && off.abs() < 0.12 && sw.shots < MAX_SHOTS {
            e.next_shot = tick + ECHO_REST;
            sw.shots += 1;
            fired.push((e.pos, e.face));
        }
    }
    for (p, face) in fired {
        let dir = Vec2::from_angle(face);
        fire(&mut commands, p1, slot, p + dir * 24.0, dir, dir * BOLT_SPEED, 1, 0.36);
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

const ORANGE: Look = Look { core: Vec3::new(1.0, 0.86, 0.55), mid: Vec3::new(1.0, 0.45, 0.06), edge: Vec3::new(0.9, 0.16, 0.02) };
const BLUE: Look = Look { core: Vec3::new(0.7, 0.94, 1.0), mid: Vec3::new(0.12, 0.5, 1.0), edge: Vec3::new(0.05, 0.14, 0.95) };
const LOOKS: [&Look; 2] = [&ORANGE, &BLUE];

#[derive(Default)]
struct Fx {
    pool: Pool,
    /// Per slot: whose counters these are, and the highest heard.
    heard: [(Option<Entity>, [u32; 5]); 4],
    /// Per slot and door: how it was last seen, for its closing.
    was: [[Option<Vec2>; 2]; 4],
    emit: f32,
    n: u32,
    swarm: Option<(Entity, u64)>,
    alive: Vec<bool>,
}

/// One door: its rim, its light, and the view through it. Everyone leaves by
/// the front, so the front shows: a heavier lip, an opening set back like a
/// short tunnel, and light spilling out with ripples moving away.
/// Uses the quad keys `id`..`id + 2`.
fn draw_door(stage: &mut Stage, pool: &mut Pool, id: u32, d: &Door, look: &Look, open: f32, other: Option<&Door>) {
    let at = stage.place(d.at);
    let now = stage.now();
    let size = DOOR_R * 2.0 / 0.7 * open;
    // Seen half edge-on: wide across the way through, narrow along it.
    stage.quad(pool, id, look, Quad {
        rot: d.n - FRAC_PI_2,
        size: Vec2::new(size, size * 0.62),
        seed: id as f32 * 3.1,
        p: Vec2::new(open, if other.is_some() { 1.0 } else { 0.35 }),
        ..Quad::round(at, 0.47, size, PORTAL, 1.25)
    });
    stage.quad(pool, id + 1, look, Quad::round(at, 0.27, DOOR_R * 5.0 * open, FLARE, 0.22 + 0.04 * (now * 5.0 + id as f32).sin()));
    let front = Vec2::from_angle(d.n);
    stage.quad(pool, id + 2, look, Quad {
        seed: id as f32,
        ..Quad::between(at + front * 8.0, at + front * (8.0 + 150.0 * open), 0.28, DOOR_R * 2.6 * open, SPILL, 0.55)
    });
    let view = other.map(|o| {
        let turn = o.n - d.n - PI;
        (stage.place(o.at) + Vec2::from_angle(o.n) * DOOR_R * 1.5, turn)
    });
    stage.warp.gate(at - front * 5.0 * open, DOOR_R * 0.82 * open, 0.56, d.n, view.map(|v| v.0));
}

fn draw(mut stage: Stage, mut fx: Local<Fx>, assets: Res<AssetServer>, ships: Query<(Entity, &Ship, &Sigga, &LinearVelocity)>) {
    let fx = &mut *fx;
    let state_on = stage.state.variant == UltimateVariant::Sigma && matches!(stage.state.phase, UltimatePhase::SigOpen | UltimatePhase::SigSwarm);
    if ships.is_empty() && !state_on {
        stage.sweep(&mut fx.pool);
        return;
    }
    let dt = stage.dt();
    let mut rims: Vec<(Vec2, f32, usize)> = Vec::new();
    for (e, ship, j, _) in &ships {
        let slot = ship.player_slot.min(3);
        if fx.heard[slot].0 != Some(e) {
            fx.heard[slot] = (Some(e), j.heard);
        }
        const SOUNDS: [&str; 5] = ["ultimate/sigga_bolt.wav", "ultimate/sigga_throw.wav", "ultimate/sigga_door.wav", "ultimate/sigga_through.wav", "ultimate/sigga_break.wav"];
        for k in 0..5 {
            if j.heard[k] > fx.heard[slot].1[k] {
                fx.heard[slot].1[k] = j.heard[k];
                stage.commands.spawn((AudioPlayer::<AudioSource>(assets.load(SOUNDS[k])), PlaybackSettings::DESPAWN));
            }
        }
        if let Some(s) = &j.seed {
            let at = stage.place(s.pos + s.dir * SEED_SPEED * stage.frac());
            stage.quad(&mut fx.pool, slot as u32 * 10 + 8, LOOKS[s.which], Quad::between(at + s.dir * 14.0, at - s.dir * 130.0, 0.5, 40.0, COMET, 1.1));
            stage.quad(&mut fx.pool, slot as u32 * 10 + 9, LOOKS[s.which], Quad::round(at, 0.51, 90.0, FLARE, 0.8));
        }
        for k in 0..2 {
            let now = j.doors[k].map(|d| d.at);
            if let (None, Some(at)) = (now, fx.was[slot][k]) {
                let at = stage.place(at);
                stage.burst(at, 16, 200.0, LOOKS[k], fx.n);
            }
            if let (Some(at), None) = (now, fx.was[slot][k]) {
                let at = stage.place(at);
                stage.burst(at, 26, 320.0, LOOKS[k], fx.n + 7);
                stage.warp.shock(at, 130.0, 0.35, 14.0);
                stage.light(at, LOOKS[k].mid, 420.0, 2.2, 0.25);
            }
            fx.was[slot][k] = now;
            let Some(d) = &j.doors[k] else { continue };
            // Springs open, and flickers before it goes.
            let x = (d.age / DOOR_OPEN_S).min(1.0);
            let last = ((DOOR_LIFE - d.age) / 0.5).clamp(0.0, 1.0);
            let open = (1.0 - (1.0 - x).powi(3)) * (1.0 + 0.18 * (x * PI).sin()) * last;
            draw_door(&mut stage, &mut fx.pool, (slot * 10 + k * 3) as u32, d, LOOKS[k], open.max(0.02), j.doors[1 - k].as_ref());
            rims.push((d.at, d.n, k));
        }
    }
    if state_on {
        let key = stage.state.key();
        let t = stage.t();
        let opening = stage.state.phase == UltimatePhase::SigOpen;
        if fx.swarm != key {
            fx.swarm = key;
            fx.alive.clear();
        }
        let doors = stage.state.sig.doors.clone();
        let count = doors.len().max(1);
        for (i, d) in doors.iter().enumerate() {
            let x = if opening { ((t - i as f32 * 0.05) / 0.35).clamp(0.0, 1.0) } else { ((SIG_SWARM_S - t) / 0.4).clamp(0.0, 1.0) };
            let open = (1.0 - (1.0 - x).powi(3)) * (1.0 + 0.2 * (x * PI).sin()) * 1.15;
            if open > 0.02 {
                draw_door(&mut stage, &mut fx.pool, 100 + i as u32 * 3, d, LOOKS[i % 2], open, Some(&doors[(i + 1) % count]).filter(|_| count > 1));
                rims.push((d.at, d.n, i % 2));
            }
        }
        stage.warp.grade(Vec3::new(0.95, 0.9, 1.15), 0.2, 0.32);
        if opening {
            stage.shake(0.25);
        }
        let echoes = stage.state.sig.echoes.clone();
        for (i, e) in echoes.iter().enumerate() {
            let at = stage.place(e.pos);
            let look = LOOKS[i % 2];
            if fx.alive.len() <= i {
                fx.alive.push(true);
                stage.warp.shock(at, 170.0, 0.4, 18.0);
                stage.burst(at, 22, 420.0, look, i as u32 * 31);
                stage.light(at, look.mid, 520.0, 2.6, 0.22);
                stage.commands.spawn((AudioPlayer::<AudioSource>(assets.load("ultimate/sigga_through.wav")), PlaybackSettings::DESPAWN));
            } else if fx.alive[i] && !e.alive {
                fx.alive[i] = false;
                stage.burst(at, 34, 460.0, look, i as u32 * 57 + 5);
                stage.warp.shock(at, 140.0, 0.35, 16.0);
            }
        }
    }
    // Sparks run round the rims and are drawn in.
    fx.emit += dt * 26.0 * rims.len() as f32;
    while fx.emit >= 1.0 && !rims.is_empty() {
        fx.emit -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let r = |k: u32| h01(fx.n, k);
        let (at, n, k) = rims[fx.n as usize % rims.len()];
        let a = r(1) * TAU;
        let axis = Vec2::from_angle(n - FRAC_PI_2);
        let p = Vec2::new(a.cos() * DOOR_R, a.sin() * DOOR_R * 0.62);
        let v = Vec2::new(-a.sin(), a.cos() * 0.62) * (60.0 + 90.0 * r(2)) - p * 0.7;
        let at = stage.place(at) + axis.rotate(p * (1.05 + 0.25 * r(3)));
        stage.ember(at, axis.rotate(v), Ember {
            life: 0.35 + 0.4 * r(4),
            size0: 4.0 + 5.0 * r(5),
            size1: 1.0,
            col0: rgba(LOOKS[k].mid * 1.3, 0.9),
            col1: rgba(LOOKS[k].edge, 0.0),
            damp: 0.6,
            stretch: 0.012,
            z: 0.48,
            ..default()
        });
    }
    stage.sweep(&mut fx.pool);
}

#[derive(Component)]
struct EchoSprite;

fn clear(mut commands: Commands, q: Query<Entity, With<EchoSprite>>) {
    for e in &q {
        commands.entity(e).try_despawn();
    }
}

/// The echoes themselves: the ship's own frames, tinted by their door.
#[allow(clippy::type_complexity)]
fn draw_echoes(
    stage: Stage,
    mut sprites: Local<Vec<Entity>>,
    mut commands: Commands,
    images: Res<Assets<Image>>,
    ships: Query<&ShipFrames, With<Ship>>,
    mut q: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<EchoSprite>, Without<crate::starfield::PrimaryCamera>)>,
) {
    let on = stage.state.variant == UltimateVariant::Sigma && stage.state.phase == UltimatePhase::SigSwarm;
    let frames = stage.state.player_entity.filter(|_| on).and_then(|p| ships.get(p).ok()).filter(|f| !f.frames.is_empty());
    let Some(frames) = frames else {
        for e in sprites.drain(..) {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let echoes = &stage.state.sig.echoes;
    while sprites.len() < echoes.len() {
        sprites.push(commands.spawn((EchoSprite, Sprite::default(), Transform::default(), Visibility::Hidden)).id());
    }
    let t = stage.t();
    let fade = ((SIG_SWARM_S - t) / 0.35).clamp(0.0, 1.0);
    for (i, s) in sprites.iter().enumerate() {
        let Ok((mut sprite, mut xf, mut vis)) = q.get_mut(*s) else { continue };
        let Some(e) = echoes.get(i).filter(|e| e.alive && fade > 0.0) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let n = frames.frames.len();
        let angle = e.face - FRAC_PI_2;
        let raw = (-angle / TAU * n as f32).rem_euclid(n as f32);
        let idx = raw.round() as usize % n;
        sprite.image = frames.frames[idx].clone();
        let grow = ((t - e.born as f32 * DT) / 0.22).clamp(0.05, 1.0);
        if let Some(img) = images.get(&sprite.image) {
            sprite.custom_size = Some(img.size_f32() / frames.scale * grow);
        }
        let c = LOOKS[i % 2].mid * 0.55 + Vec3::splat(0.75);
        sprite.color = Color::LinearRgba(rgba(c, 0.86 * fade));
        let at = stage.place(e.pos + e.vel * stage.frac());
        xf.translation = at.extend(0.42);
        xf.rotation = Quat::from_rotation_z(angle + idx as f32 * TAU / n as f32);
        *vis = Visibility::Visible;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn door(n: f32, host: bool) -> Door {
        let host = host.then_some(Host { e: Entity::PLACEHOLDER, off: Vec2::ZERO, ang: 0.0 });
        Door { at: Vec2::ZERO, n, host, on_ship: false, age: 1.0 }
    }

    /// Conflicting queries only panic when a system first runs.
    #[test]
    fn systems_have_no_conflicting_queries() {
        fn check<M>(s: impl IntoSystem<(), (), M>) {
            IntoSystem::into_system(s).initialize(&mut World::new());
        }
        check(work);
        check(travel);
        check(swarm);
        check(open_everywhere);
        check(draw);
        check(draw_echoes);
        check(clear);
    }

    #[test]
    fn into_a_wall_door_means_out_of_the_other() {
        // Door facing down, entered going up; the other faces right.
        let (turn, out) = passage(Vec2::Y * 300.0, &door(-FRAC_PI_2, true), &door(0.0, true));
        let v = Vec2::from_angle(turn).rotate(Vec2::Y * 300.0);
        assert!((v - out * 300.0).length() < 0.01, "{v}");
    }

    #[test]
    fn doors_fired_the_same_way_keep_the_heading() {
        for v in [Vec2::Y * 200.0, Vec2::Y * -200.0] {
            let (turn, _) = passage(v, &door(FRAC_PI_2, false), &door(FRAC_PI_2, false));
            let through = Vec2::from_angle(turn).rotate(v);
            assert!((through - Vec2::Y * 200.0).length() < 0.01, "{through}");
        }
    }
}
