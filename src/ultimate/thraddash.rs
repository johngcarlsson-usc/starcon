//! Thraddash hyper combo: Runaway Afterburner.
//!
//! The Torch opens its afterburner far past what the hull can hold (0.4 s,
//! time stopped). A 1500-long column of fire bursts out of its TAIL for
//! 2.4 s, and the ship is no longer in charge: it whips round until the tail
//! points at the nearest enemy (the beam scything across everything on the
//! way), then rides its own rocket away from it while the stern lashes from
//! side to side. Anything in the column burns, 1 crew every 3 ticks, 24 at
//! most. The lashing leaves gaps, and the farther away you are the wider
//! they get.
//!
//! Sim (rolled back): the held bearing, the phase of the lashing and the crew
//! burnt so far live in `UltimateState` (`thr_*`); everything else follows
//! from the phase tick. Render: the hyper-beam flame column out of the tail,
//! a ring of fire as it lights (`firewall`), haze, and embers left behind.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::h01;
use super::stage::{nearest_enemy, rgba, Cues, Look, Pool, Quad, Stage, FIREWALL, FLARE};
use super::warp::Kind;
use super::{UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::Ember;
use crate::ship::Ship;

pub(super) const THR_IGNITE_S: f32 = 0.4;
pub(super) const THR_BLAST_S: f32 = 2.4;
const BEAM_LEN: f32 = 1500.0;
const HALF_W: f32 = 44.0;
const HULL_R: f32 = 26.0;
const TAIL: f32 = 24.0;
const BURN_TICKS: u32 = 3;
const MAX_BURN: i32 = 24;
/// Whipping round at first, then holding on to the enemy (rad/s).
const WHIP: f32 = 7.5;
const WHIP_S: f32 = 0.45;
const HOLD: f32 = 1.3;
/// Speed the rocket settles at, and how quickly it gets there (1/s).
const SPEED: f32 = 430.0;
const PUSH: f32 = 3.0;

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick_blast.run_if(crate::netcode::role_is_authoritative).run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw.after(super::sync_ultimate_fx));
}

/// How far the stern swings off its bearing `t` seconds in.
fn lash(t: f32, phase: f32) -> f32 {
    let grow = (t / 0.6).min(1.0);
    grow * (0.24 * (t * 5.3 + phase).sin() + 0.11 * (t * 13.1 + phase * 2.3).sin())
}

#[allow(clippy::type_complexity)]
fn tick_blast(
    mut state: ResMut<UltimateState>,
    mut ships: Query<(Entity, &Ship, &Position, &mut Rotation, &mut LinearVelocity)>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Thraddash || state.phase != UltimatePhase::ThrBlast {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, pos, rot, _)) = ships.get(p1) else { return };
    let (slot, at) = (me.player_slot, pos.0);
    let nose = Vec2::new(-rot.sin, rot.cos);
    if state.phase_ticks == 0 {
        state.thr_aim = nose.to_angle();
        state.thr_lash = (crate::rng::ship_key(slot, at) % 628) as f32 * 0.01;
        state.thr_burnt = 0;
    }
    let t = state.phase_ticks as f32 * DT;
    // Nose away from the enemy: that puts the tail on it.
    if let Some(d) = nearest_enemy(ships.iter().map(|(_, s, p, ..)| (s, p, false)), slot, at) {
        let rate = if t < WHIP_S { WHIP } else { HOLD };
        state.thr_aim += Vec2::from_angle(state.thr_aim).angle_to(-d).clamp(-rate * DT, rate * DT);
    }
    let a = state.thr_aim + lash(t, state.thr_lash);
    let fwd = Vec2::from_angle(a);
    if let Ok((.., mut rot, mut vel)) = ships.get_mut(p1) {
        *rot = Rotation::radians(a - std::f32::consts::FRAC_PI_2);
        vel.0 = vel.0.lerp(fwd * SPEED, PUSH * DT);
    }
    if state.phase_ticks % BURN_TICKS != 0 {
        return;
    }
    let origin = at - fwd * TAIL;
    let mut burnt = false;
    for (e, s, p, ..) in &ships {
        if e == p1 || !crate::ship::hostile(s.player_slot, slot) {
            continue;
        }
        let d = crate::physics::min_image(p.0 - origin);
        let along = -d.dot(fwd);
        if !(-HULL_R..BEAM_LEN).contains(&along) || d.perp_dot(fwd).abs() > HALF_W + HULL_R {
            continue;
        }
        if state.thr_burnt >= MAX_BURN {
            continue;
        }
        burnt = true;
        let dmg = shields.get(e).map_or(1.0, |s| s.damage_factor).round() as i32;
        if let Ok(mut c) = crews.get_mut(e) {
            c.current = (c.current - dmg.max(0)).max(0);
        }
    }
    state.thr_burnt += burnt as i32;
}

const FIRE: Look = Look {
    core: Vec3::new(1.0, 0.9, 0.6),
    mid: Vec3::new(1.0, 0.45, 0.08),
    edge: Vec3::new(0.9, 0.12, 0.02),
};

#[derive(Default)]
struct Fx {
    pool: Pool,
    cues: Cues,
    emit: f32,
    n: u32,
}

fn draw(mut stage: Stage, mut fx: Local<Fx>, ships: Query<(Entity, &Ship, &Position, &Rotation)>) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let on = stage.state.variant == UltimateVariant::Thraddash && matches!(phase, UltimatePhase::ThrIgnite | UltimatePhase::ThrBlast);
    let me = stage.state.player_entity.filter(|_| on).and_then(|p| ships.get(p).ok());
    let (Some(key), Some((_, ship, pos, rot))) = (stage.state.key(), me) else {
        stage.sweep(&mut fx.pool);
        return;
    };
    let (t, now, dt) = (stage.t(), stage.now(), stage.dt());
    let back = Vec2::new(rot.sin, -rot.cos);
    let tail = stage.place(pos.0) + back * TAIL;
    if phase == UltimatePhase::ThrIgnite {
        // Heat pours into the nozzle.
        let k = (t / THR_IGNITE_S).clamp(0.0, 1.0);
        stage.quad(&mut fx.pool, 0, &FIRE, Quad::round(tail, 0.52, 50.0 + 170.0 * k * k, FLARE, 0.6 + 1.5 * k));
        stage.warp.lens(Kind::Haze, tail, 120.0, 4.0 * k, 0.0);
        stage.shake(0.35 * k);
        stage.sweep(&mut fx.pool);
        return;
    }
    if fx.cues.first(key, 1) {
        stage.warp.shock(tail, 420.0, 0.6, 36.0);
        stage.burst(tail, 110, 760.0, &FIRE, 3);
        stage.light(tail, FIRE.core, 700.0, 3.2, 0.3);
        stage.shake(0.9);
    }
    // Full power at once, a stutter now and then, choking out at the end.
    let end = ((THR_BLAST_S - t) / 0.35).clamp(0.0, 1.0);
    let choke = 1.0 - 0.3 * ((now * 23.0).sin() * (now * 9.1).sin()).max(0.0);
    let power = (t / 0.07).min(1.0) * end * choke;
    let len = BEAM_LEN * (t / 0.12).min(1.0) * (0.35 + 0.65 * end);
    let tip = tail + back * len;
    let width = HALF_W * 2.0 / 0.42 * (0.55 + 0.45 * end) * (1.0 + 0.10 * (now * 31.0).sin());
    stage.quad(&mut fx.pool, 1, &FIRE, Quad {
        seed: 3.0,
        p: Vec2::new((-t * 8.0).exp(), 0.42),
        ..Quad::between(tail - back * 8.0, tip, 0.46, width, 0.0, 1.35 * power)
    });
    stage.quad(&mut fx.pool, 0, &FIRE, Quad::round(tail, 0.52, 210.0 * (0.8 + 0.2 * choke), FLARE, 1.9 * power));
    // The ring of fire it lights with.
    let k = t / 0.55;
    if k < 1.0 {
        let r = 30.0 + 330.0 * (1.0 - (1.0 - k).powi(3));
        let half = r + 150.0;
        stage.quad(&mut fx.pool, 2, &FIRE, Quad {
            p: Vec2::new(r / half, 1.0),
            lag: Some(Vec2::new(0.0, 34.0 * (1.0 - 0.6 * k) / half)),
            ..Quad::round(tail, 0.45, half * 2.0, FIREWALL, 1.1 * (1.0 - k))
        });
    }
    for i in 0..4 {
        stage.warp.lens(Kind::Haze, tail + back * (90.0 + 230.0 * i as f32), 150.0, 3.4 * power, 0.0);
    }
    stage.warp.grade(Vec3::new(1.3, 0.8, 0.55), 0.3 * power, 0.35 * power);
    stage.shake(0.42 * power);
    // Whoever the column is on lights up.
    let fwd = -back;
    for (e, s, p, _) in &ships {
        let d = crate::physics::min_image(p.0 - pos.0) + fwd * TAIL;
        let along = -d.dot(fwd);
        if s.player_slot != ship.player_slot
            && crate::ship::hostile(s.player_slot, ship.player_slot)
            && (0.0..len).contains(&along)
            && d.perp_dot(fwd).abs() < HALF_W + HULL_R
        {
            let at = stage.place(p.0);
            stage.quad(&mut fx.pool, 100 + e.index_u32(), &FIRE, Quad::round(at, 0.6, 150.0 + 30.0 * (now * 40.0).sin(), FLARE, 1.1 * power));
        }
    }
    // Burning gouts thrown off the column, left hanging where it lashed.
    fx.emit += dt * 190.0 * power;
    while fx.emit >= 1.0 {
        fx.emit -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let r = |k: u32| h01(fx.n, k);
        let side = back.perp() * (r(1) - 0.5) * 2.0;
        let c = if r(2) < 0.3 { FIRE.core } else { FIRE.mid } * (0.6 + 0.6 * r(3));
        let big = r(4) < 0.35;
        stage.ember(tail + back * len * r(5) * 0.92 + side * HALF_W, back * (150.0 + 450.0 * r(6)) + side * (60.0 + 160.0 * r(7)), Ember {
            life: 0.35 + 0.65 * r(8),
            size0: if big { 30.0 + 22.0 * r(9) } else { 6.0 + 7.0 * r(9) },
            size1: 2.0,
            col0: rgba(c * if big { 0.55 } else { 1.4 }, if big { 0.5 } else { 1.0 }),
            col1: rgba(FIRE.edge * 0.7, 0.0),
            damp: 1.8,
            stretch: if big { 0.0 } else { 0.014 },
            z: 0.44,
            ..default()
        });
    }
    stage.sweep(&mut fx.pool);
}
