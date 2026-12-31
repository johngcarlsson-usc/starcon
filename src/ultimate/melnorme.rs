//! Melnorme hyper combo: Cosmic Billiards.
//!
//! The Trader charges an enormous multicoloured energy ball at its nose
//! (0.8 s, time stopped), then lets it go at 1250 wu/s. For 4.5 s the
//! nearest enemy is in the middle of an invisible billiard table that moves
//! along with it: whenever the ball reaches a cushion it comes straight back,
//! aimed where the enemy is heading. It glances off the enemy (3 damage, at
//! most once every 0.25 s) and off the planet, and smashes asteroids in its
//! way. Every bounce changes its colour.
//!
//! Counterplay: the ball flies straight, so change course after each bounce,
//! or keep the planet in between.
//!
//! Sim (rolled back): the ball is pure state in `UltimateState` (`mel_*`):
//! position, velocity, table centre, bounce count and hit cool-down. Each
//! tick it moves and resolves at most one collision (the nearest), so the
//! outcome never depends on query order. Render: a flare in the current
//! colour, a comet trail, and a burst on each bounce.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, h01, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KZER};
use super::{render_phase_t, render_pos, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::{spawn_ember, Ember, FxKit};
use crate::rollback::SimDespawnExt;
use crate::ship::{Planet, Ship};

pub(super) const MEL_CHARGE_S: f32 = 0.8;
pub(super) const MEL_BALL_S: f32 = 4.5;
const SPEED: f32 = 1250.0;
const BALL_R: f32 = 24.0;
const TABLE_HALF: f32 = 430.0;
const NOSE: f32 = 40.0;
const HULL_R: f32 = 26.0;
const HIT_DAMAGE: i32 = 3;
const HIT_CD_TICKS: u32 = 16;

pub(super) fn build(app: &mut App) {
    app.init_resource::<MelFx>()
        .add_systems(
            FixedUpdate,
            tick_ball.run_if(crate::netcode::role_is_authoritative).run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, draw_ball.after(super::sync_ultimate_fx));
}

/// Reflect `v` off a surface with outward normal `n` (only if moving in).
fn bounce(v: Vec2, n: Vec2) -> Vec2 {
    if v.dot(n) < 0.0 {
        v - 2.0 * v.dot(n) * n
    } else {
        v
    }
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

#[allow(clippy::type_complexity)]
fn tick_ball(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(Entity, &Ship, &Position, &Rotation, &LinearVelocity, Has<crate::ship::Invisible>)>,
    planets: Query<(&Position, &Planet), Without<Ship>>,
    asteroids: Query<(Entity, &Position, &crate::ship::Asteroid), Without<Ship>>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Melnorme || state.phase != UltimatePhase::MelBall {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, mpos, mrot, ..)) = ships.get(p1) else { return };
    let slot = me.player_slot;
    // The enemy nearest to a place (ties by slot, key): offset and velocity.
    let foe = |from: Vec2| {
        ships
            .iter()
            .filter(|(e, s, .., hidden)| *e != p1 && !hidden && crate::ship::hostile(s.player_slot, slot))
            .map(|(_, s, p, _, v, _)| (crate::physics::min_image(p.0 - from), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), v.0))
            .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
            .map(|t| (t.0, t.3))
    };
    // Straight at where that enemy will be when the ball gets there.
    let aim = |from: Vec2| {
        let (d, v) = foe(from)?;
        let mut hit = d;
        for _ in 0..3 {
            hit = d + v * (hit.length() / SPEED);
        }
        hit.try_normalize()
    };
    if state.phase_ticks == 0 {
        // Fire at the nearest enemy, else ahead.
        let fwd = Vec2::new(-mrot.sin, mrot.cos);
        let from = mpos.0 + fwd * NOSE;
        state.mel_pos = from;
        state.mel_box = from;
        state.mel_vel = aim(from).unwrap_or(fwd) * SPEED;
        state.mel_bounces = 0;
        state.mel_cd = 0;
    }
    state.mel_cd = state.mel_cd.saturating_sub(1);
    let p = wrap_pos(state.mel_pos + state.mel_vel * DT);
    state.mel_pos = p;
    if let Some((d, _)) = foe(p) {
        state.mel_box = wrap_pos(p + d);
    }
    for (e, ap, a) in &asteroids {
        if crate::physics::min_image(p - ap.0).length() < a.radius + BALL_R {
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ap.0, a.radius);
            commands.entity(e).sim_despawn();
        }
    }
    // Candidate collisions: (penetration depth, outward normal, kind,
    // tiebreak); resolve only the deepest one this tick.
    let mut best: Option<(f32, Vec2, Option<Entity>, f32)> = None;
    let mut consider = |depth: f32, n: Vec2, ship: Option<Entity>, tie: f32| {
        if depth > 0.0 && best.is_none_or(|b| depth > b.0 || (depth == b.0 && tie < b.3)) {
            best = Some((depth, n, ship, tie));
        }
    };
    // The cushions: back at the enemy.
    let rel = crate::physics::min_image(p - state.mel_box);
    if rel.abs().max_element() > TABLE_HALF && rel.dot(state.mel_vel) > 0.0 {
        state.mel_vel = aim(p).map_or(-state.mel_vel, |d| d * SPEED);
        state.mel_bounces += 1;
        return;
    }
    for (pp, pl) in &planets {
        let d = crate::physics::min_image(p - pp.0);
        consider(pl.radius + BALL_R - d.length(), d.normalize_or(Vec2::Y), None, pp.0.x);
    }
    if state.mel_cd == 0 {
        for (e, s, sp, ..) in &ships {
            if e == p1 || !crate::ship::hostile(s.player_slot, slot) {
                continue;
            }
            let d = crate::physics::min_image(p - sp.0);
            consider(HULL_R + BALL_R - d.length(), d.normalize_or(Vec2::Y), Some(e), crate::rng::ship_key(s.player_slot, sp.0) as f32);
        }
    }
    let Some((depth, n, ship, _)) = best else { return };
    state.mel_vel = bounce(state.mel_vel, n);
    state.mel_pos = wrap_pos(p + n * depth);
    state.mel_bounces += 1;
    if let Some(e) = ship {
        state.mel_cd = HIT_CD_TICKS;
        let factor = shields.get(e).map(|s| s.damage_factor).unwrap_or(1.0);
        let dmg = ((HIT_DAMAGE as f32 * factor).round() as i32).max(0);
        if let Ok(mut c) = crews.get_mut(e) {
            c.current = (c.current - dmg).max(0);
        }
        state.mel_hits += 1;
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct MelFx {
    key: Option<(Entity, u64)>,
    ball: Option<(Entity, Handle<HyperBeamMaterial>)>,
    bounces: u32,
    n: u32,
}

/// The ball's colour after `k` bounces.
fn colour(k: u32) -> Vec3 {
    const C: [[f32; 3]; 6] = [[1.0, 0.3, 0.3], [1.0, 0.75, 0.2], [0.4, 1.0, 0.35], [0.3, 0.9, 1.0], [0.45, 0.4, 1.0], [1.0, 0.35, 0.95]];
    let c = C[k as usize % C.len()];
    Vec3::new(c[0], c[1], c[2])
}

fn look(k: u32) -> BeamSpec {
    let c = colour(k);
    BeamSpec { core: Vec3::ONE, mid: c, edge: c * 0.6, body_r: 0.0, ..KZER }
}

#[allow(clippy::too_many_arguments)]
fn draw_ball(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<MelFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<HyperBeamQuad>)>,
    mut quads: Query<(&mut Transform, &mut Visibility), With<HyperBeamQuad>>,
    kit: Option<Res<FxKit>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
) {
    let on = state.variant == UltimateVariant::Melnorme && matches!(state.phase, UltimatePhase::MelCharge | UltimatePhase::MelBall);
    let key = state.key();
    if !on || fx.key != key {
        if let Some((e, _)) = fx.ball.take() {
            commands.entity(e).try_despawn();
        }
        *fx = MelFx::default();
        if !on {
            return;
        }
        fx.key = key;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((pos, rot)) = ships.get(p1) else { return };
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let t = render_phase_t(&state, &clock);
    let now = time.elapsed_secs();
    if fx.ball.is_none() {
        let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
        let e = commands
            .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_xyz(0.0, 0.0, 0.6), Visibility::Hidden))
            .id();
        fx.ball = Some((e, mat));
    }
    let (be, bm) = fx.ball.clone().unwrap();
    let charging = state.phase == UltimatePhase::MelCharge;
    let (at, size, k) = if charging {
        // Swirling through the colours as it grows at the nose.
        let fwd = Vec2::new(-rot.sin, rot.cos);
        let g = (t / MEL_CHARGE_S).clamp(0.0, 1.0);
        (render_pos(pos.0, focus) + fwd * NOSE, 30.0 + 90.0 * g, (now * 8.0) as u32)
    } else {
        let p = state.mel_pos + state.mel_vel * clock.frac();
        (render_pos(p, focus), 120.0, state.mel_bounces)
    };
    if let Ok((mut xf, mut vis)) = quads.get_mut(be) {
        let fade = if charging { 1.0 } else { ((MEL_BALL_S - t) / 0.3).clamp(0.0, 1.0) };
        *vis = if fade > 0.01 { Visibility::Visible } else { Visibility::Hidden };
        let s = size * (1.0 + 0.1 * (now * 21.0).sin());
        xf.translation = at.extend(0.6);
        xf.rotation = Quat::from_rotation_z(now * 4.0);
        xf.scale = Vec3::new(s, s, 1.0);
        if let Some(m) = mats.get_mut(&bm) {
            m.u = beam_uniform(&look(k), 2.0, now, 1.8 * fade, 1.0, 3.0, 0.0);
        }
    }
    let Some(kit) = kit else { return };
    if !charging {
        // Comet trail in the current colour.
        let c = colour(k);
        let col = LinearRgba::new(c.x * 2.0, c.y * 2.0, c.z * 2.0, 1.0);
        for i in 0..3u32 {
            fx.n = fx.n.wrapping_add(1);
            spawn_ember(&mut commands, &kit, at + Vec2::from_angle(h01(fx.n, i) * 6.283) * 10.0, Vec2::ZERO, Ember {
                life: 0.35,
                size0: 20.0,
                size1: 4.0,
                col0: col,
                col1: LinearRgba::new(c.x, c.y, c.z, 0.0),
                z: 0.59,
                ..default()
            });
        }
        // A burst, a crack and a kick on every bounce.
        if state.mel_bounces > fx.bounces {
            fx.bounces = state.mel_bounces;
            commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/meltr/sounds/wave_a01.wav")), PlaybackSettings::DESPAWN));
            if let Some(s) = shake.as_mut() {
                s.add(0.12);
            }
            crate::fxlab::spawn_light_decay(&mut commands, at, c, 260.0, 2.0, 0.08);
            for i in 0..18u32 {
                fx.n = fx.n.wrapping_add(1);
                let d = Vec2::from_angle(h01(fx.n, i) * 6.283);
                spawn_ember(&mut commands, &kit, at, d * (300.0 + 500.0 * h01(fx.n, i + 3)), Ember {
                    life: 0.3,
                    size0: 7.0,
                    size1: 1.0,
                    col0: col,
                    col1: LinearRgba::new(c.x, c.y, c.z, 0.0),
                    damp: 2.0,
                    stretch: 0.015,
                    z: 0.61,
                    ..default()
                });
            }
        }
    }
}
