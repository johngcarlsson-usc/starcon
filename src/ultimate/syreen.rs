//! Syreen hyper combo: Mass Hysteria.
//!
//! The Penetrator sends out a gigantic expanding pink shockwave (to 700
//! in 0.8 s). If it washes over an enemy, up to 8 of its crew abandon
//! ship (it always keeps at least one) and swim to the Syreen as crew
//! pods, where they swirl in a vortex round it (1.6 s). Then they are
//! hurled back at their old ship as fanatical kamikazes (homing, 2 s),
//! each dealing 1 damage on impact — so at most 8 lured + 8 hits = 16.
//! Unlike the normal song, the lured crew never join the Syreen: they're
//! weapons, not recruits.
//!
//! Sim (rolled back): `syr_target` / `syr_lured` in `UltimateState`, and
//! the pods are sensor bodies with a `SyrPod` component; their vortex
//! positions are worked out from the phase timer, and in the hurl they
//! steer like homing shots. Render: a pink ring + flare for the wave, the
//! Syreen's crew-pod sprite tinted pink with tracers for the pods.

mod eclipse;

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KZER};
use super::{render_phase_t, render_pos, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::ShotFx;
use crate::rollback::SimDespawnExt;
use crate::ship::Ship;

pub(super) const SYR_WAVE_S: f32 = 0.8;
pub(super) const SYR_VORTEX_S: f32 = 1.6;
pub(super) const SYR_HURL_S: f32 = 2.0;
const WAVE_R: f32 = 700.0;
const MAX_LURED: i32 = 8;
/// The pods reach the vortex over this long.
const GATHER_S: f32 = 0.6;
const VORTEX_R: f32 = 90.0;
const VORTEX_SPIN: f32 = 6.0;
const HURL_SPEED: f32 = 900.0;
const HURL_TURN: f32 = 4.0;
const POD_DAMAGE: i32 = 1;

/// A lured enemy crewman (rolled back).
#[derive(Component, Debug, Clone)]
pub struct SyrPod {
    pub idx: u32,
    pub count: u32,
    /// Where it left its ship.
    pub from: Vec2,
    pub victim: Entity,
    pub owner_slot: usize,
}

pub(super) fn build(app: &mut App) {
    eclipse::build(app);
    app.init_resource::<SyrFx>()
        .add_systems(
            FixedUpdate,
            (tick_hysteria, pod_hits)
                .chain()
                .run_if(crate::netcode::role_is_authoritative)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, draw_hysteria.after(super::sync_ultimate_fx));
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<SyrPod>();
}

fn wave_radius(t: f32) -> f32 {
    let k = (t / SYR_WAVE_S).clamp(0.0, 1.0);
    WAVE_R * (1.0 - (1.0 - k).powi(2))
}

fn vortex_offset(idx: u32, count: u32, t: f32) -> Vec2 {
    let a = idx as f32 * std::f32::consts::TAU / count.max(1) as f32 + VORTEX_SPIN * t;
    let wobble = 1.0 + 0.15 * (t * 9.0 + idx as f32).sin();
    Vec2::from_angle(a) * VORTEX_R * wobble
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

#[allow(clippy::type_complexity)]
fn tick_hysteria(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(Entity, &Ship, &Position), Without<SyrPod>>,
    mut crews: Query<&mut crate::ship::Crew>,
    mut pods: Query<(Entity, &SyrPod, &mut Position, &mut LinearVelocity), Without<Ship>>,
) {
    if state.variant != UltimateVariant::Syreen {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, mpos)) = ships.get(p1) else { return };
    let (slot, at) = (me.player_slot, mpos.0);
    let t = state.phase_timer_s;
    match state.phase {
        UltimatePhase::SyrWave => {
            if state.phase_ticks == 0 {
                state.syr_lured = false;
                state.syr_target = None;
            }
            if state.syr_lured {
                return;
            }
            // The nearest enemy the wave has reached (ties by slot, key).
            let r = wave_radius((state.phase_ticks + 1) as f32 * DT);
            let hit = ships
                .iter()
                .filter(|(e, s, _)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
                .map(|(e, s, p)| (crate::physics::min_image(p.0 - at).length(), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), e, p.0))
                .filter(|h| h.0 <= r)
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            let Some((_, _, _, victim, vpos)) = hit else { return };
            state.syr_lured = true;
            state.syr_target = Some(victim);
            let n = crews.get_mut(victim).map(|mut c| {
                let n = (c.current - 1).clamp(0, MAX_LURED);
                c.current -= n;
                n
            });
            let n = n.unwrap_or(0).max(0) as u32;
            for i in 0..n {
                let jitter = Vec2::from_angle(i as f32 * 2.4) * 12.0;
                let from = wrap_pos(vpos + jitter);
                commands.spawn((
                    SyrPod { idx: i, count: n, from, victim, owner_slot: slot },
                    ShotFx { color: Vec3::new(2.0, 0.6, 1.4), flash: 10.0, tracer: 9.0, smoke: false },
                    Sprite {
                        image: assets.load("ships/syrpe/sprites/shot_b01.png"),
                        color: Color::srgb(1.0, 0.6, 0.9),
                        custom_size: Some(Vec2::splat(11.0)),
                        ..default()
                    },
                    Transform::from_translation(from.extend(0.5)),
                    RigidBody::Dynamic,
                    Collider::circle(6.0),
                    Sensor,
                    Mass(0.3),
                    Position(from),
                    Rotation::default(),
                    LinearVelocity(Vec2::ZERO),
                    AngularVelocity::ZERO,
                    CollisionEventsEnabled,
                ));
            }
        }
        UltimatePhase::SyrVortex => {
            let k = (t / GATHER_S).clamp(0.0, 1.0);
            let e = k * k * (3.0 - 2.0 * k);
            for (_, pod, mut p, mut v) in &mut pods {
                let from = at + crate::physics::min_image(pod.from - at);
                p.0 = wrap_pos(from.lerp(at + vortex_offset(pod.idx, pod.count, t), e));
                v.0 = Vec2::ZERO;
            }
        }
        UltimatePhase::SyrHurl => {
            let target = state.syr_target.and_then(|v| ships.get(v).ok()).map(|(_, _, p)| p.0);
            let max_turn = HURL_TURN * DT;
            for (e, pod, p, mut v) in &mut pods {
                if state.phase_ticks + 1 >= super::phase_total_ticks(state.phase) {
                    // Spent: whatever is left fizzles out.
                    if let Ok(mut ec) = commands.get_entity(e) {
                        ec.sim_despawn();
                    }
                    continue;
                }
                let Some(tp) = target else { continue };
                let want = crate::physics::min_image(tp - p.0).normalize_or(Vec2::Y);
                if state.phase_ticks == 0 {
                    // Fling outward from the vortex first, then home.
                    let out = vortex_offset(pod.idx, pod.count, SYR_VORTEX_S).normalize_or(Vec2::Y);
                    v.0 = (want + out * 0.8).normalize_or(want) * HURL_SPEED;
                    continue;
                }
                let cur = v.0.normalize_or(want);
                let turn = cur.angle_to(want).clamp(-max_turn, max_turn);
                v.0 = Vec2::from_angle(turn).rotate(cur) * HURL_SPEED;
            }
        }
        _ => {}
    }
}

/// A hurled pod that reaches its old ship explodes on it.
fn pod_hits(
    state: Res<UltimateState>,
    mut commands: Commands,
    mut reader: MessageReader<CollisionStart>,
    pods: Query<(&SyrPod, &Position)>,
    ships: Query<&Ship>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
    assets: Res<AssetServer>,
) {
    let hurling = state.variant == UltimateVariant::Syreen && state.phase == UltimatePhase::SyrHurl;
    let mut gone = bevy::platform::collections::HashSet::<Entity>::default();
    for ev in reader.read() {
        if !hurling {
            continue;
        }
        let (pe, other) = if pods.contains(ev.collider1) {
            (ev.collider1, ev.collider2)
        } else if pods.contains(ev.collider2) {
            (ev.collider2, ev.collider1)
        } else {
            continue;
        };
        if gone.contains(&pe) {
            continue;
        }
        let Ok((pod, pp)) = pods.get(pe) else { continue };
        let Ok(ship) = ships.get(other) else { continue };
        // Fanatics: they only crash into their own old ship.
        if !crate::ship::hostile(ship.player_slot, pod.owner_slot) || other != pod.victim {
            continue;
        }
        let factor = shields.get(other).map(|s| s.damage_factor).unwrap_or(1.0);
        let dmg = ((POD_DAMAGE as f32 * factor).round() as i32).max(0);
        if let Ok(mut crew) = crews.get_mut(other) {
            crew.current = (crew.current - dmg).max(0);
        }
        crate::ship::spawn_asteroid_explosion(&mut commands, &assets, pp.0, 14.0);
        gone.insert(pe);
        if let Ok(mut ec) = commands.get_entity(pe) {
            ec.sim_despawn();
        }
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct SyrFx {
    key: Option<(Entity, u64)>,
    ring: Option<(Entity, Handle<HyperBeamMaterial>)>,
    glow: Option<(Entity, Handle<HyperBeamMaterial>)>,
    sang: bool,
}

const PINK: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 0.85, 0.95),
    mid: Vec3::new(1.0, 0.4, 0.75),
    edge: Vec3::new(0.85, 0.2, 0.6),
    body_r: 0.0,
    ..KZER
};

#[allow(clippy::too_many_arguments)]
fn draw_hysteria(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<SyrFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    ships: Query<&Position, With<Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<HyperBeamQuad>)>,
    mut quads: Query<(&mut Transform, &mut Visibility), With<HyperBeamQuad>>,
) {
    let on = state.variant == UltimateVariant::Syreen
        && matches!(state.phase, UltimatePhase::SyrWave | UltimatePhase::SyrVortex | UltimatePhase::SyrHurl);
    let key = state.key();
    if !on || fx.key != key {
        let f = &mut *fx;
        for (e, _) in f.ring.take().into_iter().chain(f.glow.take()) {
            commands.entity(e).try_despawn();
        }
        *fx = SyrFx::default();
        if !on {
            return;
        }
        fx.key = key;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok(pos) = ships.get(p1) else { return };
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let at = render_pos(pos.0, focus);
    let t = render_phase_t(&state, &clock);
    let now = time.elapsed_secs();
    if fx.ring.is_none() {
        let f = &mut *fx;
        for slot in [&mut f.ring, &mut f.glow] {
            let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
            let e = commands
                .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_translation(at.extend(0.4)), Visibility::Hidden))
                .id();
            *slot = Some((e, mat));
        }
    }
    if !fx.sang {
        fx.sang = true;
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/syrpe/sounds/wave_b01.wav")), PlaybackSettings::DESPAWN));
    }
    let (re, rm) = fx.ring.clone().unwrap();
    let (ge, gm) = fx.glow.clone().unwrap();
    let wave = state.phase == UltimatePhase::SyrWave;
    // The shockwave: a ring racing out, with a translucent pink fill.
    let r = if wave { wave_radius(t) } else { WAVE_R };
    let fade = if wave { 1.0 - 0.5 * (t / SYR_WAVE_S) } else if state.phase == UltimatePhase::SyrVortex { (0.5 - t * 1.5).max(0.0) } else { 0.0 };
    for (e, m, style, size, inten) in [(re, &rm, 5.0, r * 2.5, 1.6 * fade), (ge, &gm, 2.0, r * 2.2, 0.35 * fade)] {
        if let Ok((mut xf, mut vis)) = quads.get_mut(e) {
            *vis = if inten > 0.01 { Visibility::Visible } else { Visibility::Hidden };
            xf.translation = at.extend(if style > 4.0 { 0.41 } else { 0.4 });
            xf.rotation = Quat::from_rotation_z(now * 0.4);
            xf.scale = Vec3::new(size.max(1.0), size.max(1.0), 1.0);
        }
        if let Some(mat) = mats.get_mut(m) {
            mat.u = beam_uniform(&PINK, style, now, inten, 1.0, 6.0, 0.0);
        }
    }
}
