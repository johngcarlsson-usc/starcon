//! Druuge hyper combo: the Catherine wheel.
//!
//! The Mauler splits into four copies of itself that swing out to a ring
//! round the spot where it stood, each facing along the rim (all the same
//! way round), and the ring becomes a firework turbine: every volley all
//! four cannons fire at once along the rim, and — the Mauler's famous
//! recoil — each volley kicks the wheel round faster instead of pushing
//! the ship back, so it starts lazy and ends in a fast whirl, spraying a
//! spiral of shells. Then the copies fly back into the ship, which keeps
//! some of the spin and lets it die away.
//!
//! Sim (rolled back): the wheel's centre, angle and angular velocity live
//! in `UltimateState` (`druuge_*`). The real Druuge is arm 0: its
//! `Position` / `Rotation` are driven round the centre every tick, its
//! velocity zeroed, the pilot locked out (`HyperActive`). Volleys spawn
//! real projectiles at all four muzzles, worked out from the wheel angle.
//! The three copies are render-only and can't be hit (only the real ship
//! can).
//!
//! Render: the copies are drawn with the Mauler's own rotation frames at
//! the other arms, with afterimage trails on all four, a glowing hub and
//! ring at the centre (no spokes or arms: the ships float free at the rim,
//! and the wheel never sits still during the unleash), a volley sound,
//! and a flash when the copies collapse back into the ship.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, h01, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KOHRAH_LOOK};
use super::{render_phase_t, render_pos, AsteroidGhost, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateSim, UltimateState, UltimateVariant, DT};
use crate::fxlab::{spawn_ember, Ember, FxKit, ShotFx};
use crate::ship::{Ship, SC2_RANGE_SCALE, SC2_VEL_SCALE};

/// Frozen beat: the copies swing out to the rim.
pub(super) const DRUUGE_CHARGE_S: f32 = 0.6;
/// The wheel spins and fires, time running.
pub(super) const DRUUGE_SPIN_S: f32 = 4.5;
/// The copies fly back into the ship.
pub(super) const DRUUGE_COLLAPSE_S: f32 = 0.4;

/// Wheel radius (wu). The Mauler's hull is a long tube (~70 nose to
/// tail), so at the suggested ~80 the four nearly touched and read as one
/// connected square/pinwheel; at 120 they float clearly apart.
const WHEEL_R: f32 = 120.0;
const ARMS: usize = 4;
/// Canon WeaponRate 10 frames = 0.5 s between volleys.
const VOLLEY_S: f32 = 10.0 / 20.0;
const FIRST_VOLLEY_S: f32 = 0.15;
/// Canon Druuge cannon: velocity 120, range 40, damage 6.
const SHOT_SPEED: f32 = 120.0 * SC2_VEL_SCALE;
const SHOT_LIFE: f32 = (40.0 * SC2_RANGE_SCALE) / SHOT_SPEED;
const SHOT_DAMAGE: i32 = 6;
const MUZZLE: f32 = 30.0;
/// Wheel spin (rad/s; negative = clockwise: the ships face
/// counter-clockwise along the rim and the recoil throws them backwards).
const OMEGA0: f32 = -0.5;
/// Spin added by each volley: the canon recoil (DriftVelocity 375) of
/// four cannons at once, turned into spin.
const KICK: f32 = 1.0;
const OMEGA_MAX: f32 = 9.0;
/// Mild angular damping (1/s).
const DAMP: f32 = 0.12;

pub(super) fn build(app: &mut App) {
    app.init_resource::<DruugeFx>()
        .add_systems(
            UltimateSim,
            tick_druuge_swing
                .after(super::advance_ultimate)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(
            FixedUpdate,
            tick_druuge_wheel.run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(Update, drive_druuge_fx.after(super::sync_ultimate_fx));
}

/// Forced spin for the collapse phase (the ship spins on the spot with
/// the wheel's leftover spin; `advance_ultimate` applies it).
pub(super) fn forced_spin(state: &UltimateState) -> Option<f32> {
    (state.variant == UltimateVariant::Druuge && state.phase == UltimatePhase::DruugeCollapse)
        .then_some(state.druuge_omega)
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

/// Arm `k`'s rim angle for wheel angle `a` (the ship there faces along
/// the rim, so its heading angle equals this).
fn arm_angle(a: f32, k: usize) -> f32 {
    a + k as f32 * std::f32::consts::TAU / ARMS as f32
}

fn swing_radius(t: f32) -> f32 {
    let k = (t / DRUUGE_CHARGE_S).clamp(0.0, 1.0);
    WHEEL_R * (1.0 - (1.0 - k).powi(3))
}

/// Frozen swing-out (UltimateSim): on the first tick fix the centre where
/// the Druuge stands and its heading as the wheel angle; then ease the
/// real ship out to the rim (the copies follow on the render side).
fn tick_druuge_swing(
    mut state: ResMut<UltimateState>,
    mut ships: Query<(&mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity), With<Ship>>,
) {
    if state.variant != UltimateVariant::Druuge || state.phase != UltimatePhase::DruugeCharging {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((mut pos, mut rot, mut vel, mut av)) = ships.get_mut(p1) else { return };
    if state.phase_ticks == 0 {
        state.druuge_center = pos.0;
        state.druuge_angle = rot.sin.atan2(rot.cos);
        state.druuge_omega = OMEGA0;
        state.druuge_shots_fired = 0;
    }
    let r = swing_radius((state.phase_ticks + 1) as f32 * DT);
    let a = state.druuge_angle;
    pos.0 = wrap_pos(state.druuge_center + Vec2::from_angle(a) * r);
    *rot = Rotation::radians(a);
    vel.0 = Vec2::ZERO;
    av.0 = 0.0;
}

/// The unleash (FixedUpdate): turn the wheel, drive the real ship round
/// the rim, and on each volley fire all four cannons along the rim (shots
/// inherit the rim's velocity, so the streams curl into a spiral) and kick
/// the wheel faster. In the collapse the ship just holds still (it spins
/// on the spot via `forced_spin`).
fn tick_druuge_wheel(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut ships: Query<(&mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity), With<Ship>>,
) {
    if state.variant != UltimateVariant::Druuge {
        return;
    }
    let collapse = state.phase == UltimatePhase::DruugeCollapse;
    if state.phase != UltimatePhase::DruugeBarrage && !collapse {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((mut pos, mut rot, mut vel, mut av)) = ships.get_mut(p1) else { return };
    vel.0 = Vec2::ZERO;
    if collapse {
        return;
    }
    state.druuge_angle = (state.druuge_angle + state.druuge_omega * DT).rem_euclid(std::f32::consts::TAU);
    state.druuge_omega *= (-DAMP * DT).exp();
    let (c, a, w) = (state.druuge_center, state.druuge_angle, state.druuge_omega);
    pos.0 = wrap_pos(c + Vec2::from_angle(a) * WHEEL_R);
    *rot = Rotation::radians(a);
    av.0 = 0.0;

    let due = FIRST_VOLLEY_S + state.druuge_shots_fired as f32 * VOLLEY_S;
    if state.phase_timer_s + 1e-4 < due || due > DRUUGE_SPIN_S - 0.2 {
        return;
    }
    for k in 0..ARMS {
        let th = arm_angle(a, k);
        let face = Vec2::new(-th.sin(), th.cos());
        let at = wrap_pos(c + Vec2::from_angle(th) * WHEEL_R + face * MUZZLE);
        let v = face * (SHOT_SPEED + w * WHEEL_R);
        commands.spawn((
            crate::ship::Projectile { owner: p1, damage: SHOT_DAMAGE, lifetime: SHOT_LIFE },
            ShotFx { color: Vec3::new(2.0, 0.85, 0.3), flash: 22.0, tracer: 12.0, smoke: false },
            Sprite {
                image: assets.load("ships/druma/sprites/shot_a01.png"),
                custom_size: Some(Vec2::splat(12.0)),
                ..default()
            },
            Transform::from_translation(at.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle(6.0),
            Sensor,
            Mass(1.0),
            Position(at),
            Rotation::radians(th),
            LinearVelocity(v),
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ));
    }
    state.druuge_shots_fired += 1;
    state.druuge_omega = (state.druuge_omega - KICK).max(-OMEGA_MAX);
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

/// Marker on a render-only wheel copy.
#[derive(Component)]
pub struct DruugeCopy;

#[derive(Resource, Default)]
struct DruugeFx {
    key: Option<(Entity, u64)>,
    copies: Vec<Entity>,
    hub: Option<(Entity, Handle<HyperBeamMaterial>)>,
    ring: Option<(Entity, Handle<HyperBeamMaterial>)>,
    volleys: usize,
    flashed: bool,
    n: u32,
}

const HUB_LOOK: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 0.95, 0.75),
    mid: Vec3::new(1.0, 0.5, 0.1),
    edge: Vec3::new(0.8, 0.15, 0.05),
    ..KOHRAH_LOOK
};

/// Frame index + leftover rotation for a hull heading `a` (the same
/// rounding `ship::swap_rotation_frame` uses).
fn hull_frame(a: f32, n: usize) -> (usize, f32) {
    use std::f32::consts::{PI, TAU};
    let nf = n as f32;
    let idx = (((-a) / TAU * nf).rem_euclid(nf).round() as usize) % n;
    let mut residual = a + idx as f32 * TAU / nf;
    if residual > PI {
        residual -= TAU;
    } else if residual < -PI {
        residual += TAU;
    }
    (idx, residual)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn drive_druuge_fx(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<DruugeFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    ships: Query<(&Position, &crate::ship::ShipFrames, &Sprite, &Transform), (With<Ship>, Without<DruugeCopy>, Without<HyperBeamQuad>)>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<DruugeCopy>, Without<HyperBeamQuad>, Without<Ship>)>,
    mut copies: Query<(&mut Transform, &mut Sprite, &mut Visibility), (With<DruugeCopy>, Without<Ship>, Without<HyperBeamQuad>)>,
    mut quads: Query<(&mut Transform, &mut Visibility), (With<HyperBeamQuad>, Without<DruugeCopy>, Without<Ship>)>,
    kit: Option<Res<FxKit>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
) {
    use std::f32::consts::TAU;
    let active = state.variant == UltimateVariant::Druuge
        && matches!(
            state.phase,
            UltimatePhase::DruugeCharging | UltimatePhase::DruugeBarrage | UltimatePhase::DruugeCollapse
        );
    let key = state.key();
    if !active || fx.key != key {
        let f = &mut *fx;
        for e in f.copies.drain(..).chain(f.hub.take().map(|h| h.0)).chain(f.ring.take().map(|h| h.0)) {
            commands.entity(e).try_despawn();
        }
        *fx = DruugeFx::default();
        if !active {
            return;
        }
        fx.key = key;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship_pos, frames, ship_sprite, ship_xf)) = ships.get(p1) else { return };
    if frames.frames.is_empty() {
        return;
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let t = render_phase_t(&state, &clock);
    let now = time.elapsed_secs();
    let centre = render_pos(state.druuge_center, focus);
    let ship_at = render_pos(ship_pos.0, focus);
    let spinning = state.phase == UltimatePhase::DruugeBarrage;
    // Smooth between sim ticks while the wheel turns.
    let a = state.druuge_angle + if spinning { state.druuge_omega * clock.frac() } else { 0.0 };
    let w = state.druuge_omega;

    if fx.copies.is_empty() {
        for _ in 1..ARMS {
            let e = commands
                .spawn((DruugeCopy, Sprite { image: frames.frames[0].clone(), ..default() }, Transform::from_translation(centre.extend(0.45)), Visibility::Hidden))
                .id();
            fx.copies.push(e);
        }
    }
    let mut quad = |z: f32, mats: &mut Assets<HyperBeamMaterial>| {
        let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
        let e = commands
            .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_translation(centre.extend(z))))
            .id();
        (e, mat)
    };
    if fx.hub.is_none() {
        fx.hub = Some(quad(0.42, &mut mats));
    }
    if fx.ring.is_none() {
        fx.ring = Some(quad(0.41, &mut mats));
    }

    // Where each arm is this frame, and how much of the copy shows.
    let collapse_k = if state.phase == UltimatePhase::DruugeCollapse {
        (t / DRUUGE_COLLAPSE_S).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let radius = match state.phase {
        UltimatePhase::DruugeCharging => swing_radius(t),
        _ => WHEEL_R,
    };
    let n = frames.frames.len();
    let mut hulls = vec![(ship_at, a)];
    for (i, &e) in fx.copies.iter().enumerate() {
        let th = arm_angle(a, i + 1);
        let rim = centre + Vec2::from_angle(th) * radius;
        let at = rim.lerp(ship_at, collapse_k * collapse_k);
        // A copy turns to match the ship as it flies home.
        let heading = th + (a - th) * collapse_k;
        hulls.push((at, heading));
        let Ok((mut xf, mut sprite, mut vis)) = copies.get_mut(e) else { continue };
        *vis = if collapse_k >= 0.98 { Visibility::Hidden } else { Visibility::Visible };
        let (idx, residual) = hull_frame(heading, n);
        sprite.image = frames.frames[idx].clone();
        sprite.custom_size = ship_sprite.custom_size;
        sprite.color = Color::srgba(1.0, 0.92, 0.8, 1.0 - 0.6 * collapse_k);
        xf.translation = at.extend(0.45);
        xf.rotation = Quat::from_rotation_z(residual);
        xf.scale = ship_xf.scale;
    }

    // Hub and ring: a firework turbine at the centre, livelier the faster
    // it spins. The ring sits well inside the rim so nothing links the
    // ships into a shape.
    let spin_k = (w.abs() / OMEGA_MAX).clamp(0.0, 1.0);
    let fade = 1.0 - collapse_k;
    let open = match state.phase {
        UltimatePhase::DruugeCharging => (t / DRUUGE_CHARGE_S).clamp(0.0, 1.0),
        _ => 1.0,
    };
    if let Some((e, m)) = fx.hub.clone() {
        if let Ok((mut xf, mut vis)) = quads.get_mut(e) {
            *vis = Visibility::Visible;
            let s = WHEEL_R * (0.8 + 0.6 * spin_k) * open * (1.0 + 0.1 * (now * 33.0).sin());
            xf.translation = centre.extend(0.42);
            xf.rotation = Quat::from_rotation_z(-a);
            xf.scale = Vec3::new(s, s, 1.0);
        }
        if let Some(mat) = mats.get_mut(&m) {
            mat.u = beam_uniform(&HUB_LOOK, 2.0, now, (0.7 + 0.8 * spin_k) * open * fade, 1.0, 3.0, 0.0);
        }
    }
    if let Some((e, m)) = fx.ring.clone() {
        if let Ok((mut xf, mut vis)) = quads.get_mut(e) {
            *vis = Visibility::Visible;
            let s = WHEEL_R * 0.8 * open;
            xf.translation = centre.extend(0.41);
            xf.rotation = Quat::from_rotation_z(a);
            xf.scale = Vec3::new(s, s, 1.0);
        }
        if let Some(mat) = mats.get_mut(&m) {
            mat.u = beam_uniform(&HUB_LOOK, 5.0, now, (0.5 + 0.9 * spin_k) * open * fade, 1.0, 1.0, a);
        }
    }

    // Afterimages: a fading copy of each hull every frame, longer the
    // faster it spins (reads as motion blur round the rim).
    if spinning || collapse_k > 0.0 {
        let life = 0.08 + 0.18 * spin_k;
        for &(at, heading) in &hulls {
            let (idx, residual) = hull_frame(heading, n);
            let col = Color::srgba(1.0, 0.6, 0.25, 0.25 + 0.3 * spin_k);
            commands.spawn((
                AsteroidGhost { remaining_s: life, total_s: life, base_color: col },
                Sprite { image: frames.frames[idx].clone(), color: col, custom_size: ship_sprite.custom_size, ..default() },
                Transform { translation: at.extend(0.4), rotation: Quat::from_rotation_z(residual), scale: ship_xf.scale },
            ));
        }
    }

    // A cannon report per volley (deduped: a rollback re-firing a volley
    // doesn't replay it).
    if state.druuge_shots_fired > fx.volleys {
        fx.volleys = state.druuge_shots_fired;
        commands.spawn((
            AudioPlayer::<AudioSource>(assets.load("ships/druma/sounds/wave_a01.wav")),
            PlaybackSettings::DESPAWN,
        ));
        if let Some(s) = shake.as_mut() {
            s.add(0.08 + 0.1 * spin_k);
        }
    }

    // The copies slam back into the ship with a flash.
    if collapse_k > 0.85 && !fx.flashed {
        fx.flashed = true;
        if let Some(s) = shake.as_mut() {
            s.add(0.35);
        }
        crate::fxlab::spawn_light_decay(&mut commands, ship_at, HUB_LOOK.mid, 220.0, 2.5, 0.12);
        if let Some(kit) = kit.as_ref() {
            for i in 0..40u32 {
                fx.n = fx.n.wrapping_add(1);
                let dir = Vec2::from_angle(h01(fx.n, i) * TAU);
                spawn_ember(&mut commands, kit, ship_at, dir * (250.0 + 500.0 * h01(fx.n, i + 3)), Ember {
                    life: 0.3 + 0.3 * h01(fx.n, 7),
                    size0: 7.0,
                    size1: 1.0,
                    col0: LinearRgba::new(2.0, 1.6, 1.0, 1.0),
                    col1: LinearRgba::new(1.0, 0.3, 0.05, 0.0),
                    damp: 2.0,
                    stretch: 0.015,
                    z: 0.6,
                    ..default()
                });
            }
        }
    }
}
