//! Supox hyper combo: Bloom.
//!
//! The Blade bursts into six translucent green afterimage copies that
//! strafe outward along petal curves to a ring 140 out round it. The ring
//! follows the Blade (the pilot keeps flying) and every 0.5 s for 3 s all
//! six copies fire the Supox primary at the opponent at once; then they
//! collapse back into the ship.
//!
//! The copies are render-only (they can't be hit); their shots are real
//! projectiles (the canon Supox shot: velocity 120, range 15, damage 1),
//! spawned in the sim at the copies' ring positions (as sensors, so the
//! stream doesn't shove the target out of range), which are worked out
//! from the Blade's pose and the phase timer.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::{render_phase_t, render_pos, AsteroidGhost, UltRenderClock, UltimatePhase, UltimateState, UltimateVariant};
use crate::ship::{Ship, SC2_RANGE_SCALE, SC2_VEL_SCALE};

pub(super) const SUP_BLOOM_S: f32 = 0.5;
pub(super) const SUP_VOLLEY_S: f32 = 3.0;
pub(super) const SUP_COLLAPSE_S: f32 = 0.35;
const COPIES: usize = 6;
const RING_R: f32 = 140.0;
/// Sideways bulge of the petal path on the way out / back (wu).
const PETAL: f32 = 55.0;
/// A volley every 32 ticks (0.5 s): 6 volleys, 36 shots at most.
const VOLLEY_TICKS: u32 = 32;
const SHOT_SPEED: f32 = 120.0 * SC2_VEL_SCALE;
const SHOT_LIFE: f32 = (15.0 * SC2_RANGE_SCALE) / SHOT_SPEED;
const SHOT_DAMAGE: i32 = 1;

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick_volleys.run_if(crate::netcode::role_is_authoritative).run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw_copies.after(super::sync_ultimate_fx));
}

/// Copy `k`'s offset from the Blade at time `t` into `phase`, given the
/// Blade's heading `h`. Petal curve: out along its spoke with a sideways
/// bulge, hold the ring, then back the other way round.
fn copy_offset(phase: UltimatePhase, t: f32, h: f32, k: usize) -> Option<Vec2> {
    let a = h + std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::TAU / COPIES as f32;
    let spoke = Vec2::from_angle(a);
    let side = spoke.perp();
    let (u, sign) = match phase {
        UltimatePhase::SupBloom => ((t / SUP_BLOOM_S).clamp(0.0, 1.0), 1.0),
        UltimatePhase::SupVolley => (1.0, 0.0),
        UltimatePhase::SupCollapse => (1.0 - (t / SUP_COLLAPSE_S).clamp(0.0, 1.0), -1.0),
        _ => return None,
    };
    let e = 1.0 - (1.0 - u).powi(2);
    Some(spoke * RING_R * e + side * PETAL * sign * (u * std::f32::consts::PI).sin())
}

fn active(state: &UltimateState) -> bool {
    state.variant == UltimateVariant::Supox
        && matches!(state.phase, UltimatePhase::SupBloom | UltimatePhase::SupVolley | UltimatePhase::SupCollapse)
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

/// Synchronised volleys from the six copies at the nearest opponent.
fn tick_volleys(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(Entity, &Ship, &Position, &Rotation, &LinearVelocity)>,
) {
    if state.variant != UltimateVariant::Supox || state.phase != UltimatePhase::SupVolley || state.phase_ticks % VOLLEY_TICKS != 0 {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, pos, rot, vel)) = ships.get(p1) else { return };
    let (slot, at, h, v) = (me.player_slot, pos.0, rot.sin.atan2(rot.cos), vel.0);
    let target = ships
        .iter()
        .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
        .map(|(_, s, p, ..)| (crate::physics::min_image(p.0 - at), s.player_slot, crate::rng::ship_key(s.player_slot, p.0)))
        .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
        .map(|t| t.0);
    for k in 0..COPIES {
        let Some(off) = copy_offset(state.phase, state.phase_timer_s, h, k) else { continue };
        let from = at + off;
        let dir = match target {
            Some(d) => (d - off).normalize_or(Vec2::new(-h.sin(), h.cos())),
            None => Vec2::new(-h.sin(), h.cos()),
        };
        let muzzle = wrap_pos(from + dir * 24.0);
        commands.spawn((
            crate::ship::Projectile { owner: p1, damage: SHOT_DAMAGE, lifetime: SHOT_LIFE },
            Sprite {
                image: assets.load("ships/supbl/sprites/shot_a01.png"),
                custom_size: Some(Vec2::splat(6.0)),
                ..default()
            },
            Transform::from_translation(muzzle.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle(3.0),
            // A sensor, unlike the normal shot: 24 hits a second of
            // physical impacts would shove the target out of range.
            Sensor,
            Mass(0.5),
            Position(muzzle),
            Rotation::radians((-dir.x).atan2(dir.y)),
            LinearVelocity(v + dir * SHOT_SPEED),
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ));
    }
    state.sup_volleys += 1;
}

/// The copies: translucent green Blades on their petals, each with a
/// fading green afterimage trail, facing the way the Blade faces. A volley
/// report is played per volley.
#[derive(Component)]
struct SupCopy;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_copies(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut copies: Local<Vec<Entity>>,
    mut volleys: Local<(Option<(Entity, u64)>, u32)>,
    ships: Query<(&Position, &Rotation, &crate::ship::ShipFrames, &Sprite, &Transform), (With<Ship>, Without<SupCopy>)>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<SupCopy>, Without<Ship>)>,
    mut drawn: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<SupCopy>, Without<Ship>)>,
) {
    let Some(p1) = state.player_entity.filter(|_| active(&state)) else {
        for e in copies.drain(..) {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let Ok((pos, rot, frames, ship_sprite, ship_xf)) = ships.get(p1) else { return };
    if frames.frames.is_empty() {
        return;
    }
    if volleys.0 != state.key() {
        *volleys = (state.key(), 0);
    }
    if state.sup_volleys > volleys.1 {
        volleys.1 = state.sup_volleys;
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/supbl/sounds/wave_a01.wav")), PlaybackSettings::DESPAWN));
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let at = render_pos(pos.0, focus);
    let h = rot.sin.atan2(rot.cos);
    let t = render_phase_t(&state, &clock);
    while copies.len() < COPIES {
        copies.push(commands.spawn((SupCopy, Sprite::default(), Transform::default(), Visibility::Hidden)).id());
    }
    use std::f32::consts::{PI, TAU};
    let n = frames.frames.len();
    let nf = n as f32;
    let idx = (((-h) / TAU * nf).rem_euclid(nf).round() as usize) % n;
    let mut residual = h + idx as f32 * TAU / nf;
    if residual > PI {
        residual -= TAU;
    } else if residual < -PI {
        residual += TAU;
    }
    let green = Color::srgba(0.45, 1.0, 0.55, 0.55);
    for (k, &e) in copies.iter().enumerate() {
        let Some(off) = copy_offset(state.phase, t, h, k) else { continue };
        let Ok((mut s, mut xf, mut vis)) = drawn.get_mut(e) else { continue };
        *vis = Visibility::Visible;
        s.image = frames.frames[idx].clone();
        s.custom_size = ship_sprite.custom_size;
        s.color = green;
        xf.translation = (at + off).extend(0.48);
        xf.rotation = Quat::from_rotation_z(residual);
        xf.scale = ship_xf.scale;
        let ghost = Color::srgba(0.3, 1.0, 0.45, 0.3);
        commands.spawn((
            AsteroidGhost { remaining_s: 0.22, total_s: 0.22, base_color: ghost },
            Sprite { image: frames.frames[idx].clone(), color: ghost, custom_size: ship_sprite.custom_size, ..default() },
            Transform { translation: (at + off).extend(0.47), rotation: Quat::from_rotation_z(residual), scale: ship_xf.scale },
        ));
    }
}
