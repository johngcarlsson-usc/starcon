//! Ilwrath hyper combo: Web of Torment.
//!
//! The Avenger cloaks and blink-jumps six times round the opponent in a
//! ring 350 out, leaving a burning anchor at each spot. Fire strands join
//! the anchors into a cage — the ring plus spokes to a knot in the middle
//! — and then the web tightens: the anchors pull in to a quarter of the
//! radius over 3 s. A strand touching an enemy burns it (1 crew every
//! 0.2 s of contact, shield-scaled). The Avenger rides the last anchor
//! and decloaks at the end.
//!
//! Sim (rolled back): the web's centre, start angle and jump count live
//! in `UltimateState` (`ilw_*`); everything else (anchor positions, the
//! strands) is worked out from them and the phase timer. The cloak is
//! visual (the Avenger is locked in place by the cinematic meanwhile).
//! Render: strands are flame tubes (the hyper-beam flame shader), anchors
//! and the knot are burning flares.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KZER};
use super::{render_phase_t, render_pos, seg_dist, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateState, UltimateVariant};
use crate::ship::Ship;

/// Six blink-jumps, one every 0.18 s.
pub(super) const ILW_WEB_S: f32 = 1.1;
pub(super) const ILW_TIGHTEN_S: f32 = 3.0;
const JUMPS: u32 = 6;
const JUMP_TICKS: u32 = 12;
const WEB_R: f32 = 350.0;
/// The web closes to this fraction of its radius.
const TIGHT: f32 = 0.25;
/// A strand burns what's within this of its centre line (plus a hull).
const STRAND_HALF_W: f32 = 14.0;
const HULL_R: f32 = 24.0;
/// 1 crew every this many ticks of contact (0.2 s).
const BURN_TICKS: u32 = 13;

pub(super) fn build(app: &mut App) {
    app.init_resource::<IlwFx>()
        .add_systems(
            FixedUpdate,
            tick_web.run_if(crate::netcode::role_is_authoritative).run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, draw_web.after(super::sync_ultimate_fx))
        .add_systems(
            PostUpdate,
            cloak_avenger
                .after(crate::starfield::apply_toroidal_render_offset)
                .before(bevy::transform::TransformSystems::Propagate),
        );
}

fn active(state: &UltimateState) -> bool {
    state.variant == UltimateVariant::Ilwrath && matches!(state.phase, UltimatePhase::IlwWeb | UltimatePhase::IlwTighten)
}

/// Web radius at time `t` into the given phase.
fn radius(phase: UltimatePhase, t: f32) -> f32 {
    if phase == UltimatePhase::IlwTighten {
        let k = (t / ILW_TIGHTEN_S).clamp(0.0, 1.0);
        let e = k * k * (3.0 - 2.0 * k);
        WEB_R * (1.0 - (1.0 - TIGHT) * e)
    } else {
        WEB_R
    }
}

/// Anchor `k`'s offset from the centre.
fn anchor(state: &UltimateState, k: u32, r: f32) -> Vec2 {
    Vec2::from_angle(state.ilw_angle0 + k as f32 * std::f32::consts::TAU / JUMPS as f32) * r
}

/// The strands placed so far, as (from, to) offsets from the centre: the
/// ring between consecutive anchors (closed once all six are down) and a
/// spoke from each anchor to the knot.
fn strands(state: &UltimateState, r: f32) -> Vec<(Vec2, Vec2)> {
    let n = state.ilw_jumps.min(JUMPS);
    let mut out = Vec::new();
    for k in 0..n {
        let a = anchor(state, k, r);
        out.push((a, Vec2::ZERO));
        if k + 1 < n {
            out.push((a, anchor(state, k + 1, r)));
        } else if n == JUMPS {
            out.push((a, anchor(state, 0, r)));
        }
    }
    out
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

/// Jumps, the Avenger's position, and the burning (FixedUpdate).
fn tick_web(
    mut state: ResMut<UltimateState>,
    mut ships: Query<(Entity, &Ship, &mut Position, &mut Rotation, &mut LinearVelocity)>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if !active(&state) {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, mpos, _, _)) = ships.get(p1) else { return };
    let (slot, from) = (me.player_slot, mpos.0);
    if state.phase == UltimatePhase::IlwWeb && state.phase_ticks == 0 {
        // Centre the web on the nearest enemy (ties by slot, key).
        let target = ships
            .iter()
            .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
            .map(|(_, s, p, ..)| (crate::physics::min_image(p.0 - from), s.player_slot, crate::rng::ship_key(s.player_slot, p.0)))
            .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
            .map(|t| t.0);
        let d = target.unwrap_or(Vec2::Y * WEB_R);
        state.ilw_center = from + d;
        // First anchor on the Avenger's side of the target.
        state.ilw_angle0 = (-d).y.atan2(-d.x);
        state.ilw_jumps = 0;
    }
    if state.phase == UltimatePhase::IlwWeb && state.phase_ticks % JUMP_TICKS == 0 && state.ilw_jumps < JUMPS {
        state.ilw_jumps += 1;
    }
    // The Avenger sits on its latest anchor, facing the knot.
    let r = radius(state.phase, state.phase_timer_s);
    let k = state.ilw_jumps.max(1) - 1;
    let a = anchor(&state, k, r);
    if let Ok((_, _, mut p, mut rot, mut v)) = ships.get_mut(p1) {
        p.0 = wrap_pos(state.ilw_center + a);
        *rot = Rotation::radians((a.x).atan2(-a.y));
        v.0 = Vec2::ZERO;
    }
    // Burn every enemy a strand touches.
    if state.phase_ticks % BURN_TICKS != BURN_TICKS - 1 {
        return;
    }
    let lines = strands(&state, r);
    let centre = state.ilw_center;
    for (e, s, p, ..) in &ships {
        if e == p1 || !crate::ship::hostile(s.player_slot, slot) {
            continue;
        }
        let rel = crate::physics::min_image(p.0 - centre);
        if !lines.iter().any(|(a, b)| seg_dist(rel, *a, *b).0 < STRAND_HALF_W + HULL_R) {
            continue;
        }
        let factor = shields.get(e).map(|s| s.damage_factor).unwrap_or(1.0);
        let dmg = (factor.round() as i32).max(0);
        if let Ok(mut crew) = crews.get_mut(e) {
            crew.current = (crew.current - dmg).max(0);
        }
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct IlwFx {
    key: Option<(Entity, u64)>,
    quads: Vec<(Entity, Handle<HyperBeamMaterial>)>,
    jumps_seen: u32,
    decloaked: bool,
}

const FIRE: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 0.85, 0.6),
    mid: Vec3::new(1.0, 0.35, 0.08),
    edge: Vec3::new(0.85, 0.08, 0.04),
    body_r: 0.36,
    ..KZER
};

/// 12 strand tubes + 6 anchors + the knot.
const QUADS: usize = 19;
const TUBE_W: f32 = 64.0;

#[allow(clippy::too_many_arguments)]
fn draw_web(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<IlwFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    ships: Query<&Position, With<Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<HyperBeamQuad>)>,
    mut quads: Query<(&mut Transform, &mut Visibility), With<HyperBeamQuad>>,
) {
    let key = state.key();
    if !active(&state) || fx.key != key {
        // Decloak shimmer as the web lets go.
        if fx.key.is_some() && !fx.decloaked {
            if let Some(p) = fx.key.and_then(|(e, _)| ships.get(e).ok()) {
                let focus = camera.single().ok().map(|c| c.translation.truncate());
                crate::fxlab::spawn_light_decay(&mut commands, render_pos(p.0, focus), FIRE.mid, 200.0, 2.0, 0.15);
            }
        }
        for (e, _) in fx.quads.drain(..) {
            commands.entity(e).try_despawn();
        }
        *fx = IlwFx::default();
        if !active(&state) {
            return;
        }
        fx.key = key;
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let centre = render_pos(state.ilw_center, focus);
    let t = render_phase_t(&state, &clock);
    let now = time.elapsed_secs();
    let r = radius(state.phase, t);
    while fx.quads.len() < QUADS {
        let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
        let e = commands
            .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_translation(centre.extend(0.46)), Visibility::Hidden))
            .id();
        fx.quads.push((e, mat));
    }
    // A blink flash and a hiss at each new anchor.
    if state.ilw_jumps > fx.jumps_seen {
        fx.jumps_seen = state.ilw_jumps;
        let at = centre + anchor(&state, state.ilw_jumps - 1, r);
        crate::fxlab::spawn_light_decay(&mut commands, at, FIRE.mid, 220.0, 2.5, 0.12);
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/ilwav/sounds/wave_b01.wav")), PlaybackSettings::DESPAWN));
    }
    let lines = strands(&state, r);
    let tight = if state.phase == UltimatePhase::IlwTighten { (t / ILW_TIGHTEN_S).clamp(0.0, 1.0) } else { 0.0 };
    for (i, (e, m)) in fx.quads.iter().enumerate() {
        let Ok((mut xf, mut vis)) = quads.get_mut(*e) else { continue };
        if i < 12 {
            // Strand tube from a to b.
            let Some((a, b)) = lines.get(i).copied() else {
                *vis = Visibility::Hidden;
                continue;
            };
            let (a, b) = (centre + a, centre + b);
            let d = b - a;
            let len = d.length().max(1.0);
            *vis = Visibility::Visible;
            xf.translation = ((a + b) * 0.5).extend(0.46);
            xf.rotation = Quat::from_rotation_z(d.y.atan2(d.x) - std::f32::consts::FRAC_PI_2);
            xf.scale = Vec3::new(TUBE_W, len + 20.0, 1.0);
            if let Some(mat) = mats.get_mut(m) {
                mat.u = beam_uniform(&FIRE, 0.0, now + i as f32 * 0.37, 1.0 + 0.6 * tight, (len + 20.0) / TUBE_W, i as f32 * 1.3, 0.0);
            }
        } else {
            // Anchors (12..18) and the knot (18).
            let k = (i - 12) as u32;
            let (at, size) = if k < JUMPS {
                if k >= state.ilw_jumps {
                    *vis = Visibility::Hidden;
                    continue;
                }
                (centre + anchor(&state, k, r), 70.0)
            } else {
                if state.ilw_jumps < 2 {
                    *vis = Visibility::Hidden;
                    continue;
                }
                (centre, 90.0 + 80.0 * tight)
            };
            *vis = Visibility::Visible;
            let s = size * (1.0 + 0.15 * (now * 23.0 + i as f32).sin());
            xf.translation = at.extend(0.47);
            xf.rotation = Quat::from_rotation_z(now * 1.5 + i as f32);
            xf.scale = Vec3::new(s, s, 1.0);
            if let Some(mat) = mats.get_mut(m) {
                mat.u = beam_uniform(&FIRE, 2.0, now, 1.4 + tight, 1.0, i as f32, 0.0);
            }
        }
    }
}

/// The cloak: hide the Avenger (alpha 0, restored after) while it weaves.
#[allow(clippy::type_complexity)]
fn cloak_avenger(
    state: Res<UltimateState>,
    mut hidden: Local<Option<(Entity, Color)>>,
    mut sprites: Query<&mut Sprite, With<Ship>>,
) {
    let want = state.player_entity.filter(|_| active(&state));
    if let Some((e, col)) = *hidden {
        if Some(e) != want {
            if let Ok(mut s) = sprites.get_mut(e) {
                s.color = col;
            }
            *hidden = None;
        }
    }
    let Some(e) = want else { return };
    let Ok(mut s) = sprites.get_mut(e) else { return };
    if hidden.is_none() {
        *hidden = Some((e, s.color));
    }
    // A faint shimmer, not quite gone.
    s.color = s.color.with_alpha(0.06);
}
