//! Thraddash hyper combo: Runaway Afterburner.
//!
//! The Torch opens its afterburner far past what the hull can hold (0.4 s,
//! time stopped), and for 3.8 s it coughs: blasts of random length and
//! strength with random gaps between them. Each one throws a short ragged
//! cone of fire out of the tail (up to 520 long, 1 crew every 2 ticks),
//! spatters burning fuel that hangs in space behind it (1 crew a splat), and
//! kicks the ship off on a new heading. The pilot has no say in it. It is
//! only just not blind: far from the enemy the nose drifts toward it, close
//! by the tail does, so the ship careers past it again and again. 24 crew
//! at most in all.
//!
//! Counterplay: the cones are short and the coughs have gaps. Get away from
//! it, and don't fly through the splatter.
//!
//! Sim (rolled back): `UltimateState::thr` holds all of it; the coughs are
//! keyed random draws. Render: each cough is a gout of flame (`gout` in
//! `hyper_beam.wgsl`) that stays where it was blown, plus splats and embers.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::h01;
use super::stage::{rgba, Cues, Look, Pool, Quad, Stage, FIREWALL, FLARE, GOUT};
use super::warp::Kind;
use super::{UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::Ember;
use crate::ship::Ship;

pub(super) const THR_IGNITE_S: f32 = 0.4;
pub(super) const THR_BLAST_S: f32 = 3.8;
/// No new cough this close to the end.
const LAST_COUGH_S: f32 = 0.35;
const REACH: f32 = 520.0;
/// Half-angle of the cone (rad).
const CONE: f32 = 0.52;
const HULL_R: f32 = 26.0;
const TAIL: f32 = 24.0;
const BURN_TICKS: u32 = 2;
const MAX_BURN: i32 = 24;
/// Rocket push at full strength, and the speed it tops out at.
const PUSH: f32 = 2900.0;
const TOP_SPEED: f32 = 640.0;
/// How hard the ship is pulled back toward the enemy's neighbourhood.
const GUIDE: f32 = 60.0;
const NEAR: f32 = 440.0;
/// How far ahead of a moving enemy it drifts (s).
const LEAD_S: f32 = 0.6;
const MAX_SPIN: f32 = 9.0;
const MAX_SPLATS: usize = 44;
const SPLAT_R: f32 = 30.0;

/// A blob of burning fuel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Splat {
    pub pos: Vec2,
    pub vel: Vec2,
    pub life: f32,
    pub id: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Runaway {
    pub firing: bool,
    /// Strength of this cough, and the tick it (or this gap) ends.
    pub power: f32,
    pub until: u32,
    pub coughs: u32,
    pub heading: f32,
    pub spin: f32,
    pub burnt: i32,
    pub splats: Vec<Splat>,
    pub thrown: u32,
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick_blast.run_if(crate::netcode::role_is_authoritative).run_if(in_state(crate::AppState::InMatch)),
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
    rand: crate::rng::SimRand,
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
    let nose = Vec2::new(-rot.sin, rot.cos).to_angle();
    let tick = state.phase_ticks;
    let left = THR_BLAST_S - state.phase_timer_s;
    let mut rng = rand.keyed(crate::rng::salt("thr_cough"), crate::rng::ship_key(slot, at) ^ tick as u64);
    let r = &mut state.thr;
    if tick == 0 {
        *r = Runaway { heading: nose, ..default() };
    }
    if tick >= r.until {
        r.firing = !r.firing && left > LAST_COUGH_S;
        if r.firing {
            // The first is always a big one.
            r.power = if r.coughs == 0 { 1.0 } else { 0.55 + 0.45 * rng.f32() };
            r.until = tick + 9 + (rng.f32() * 16.0) as u32;
            r.coughs += 1;
            let kick = 2.5 + 5.0 * rng.f32();
            r.spin += if rng.f32() < 0.5 { -kick } else { kick };
        } else {
            r.until = tick + 3 + (rng.f32() * 8.0) as u32;
        }
    }
    let prey = ships
        .iter()
        .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
        .map(|(_, s, p, _, v)| (crate::physics::min_image(p.0 - at), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), v.0))
        .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    if let Some((d, _, _, v)) = prey {
        let d = d + v * LEAD_S;
        let want = if d.length() > NEAR { d } else { -d };
        r.spin += Vec2::from_angle(r.heading).angle_to(want).clamp(-1.4, 1.4) * GUIDE * DT;
    }
    r.spin = (r.spin * (1.0 - 2.6 * DT)).clamp(-MAX_SPIN, MAX_SPIN);
    r.heading += r.spin * DT;
    let fwd = Vec2::from_angle(r.heading);
    let mut flying = Vec2::ZERO;
    if let Ok((.., mut rot, mut vel)) = ships.get_mut(p1) {
        *rot = Rotation::radians(r.heading - std::f32::consts::FRAC_PI_2);
        if r.firing {
            vel.0 = (vel.0 + fwd * PUSH * r.power * DT).clamp_length_max(TOP_SPEED);
        }
        flying = vel.0;
    }
    let origin = at - fwd * TAIL;
    if r.firing && tick % 2 == 0 && r.splats.len() < MAX_SPLATS {
        let dir = Vec2::from_angle(rng.signed_unit() * (CONE + 0.12)).rotate(-fwd);
        r.thrown += 1;
        r.splats.push(Splat {
            pos: wrap_pos(origin),
            vel: dir * (260.0 + 560.0 * rng.f32()) * r.power + flying * 0.3,
            life: 1.0 + 1.1 * rng.f32(),
            id: r.thrown,
        });
    }
    for s in &mut r.splats {
        s.pos = wrap_pos(s.pos + s.vel * DT);
        s.vel *= 1.0 - 2.4 * DT;
        s.life -= DT;
    }
    r.splats.retain(|s| s.life > 0.0);
    let mut foes: Vec<(usize, Entity, Vec2)> = ships
        .iter()
        .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
        .map(|(e, s, p, ..)| (s.player_slot, e, p.0))
        .collect();
    foes.sort_by_key(|f| (f.0, crate::rng::pos_key(f.2)));
    let reach = REACH * r.power;
    for (_, e, p) in foes {
        let mut hits = 0;
        let d = crate::physics::min_image(p - origin);
        let along = -d.dot(fwd);
        if r.firing
            && tick % BURN_TICKS == 0
            && along > -HULL_R
            && d.length() < reach + HULL_R
            && d.perp_dot(fwd).abs() < along.max(0.0) * CONE.tan() + HULL_R + 8.0
        {
            hits += 1;
        }
        r.splats.retain(|s| {
            let hit = crate::physics::min_image(s.pos - p).length() < SPLAT_R + HULL_R;
            hits += hit as i32;
            !hit
        });
        let hits = hits.min(MAX_BURN - r.burnt);
        if hits <= 0 {
            continue;
        }
        r.burnt += hits;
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

/// A cough on screen: it follows the tail while it lasts, then hangs where
/// it was blown and burns out.
struct Gout {
    cough: u32,
    tail: Vec2,
    back: Vec2,
    reach: f32,
    age: f32,
    over: f32,
}

#[derive(Default)]
struct Fx {
    pool: Pool,
    cues: Cues,
    gouts: Vec<Gout>,
    emit: f32,
    n: u32,
}

const GOUT_FADE_S: f32 = 0.42;

fn draw(mut stage: Stage, mut fx: Local<Fx>, assets: Res<AssetServer>, ships: Query<(&Position, &Rotation), With<Ship>>) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let on = stage.state.variant == UltimateVariant::Thraddash && matches!(phase, UltimatePhase::ThrIgnite | UltimatePhase::ThrBlast);
    let me = stage.state.player_entity.filter(|_| on).and_then(|p| ships.get(p).ok());
    let (Some(key), Some((pos, rot))) = (stage.state.key(), me) else {
        fx.gouts.clear();
        stage.sweep(&mut fx.pool);
        return;
    };
    let (t, now, dt) = (stage.t(), stage.now(), stage.dt());
    let back = Vec2::new(rot.sin, -rot.cos);
    let tail_sim = pos.0 + back * TAIL;
    let tail = stage.place(tail_sim);
    if phase == UltimatePhase::ThrIgnite {
        // Heat pours into the nozzle.
        let k = (t / THR_IGNITE_S).clamp(0.0, 1.0);
        fx.gouts.clear();
        stage.quad(&mut fx.pool, 0, &FIRE, Quad::round(tail, 0.52, 50.0 + 170.0 * k * k, FLARE, 0.6 + 1.5 * k));
        stage.warp.lens(Kind::Haze, tail, 120.0, 4.0 * k, 0.0);
        stage.shake(0.35 * k);
        stage.sweep(&mut fx.pool);
        return;
    }
    let (firing, power, cough) = (stage.state.thr.firing, stage.state.thr.power, stage.state.thr.coughs);
    if fx.cues.first(key, 1) {
        stage.warp.shock(tail, 420.0, 0.6, 36.0);
        stage.light(tail, FIRE.core, 700.0, 3.2, 0.3);
        stage.shake(0.9);
    }
    // The ring of fire it lights with.
    let k = t / 0.5;
    if k < 1.0 {
        let r = 30.0 + 250.0 * (1.0 - (1.0 - k).powi(3));
        let half = r + 150.0;
        stage.quad(&mut fx.pool, 2, &FIRE, Quad {
            p: Vec2::new(r / half, 1.0),
            lag: Some(Vec2::new(0.0, 34.0 * (1.0 - 0.6 * k) / half)),
            ..Quad::round(tail, 0.45, half * 2.0, FIREWALL, 1.0 * (1.0 - k))
        });
    }
    // A new cough.
    if firing && fx.cues.first(key, 100 + cough) {
        fx.gouts.push(Gout { cough, tail: tail_sim, back, reach: REACH * power, age: 0.0, over: 0.0 });
        stage.commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/thrto/sounds/wave_b01.wav")), PlaybackSettings::DESPAWN));
        stage.warp.shock(tail, 240.0 * power, 0.4, 24.0 * power);
        stage.light(tail, FIRE.mid, 460.0 * power, 2.4 * power, 0.14);
        stage.shake(0.75 * power);
        for i in 0..(46.0 * power) as u32 {
            let r = |k: u32| h01(cough * 131 + i, k);
            let dir = Vec2::from_angle((r(1) - 0.5) * 2.5 * CONE).rotate(back);
            let c = if r(2) < 0.35 { FIRE.core } else { FIRE.mid } * 1.5;
            stage.ember(tail, dir * (250.0 + 850.0 * r(3)) * power, Ember {
                life: 0.3 + 0.7 * r(4),
                size0: 5.0 + 9.0 * r(5),
                size1: 1.0,
                col0: rgba(c, 1.0),
                col1: rgba(FIRE.edge, 0.0),
                damp: 2.0,
                stretch: 0.016,
                z: 0.62,
                ..default()
            });
        }
    }
    let mut gouts = std::mem::take(&mut fx.gouts);
    gouts.retain_mut(|g| {
        g.age += dt;
        if firing && g.cough == cough {
            (g.tail, g.back) = (tail_sim, back);
        } else {
            g.over += dt / GOUT_FADE_S;
            g.tail += g.back * 110.0 * dt;
        }
        g.over < 1.0
    });
    for g in &gouts {
        let from = stage.place(g.tail);
        let long = g.reach * 1.25;
        let front = 1.0 - (1.0 - (g.age / 0.16).min(1.0)).powi(2);
        stage.quad(&mut fx.pool, 10 + g.cough % 12, &FIRE, Quad {
            seed: g.cough as f32 * 7.3 % 41.0,
            p: Vec2::new(front, g.over),
            ..Quad::between(from, from + g.back * long, 0.46, long * 1.5, GOUT, 1.25)
        });
        stage.warp.lens(Kind::Haze, from + g.back * long * 0.4, long * 0.45, 3.2 * (1.0 - g.over), 0.0);
    }
    fx.gouts = gouts;
    let glow = if firing { power } else { 0.25 };
    stage.quad(&mut fx.pool, 0, &FIRE, Quad::round(tail, 0.52, 60.0 + 130.0 * glow * (1.0 + 0.2 * (now * 47.0).sin()), FLARE, 0.4 + 1.4 * glow));
    stage.warp.grade(Vec3::new(1.3, 0.8, 0.55), 0.24, 0.3);
    // Burning splats, guttering out.
    let frac = stage.frac();
    let splats = stage.state.thr.splats.clone();
    for s in &splats {
        let k = (s.life / 0.5).min(1.0);
        // Drops of burning fuel: streaks while they fly, guttering flames after.
        let size = (30.0 + 26.0 * h01(s.id, 3)) * (0.5 + 0.5 * k) * (1.0 + 0.2 * (now * 19.0 + s.id as f32).sin());
        let lean = Vec2::from_angle(h01(s.id, 4) * 6.283 + 0.5 * (now * 6.0 + s.id as f32).sin()) * 60.0;
        let dir = (s.vel + lean).normalize_or(Vec2::Y);
        let len = size * 2.3 + s.vel.length() * 0.14;
        let at = stage.place(s.pos + s.vel * frac);
        stage.quad(&mut fx.pool, 100 + s.id, &FIRE, Quad {
            seed: s.id as f32 * 3.7 % 37.0,
            p: Vec2::new(1.0, 0.75 * (1.0 - k)),
            ..Quad::between(at + dir * size * 0.6, at - dir * len, 0.45, size * 2.6, GOUT, 1.15)
        });
        stage.quad(&mut fx.pool, 400 + s.id, &FIRE, Quad::round(at, 0.45, size * 1.5, FLARE, 0.32 * k));
    }
    // Fire licking off them, and smoke off the nozzle.
    fx.emit += dt * (20.0 + 3.0 * splats.len() as f32);
    while fx.emit >= 1.0 {
        fx.emit -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let r = |k: u32| h01(fx.n, k);
        let at = match splats.get(fx.n as usize % (splats.len() + 1)) {
            Some(s) => stage.place(s.pos),
            None => tail,
        };
        let c = FIRE.mid * (0.5 + 0.7 * r(3));
        stage.ember(at + Vec2::from_angle(r(1) * 6.283) * 10.0, Vec2::from_angle(r(2) * 6.283) * (20.0 + 70.0 * r(4)), Ember {
            life: 0.3 + 0.5 * r(5),
            size0: 9.0 + 14.0 * r(6),
            size1: 2.0,
            col0: rgba(c, 0.6),
            col1: rgba(FIRE.edge * 0.6, 0.0),
            damp: 1.4,
            stretch: 0.0,
            z: 0.44,
            ..default()
        });
    }
    stage.sweep(&mut fx.pool);
}
