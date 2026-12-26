//! Thraddash hyper combo: Runaway Afterburner.
//!
//! The Torch's own afterburner, opened far past what the hull can hold. It
//! lights with a ring of fire (0.4 s, time stopped), then burns flat out for
//! 3 s: the ship hurtles forward, steered by its pilot as ever, and a long
//! plume roars out of the tail (about 600, 1 crew every 3 ticks). Like the
//! normal special it leaves fireballs that hang in space, but big ones,
//! thrown far back (2 crew each, gone on contact). They all gutter out in
//! the last 0.9 s. 30 crew at most in all.
//!
//! Counterplay: it burns only behind the ship. Stay off its tail and don't
//! fly through the trail.
//!
//! Sim (rolled back): `UltimateState::thr`. Render: the plume and the
//! fireballs are ragged flame (`gout` in `hyper_beam.wgsl`), with shock
//! diamonds down the plume.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::h01;
use super::stage::{rgba, Cues, Look, Pool, Quad, Stage, FIREBALL, FIREWALL, FLARE, GOUT};
use super::warp::Kind;
use super::{UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::Ember;
use crate::ship::Ship;

pub(super) const THR_IGNITE_S: f32 = 0.4;
const BURN_S: f32 = 3.0;
const GUTTER_S: f32 = 0.9;
pub(super) const THR_BLAST_S: f32 = BURN_S + GUTTER_S;
const HULL_R: f32 = 26.0;
const TAIL: f32 = 24.0;
/// Rocket push, the speed it tops out at, and how fast the pilot can turn.
const PUSH: f32 = 3000.0;
const TOP_SPEED: f32 = 760.0;
const TURN: f32 = 3.4;
/// The plume, and its half-width at the nozzle and per unit of length.
const REACH: f32 = 600.0;
const PLUME_W: f32 = 22.0;
const PLUME_SPREAD: f32 = 0.2;
const PLUME_TICKS: u32 = 3;
/// Fireballs: one every so many ticks, thrown back this fast.
const FLAME_TICKS: u32 = 4;
const FLAME_SPEED: f32 = 860.0;
const FLAME_DRAG: f32 = 2.1;
const FLAME_R: f32 = 40.0;
const FLAME_DAMAGE: i32 = 2;
const MAX_BURN: i32 = 30;

/// A fireball left hanging behind the ship.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flame {
    pub pos: Vec2,
    pub vel: Vec2,
    pub id: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Torch {
    pub burnt: i32,
    pub flames: Vec<Flame>,
    pub thrown: u32,
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick_blast
            .after(crate::input::SlotInputProducerSet)
            .after(super::SignalFilter)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw.after(super::sync_ultimate_fx));
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

#[allow(clippy::type_complexity)]
fn tick_blast(
    mut state: ResMut<UltimateState>,
    inputs: Res<crate::input::SlotInputs>,
    mut ships: Query<(Entity, &Ship, &Position, &mut Rotation, &mut LinearVelocity)>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Thraddash || state.phase != UltimatePhase::ThrBlast {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let tick = state.phase_ticks;
    let burning = tick < (BURN_S / DT) as u32;
    let Ok((_, me, pos, mut rot, mut vel)) = ships.get_mut(p1) else { return };
    let (slot, at) = (me.player_slot, pos.0);
    let fwd = super::steered(&inputs, slot, Vec2::new(-rot.sin, rot.cos), TURN);
    *rot = Rotation::from_sin_cos(-fwd.x, fwd.y);
    if burning {
        vel.0 = (vel.0 + fwd * PUSH * DT).clamp_length_max(TOP_SPEED);
    } else {
        vel.0 *= 1.0 - 0.9 * DT;
    }
    let origin = at - fwd * TAIL;
    let t = &mut state.thr;
    if tick == 0 {
        *t = Torch::default();
    }
    if burning && tick % FLAME_TICKS == 0 {
        t.thrown += 1;
        // Alternate short and long throws, a little to either side.
        let n = t.thrown;
        let back = Vec2::from_angle(0.11 * (n as f32 * 2.4).sin()).rotate(-fwd);
        let speed = FLAME_SPEED * [1.0, 0.45, 0.8, 0.25][n as usize % 4];
        t.flames.push(Flame { pos: wrap_pos(origin), vel: back * speed, id: n });
    }
    for f in &mut t.flames {
        f.pos = wrap_pos(f.pos + f.vel * DT);
        f.vel *= 1.0 - FLAME_DRAG * DT;
    }
    let mut foes: Vec<(usize, Entity, Vec2)> = ships
        .iter()
        .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
        .map(|(e, s, p, ..)| (s.player_slot, e, p.0))
        .collect();
    foes.sort_by_key(|f| (f.0, crate::rng::pos_key(f.2)));
    for (_, e, p) in foes {
        let mut hits = 0;
        let d = crate::physics::min_image(p - origin);
        let along = -d.dot(fwd);
        if burning
            && tick % PLUME_TICKS == 0
            && along > -HULL_R
            && along < REACH + HULL_R
            && d.perp_dot(fwd).abs() < along.max(0.0) * PLUME_SPREAD + PLUME_W + HULL_R
        {
            hits += 1;
        }
        t.flames.retain(|f| {
            let hit = crate::physics::min_image(f.pos - p).length() < FLAME_R + HULL_R;
            hits += hit as i32 * FLAME_DAMAGE;
            !hit
        });
        let hits = hits.min(MAX_BURN - t.burnt);
        if hits <= 0 {
            continue;
        }
        t.burnt += hits;
        let factor = shields.get(e).map_or(1.0, |s| s.damage_factor).round() as i32;
        if let Ok(mut c) = crews.get_mut(e) {
            c.current = (c.current - hits * factor.max(0)).max(0);
        }
    }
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

fn draw(mut stage: Stage, mut fx: Local<Fx>, assets: Res<AssetServer>, ships: Query<(&Position, &Rotation, &LinearVelocity), With<Ship>>) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let on = stage.state.variant == UltimateVariant::Thraddash && matches!(phase, UltimatePhase::ThrIgnite | UltimatePhase::ThrBlast);
    let me = stage.state.player_entity.filter(|_| on).and_then(|p| ships.get(p).ok());
    let (Some(key), Some((pos, rot, vel))) = (stage.state.key(), me) else {
        stage.sweep(&mut fx.pool);
        return;
    };
    let (t, now, dt) = (stage.t(), stage.now(), stage.dt());
    let back = Vec2::new(rot.sin, -rot.cos);
    let tail = stage.place(pos.0 + back * TAIL);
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
        stage.warp.shock(tail, 460.0, 0.6, 38.0);
        stage.light(tail, FIRE.core, 800.0, 3.4, 0.3);
        stage.shake(1.0);
    }
    // The ring of fire it lights with.
    let k = t / 0.5;
    if k < 1.0 {
        let r = 30.0 + 250.0 * (1.0 - (1.0 - k).powi(3));
        let half = r + 150.0;
        stage.quad(&mut fx.pool, 2, &FIRE, Quad {
            p: Vec2::new(r / half, 1.0),
            lag: Some(Vec2::new(0.0, 34.0 * (1.0 - 0.6 * k) / half)),
            ..Quad::round(tail, 0.45, half * 2.0, FIREWALL, 1.0 - k)
        });
    }
    // The plume: a broad ragged flame with a hot spear inside it.
    let front = 1.0 - (1.0 - (t / 0.22).min(1.0)).powi(2);
    let over = ((t - BURN_S) / 0.4).clamp(0.0, 1.0);
    let on = 1.0 - over;
    if over < 1.0 {
        let long = REACH * 1.25 * (1.0 + 0.04 * (now * 31.0).sin());
        for (id, len, width, bright, seed) in [(3, long, 0.62, 1.0, 3.0), (4, long * 0.72, 0.30, 1.25, 17.0)] {
            stage.quad(&mut fx.pool, id, &FIRE, Quad {
                seed,
                p: Vec2::new(front, over),
                ..Quad::between(tail, tail + back * len, 0.46 + 0.01 * id as f32, len * width, GOUT, bright)
            });
        }
        // Shock diamonds.
        for i in 0..5u32 {
            let along = 46.0 + 62.0 * i as f32 + 5.0 * (now * 40.0 + i as f32).sin();
            let size = (74.0 - 9.0 * i as f32) * (1.0 + 0.12 * (now * 53.0 + i as f32 * 2.0).sin());
            stage.quad(&mut fx.pool, 10 + i, &FIRE, Quad::round(tail + back * along, 0.53, size, FLARE, (1.0 - 0.14 * i as f32) * on * front));
        }
        stage.quad(&mut fx.pool, 0, &FIRE, Quad::round(tail, 0.52, 140.0 + 24.0 * (now * 47.0).sin(), FLARE, 1.4 * on));
        stage.warp.lens(Kind::Haze, tail + back * long * 0.45, long * 0.45, 4.0 * on, 0.0);
        stage.shake(0.22 * on);
        stage.light(tail + back * 60.0, FIRE.mid, 520.0, 1.6 * on, 0.05);
    }
    // The special's own roar, over and over.
    if t < BURN_S && fx.cues.first(key, 100 + (t / 0.28) as u32) {
        stage.commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/thrto/sounds/wave_b01.wav")), PlaybackSettings::DESPAWN));
    }
    stage.warp.grade(Vec3::new(1.3, 0.8, 0.55), 0.24, 0.3);
    // The fireballs, blown back and then hanging there.
    let left = ((THR_BLAST_S - t) / GUTTER_S).clamp(0.0, 1.0);
    let frac = stage.frac();
    let flames = stage.state.thr.flames.clone();
    for f in &flames {
        let id = f.id;
        let size = (62.0 + 26.0 * h01(id, 3)) * (0.55 + 0.45 * left) * (1.0 + 0.1 * (now * 17.0 + id as f32).sin());
        let lean = Vec2::from_angle(h01(id, 4) * 6.283 + 0.6 * (now * 5.0 + id as f32).sin()) * 60.0;
        let dir = (f.vel + lean).normalize_or(Vec2::Y);
        let len = size * 1.5 + f.vel.length() * 0.12;
        let at = stage.place(f.pos + f.vel * frac);
        stage.quad(&mut fx.pool, 100 + id, &FIRE, Quad {
            seed: id as f32 * 3.7 % 37.0,
            p: Vec2::new(1.0, 0.85 * (1.0 - left)),
            // A little longer along its flight while it is fast.
            ..Quad::between(at - dir * len, at + dir * len, 0.45, size * 2.7, FIREBALL, 1.0)
        });
        stage.quad(&mut fx.pool, 400 + id, &FIRE, Quad::round(at, 0.44, size * 1.9, FLARE, 0.3 * left));
    }
    // Sparks out of the nozzle, fire licking off the fireballs.
    fx.emit += dt * (110.0 * on + 2.0 * flames.len() as f32);
    while fx.emit >= 1.0 {
        fx.emit -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let r = |k: u32| h01(fx.n, k);
        let spark = flames.is_empty() || r(9) < on * 110.0 / (110.0 * on + 2.0 * flames.len() as f32);
        let (at, v) = if spark {
            (tail, Vec2::from_angle((r(1) - 0.5) * 0.7).rotate(back) * (350.0 + 900.0 * r(2)) + vel.0 * 0.3)
        } else {
            let f = &flames[fx.n as usize % flames.len()];
            (stage.place(f.pos) + Vec2::from_angle(r(1) * 6.283) * 18.0, Vec2::from_angle(r(2) * 6.283) * (20.0 + 70.0 * r(4)))
        };
        let c = if spark && r(3) < 0.4 { FIRE.core } else { FIRE.mid } * (0.7 + 0.8 * r(7));
        stage.ember(at, v, Ember {
            life: 0.3 + 0.5 * r(5),
            size0: if spark { 4.0 + 7.0 * r(6) } else { 9.0 + 14.0 * r(6) },
            size1: 1.5,
            col0: rgba(c, 0.8),
            col1: rgba(FIRE.edge * 0.6, 0.0),
            damp: 1.6,
            stretch: if spark { 0.016 } else { 0.0 },
            z: if spark { 0.62 } else { 0.44 },
            ..default()
        });
    }
    stage.sweep(&mut fx.pool);
}
