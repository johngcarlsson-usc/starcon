//! Druuge hyper combo: the broadside.
//!
//! A short frozen beat while the cannon glows white-hot, then the Mauler
//! lets loose two wide sprays of its shells straight ahead, half a second
//! apart. Each spray kicks the ship back (the Mauler's famous recoil, but
//! gentler than firing that many shells one by one would be).
//!
//! Sim (rolled back): spray count in `UltimateState::druuge_shots_fired`;
//! the shells are real projectiles; the recoil is a velocity change.
//! Render: a muzzle glow while charging, a flash, sound and shake per spray.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, h01, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KOHRAH_LOOK};
use super::{render_phase_t, render_pos, UltimateMeshes, UltimatePhase, UltimateSim, UltimateState, UltimateVariant};
use crate::fxlab::{spawn_ember, Ember, FxKit, ShotFx};
use crate::ship::{Ship, SC2_RANGE_SCALE, SC2_VEL_SCALE};

/// Frozen beat: the cannon charges.
pub(super) const DRUUGE_CHARGE_S: f32 = 0.6;
/// The two sprays, time running.
pub(super) const DRUUGE_SPIN_S: f32 = 1.2;
/// Short tail before the pilot gets the ship back.
pub(super) const DRUUGE_COLLAPSE_S: f32 = 0.15;

const SPRAYS: usize = 2;
const SPRAY_AT: [f32; SPRAYS] = [0.1, 0.6];
/// Shells per spray and the fan's half-angle (rad).
const SHELLS: usize = 7;
const FAN: f32 = 0.42;
/// Canon Druuge cannon: velocity 120, range 40, damage 6.
const SHOT_SPEED: f32 = 120.0 * SC2_VEL_SCALE;
const SHOT_LIFE: f32 = (40.0 * SC2_RANGE_SCALE) / SHOT_SPEED;
const SHOT_DAMAGE: i32 = 6;
const MUZZLE: f32 = 30.0;
/// Recoil per spray: 1.5 canon shells' worth (DriftVelocity 375), not 7.
const SPRAY_RECOIL: f32 = 1.5 * 375.0 * SC2_VEL_SCALE;

pub(super) fn build(app: &mut App) {
    app.init_resource::<DruugeFx>()
        .add_systems(
            UltimateSim,
            tick_druuge_sprays
                .after(super::advance_ultimate)
                .run_if(in_state(crate::AppState::InMatch))
                .run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(Update, drive_druuge_fx.after(super::sync_ultimate_fx));
}

/// The broadside never spins the ship.
pub(super) fn forced_spin(_state: &UltimateState) -> Option<f32> {
    None
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

/// Fire each spray when its time comes: a fan of shells from the nose,
/// and a kick backwards.
fn tick_druuge_sprays(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut ships: Query<(&Position, &Rotation, &mut LinearVelocity, &Mass), With<Ship>>,
) {
    if state.variant != UltimateVariant::Druuge {
        return;
    }
    if state.phase == UltimatePhase::DruugeCharging && state.phase_ticks == 0 {
        state.druuge_shots_fired = 0;
        state.druuge_omega = 0.0;
    }
    if state.phase != UltimatePhase::DruugeBarrage {
        return;
    }
    let k = state.druuge_shots_fired;
    if k >= SPRAYS || state.phase_timer_s + 1e-4 < SPRAY_AT[k] {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((pos, rot, mut vel, mass)) = ships.get_mut(p1) else { return };
    let heading = rot.sin.atan2(rot.cos);
    // The second spray fills the gaps of the first.
    let stagger = if k % 2 == 1 { 0.5 } else { 0.0 };
    for i in 0..SHELLS {
        let f = (i as f32 + stagger) / (SHELLS as f32 - 1.0 + stagger * 2.0);
        let th = heading + FAN * (2.0 * f - 1.0);
        let face = Vec2::new(-th.sin(), th.cos());
        let at = wrap_pos(pos.0 + face * MUZZLE);
        commands.spawn((
            crate::ship::Projectile { owner: p1, damage: SHOT_DAMAGE, lifetime: SHOT_LIFE },
            ShotFx { color: Vec3::new(2.0, 0.85, 0.3), flash: 22.0, tracer: 12.0, smoke: false },
            Sprite { image: assets.load("ships/druma/sprites/shot_a01.png"), custom_size: Some(Vec2::splat(12.0)), ..default() },
            Transform::from_translation(at.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle(6.0),
            Sensor,
            Mass(1.0),
            Position(at),
            Rotation::radians(th),
            LinearVelocity(face * SHOT_SPEED),
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ));
    }
    let fwd = Vec2::new(-rot.sin, rot.cos);
    vel.0 -= fwd * SPRAY_RECOIL / mass.0.max(0.0001);
    state.druuge_shots_fired += 1;
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct DruugeFx {
    key: Option<(Entity, u64)>,
    glow: Option<(Entity, Handle<HyperBeamMaterial>)>,
    volleys: usize,
    n: u32,
}

const HUB_LOOK: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 0.95, 0.75),
    mid: Vec3::new(1.0, 0.5, 0.1),
    edge: Vec3::new(0.8, 0.15, 0.05),
    ..KOHRAH_LOOK
};

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn drive_druuge_fx(
    state: Res<UltimateState>,
    clock: Res<super::UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<DruugeFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    ships: Query<(&Position, &Rotation), (With<Ship>, Without<HyperBeamQuad>)>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<HyperBeamQuad>, Without<Ship>)>,
    mut quads: Query<(&mut Transform, &mut Visibility), (With<HyperBeamQuad>, Without<Ship>)>,
    kit: Option<Res<FxKit>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
) {
    let active = state.variant == UltimateVariant::Druuge
        && matches!(
            state.phase,
            UltimatePhase::DruugeCharging | UltimatePhase::DruugeBarrage | UltimatePhase::DruugeCollapse
        );
    let key = state.key();
    if !active || fx.key != key {
        if let Some((e, _)) = fx.glow.take() {
            commands.entity(e).try_despawn();
        }
        *fx = DruugeFx::default();
        if !active {
            return;
        }
        fx.key = key;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship_pos, rot)) = ships.get(p1) else { return };
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let t = render_phase_t(&state, &clock);
    let now = time.elapsed_secs();
    let fwd = Vec2::new(-rot.sin, rot.cos);
    let nose = render_pos(ship_pos.0, focus) + fwd * MUZZLE;

    if fx.glow.is_none() {
        let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
        let e = commands
            .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_translation(nose.extend(0.55))))
            .id();
        fx.glow = Some((e, mat));
    }
    // Muzzle glow: swells while charging, flares on each spray, then fades.
    let since = state
        .druuge_shots_fired
        .checked_sub(1)
        .map(|k| (t - SPRAY_AT[k]).max(0.0))
        .filter(|_| state.phase == UltimatePhase::DruugeBarrage);
    let k = match state.phase {
        UltimatePhase::DruugeCharging => (t / DRUUGE_CHARGE_S).clamp(0.0, 1.0),
        UltimatePhase::DruugeBarrage => 0.5 + since.map_or(0.0, |s| (1.0 - s * 4.0).max(0.0)),
        _ => (1.0 - t / DRUUGE_COLLAPSE_S).clamp(0.0, 1.0) * 0.4,
    };
    if let Some((e, m)) = fx.glow.clone() {
        if let Ok((mut xf, mut vis)) = quads.get_mut(e) {
            *vis = Visibility::Visible;
            let s = 70.0 * (0.3 + k) * (1.0 + 0.08 * (now * 37.0).sin());
            xf.translation = nose.extend(0.55);
            xf.rotation = Quat::from_rotation_z(now * 3.0);
            xf.scale = Vec3::new(s, s, 1.0);
        }
        if let Some(mat) = mats.get_mut(&m) {
            mat.u = beam_uniform(&HUB_LOOK, 2.0, now, 0.4 + 0.9 * k, 1.0, 3.0, 0.0);
        }
    }

    // A cannon report, flash and sparks per spray (deduped against rollback).
    if state.druuge_shots_fired > fx.volleys {
        fx.volleys = state.druuge_shots_fired;
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/druma/sounds/wave_a01.wav")), PlaybackSettings::DESPAWN));
        if let Some(s) = shake.as_mut() {
            s.add(0.18);
        }
        crate::fxlab::spawn_light_decay(&mut commands, nose, HUB_LOOK.mid, 200.0, 2.5, 0.12);
        if let Some(kit) = kit.as_ref() {
            for i in 0..24u32 {
                fx.n = fx.n.wrapping_add(1);
                let a = (h01(fx.n, i) - 0.5) * 1.2;
                let dir = Vec2::from_angle(a).rotate(fwd);
                spawn_ember(&mut commands, kit, nose, dir * (300.0 + 500.0 * h01(fx.n, i + 3)), Ember {
                    life: 0.25 + 0.25 * h01(fx.n, 7),
                    size0: 6.0,
                    size1: 1.0,
                    col0: LinearRgba::new(2.0, 1.6, 1.0, 1.0),
                    col1: LinearRgba::new(1.0, 0.3, 0.05, 0.0),
                    damp: 2.5,
                    stretch: 0.015,
                    z: 0.6,
                    ..default()
                });
            }
        }
    }
}
