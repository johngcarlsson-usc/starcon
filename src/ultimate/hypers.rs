//! Three hyper combos built on the shared cinematic (see the parent
//! module for the phase machine and the rollback rules):
//!
//! - **Ur-Quan Kzer-Za** — one thick sustained column of fusion flame
//!   straight out of the Dreadnought's nose. The strongest of the three:
//!   heavy damage to anything in the column, enemy shots and asteroids in
//!   it are burnt away, and the target is shoved down the column.
//! - **Umgah** — the Drone's antimatter cone grown huge: wider and much
//!   weaker than the Kzer-Za column, and the Drone spins faster and faster
//!   while it fires, sweeping the cone round like a lawn sprinkler.
//! - **Kohr-Ah** — every spinning blade mine the Marauder has laid
//!   glows hot where it lies, eight more burst out of the Marauder's hull
//!   and fan out around it while time is stopped, then they are all flung
//!   at the enemy at high speed (like the Slylandro asteroid storm).
//!
//! Sim side (rolled back): the beams' damage is a fixed per-tick amount
//! derived from the phase tick counter, the column test is a wrap-aware
//! segment test, and the blades are ordinary `Projectile`s with a
//! `KohrAhBlade` marker. Nothing here depends on query order or on
//! wall-clock time. Render side: an additive shader column + muzzle flare
//! (`hyper_beam.wgsl`), fxlab embers / smoke / lights and camera shake — all in `Update`, reading the sim and never writing it.

use avian2d::prelude::*;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dKey, Material2dPlugin};

use super::{
    intercept_time, render_phase_t, render_pos, KohrAhBlade, UltRenderClock, UltimateMeshes,
    UltimatePhase, UltimateSim, UltimateState, UltimateVariant, DT,
};
use crate::fxlab::{spawn_ember, Ember, FxKit, ShotFx};
use crate::rollback::SimDespawnExt;
use crate::ship::{Crew, Ship};

// ----------------------------------------------------------------
// Tuning.
// ----------------------------------------------------------------

/// One forward beam combo.
pub(super) struct BeamSpec {
    /// Frozen wind-up before the beam (s).
    pub charge_s: f32,
    /// How long the beam fires, time running (s).
    pub beam_s: f32,
    /// Column length from the muzzle (wu).
    pub len: f32,
    /// Half-width of the damaging shape at the muzzle (wu).
    pub half_w: f32,
    /// Widening of the shape per unit of length: 0 = a straight column,
    /// > 0 = a cone (tan of its half-angle).
    pub cone_tan: f32,
    /// Crew damage per second to a ship in the column.
    pub dps: f32,
    /// Push down the column on a ship in it (wu/s²) ...
    pub knock: f32,
    /// ... up to this speed along the column (wu/s), so the target is
    /// driven back but stays in the burn.
    pub push_speed: f32,
    /// The firer drifts back at this speed while firing (wu/s).
    pub recoil: f32,
    /// Muzzle distance ahead of the ship centre (wu).
    pub nose: f32,
    // -- look --
    pub style: f32,
    pub core: Vec3,
    pub mid: Vec3,
    pub edge: Vec3,
    /// Drawn width of the beam quad (wu); flame tongues and the halo
    /// spill past the damaging column.
    pub quad_w: f32,
    /// Body radius as a fraction of the quad's half-width (for a cone:
    /// at the far end).
    pub body_r: f32,
    /// The drawn beam starts this far behind the muzzle (wu).
    pub back: f32,
    /// Muzzle flare size (wu).
    pub bloom: f32,
    /// Camera trauma scale.
    pub shake: f32,
    /// Ember / spark emission rate along the beam (per second).
    pub embers: f32,
}

/// Ur-Quan Kzer-Za fusion column: up to ~70 crew to a ship that sits in
/// it for the whole burn.
pub(super) const KZER: BeamSpec = BeamSpec {
    charge_s: 0.75,
    beam_s: 2.6,
    len: 1500.0,
    half_w: 62.0,
    cone_tan: 0.0,
    dps: 30.0,
    knock: 1400.0,
    push_speed: 260.0,
    recoil: 30.0,
    nose: 40.0,
    style: 0.0,
    core: Vec3::new(1.0, 0.97, 0.86),
    mid: Vec3::new(1.0, 0.6, 0.12),
    edge: Vec3::new(0.95, 0.24, 0.03),
    quad_w: 360.0,
    body_r: 0.42,
    back: 30.0,
    bloom: 280.0,
    shake: 0.6,
    embers: 170.0,
};

/// Umgah antimatter cone: the Drone's primary cone grown huge — 480
/// long, opening at 30° either side of the nose (about 570 across at the
/// far end). 14 crew/s, but only while the sweep is on the target (~10 in practice), and the Drone spins faster and faster while
/// it fires (`umgah_spin`), sweeping the cone round like a lawn
/// sprinkler, so a target only takes part of it.
pub(super) const UMGAH: BeamSpec = BeamSpec {
    charge_s: 0.5,
    beam_s: 2.4,
    len: 480.0,
    half_w: 10.0,
    cone_tan: 0.577,
    dps: 14.0,
    knock: 400.0,
    push_speed: 110.0,
    recoil: 0.0,
    nose: 22.0,
    style: 4.0,
    core: Vec3::new(0.85, 1.0, 0.95),
    mid: Vec3::new(0.12, 0.95, 0.7),
    edge: Vec3::new(0.6, 0.16, 1.0),
    quad_w: 720.0,
    body_r: 0.8,
    back: 0.0,
    bloom: 150.0,
    shake: 0.25,
    embers: 110.0,
};

/// Umgah spin while the cone fires (rad/s): starts lazy and accelerates
/// to `UMGAH_SPIN_MAX` by the end (the Arilou blade spins at 14).
const UMGAH_SPIN_MIN: f32 = 0.25;
pub(super) const UMGAH_SPIN_MAX: f32 = 9.0;
/// After the combo the spin dies away at this rate (1/s, exponential).
const UMGAH_SPIN_DECAY: f32 = 3.5;

/// The forced spin for the current phase of the cinematic, if any.
pub(super) fn forced_spin(state: &UltimateState) -> Option<f32> {
    if state.variant != UltimateVariant::Umgah || state.phase != UltimatePhase::UmgahBlast {
        return None;
    }
    Some(umgah_spin(state.phase_timer_s))
}

/// Umgah spin `t` seconds into the blast: 0.25 → 9 rad/s, ramping on a
/// t² curve so the last second is the wild part.
fn umgah_spin(t: f32) -> f32 {
    let k = (t / UMGAH.beam_s).clamp(0.0, 1.0);
    UMGAH_SPIN_MIN + (UMGAH_SPIN_MAX - UMGAH_SPIN_MIN) * k * k
}

/// Left on the Umgah when its combo ends: the leftover spin, dying away
/// (`tick_spin_down`) instead of snapping to a stop.
#[derive(Component, Debug, Clone)]
pub struct SpinDown {
    pub w: f32,
}

/// Spin the Drone down after its combo (sim). Runs after the player-input
/// system, which would otherwise zero the spin; the pilot gets the helm
/// back once it has died away.
fn tick_spin_down(mut commands: Commands, mut q: Query<(Entity, &mut SpinDown, &mut AngularVelocity)>) {
    for (e, mut s, mut av) in &mut q {
        s.w *= (-UMGAH_SPIN_DECAY * DT).exp();
        if s.w.abs() < 0.3 {
            commands.entity(e).try_remove::<SpinDown>();
            continue;
        }
        av.0 = s.w;
    }
}

/// Hull radius used by the column test (ships vary; this is generous).
const BEAM_SHIP_R: f32 = 26.0;
/// Beam strength ramps up over this long ...
const BEAM_RISE_S: f32 = 0.1;
/// ... and dies away over this long at the end.
const BEAM_FADE_S: f32 = 0.3;

pub(super) const KOHRAH_SHARPEN_S: f32 = 0.9;
pub(super) const KOHRAH_SLAUGHTER_S: f32 = 2.6;
/// Extra blades that burst out of the Marauder's hull.
/// Fan radius the hull blades end up at (wu), and how long they take.
const KOHRAH_FAN_R: f32 = 95.0;
const KOHRAH_FAN_S: f32 = 0.4;
const KOHRAH_PLANTED: usize = 8;
/// Slow enough to see coming and side-step.
const KOHRAH_SPEED_MIN: f32 = 1000.0;
const KOHRAH_SPEED_MAX: f32 = 1400.0;
/// How hard a flung blade steers onto the enemy (rad/s).
const KOHRAH_TURN: f32 = 1.0;
/// Up to 17 blades fly (9 laid + 8), so one crew each is plenty.
const KOHRAH_BLADE_DAMAGE: i32 = 1;

fn spec_for(variant: UltimateVariant) -> Option<&'static BeamSpec> {
    match variant {
        UltimateVariant::KzerZa => Some(&KZER),
        UltimateVariant::Umgah => Some(&UMGAH),
        _ => None,
    }
}

/// Beam strength 0..1 at `t` seconds into the firing phase. Shared by the
/// sim (damage while >= 0.5) and the render.
fn beam_power(spec: &BeamSpec, t: f32) -> f32 {
    let up = (t / BEAM_RISE_S).min(1.0);
    let down = ((spec.beam_s - t) / BEAM_FADE_S).clamp(0.0, 1.0);
    up.min(down)
}

/// Integer crew damage on phase tick `k` for a damage rate of `dps`:
/// the per-tick increments of `floor(dps * t)`, so the total is exact.
fn beam_tick_damage(dps: f32, k: u32) -> i32 {
    ((dps * (k + 1) as f32 * DT).floor() - (dps * k as f32 * DT).floor()) as i32
}

/// Is a disc of radius `r` at `p` inside the column from `origin` along
/// `dir`? Wrap-aware.
fn in_column(spec: &BeamSpec, origin: Vec2, dir: Vec2, p: Vec2, r: f32) -> bool {
    let d = crate::physics::min_image(p - origin);
    let along = d.dot(dir);
    // A cone ends in an arc round the muzzle (as drawn), a beam square.
    let reach = if spec.cone_tan > 0.0 { d.length() } else { along };
    along > -r
        && reach < spec.len + r
        && d.perp_dot(dir).abs() < half_width(spec, along.max(0.0)) + r
}

/// Half-width of the damaging shape `along` units from the muzzle.
fn half_width(spec: &BeamSpec, along: f32) -> f32 {
    spec.half_w + along * spec.cone_tan
}

fn forward(rot: &Rotation) -> Vec2 {
    Vec2::new(-rot.sin, rot.cos)
}

pub(super) fn build(app: &mut App) {
    app.add_plugins(Material2dPlugin::<HyperBeamMaterial>::default())
        .init_resource::<HyperBeamFx>()
        .init_resource::<KohrAhFx>()
        .add_systems(
            UltimateSim,
            tick_kohrah_gather
                .after(super::advance_ultimate)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(
            FixedUpdate,
            (tick_hyper_beam, tick_kohrah_launch, tick_kohrah_blades)
                .chain()
                .run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(
            FixedUpdate,
            tick_spin_down
                .after(crate::ship::apply_player_input)
                .run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(
            Update,
            (drive_hyper_beams, drive_kohrah_fx, play_phase_sounds).after(super::sync_ultimate_fx),
        );
}

// ----------------------------------------------------------------
// Beams (sim).
// ----------------------------------------------------------------

/// Kzer-Za / Umgah firing phase: the parent's lock holds the firer's
/// heading (Kzer-Za) or spins it (Umgah, `forced_spin`); it drifts back
/// slowly (or holds still), and everything in the shape burns:
/// column: enemy crew (a fixed amount per tick, shield-scaled), enemy
/// shots and asteroids. Ships in the column are shoved down it.
#[allow(clippy::too_many_arguments)]
fn tick_hyper_beam(
    state: Res<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut ships: Query<(Entity, &Ship, &Position, &Rotation, &mut LinearVelocity)>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut Crew>,
    asteroids: Query<(Entity, &Position), (With<crate::ship::Asteroid>, Without<Ship>)>,
    projectiles: Query<(Entity, &Position, &crate::ship::Projectile), Without<Ship>>,
) {
    let firing = matches!(
        (state.variant, state.phase),
        (UltimateVariant::KzerZa, UltimatePhase::KzerZaBeam)
            | (UltimateVariant::Umgah, UltimatePhase::UmgahBlast)
    );
    if !firing {
        return;
    }
    let Some(spec) = spec_for(state.variant) else { return };
    let Some(p1) = state.player_entity else { return };
    let Ok((_, firer, pos, rot, mut vel)) = ships.get_mut(p1) else { return };
    let slot = firer.player_slot;
    let dir = forward(rot);
    let origin = pos.0 + dir * spec.nose;
    vel.0 = -dir * spec.recoil;

    if beam_power(spec, state.phase_timer_s) < 0.5 {
        return;
    }
    let dmg = beam_tick_damage(spec.dps, state.phase_ticks);
    for (e, ship, p, _, mut v) in &mut ships {
        if e == p1 || !crate::ship::hostile(ship.player_slot, slot) || !in_column(spec, origin, dir, p.0, BEAM_SHIP_R) {
            continue;
        }
        if dmg > 0 {
            let factor = shields.get(e).map(|s| s.damage_factor).unwrap_or(1.0);
            let d = ((dmg as f32 * factor).round() as i32).max(0);
            if let Ok(mut crew) = crews.get_mut(e) {
                crew.current = (crew.current - d).max(0);
            }
        }
        let push_dir = if spec.cone_tan > 0.0 {
            crate::physics::min_image(p.0 - origin).normalize_or(dir)
        } else {
            dir
        };
        let along = v.0.dot(push_dir);
        if along < spec.push_speed {
            v.0 += push_dir * (spec.knock * DT).min(spec.push_speed - along);
        }
    }
    for (e, p) in &asteroids {
        if in_column(spec, origin, dir, p.0, 18.0) {
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, p.0, 24.0);
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
        }
    }
    for (e, p, proj) in &projectiles {
        if proj.owner != p1 && in_column(spec, origin, dir, p.0, 6.0) {
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, p.0, 10.0);
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
        }
    }
}

// ----------------------------------------------------------------
// Kohr-Ah blade storm (sim).
// ----------------------------------------------------------------

/// Nearest ship not on `slot`'s side to `from` (wrap-aware; ties by slot
/// then ship key, never query order): (position, velocity).
fn nearest_enemy<'a>(
    ships: impl Iterator<Item = (Entity, &'a Ship, &'a Position, &'a LinearVelocity)>,
    firer: Entity,
    slot: usize,
    from: Vec2,
) -> Option<(Vec2, Vec2)> {
    ships
        .filter(|(e, s, ..)| *e != firer && crate::ship::hostile(s.player_slot, slot))
        .map(|(_, s, p, v)| {
            let d2 = crate::physics::min_image(p.0 - from).length_squared();
            (d2, s.player_slot, crate::rng::ship_key(s.player_slot, p.0), p.0, v.0)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
        .map(|(_, _, _, p, v)| (p, v))
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

/// First tick of KohrAhSharpening (frozen): sweep up every blade mine the
/// Marauder has out (dropped passive blades and the one it is carrying;
/// they stay where they are), and spawn `KOHRAH_PLANTED` more inside the
/// hull. For the rest of the frozen beat those burst out and fan round the
/// ship (ease-out to `KOHRAH_FAN_R`), then everything waits, glowing, for
/// the release.
#[allow(clippy::type_complexity)]
fn tick_kohrah_gather(
    state: Res<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(&Ship, &Position)>,
    mut carriers: Query<&mut crate::ship::KohrAhBladeCarrier>,
    mut blades: Query<
        (
            Entity,
            &mut crate::ship::Projectile,
            &mut LinearVelocity,
            Has<crate::ship::KohrAhBladePassive>,
        ),
        Without<Ship>,
    >,
    mut fans: Query<(&KohrAhBlade, &mut Position), Without<Ship>>,
    rotations: Query<&Rotation, With<Ship>>,
) {
    if state.variant != UltimateVariant::KohrAh || state.phase != UltimatePhase::KohrAhSharpening {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship, pos)) = ships.get(p1) else { return };
    if state.phase_ticks > 0 {
        // Burst out of the hull and fan round it.
        let k = (state.phase_timer_s / KOHRAH_FAN_S).min(1.0);
        let r = 14.0 + (KOHRAH_FAN_R - 14.0) * (1.0 - (1.0 - k).powi(3));
        for (blade, mut bp) in &mut fans {
            if let (true, Some(a)) = (blade.owner == p1, blade.fan) {
                bp.0 = wrap_pos(pos.0 + Vec2::from_angle(a) * r);
            }
        }
        return;
    }
    // The carried blade is handed over to the combo: forget it so the
    // release of FIRE doesn't turn it back into a passive mine.
    let carried = carriers.get_mut(p1).ok().and_then(|mut c| c.current.take());
    let mut swept = 0;
    for (e, mut proj, mut vel, passive) in &mut blades {
        if proj.owner != p1 || !(passive || carried == Some(e)) {
            continue;
        }
        proj.lifetime = KOHRAH_SLAUGHTER_S + 0.4;
        proj.damage = KOHRAH_BLADE_DAMAGE;
        vel.0 = Vec2::ZERO;
        commands
            .entity(e)
            .try_remove::<crate::ship::KohrAhBladePassive>()
            .try_insert(KohrAhBlade { owner: p1, speed: 0.0, fan: None });
        swept += 1;
    }
    // Fan slots evenly round the hull, starting at the nose.
    let heading = rotations.get(p1).map(|r| r.sin.atan2(r.cos)).unwrap_or(0.0) + std::f32::consts::FRAC_PI_2;
    for i in 0..KOHRAH_PLANTED {
        let a = heading + i as f32 * std::f32::consts::TAU / KOHRAH_PLANTED as f32;
        spawn_blade(&mut commands, &assets, p1, wrap_pos(pos.0 + Vec2::from_angle(a) * 14.0), a);
    }
    debug!("Kohr-Ah combo: P{} swept {} blades, {} from the hull", ship.player_slot + 1, swept, KOHRAH_PLANTED);
}

/// A Kohr-Ah blade mine like the primary's (`ship::tick_kohma_blade`),
/// parked at `at` for the combo.
fn spawn_blade(commands: &mut Commands, assets: &AssetServer, owner: Entity, at: Vec2, fan: f32) {
    commands.spawn((
        crate::ship::Projectile {
            owner,
            damage: KOHRAH_BLADE_DAMAGE,
            lifetime: KOHRAH_SLAUGHTER_S + 0.4,
        },
        KohrAhBlade { owner, speed: 0.0, fan: Some(fan) },
        Sprite {
            image: assets.load("ships/kohma/sprites/shot_a01.png"),
            color: Color::srgb(1.0, 0.85, 0.4),
            custom_size: Some(Vec2::splat(28.0)),
            ..default()
        },
        Transform::from_translation(at.extend(0.5)),
        RigidBody::Dynamic,
        Collider::circle(12.0),
        Sensor,
        Mass(1.0),
        Position(at),
        Rotation::radians(0.0),
        LinearVelocity(Vec2::ZERO),
        AngularVelocity(8.0),
        LinearDamping(0.0),
        AngularDamping(0.0),
        CollisionEventsEnabled,
    ));
}

/// First tick of KohrAhSlaughter: fling every combo blade at the nearest
/// enemy along a predicted intercept, each at its own (keyed-random) high
/// speed.
fn tick_kohrah_launch(
    state: Res<UltimateState>,
    rand: crate::rng::SimRand,
    ships: Query<(Entity, &Ship, &Position, &LinearVelocity)>,
    mut blades: Query<
        (&mut KohrAhBlade, &Position, &mut LinearVelocity, &mut AngularVelocity),
        Without<Ship>,
    >,
) {
    if state.variant != UltimateVariant::KohrAh
        || state.phase != UltimatePhase::KohrAhSlaughter
        || state.phase_ticks != 0
    {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, firer, fpos, _)) = ships.get(p1) else { return };
    let target = nearest_enemy(ships.iter(), p1, firer.player_slot, fpos.0);
    for (mut blade, pos, mut vel, mut ang) in &mut blades {
        if blade.owner != p1 {
            continue;
        }
        let mut rng = rand.keyed(crate::rng::salt("kohrah_fling"), crate::rng::pos_key(pos.0));
        let speed = KOHRAH_SPEED_MIN + rng.f32() * (KOHRAH_SPEED_MAX - KOHRAH_SPEED_MIN);
        let dir = match target {
            Some((tp, tv)) => {
                let delta = crate::physics::min_image(tp - pos.0);
                match intercept_time(delta, tv, speed) {
                    Some(tau) => (delta + tv * tau).normalize_or(delta.normalize_or(Vec2::Y)),
                    None => delta.normalize_or(Vec2::Y),
                }
            }
            None => crate::physics::min_image(pos.0 - fpos.0).normalize_or(Vec2::Y),
        };
        vel.0 = dir * speed;
        ang.0 = if rng.bool() { 30.0 } else { -30.0 };
        blade.speed = speed;
    }
}

/// While KohrAhSlaughter runs, steer each flung blade onto the nearest
/// enemy (limited turn rate, constant speed).
fn tick_kohrah_blades(
    state: Res<UltimateState>,
    ships: Query<(Entity, &Ship, &Position, &LinearVelocity)>,
    mut blades: Query<(&KohrAhBlade, &Position, &mut LinearVelocity), Without<Ship>>,
) {
    if state.variant != UltimateVariant::KohrAh
        || state.phase != UltimatePhase::KohrAhSlaughter
        || state.phase_ticks == 0
    {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, firer, fpos, _)) = ships.get(p1) else { return };
    let Some((tp, _)) = nearest_enemy(ships.iter(), p1, firer.player_slot, fpos.0) else { return };
    let max_turn = KOHRAH_TURN * DT;
    for (blade, pos, mut vel) in &mut blades {
        if blade.owner != p1 || blade.speed <= 0.0 {
            continue;
        }
        let want = crate::physics::min_image(tp - pos.0);
        let cur = vel.0.normalize_or(Vec2::Y);
        let Some(want) = want.try_normalize() else { continue };
        let turn = cur.angle_to(want).clamp(-max_turn, max_turn);
        vel.0 = Vec2::from_angle(turn).rotate(cur) * blade.speed;
    }
}

// ----------------------------------------------------------------
// Render: shader material.
// ----------------------------------------------------------------

#[derive(Clone, Copy, ShaderType, Debug, Default)]
pub struct HyperBeamUniform {
    core: Vec4,
    mid: Vec4,
    edge: Vec4,
    /// x time, y intensity, z style, w aspect (length / width).
    params: Vec4,
    /// x seed, y body radius, z ignition flash.
    params2: Vec4,
}

/// Additive beam / flare material (`hyper_beam.wgsl`).
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct HyperBeamMaterial {
    #[uniform(0)]
    pub(super) u: HyperBeamUniform,
}

impl HyperBeamMaterial {
    pub(super) fn new(u: HyperBeamUniform) -> Self {
        Self { u }
    }
}

impl Material2d for HyperBeamMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/hyper_beam.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: Material2dKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        crate::fxlab::additive(descriptor);
        Ok(())
    }
}

pub(super) fn beam_uniform(spec: &BeamSpec, style: f32, t: f32, intensity: f32, aspect: f32, seed: f32, flash: f32) -> HyperBeamUniform {
    HyperBeamUniform {
        core: spec.core.extend(1.0),
        mid: spec.mid.extend(1.0),
        edge: spec.edge.extend(1.0),
        params: Vec4::new(t, intensity, style, aspect),
        params2: Vec4::new(seed, spec.body_r, flash, spec.half_w / (spec.quad_w * 0.5)),
    }
}

/// A uniform from plain colours and raw parameters (see the shader header).
pub(super) fn look_uniform(colors: [Vec3; 3], params: Vec4, params2: Vec4) -> HyperBeamUniform {
    HyperBeamUniform {
        core: colors[0].extend(1.0),
        mid: colors[1].extend(1.0),
        edge: colors[2].extend(1.0),
        params,
        params2,
    }
}

/// Marker on the beam / flare quads.
#[derive(Component)]
pub struct HyperBeamQuad;

/// Render bookkeeping for the beam combos (not rolled back).
#[derive(Resource, Default)]
struct HyperBeamFx {
    key: Option<(Entity, u64)>,
    beam: Option<(Entity, Handle<HyperBeamMaterial>)>,
    flare: Option<(Entity, Handle<HyperBeamMaterial>)>,
    ignited: bool,
    emit: f32,
    smoke: f32,
    light: f32,
    hit: f32,
    n: u32,
}

/// Tiny render-side hash (never used by the sim).
pub(super) fn h01(n: u32, k: u32) -> f32 {
    (crate::rng::mix64(((n as u64) << 32) ^ k as u64) >> 40) as f32 / (1u64 << 24) as f32
}

fn lin(v: Vec3, k: f32, a: f32) -> LinearRgba {
    LinearRgba::new(v.x * k, v.y * k, v.z * k, a)
}

/// Draw the Kzer-Za / Umgah charge-up and beam: the shader column, the
/// muzzle flare, embers streaming down the beam, smoke rolling off it,
/// sparks where it hits, lights on nearby hulls, a white-hot ignition
/// burst and a sustained camera rattle.
#[allow(clippy::too_many_arguments)]
fn drive_hyper_beams(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<HyperBeamFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    ships: Query<(Entity, &Ship, &Position, &Rotation)>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<HyperBeamQuad>)>,
    mut quads: Query<(&mut Transform, &mut Visibility), With<HyperBeamQuad>>,
    kit: Option<Res<FxKit>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
) {
    let stage = match (state.variant, state.phase) {
        (UltimateVariant::KzerZa, UltimatePhase::KzerZaCharging)
        | (UltimateVariant::Umgah, UltimatePhase::UmgahCharging) => Some(false),
        (UltimateVariant::KzerZa, UltimatePhase::KzerZaBeam)
        | (UltimateVariant::Umgah, UltimatePhase::UmgahBlast) => Some(true),
        _ => None,
    };
    let key = state.key();
    if stage.is_none() || fx.key != key {
        for (e, _) in fx.beam.take().into_iter().chain(fx.flare.take()) {
            commands.entity(e).try_despawn();
        }
        *fx = HyperBeamFx::default();
        if stage.is_none() {
            return;
        }
        fx.key = key;
    }
    let Some(firing) = stage else { return };
    let Some(spec) = spec_for(state.variant) else { return };
    let Some(p1) = state.player_entity else { return };
    let Ok((_, firer, pos, rot)) = ships.get(p1) else { return };
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let dir = forward(rot);
    let side = dir.perp();
    let origin = render_pos(pos.0, focus) + dir * spec.nose;
    let angle = dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2;
    let now = time.elapsed_secs();
    let dt = time.delta_secs().min(0.05);
    let seed = (state.start_tick % 97) as f32 * 1.37;
    let t = render_phase_t(&state, &clock);

    // Spawn the quads on first use (hidden until posed).
    let mut quad = |z: f32, mats: &mut Assets<HyperBeamMaterial>| {
        let mat = mats.add(HyperBeamMaterial { u: HyperBeamUniform::default() });
        let e = commands
            .spawn((
                HyperBeamQuad,
                Mesh2d(meshes.quad.clone()),
                MeshMaterial2d(mat.clone()),
                Transform::from_translation(origin.extend(z)),
                Visibility::Hidden,
            ))
            .id();
        (e, mat)
    };
    if fx.beam.is_none() {
        fx.beam = Some(quad(0.62, &mut mats));
    }
    if fx.flare.is_none() {
        fx.flare = Some(quad(0.63, &mut mats));
    }
    let (beam_e, beam_m) = fx.beam.clone().unwrap();
    let (flare_e, flare_m) = fx.flare.clone().unwrap();

    let (beam_i, flare_i, flare_size, flash, width_k) = if !firing {
        let k = (t / spec.charge_s).clamp(0.0, 1.0);
        let flicker = 1.0 + 0.12 * (now * 41.0).sin() + 0.08 * (now * 67.0).sin();
        (0.0, (0.35 + 1.3 * k * k) * flicker, spec.bloom * (0.2 + 0.55 * k) * flicker, 0.0, 0.0)
    } else {
        let p = beam_power(spec, t);
        let ignite = (-t * 9.0).exp();
        let open = 0.55 + 0.45 * (t / 0.08).min(1.0);
        let fade = 0.35 + 0.65 * ((spec.beam_s - t) / BEAM_FADE_S).clamp(0.0, 1.0);
        let wob = 1.0 + 0.05 * (now * 37.0).sin() + 0.03 * (now * 59.0).sin();
        let flicker = 1.0 + 0.15 * (now * 31.0).sin();
        (
            p * (1.0 + 0.4 * ignite),
            p * 1.3 * flicker + ignite,
            spec.bloom * (0.85 + 0.5 * ignite) * flicker * p.max(0.25),
            ignite,
            open * fade * wob * (1.0 + 0.3 * ignite),
        )
    };

    // Beam column.
    if let Ok((mut xf, mut vis)) = quads.get_mut(beam_e) {
        let show = beam_i > 0.002;
        *vis = if show { Visibility::Visible } else { Visibility::Hidden };
        if show {
            let w = spec.quad_w * width_k;
            let qlen = spec.len + 2.0 * spec.back;
            xf.translation = (origin + dir * (spec.len * 0.5 - spec.back)).extend(0.62);
            xf.rotation = Quat::from_rotation_z(angle);
            xf.scale = Vec3::new(w, qlen, 1.0);
            if let Some(m) = mats.get_mut(&beam_m) {
                m.u = beam_uniform(spec, spec.style, now, beam_i, qlen / w.max(1.0), seed, flash);
            }
        }
    }
    // Muzzle flare.
    if let Ok((mut xf, mut vis)) = quads.get_mut(flare_e) {
        *vis = Visibility::Visible;
        xf.translation = origin.extend(0.63);
        xf.rotation = Quat::from_rotation_z(now * 0.7);
        xf.scale = Vec3::new(flare_size, flare_size, 1.0);
        if let Some(m) = mats.get_mut(&flare_m) {
            m.u = beam_uniform(spec, 2.0, now, flare_i, 1.0, seed, 0.0);
        }
    }

    let Some(kit) = kit else { return };
    let hot = lin(spec.core, 2.2, 1.0);
    let warm = lin(spec.mid, 1.8, 1.0);
    let cool = lin(spec.edge, 0.8, 0.0);
    if !firing {
        // Energy streaks pulled into the muzzle.
        let k = (t / spec.charge_s).clamp(0.0, 1.0);
        fx.emit += dt * spec.embers * (0.4 + k);
        while fx.emit >= 1.0 {
            fx.emit -= 1.0;
            fx.n = fx.n.wrapping_add(1);
            let a = h01(fx.n, 1) * std::f32::consts::TAU;
            let r = spec.bloom * (0.8 + 0.8 * h01(fx.n, 2));
            let at = origin + Vec2::from_angle(a) * r;
            let tangent = Vec2::from_angle(a).perp() * (80.0 + 120.0 * h01(fx.n, 3));
            spawn_ember(&mut commands, &kit, at, tangent, Ember {
                life: 0.45,
                size0: 3.0 + 4.0 * h01(fx.n, 4),
                size1: 7.0,
                col0: warm,
                col1: hot,
                damp: 1.5,
                stretch: 0.02,
                fade_in: 0.3,
                attract: Some((origin, 2600.0 * (spec.bloom / 280.0))),
                z: 0.64,
                ..default()
            });
        }
        if let Some(s) = shake.as_mut() {
            s.add(dt * spec.shake * 0.5 * k);
        }
        return;
    }

    // ---- Firing ----
    let p = beam_power(spec, t);
    if !fx.ignited {
        fx.ignited = true;
        if let Some(s) = shake.as_mut() {
            s.add(spec.shake * 1.1);
        }
        for i in 0..(spec.embers * 0.25) as u32 {
            fx.n = fx.n.wrapping_add(1);
            let a = (h01(fx.n, i) - 0.5) * 2.2;
            let v = Vec2::from_angle(a).rotate(dir) * (500.0 + 900.0 * h01(fx.n, i + 7));
            spawn_ember(&mut commands, &kit, origin, v, Ember {
                life: 0.35 + 0.3 * h01(fx.n, 9),
                size0: 8.0,
                size1: 1.0,
                col0: if i % 3 == 0 { hot } else { warm },
                col1: cool,
                damp: 2.5,
                stretch: 0.015,
                z: 0.64,
                ..default()
            });
        }
    }
    if p <= 0.02 {
        return;
    }
    if let Some(s) = shake.as_mut() {
        s.add(dt * spec.shake * 1.7 * p);
    }
    // Embers streaming down the column.
    fx.emit += dt * spec.embers * p;
    while fx.emit >= 1.0 {
        fx.emit -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let along = spec.len * 0.85 * h01(fx.n, 1).powf(1.4);
        let off = (h01(fx.n, 2) - 0.5) * 2.0 * half_width(spec, along) * 1.1;
        let at = origin + dir * along + side * off;
        let out = (dir * along.max(1.0) + side * off * spec.cone_tan.min(1.0)).normalize_or(dir);
        let v = out * (450.0 + 900.0 * h01(fx.n, 3)) + side * off.signum() * (40.0 + 220.0 * h01(fx.n, 4));
        let c0 = if h01(fx.n, 5) < 0.4 { hot } else { warm };
        spawn_ember(&mut commands, &kit, at, v, Ember {
            life: 0.25 + 0.3 * h01(fx.n, 6),
            size0: 4.0 + 6.0 * h01(fx.n, 7),
            size1: 1.0,
            col0: c0,
            col1: cool,
            damp: 1.2,
            stretch: 0.012,
            z: 0.64,
            ..default()
        });
    }
    // Smoke (flame) or violet motes (antimatter) rolling off the edges.
    fx.smoke += dt * spec.embers * 0.18 * p;
    while fx.smoke >= 1.0 {
        fx.smoke -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let along = spec.len * 0.8 * h01(fx.n, 1);
        let sgn = if h01(fx.n, 2) < 0.5 { -1.0 } else { 1.0 };
        let at = origin + dir * along + side * sgn * half_width(spec, along) * (1.0 + 0.5 * h01(fx.n, 3));
        let v = side * sgn * (30.0 + 60.0 * h01(fx.n, 4)) + dir * 90.0;
        let ember = if spec.style < 0.5 {
            Ember {
                life: 0.9 + 0.6 * h01(fx.n, 5),
                size0: 30.0,
                size1: 95.0,
                col0: LinearRgba::new(0.42, 0.24, 0.12, 0.32),
                col1: LinearRgba::new(0.12, 0.1, 0.1, 0.0),
                damp: 0.8,
                spin: (h01(fx.n, 6) - 0.5) * 1.5,
                fade_in: 0.15,
                smoke: Some((h01(fx.n, 7) * 4.0) as u8),
                z: 0.3,
                ..default()
            }
        } else {
            Ember {
                life: 0.5 + 0.4 * h01(fx.n, 5),
                size0: 10.0,
                size1: 2.0,
                col0: lin(spec.edge, 2.0, 1.0),
                col1: lin(spec.mid, 1.0, 0.0),
                damp: 1.0,
                z: 0.64,
                ..default()
            }
        };
        spawn_ember(&mut commands, &kit, at, v, ember);
    }
    // Light the hulls along the column.
    fx.light += dt;
    if fx.light >= 0.05 {
        fx.light = 0.0;
        for k in 0..4 {
            let at = origin + dir * spec.len * (0.08 + 0.25 * k as f32);
            let r = half_width(spec, spec.len * (0.08 + 0.25 * k as f32)) * 4.5;
            crate::fxlab::spawn_light_decay(&mut commands, at, spec.mid, r.min(400.0), 1.3 * p, 0.06);
        }
    }
    // Splash where it hits a ship.
    let cam_origin = origin;
    let sim_origin = pos.0 + dir * spec.nose;
    fx.hit += dt * 140.0 * p;
    let mut burst = 0;
    while fx.hit >= 1.0 {
        fx.hit -= 1.0;
        burst += 1;
    }
    if burst == 0 {
        return;
    }
    for (e, ship, sp, _) in &ships {
        if e == p1 || !crate::ship::hostile(ship.player_slot, firer.player_slot) || !in_column(spec, sim_origin, dir, sp.0, BEAM_SHIP_R) {
            continue;
        }
        let at = cam_origin + crate::physics::min_image(sp.0 - sim_origin);
        for _ in 0..burst {
            fx.n = fx.n.wrapping_add(1);
            let a = (h01(fx.n, 1) - 0.5) * 2.6;
            let v = Vec2::from_angle(a).rotate(dir) * (300.0 + 700.0 * h01(fx.n, 2))
                + side * (h01(fx.n, 3) - 0.5) * 900.0;
            spawn_ember(&mut commands, &kit, at, v, Ember {
                life: 0.2 + 0.25 * h01(fx.n, 4),
                size0: 6.0 + 5.0 * h01(fx.n, 5),
                size1: 1.0,
                col0: if h01(fx.n, 6) < 0.3 { hot } else { warm },
                col1: cool,
                damp: 2.0,
                stretch: 0.016,
                z: 0.65,
                ..default()
            });
        }
        crate::fxlab::spawn_light_decay(&mut commands, at, spec.core, 160.0, 2.0 * p, 0.05);
    }
}

// ----------------------------------------------------------------
// Render: Kohr-Ah blade storm.
// ----------------------------------------------------------------

/// Render bookkeeping for the Kohr-Ah combo (not rolled back).
#[derive(Resource, Default)]
struct KohrAhFx {
    /// Glow halo under each combo blade: blade → (halo, material).
    halos: bevy::platform::collections::HashMap<Entity, (Entity, Handle<HyperBeamMaterial>)>,
    /// Targeting line from each blade to the enemy while time is stopped.
    lines: bevy::platform::collections::HashMap<Entity, (Entity, Handle<HyperBeamMaterial>)>,
    /// Cinematic whose launch already rattled the camera.
    shaken: Option<(Entity, u64)>,
    emit: f32,
    n: u32,
}

pub(super) const KOHRAH_LOOK: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 0.95, 0.8),
    mid: Vec3::new(1.0, 0.55, 0.12),
    edge: Vec3::new(0.9, 0.18, 0.04),
    body_r: 0.0,
    ..KZER
};

/// Dress the Kohr-Ah combo's blades: a hot flare under each one that
/// swells while time is stopped, sparks swirling into it, a tracer /
/// muzzle flash (`ShotFx`) so a flung blade streaks like a comet, and a
/// camera kick on the release.
#[allow(clippy::too_many_arguments)]
fn drive_kohrah_fx(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<KohrAhFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    blades: Query<(Entity, &KohrAhBlade, &Position, Has<ShotFx>)>,
    ships: Query<(Entity, &Ship, &Position, &LinearVelocity)>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<HyperBeamQuad>)>,
    mut quads: Query<&mut Transform, With<HyperBeamQuad>>,
    kit: Option<Res<FxKit>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
) {
    let charging = state.variant == UltimateVariant::KohrAh && state.phase == UltimatePhase::KohrAhSharpening;
    let flying = state.variant == UltimateVariant::KohrAh && state.phase == UltimatePhase::KohrAhSlaughter;
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let now = time.elapsed_secs();
    let dt = time.delta_secs().min(0.05);
    let t = render_phase_t(&state, &clock);

    // Drop halos whose blade is gone (hit, expired, rolled back).
    let live: bevy::platform::collections::HashSet<Entity> = blades.iter().map(|b| b.0).collect();
    fx.halos.retain(|blade, (halo, _)| {
        let keep = live.contains(blade);
        if !keep {
            commands.entity(*halo).try_despawn();
        }
        keep
    });
    let charging_now = state.variant == UltimateVariant::KohrAh && state.phase == UltimatePhase::KohrAhSharpening;
    fx.lines.retain(|blade, (line, _)| {
        let keep = charging_now && live.contains(blade);
        if !keep {
            commands.entity(*line).try_despawn();
        }
        keep
    });
    // The enemy the blades will be flung at (sim positions).
    let target = state.player_entity.and_then(|p1| {
        let (_, firer, fpos, _) = ships.get(p1).ok()?;
        nearest_enemy(ships.iter(), p1, firer.player_slot, fpos.0).map(|t| t.0)
    });

    if flying && fx.shaken != state.key() {
        fx.shaken = state.key();
        if let Some(s) = shake.as_mut() {
            s.add(0.45);
        }
    }

    let k = if charging { (t / KOHRAH_SHARPEN_S).clamp(0.0, 1.0) } else { 0.0 };
    let mut sorted: Vec<_> = blades.iter().collect();
    sorted.sort_by_key(|b| b.0);
    for (e, blade, pos, has_fx) in sorted {
        if !has_fx {
            commands.entity(e).try_insert(ShotFx {
                color: Vec3::new(2.0, 0.8, 0.25),
                flash: if blade.fan.is_some() { 46.0 } else { 26.0 },
                tracer: 24.0,
                smoke: false,
            });
        }
        let at = render_pos(pos.0, focus);
        let (halo, mat) = fx
            .halos
            .entry(e)
            .or_insert_with(|| {
                let mat = mats.add(HyperBeamMaterial { u: HyperBeamUniform::default() });
                let halo = commands
                    .spawn((
                        HyperBeamQuad,
                        Mesh2d(meshes.quad.clone()),
                        MeshMaterial2d(mat.clone()),
                        Transform::from_translation(at.extend(0.45)),
                    ))
                    .id();
                (halo, mat)
            })
            .clone();
        let phase = (e.to_bits() % 97) as f32 * 0.7;
        let pulse = 1.0 + 0.2 * (now * 23.0 + phase).sin();
        let (size, inten) = if charging {
            ((50.0 + 70.0 * k) * pulse, (0.6 + 1.2 * k) * pulse)
        } else if flying {
            (70.0 * pulse, 1.1)
        } else {
            (40.0 * pulse, 0.5)
        };
        if let Ok(mut xf) = quads.get_mut(halo) {
            xf.translation = at.extend(0.45);
            xf.rotation = Quat::from_rotation_z(now * 3.0 + phase);
            xf.scale = Vec3::new(size, size, 1.0);
        }
        if let Some(m) = mats.get_mut(&mat) {
            m.u = beam_uniform(&KOHRAH_LOOK, 2.0, now + phase, inten, 1.0, phase, 0.0);
        }
        // Targeting line to the enemy while the blades sharpen.
        let Some(tp) = target.filter(|_| charging) else { continue };
        let delta = crate::physics::min_image(tp - pos.0);
        let len = delta.length();
        if len < 1.0 {
            continue;
        }
        let (line, lmat) = fx
            .lines
            .entry(e)
            .or_insert_with(|| {
                let mat = mats.add(HyperBeamMaterial { u: HyperBeamUniform::default() });
                let line = commands
                    .spawn((
                        HyperBeamQuad,
                        Mesh2d(meshes.quad.clone()),
                        MeshMaterial2d(mat.clone()),
                        Transform::from_translation(at.extend(0.44)),
                    ))
                    .id();
                (line, mat)
            })
            .clone();
        let width = 16.0;
        if let Ok(mut xf) = quads.get_mut(line) {
            xf.translation = (at + delta * 0.5).extend(0.44);
            xf.rotation = Quat::from_rotation_z(delta.y.atan2(delta.x) - std::f32::consts::FRAC_PI_2);
            xf.scale = Vec3::new(width, len, 1.0);
        }
        if let Some(m) = mats.get_mut(&lmat) {
            let fade_in = (t / 0.25).min(1.0);
            m.u = beam_uniform(&KOHRAH_LOOK, 3.0, now + phase, 0.9 * fade_in, len / width, phase, 0.0);
        }
    }

    // Sparks swirling into the blades while the combo winds up.
    let Some(kit) = kit else { return };
    if !charging || fx.halos.is_empty() {
        return;
    }
    fx.emit += dt * 30.0 * fx.halos.len() as f32;
    let list: Vec<Vec2> = blades.iter().map(|b| render_pos(b.2.0, focus)).collect();
    while fx.emit >= 1.0 {
        fx.emit -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let c = list[(fx.n as usize) % list.len()];
        let a = h01(fx.n, 1) * std::f32::consts::TAU;
        let at = c + Vec2::from_angle(a) * (60.0 + 50.0 * h01(fx.n, 2));
        spawn_ember(&mut commands, &kit, at, Vec2::from_angle(a).perp() * 120.0, Ember {
            life: 0.35,
            size0: 3.0,
            size1: 6.0,
            col0: lin(KOHRAH_LOOK.mid, 1.8, 1.0),
            col1: lin(KOHRAH_LOOK.core, 2.0, 1.0),
            damp: 1.0,
            stretch: 0.02,
            fade_in: 0.3,
            attract: Some((c, 1600.0)),
            z: 0.6,
            ..default()
        });
    }
}

// ----------------------------------------------------------------
// Render: per-phase sound effects.
// ----------------------------------------------------------------

/// The sound that starts with a cinematic phase, timed to it: the
/// Kzer-Za charge whine whose boom lands on ignition, the Umgah cone hum
/// rising with the spin, the Kohr-Ah charge ring and blade launches, and
/// the Mmrnmhrm mega-ship's assembly clanks.
fn phase_sound(variant: UltimateVariant, phase: UltimatePhase) -> Option<&'static str> {
    use UltimatePhase as P;
    use UltimateVariant as V;
    match (variant, phase) {
        (V::Yehat, P::YehatSummoning) => Some("ultimate/utwju_shield.wav"),
        (V::Yehat, P::YehatVolley) => Some("ultimate/supbl_volley.wav"),
        (V::Spathi, P::SpathiBarrage) => Some("ultimate/supbl_volley.wav"),
        (V::Chenjesu, P::ChenjesuCharging) => Some("ultimate/hyper_surge.wav"),
        (V::Chenjesu, P::ChenjesuTempest) => Some("ultimate/shosc_shatter.wav"),
        (V::Pkunk, P::PkunkSummoning) => Some("ultimate/pkufu_phoenix.wav"),
        (V::Pkunk, P::PkunkPan) => Some("ultimate/pkufu_screech.wav"),
        (V::Slylandro, P::SlylandroCharging) => Some("ultimate/ilwav_web.wav"),
        (V::KzerZa, P::KzerZaCharging) => Some("ultimate/kzedr_cannon.wav"),
        (V::Umgah, P::UmgahCharging) => Some("ultimate/umgdr_cone.wav"),
        (V::KohrAh, P::KohrAhSharpening) => Some("ultimate/kohma_blades.wav"),
        (V::Mmrnmhrm, P::MmrxfTransform) => Some("ultimate/mmrxf_assemble.wav"),
        (V::ZoqFotPik, P::ZfpGulp) => Some("ultimate/zfp_gulp.wav"),
        (V::Ilwrath, P::IlwWeb) => Some("ultimate/ilwav_web.wav"),
        (V::Ilwrath, P::IlwTighten) => Some("ultimate/ilwav_snap.wav"),
        (V::Kitamura, P::BusSplit) => Some("ultimate/bustr_split.wav"),
        (V::Hasegawa, P::HadWind) => Some("ultimate/hadrv_rev.wav"),
        (V::Sigma, P::SigOpen) => Some("ultimate/sigga_open.wav"),
        (V::Supox, P::SupBloom) => Some("ultimate/supbl_burst.wav"),
        (V::Supox, P::SupVolley) => Some("ultimate/supbl_vines.wav"),
        (V::Utwig, P::UtwShield) => Some("ultimate/utwju_shield.wav"),
        (V::Utwig, P::UtwBeam) => Some("ultimate/utwju_roar.wav"),
        (V::Syreen, P::SyrWave) => Some("ultimate/sypen_song.wav"),
        (V::Syreen, P::SyrVortex) => Some("ultimate/sypen_whirl.wav"),
        (V::Syreen, P::SyrHurl) => Some("ultimate/sypen_hurl.wav"),
        (V::Vux, P::VuxInfest) => Some("ultimate/vuxin_squelch.wav"),
        (V::Melnorme, P::MelBall) => Some("ultimate/hyper_surge.wav"),
        (V::Androsynth, P::AndCloud) => Some("ultimate/andgu_bubbles.wav"),
        (V::Androsynth, P::AndPinball) => Some("ultimate/andgu_comet.wav"),
        (V::Mycon, P::MycSpore) => Some("ultimate/mypo_spore.wav"),
        (V::Mycon, P::MycErupt) => Some("ultimate/mypo_rumble.wav"),
        (V::Thraddash, P::ThrIgnite) => Some("ultimate/thrto_roar.wav"),
        (V::Thraddash, P::ThrBlast) => Some("ultimate/thrto_fire.wav"),
        (V::TauBomber, P::TauHush) => Some("ultimate/taubo_snow.wav"),
        (V::TauTorrent, P::StormGather) => Some("ultimate/mypo_rumble.wav"),
        (V::TauTorrent, P::StormStrike) => Some("ultimate/shosc_shatter.wav"),
        (V::TauDagger, P::DaggerMark) => Some("ultimate/hyper_surge.wav"),
        (V::TauDagger, P::DaggerCut) => Some("ultimate/shosc_shatter.wav"),
        (V::TauMissileCruiser, P::ArmadaDeploy) => Some("ultimate/mmrxf_assemble.wav"),
        (V::TauFiend, P::HellGrip) => Some("ultimate/thrto_roar.wav"),
        (V::TauFiend, P::HellSnap) => Some("ultimate/ilwav_snap.wav"),
        (V::TauMercury, P::MercuryFlow) => Some("ultimate/zfp_spit.wav"),
        (V::TauMercury, P::MercurySplash) => Some("ultimate/zfp_splat.wav"),
        (V::TauHunter, P::MirrorHall) => Some("ultimate/ilwav_web.wav"),
        (V::TauHunter, P::MirrorShatter) => Some("ultimate/shosc_shatter.wav"),
        (V::TauLeviathan, P::DeepDive) => Some("ultimate/andgu_bubbles.wav"),
        (V::TauLeviathan, P::DeepBite) => Some("ultimate/zfp_gulp.wav"),
        (V::TauEmp, P::SignalWarn) => Some("ultimate/ilwav_web.wav"),
        (V::TauEmp, P::SignalPulse) => Some("ultimate/ilwav_snap.wav"),
        (V::TauBomber, P::TauBloom) => Some("ultimate/taubo_bloom.wav"),
        (V::TauSlider, P::RewindSlow) => Some("ultimate/tausl_slow.wav"),
        (V::TauSlider, P::RewindReverse) => Some("ultimate/tausl_rewind.wav"),
        (V::TauSlider, P::RewindResume) => Some("ultimate/tausl_clunk.wav"),
        _ => None,
    }
}

/// Play a phase's sound once when the sim enters it. Deduped on
/// (ship, trigger tick, phase), so a rollback that re-simulates the phase
/// start doesn't play it again.
fn play_phase_sounds(
    state: Res<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut played: Local<std::collections::VecDeque<(Entity, u64, UltimatePhase)>>,
) {
    let Some((ship, start)) = state.key() else { return };
    let Some(path) = phase_sound(state.variant, state.phase) else { return };
    let key = (ship, start, state.phase);
    if played.contains(&key) {
        return;
    }
    played.push_back(key);
    while played.len() > 16 {
        played.pop_front();
    }
    commands.spawn((AudioPlayer::<AudioSource>(assets.load(path)), PlaybackSettings::DESPAWN));
}
