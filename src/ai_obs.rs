//! Observation vector for learned pilots, shared by the training
//! environment (`train_env`) and the in-game trained AI (`ai_policy`).
//! Layout documented in docs/AI_TRAINING.md. Any change here changes
//! what every exported policy sees, so keep it in step with training.

use avian2d::prelude::{AngularVelocity, CollisionLayers, LinearVelocity, Position, Rotation};
use bevy::prelude::*;

use crate::ship::{Battery, Crew, Projectile, Ship, ShipClass};

/// Hostile projectiles reported per observation (nearest first).
pub const K_PROJ: usize = 8;
/// Floats per projectile slot: rel pos (2), rel vel (2), present, damage.
const PROJ_F: usize = 6;
/// Length of the observation vector (the last two entries are the own
/// and enemy ship class indices into `ALL_CLASSES`, for an embedding).
pub const OBS_DIM: usize = 30 + K_PROJ * PROJ_F + 2;
/// World-unit scale for positions and velocities in the observation.
const POS_SCALE: f32 = 1000.0;
const VEL_SCALE: f32 = 1000.0;
/// Reference crew/battery for the absolute (unnormalised) features.
const REF_POOL: f32 = 42.0;
/// Episode cap the training environment uses by default (300 s); the
/// observation's time fraction is `tick / max_ticks`.
pub const TRAIN_MAX_TICKS: u64 = 64 * 300;

#[derive(Clone, Copy)]
pub struct ShipSnap {
    pub entity: Entity,
    pub class: ShipClass,
    pub pos: Vec2,
    pub vel: Vec2,
    pub sin: f32,
    pub cos: f32,
    pub angvel: f32,
    pub crew: i32,
    pub crew_max: i32,
    pub batt: i32,
    pub batt_max: i32,
}

/// The ship of each slot (lowest entity id if a slot has several).
pub fn ships(world: &mut World) -> [Option<ShipSnap>; 4] {
    let mut out: [Option<ShipSnap>; 4] = [None; 4];
    let mut q = world.query::<(
        Entity,
        &Ship,
        &ShipClass,
        &Position,
        &Rotation,
        &LinearVelocity,
        &AngularVelocity,
        &Crew,
        &Battery,
    )>();
    for (e, ship, class, p, r, v, w, c, b) in q.iter(world) {
        let s = ship.player_slot;
        if s >= 4 || out[s].is_some_and(|o| o.entity < e) {
            continue;
        }
        out[s] = Some(ShipSnap {
            entity: e,
            class: *class,
            pos: p.0,
            vel: v.0,
            sin: r.sin,
            cos: r.cos,
            angvel: w.0,
            crew: c.current.max(0),
            crew_max: c.max.max(1),
            batt: b.current.max(0),
            batt_max: b.max.max(1),
        });
    }
    out
}

/// Observation for `slot` against the ship of slot `enemy` (layout in docs/AI_TRAINING.md).
/// Directions are in the ship's own frame: +y = nose, +x = starboard.
/// `time_frac` is the episode time fraction (tick / max_ticks) and
/// `classes` the own and enemy ship classes (embedding indices).
pub fn observe(world: &mut World, slot: usize, enemy: Option<usize>, time_frac: f32, classes: [ShipClass; 2]) -> Vec<f32> {
    let snap = ships(world);
    let mut o = Vec::with_capacity(OBS_DIM);
    let me = snap[slot];
    let en = enemy.and_then(|e| snap[e]);
    // Body frame of our ship (or world frame if we're dead).
    let (sin, cos) = me.map_or((0.0, 1.0), |m| (m.sin, m.cos));
    let fwd = Vec2::new(-sin, cos);
    let right = Vec2::new(cos, sin);
    let body = |v: Vec2| Vec2::new(v.dot(right), v.dot(fwd));
    let my_pos = me.map_or(Vec2::ZERO, |m| m.pos);
    let my_vel = me.map_or(Vec2::ZERO, |m| m.vel);

    // 0..5: own heading (world), angular velocity, velocity (body).
    o.extend([sin, cos, me.map_or(0.0, |m| m.angvel) / 5.0]);
    let v = body(my_vel) / VEL_SCALE;
    o.extend([v.x, v.y]);
    // 5..15: enemy relative state.
    match en {
        Some(e) => {
            let d = crate::physics::min_image(e.pos - my_pos);
            let dist = d.length();
            let rp = body(d) / POS_SCALE;
            let rv = body(e.vel - my_vel) / VEL_SCALE;
            let dir = if dist > 1e-3 { body(d) / dist } else { Vec2::ZERO };
            // Enemy heading relative to ours.
            let rel_sin = e.sin * cos - e.cos * sin;
            let rel_cos = e.cos * cos + e.sin * sin;
            o.extend([rp.x, rp.y, dist / POS_SCALE, rv.x, rv.y, rel_sin, rel_cos, e.angvel / 5.0, dir.x, dir.y]);
        }
        None => o.extend([0.0; 10]),
    }
    // 15..24: pools (fraction of max, and absolute / 42), enemy alive.
    for s in [me, en] {
        match s {
            Some(s) => o.extend([
                s.crew as f32 / s.crew_max as f32,
                s.crew as f32 / REF_POOL,
                s.batt as f32 / s.batt_max as f32,
                s.batt_max as f32 / REF_POOL,
            ]),
            None => o.extend([0.0; 4]),
        }
    }
    o.push(if en.is_some() { 1.0 } else { 0.0 });
    // 24..27: planet relative position (body) and distance (the nearest
    // one, so the pick doesn't depend on query order).
    let mut pq = world.query_filtered::<&Position, With<crate::ship::Planet>>();
    let planet = pq
        .iter(world)
        .map(|p| crate::physics::min_image(p.0 - my_pos))
        .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
    match planet {
        Some(d) => {
            let rp = body(d) / POS_SCALE;
            o.extend([rp.x, rp.y, d.length() / POS_SCALE]);
        }
        None => o.extend([0.0, 0.0, 10.0]),
    }
    // 27..30: episode time fraction, own speed, enemy speed.
    o.push(time_frac);
    o.push(my_vel.length() / VEL_SCALE);
    o.push(en.map_or(0.0, |e| e.vel.length()) / VEL_SCALE);
    // 30..30+K*6: nearest hostile projectiles (any projectile not on our
    // slot's projectile collision layer).
    let own_bit = 1u32 << (5 + slot.min(3));
    let mut shots: Vec<(f32, Entity, [f32; PROJ_F])> = Vec::new();
    let mut q = world.query::<(Entity, &Projectile, &Position, Option<&LinearVelocity>, Option<&CollisionLayers>)>();
    for (pe, proj, p, v, layers) in q.iter(world) {
        if layers.is_some_and(|l| l.memberships.0 & own_bit != 0) {
            continue;
        }
        if me.is_some_and(|m| m.entity == proj.owner) {
            continue;
        }
        let d = crate::physics::min_image(p.0 - my_pos);
        let rp = body(d) / POS_SCALE;
        let rv = body(v.map_or(Vec2::ZERO, |v| v.0) - my_vel) / VEL_SCALE;
        shots.push((d.length_squared(), pe, [rp.x, rp.y, rv.x, rv.y, 1.0, proj.damage as f32 / 10.0]));
    }
    // Ties broken by entity so the order never depends on query order.
    shots.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
    for i in 0..K_PROJ {
        match shots.get(i) {
            Some((_, _, f)) => o.extend(f),
            None => o.extend([0.0; PROJ_F]),
        }
    }
    // Class indices (for an embedding on the Python side).
    o.push(crate::ship::class_to_index(classes[0]) as f32);
    o.push(crate::ship::class_to_index(classes[1]) as f32);
    debug_assert_eq!(o.len(), OBS_DIM);
    o
}
