//! Thraddash hyper combo: Ring of Fire.
//!
//! The Torch fires up an insanely powerful afterburner (0.4 s, time
//! stopped) and automatically races one huge circle, 380 out, round the
//! opponent in 1.2 s, leaving an unbroken ring of fire behind it. The ring
//! keeps the opponent in its middle until the lap is done, so it can't just
//! fly out before it closes. Then the ring shrinks shut over 2.55 s, still
//! drifting after the opponent (slower than any ship flies) while the pilot
//! flies free: the opponent must break out through the wall of flame (about
//! 5 crew at full speed) or be roasted as it closes. The band burns 1 crew
//! every 3 ticks; once the ring has closed on a ship, 1 every 5. As it snaps
//! shut a firestorm bursts from the middle for 8.
//!
//! Sim (rolled back): the ring's centre and start angle live in
//! `UltimateState` (`thr_*`); the Torch's lap and the ring's extent and
//! radius are worked out from the phase timer. Render: the ring is one
//! wall of flame (`firewall` in `hyper_beam.wgsl`) plus embers and heat haze.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, h01, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KZER};
use super::{render_phase_t, render_pos, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateState, UltimateVariant, DT};
use super::stage::{Cues, Look, Pool, Quad, Stage, FIREWALL, FLARE};
use super::warp::Kind;
use crate::fxlab::{spawn_ember, Ember, FxKit};
use crate::ship::Ship;

pub(super) const THR_IGNITE_S: f32 = 0.4;
pub(super) const THR_LAP_S: f32 = 1.2;
pub(super) const THR_SHRINK_S: f32 = 3.0;
const RING_R: f32 = 380.0;
/// The ring closes completely at this fraction of the shrink phase.
const CLOSE_AT: f32 = 0.85;
const BAND: f32 = 30.0;
/// How fast the ring's middle follows the opponent (wu/s): during the lap,
/// then while it shrinks.
const LAP_TRACK: f32 = 520.0;
const HUNT: f32 = 110.0;
/// The firestorm as the ring snaps shut.
const BLAST_R: f32 = 130.0;
const BLAST_DAMAGE: i32 = 8;
const HULL_R: f32 = 24.0;
const BURN_TICKS: u32 = 3;
/// Inside the closed ring.
const ROAST_TICKS: u32 = 5;

pub(super) fn build(app: &mut App) {
    app.init_resource::<ThrFx>()
        .add_systems(
            FixedUpdate,
            tick_ring.run_if(crate::netcode::role_is_authoritative).run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, (draw_ring, draw_firestorm).after(super::sync_ultimate_fx));
}

/// (ring radius, fraction of the lap drawn) at `t` into `phase`.
fn ring(phase: UltimatePhase, t: f32) -> (f32, f32) {
    match phase {
        UltimatePhase::ThrLap => (RING_R, (t / THR_LAP_S).clamp(0.0, 1.0)),
        UltimatePhase::ThrShrink => {
            let k = (t / (THR_SHRINK_S * CLOSE_AT)).clamp(0.0, 1.0);
            (RING_R * (1.0 - k * k * (3.0 - 2.0 * k)), 1.0)
        }
        _ => (RING_R, 0.0),
    }
}

/// The tick of the shrink phase on which the ring snaps shut.
fn shut_tick() -> u32 {
    (THR_SHRINK_S * CLOSE_AT / DT) as u32
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

#[allow(clippy::type_complexity)]
fn tick_ring(
    mut state: ResMut<UltimateState>,
    mut ships: Query<(Entity, &Ship, &mut Position, &mut Rotation, &mut LinearVelocity)>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Thraddash || !matches!(state.phase, UltimatePhase::ThrLap | UltimatePhase::ThrShrink) {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, mpos, ..)) = ships.get(p1) else { return };
    let (slot, at) = (me.player_slot, mpos.0);
    if state.phase == UltimatePhase::ThrLap && state.phase_ticks == 0 {
        // Circle the nearest enemy (ties by slot, key), starting from
        // the Torch's side of it.
        let d = ships
            .iter()
            .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
            .map(|(_, s, p, ..)| (crate::physics::min_image(p.0 - at), s.player_slot, crate::rng::ship_key(s.player_slot, p.0)))
            .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
            .map(|t| t.0)
            .unwrap_or(Vec2::Y * RING_R);
        state.thr_center = at + d;
        state.thr_angle0 = (-d).y.atan2(-d.x);
    }
    // The ring's middle follows the enemy nearest to it.
    let c = state.thr_center;
    let chase = super::stage::nearest_enemy(ships.iter().map(|(_, s, p, ..)| (s, p, false)), slot, c);
    if let Some(d) = chase {
        let speed = if state.phase == UltimatePhase::ThrLap { LAP_TRACK } else { HUNT };
        state.thr_center = wrap_pos(c + d.clamp_length_max(speed * DT));
    }
    let (r, drawn) = ring(state.phase, state.phase_timer_s);
    if state.phase == UltimatePhase::ThrLap {
        // The Torch races the lap (counter-clockwise), nose along it.
        let a = state.thr_angle0 + std::f32::consts::TAU * drawn;
        if let Ok((_, _, mut p, mut rot, mut v)) = ships.get_mut(p1) {
            p.0 = wrap_pos(state.thr_center + Vec2::from_angle(a) * r);
            *rot = Rotation::radians(a);
            v.0 = Vec2::from_angle(a + std::f32::consts::FRAC_PI_2) * (std::f32::consts::TAU * r / THR_LAP_S);
        }
    }
    let band_tick = state.phase_ticks % BURN_TICKS == BURN_TICKS - 1;
    let roast_tick = state.phase_ticks % ROAST_TICKS == ROAST_TICKS - 1;
    let blast = state.phase == UltimatePhase::ThrShrink && state.phase_ticks == shut_tick();
    if !band_tick && !roast_tick && !blast {
        return;
    }
    let centre = state.thr_center;
    let a0 = state.thr_angle0;
    for (e, s, p, ..) in &ships {
        if e == p1 || !crate::ship::hostile(s.player_slot, slot) {
            continue;
        }
        let d = crate::physics::min_image(p.0 - centre);
        let dist = d.length();
        let in_band = (dist - r).abs() < BAND + HULL_R;
        let swept = (d.y.atan2(d.x) - a0).rem_euclid(std::f32::consts::TAU) <= std::f32::consts::TAU * drawn;
        let closed = r < HULL_R + BAND && dist < r + HULL_R + BAND;
        let burns = (closed && roast_tick) || (!closed && in_band && swept && band_tick);
        let hit = burns as i32 + if blast && dist < BLAST_R { BLAST_DAMAGE } else { 0 };
        if hit == 0 {
            continue;
        }
        let factor = shields.get(e).map(|s| s.damage_factor).unwrap_or(1.0);
        let dmg = (factor.round() as i32).max(0) * hit;
        if let Ok(mut c) = crews.get_mut(e) {
            c.current = (c.current - dmg).max(0);
        }
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct ThrFx {
    key: Option<(Entity, u64)>,
    flare: Option<(Entity, Handle<HyperBeamMaterial>)>,
    n: u32,
    roared: bool,
}

const FLAME: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 0.9, 0.6),
    mid: Vec3::new(1.0, 0.45, 0.08),
    edge: Vec3::new(0.9, 0.12, 0.02),
    body_r: 0.38,
    ..KZER
};

#[allow(clippy::too_many_arguments)]
fn draw_ring(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<ThrFx>,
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
    let on = state.variant == UltimateVariant::Thraddash
        && matches!(state.phase, UltimatePhase::ThrIgnite | UltimatePhase::ThrLap | UltimatePhase::ThrShrink);
    let key = state.key();
    if !on || fx.key != key {
        let f = &mut *fx;
        if let Some((e, _)) = f.flare.take() {
            commands.entity(e).try_despawn();
        }
        *fx = ThrFx::default();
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
    if fx.flare.is_none() {
        let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
        let e = commands
            .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_xyz(0.0, 0.0, 0.52), Visibility::Hidden))
            .id();
        fx.flare = Some((e, mat));
    }
    let at = render_pos(pos.0, focus);
    let back = Vec2::new(rot.sin, -rot.cos);
    // Afterburner flare behind the Torch, huge while igniting and lapping.
    let burner = match state.phase {
        UltimatePhase::ThrIgnite => (t / THR_IGNITE_S).clamp(0.0, 1.0),
        UltimatePhase::ThrLap => 1.0,
        _ => (1.0 - t / 0.4).max(0.0),
    };
    if let Some((e, m)) = fx.flare.clone() {
        if let Ok((mut xf, mut vis)) = quads.get_mut(e) {
            *vis = if burner > 0.01 { Visibility::Visible } else { Visibility::Hidden };
            let s = 140.0 * burner * (1.0 + 0.15 * (now * 37.0).sin());
            xf.translation = (at + back * 30.0).extend(0.52);
            xf.scale = Vec3::new(s.max(1.0), s.max(1.0), 1.0);
        }
        if let Some(mat) = mats.get_mut(&m) {
            mat.u = beam_uniform(&FLAME, 2.0, now, 2.0 * burner, 1.0, 2.0, 0.0);
        }
    }
    if !fx.roared && state.phase != UltimatePhase::ThrIgnite {
        fx.roared = true;
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/thrto/sounds/wave_b01.wav")), PlaybackSettings::DESPAWN));
        if let Some(s) = shake.as_mut() {
            s.add(0.3);
        }
    }
    let (r, drawn) = ring(state.phase, t);
    let centre = render_pos(state.thr_center, focus);
    // Embers rising off the ring.
    let Some(kit) = kit else { return };
    if drawn > 0.0 && state.phase != UltimatePhase::ThrIgnite {
        for k in 0..6u32 {
            fx.n = fx.n.wrapping_add(1);
            let a = state.thr_angle0 + h01(fx.n, k) * std::f32::consts::TAU * drawn;
            let p = centre + Vec2::from_angle(a) * (r + BAND * (h01(fx.n, k + 9) - 0.5));
            spawn_ember(&mut commands, &kit, p, Vec2::from_angle(a) * (40.0 + 120.0 * h01(fx.n, k + 5)), Ember {
                life: 0.5,
                size0: 6.0,
                size1: 1.0,
                col0: LinearRgba::new(2.2, 1.0, 0.3, 1.0),
                col1: LinearRgba::new(0.9, 0.15, 0.02, 0.0),
                damp: 1.0,
                z: 0.47,
                ..default()
            });
        }
    }
}

/// The heat of the ring, and the firestorm as it snaps shut.
fn draw_firestorm(mut stage: Stage, mut pool: Local<Pool>, mut cues: Local<Cues>) {
    let phase = stage.state.phase;
    let on = stage.state.variant == UltimateVariant::Thraddash
        && matches!(phase, UltimatePhase::ThrIgnite | UltimatePhase::ThrLap | UltimatePhase::ThrShrink);
    let Some(key) = stage.state.key().filter(|_| on) else {
        stage.sweep(&mut pool);
        return;
    };
    let t = stage.t();
    let at = stage.place(stage.state.thr_center);
    if phase != UltimatePhase::ThrIgnite {
        let (r, drawn) = ring(phase, t);
        stage.warp.lens(Kind::Haze, at, r + 90.0, 3.2 * drawn, 0.0);
        let half = r + BAND * 5.0;
        let dim = 0.35 + 0.65 * (r / 120.0).min(1.0);
        stage.quad(&mut pool, 0, &FIRE, Quad {
            rot: stage.state.thr_angle0,
            p: Vec2::new(r / half, drawn),
            lag: Some(Vec2::new(0.0, BAND * 1.15 / half)),
            ..Quad::round(at, 0.46, half * 2.0, FIREWALL, 1.1 * dim)
        });
        stage.warp.grade(Vec3::new(1.3, 0.8, 0.55), 0.25 * drawn, 0.3 * drawn);
    }
    let since = t - shut_tick() as f32 * DT;
    if phase == UltimatePhase::ThrShrink && since >= 0.0 {
        if cues.first(key, 1) {
            stage.warp.shock(at, 460.0, 0.6, 34.0);
            stage.burst(at, 130, 700.0, &FIRE, 5);
            stage.light(at, FIRE.mid, 620.0, 3.0, 0.35);
            stage.shake(0.75);
            crate::fxlab::spawn_show(&mut stage.commands, 0, at, 2.2);
        }
        // A fireball swelling, then burning out.
        let k = (since / (THR_SHRINK_S * (1.0 - CLOSE_AT))).clamp(0.0, 1.0);
        let size = 150.0 + 330.0 * (1.0 - (1.0 - k).powi(3));
        stage.quad(&mut pool, 1, &FIRE, Quad::round(at, 0.5, size, FLARE, 1.7 * (1.0 - k)));
    }
    stage.sweep(&mut pool);
}

const FIRE: Look = Look { core: FLAME.core, mid: FLAME.mid, edge: FLAME.edge };
