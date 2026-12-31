//! Mycon hyper combo: Volcanic World.
//!
//! The Podship fires a spore into the planet (0.7 s). The planet turns
//! volcanic — glowing molten red — and for 3.5 s erupts a lava blob every
//! 6 ticks from its surface toward the opponent, scattered ±0.6 rad, at
//! 450–800 wu/s (about 37 in all). Each blob that touches an enemy deals 2
//! damage and bursts; blobs and asteroids destroy each other. Then the
//! planet cools back. Without a planet the Podship erupts from itself.
//! The pilot keeps flying.
//!
//! Sim (rolled back): the blobs reuse the Shofixti planet shards
//! (`shofixti::PlanetShard`: hits, asteroid collisions, lifetime and the
//! "never its own side" rule); the spore and the eruption point live in
//! `UltimateState` (`myc_*`). Render: the spore flies in, the planet is
//! tinted molten with a pulsing glow, and blobs trail fire and smoke.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KZER};
use super::shofixti::PlanetShard;
use super::{render_phase_t, render_pos, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateState, UltimateVariant};
use crate::fxlab::ShotFx;
use crate::ship::{Planet, Ship};

pub(super) const MYC_SPORE_S: f32 = 0.7;
pub(super) const MYC_ERUPT_S: f32 = 3.5;
const BLOB_TICKS: u32 = 6;
const SCATTER: f32 = 0.6;
const BLOB_SPEED_MIN: f32 = 450.0;
const BLOB_SPEED_MAX: f32 = 800.0;
const BLOB_DAMAGE: i32 = 2;
const BLOB_LIFE_S: f32 = 2.6;

pub(super) fn build(app: &mut App) {
    app.init_resource::<MycFx>()
        .add_systems(
            FixedUpdate,
            tick_volcano.run_if(crate::netcode::role_is_authoritative).run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, draw_volcano.after(super::sync_ultimate_fx));
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

#[allow(clippy::type_complexity)]
fn tick_volcano(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    rand: crate::rng::SimRand,
    ships: Query<(Entity, &Ship, &Position)>,
    planets: Query<(&Position, &Planet), Without<Ship>>,
) {
    if state.variant != UltimateVariant::Mycon {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, mpos)) = ships.get(p1) else { return };
    let (slot, at) = (me.player_slot, mpos.0);
    match state.phase {
        UltimatePhase::MycSpore if state.phase_ticks == 0 => {
            // The nearest planet (ties by position), or the Podship itself.
            let planet = planets
                .iter()
                .map(|(p, pl)| (crate::physics::min_image(p.0 - at), pl.radius))
                .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.0.x.total_cmp(&b.0.x)));
            state.myc_from = at;
            match planet {
                Some((d, r)) => {
                    state.myc_vent = at + d;
                    state.myc_radius = r;
                }
                None => {
                    state.myc_vent = at;
                    state.myc_radius = 30.0;
                }
            }
        }
        UltimatePhase::MycErupt if state.phase_ticks % BLOB_TICKS == 0 => {
            let vent = state.myc_vent;
            let target = ships
                .iter()
                .filter(|(e, s, _)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
                .map(|(_, s, p)| (crate::physics::min_image(p.0 - vent), s.player_slot, crate::rng::ship_key(s.player_slot, p.0)))
                .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
                .map(|t| t.0);
            let mut rng = rand.keyed(crate::rng::salt("myc_lava"), crate::rng::pos_key(vent) ^ state.phase_ticks as u64);
            let base = match target {
                Some(d) => d.y.atan2(d.x),
                None => rng.f32() * std::f32::consts::TAU,
            };
            let a = base + rng.signed_unit() * SCATTER;
            let dir = Vec2::from_angle(a);
            let speed = BLOB_SPEED_MIN + rng.f32() * (BLOB_SPEED_MAX - BLOB_SPEED_MIN);
            let size = 16.0 + rng.f32() * 10.0;
            let from = wrap_pos(vent + dir * (state.myc_radius + size));
            commands.spawn((
                PlanetShard { owner_slot: slot, damage: BLOB_DAMAGE, life_s: BLOB_LIFE_S, seek_s: 0.0, miss: Vec2::ZERO },
                ShotFx { color: Vec3::new(2.0, 0.7, 0.15), flash: 18.0, tracer: size * 0.8, smoke: true },
                Sprite {
                    image: assets.load("ships/mycpo/sprites/shot_a01.png"),
                    color: Color::srgb(1.0, 0.45, 0.15),
                    custom_size: Some(Vec2::splat(size)),
                    ..default()
                },
                Transform::from_translation(from.extend(0.48)),
                RigidBody::Dynamic,
                Collider::circle(size * 0.42),
                Sensor,
                Mass(0.5),
                Position(from),
                Rotation::radians(a),
                LinearVelocity(dir * speed),
                AngularVelocity(rng.signed_unit() * 6.0),
                CollisionEventsEnabled,
            ));
        }
        _ => {}
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct MycFx {
    key: Option<(Entity, u64)>,
    spore: Option<(Entity, Handle<HyperBeamMaterial>)>,
    glow: Option<(Entity, Handle<HyperBeamMaterial>)>,
    tinted: Option<(Entity, Color)>,
}

const LAVA: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 0.85, 0.5),
    mid: Vec3::new(1.0, 0.35, 0.05),
    edge: Vec3::new(0.7, 0.08, 0.02),
    body_r: 0.0,
    ..KZER
};

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_volcano(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<MycFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<HyperBeamQuad>)>,
    mut quads: Query<(&mut Transform, &mut Visibility), With<HyperBeamQuad>>,
    mut planets: Query<(Entity, &Position, &mut Sprite), With<Planet>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
) {
    let on = state.variant == UltimateVariant::Mycon && matches!(state.phase, UltimatePhase::MycSpore | UltimatePhase::MycErupt);
    let key = state.key();
    if !on || fx.key != key {
        let f = &mut *fx;
        for (e, _) in f.spore.take().into_iter().chain(f.glow.take()) {
            commands.entity(e).try_despawn();
        }
        if let Some((e, col)) = f.tinted.take() {
            if let Ok((_, _, mut s)) = planets.get_mut(e) {
                s.color = col;
            }
        }
        *fx = MycFx::default();
        if !on {
            return;
        }
        fx.key = key;
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/mycpo/sounds/wave_a01.wav")), PlaybackSettings::DESPAWN));
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let t = render_phase_t(&state, &clock);
    let now = time.elapsed_secs();
    let vent = render_pos(state.myc_vent, focus);
    let mut quad = |mats: &mut Assets<HyperBeamMaterial>| {
        let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
        let e = commands
            .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_xyz(0.0, 0.0, 0.07), Visibility::Hidden))
            .id();
        (e, mat)
    };
    if fx.spore.is_none() {
        fx.spore = Some(quad(&mut mats));
        fx.glow = Some(quad(&mut mats));
    }
    let (se, sm) = fx.spore.clone().unwrap();
    let (ge, gm) = fx.glow.clone().unwrap();
    let erupt = state.phase == UltimatePhase::MycErupt;
    // The spore, flying in.
    if let Ok((mut xf, mut vis)) = quads.get_mut(se) {
        if erupt {
            *vis = Visibility::Hidden;
        } else {
            let k = (t / MYC_SPORE_S).clamp(0.0, 1.0);
            let from = render_pos(state.myc_from, focus);
            let p = from.lerp(from + crate::physics::min_image(state.myc_vent - state.myc_from), k * k);
            *vis = Visibility::Visible;
            xf.translation = p.extend(0.6);
            xf.scale = Vec3::new(50.0, 50.0, 1.0);
            if let Some(m) = mats.get_mut(&sm) {
                m.u = beam_uniform(&BeamSpec { mid: Vec3::new(0.8, 0.4, 1.0), edge: Vec3::new(0.5, 0.2, 0.8), ..LAVA }, 2.0, now, 1.6, 1.0, 1.0, 0.0);
            }
        }
    }
    // The planet: molten glow, peaking mid-eruption, cooling at the end.
    let heat = if erupt { (t / 0.3).min(1.0) * ((MYC_ERUPT_S - t) / 0.8).clamp(0.0, 1.0) } else { 0.0 };
    if let Ok((mut xf, mut vis)) = quads.get_mut(ge) {
        *vis = if heat > 0.01 { Visibility::Visible } else { Visibility::Hidden };
        let s = (state.myc_radius * 3.2) * (1.0 + 0.06 * (now * 13.0).sin());
        xf.translation = vent.extend(0.07);
        xf.rotation = Quat::from_rotation_z(now * 0.3);
        xf.scale = Vec3::new(s, s, 1.0);
        if let Some(m) = mats.get_mut(&gm) {
            m.u = beam_uniform(&LAVA, 2.0, now, 1.3 * heat, 1.0, 5.0, 0.0);
        }
    }
    let planet = planets
        .iter_mut()
        .min_by(|a, b| crate::physics::min_image(a.1.0 - state.myc_vent).length_squared().total_cmp(&crate::physics::min_image(b.1.0 - state.myc_vent).length_squared()));
    if let Some((e, _, mut s)) = planet {
        if fx.tinted.is_none() {
            fx.tinted = Some((e, s.color));
        }
        let molten = Color::srgb(1.0, 0.45, 0.25);
        s.color = Color::WHITE.mix(&molten, heat);
    }
    if erupt && heat > 0.5 {
        if let Some(sh) = shake.as_mut() {
            sh.add(0.01);
        }
    }
}
