//! Particle effects (bevy_enoki). Everything here is render-only: it
//! runs in `Update`, reads render `Transform`s and never touches the
//! simulation, so it cannot affect rollback or determinism. Enoki's own
//! randomness (`rand::random`) is fine for the same reason.
//!
//! Every spawner opts out of frustum culling: enoki's auto-AABB is
//! computed from world-space particle positions but read as local to
//! the spawner, so it culls whole effects whenever the spawner isn't
//! at the world origin.
//!
//! - Chmmr tractor: wispy steam drawn from the gripped ship toward the
//!   Chmmr.
//! - Arilou hyper blade: roaring flame along the spinning blade that
//!   leaves a burning sweep behind it.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy_enoki::prelude::*;

use crate::ship::{Ship, TractorBeam};
use crate::ultimate::{UltimatePhase, UltimateState, UltimateVariant};

pub struct VfxPlugin;

impl Plugin for VfxPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            EnokiPlugin,
            Particle2dMaterialPlugin::<FireParticleMaterial>::default(),
            Particle2dMaterialPlugin::<SteamParticleMaterial>::default(),
        ))
        .add_systems(Startup, setup_vfx)
        // After the toroidal render offset, so the ship Transforms we
        // read are the imaged positions actually drawn this frame.
        .init_resource::<RecentBooms>()
        .add_systems(
            PostUpdate,
            (tractor_steam, arilou_flame, explosion_bursts)
                .after(crate::starfield::apply_toroidal_render_offset)
                .before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

/// Noisy flame puff; colour comes from heat (see vfx_fire.wgsl).
#[derive(AsBindGroup, Asset, TypePath, Clone)]
pub struct FireParticleMaterial {
    #[uniform(0)]
    tint: LinearRgba,
}

impl Particle2dMaterial for FireParticleMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/vfx_fire.wgsl".into()
    }
}

/// Torn, curling steam wisp (see vfx_steam.wgsl).
#[derive(AsBindGroup, Asset, TypePath, Clone)]
pub struct SteamParticleMaterial {
    #[uniform(0)]
    tint: LinearRgba,
}

impl Particle2dMaterial for SteamParticleMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/vfx_steam.wgsl".into()
    }
}

#[derive(Resource)]
struct VfxAssets {
    fire_mat: Handle<FireParticleMaterial>,
    steam_mat: Handle<SteamParticleMaterial>,
    fire_fx: Handle<Particle2dEffect>,
    steam_fx: Handle<Particle2dEffect>,
    /// Explosion bursts per size tier (small, medium, large):
    /// (fireball, sparks, smoke).
    boom_fx: [[Handle<Particle2dEffect>; 3]; 3],
}

const STEAM_LIFE_S: f32 = 0.8;

fn steam_effect() -> Particle2dEffect {
    let pale = |a: f32| LinearRgba::new(0.62, 0.78, 1.0, a);
    Particle2dEffect {
        spawn_rate: 0.01,
        spawn_amount: 3,
        emission_shape: EmissionShape::Circle(22.0),
        lifetime: Rval(STEAM_LIFE_S, 0.25),
        linear_speed: Some(Rval(200.0, 0.25)),
        linear_acceleration: None,
        direction: Some(Rval(Vec2::X, 0.05)),
        angular_speed: Some(Rval(2.5, 1.0)),
        angular_acceleration: None,
        scale: Some(Rval(16.0, 0.3)),
        color: None,
        gravity_direction: None,
        gravity_speed: None,
        linear_damp: None,
        angular_damp: None,
        scale_curve: Some(
            MultiCurve::new()
                .with_point(14.0, 0.0, None)
                .with_point(44.0, 0.5, Some(EaseFunction::QuadraticOut))
                .with_point(62.0, 1.0, None),
        ),
        color_curve: Some(
            MultiCurve::new()
                .with_point(pale(0.0), 0.0, None)
                .with_point(pale(0.55), 0.15, None)
                .with_point(pale(0.32), 0.6, None)
                .with_point(pale(0.0), 1.0, None),
        ),
        attractors: None,
        // Wisps ride along with the gripped ship, which is usually
        // being dragged fast; left in world space they'd trail off-screen.
        relative_positioning: Some(true),
    }
}

fn fire_effect() -> Particle2dEffect {
    Particle2dEffect {
        spawn_rate: 0.005,
        spawn_amount: 3,
        emission_shape: EmissionShape::Circle(16.0),
        lifetime: Rval(0.45, 0.45),
        linear_speed: Some(Rval(55.0, 0.8)),
        linear_acceleration: None,
        direction: Some(Rval(Vec2::X, 1.0)),
        angular_speed: Some(Rval(3.0, 1.0)),
        angular_acceleration: None,
        scale: Some(Rval(30.0, 0.3)),
        // Alpha carries "heat" into the shader.
        color: Some(LinearRgba::new(1.0, 1.0, 1.0, 1.0)),
        gravity_direction: None,
        gravity_speed: None,
        linear_damp: Some(Rval(2.0, 0.3)),
        angular_damp: None,
        scale_curve: Some(
            MultiCurve::new()
                .with_point(26.0, 0.0, None)
                .with_point(46.0, 0.35, Some(EaseFunction::QuadraticOut))
                .with_point(18.0, 1.0, None),
        ),
        color_curve: None,
        attractors: None,
        relative_positioning: None,
    }
}

fn setup_vfx(
    mut commands: Commands,
    mut fire: ResMut<Assets<FireParticleMaterial>>,
    mut steam: ResMut<Assets<SteamParticleMaterial>>,
    mut effects: ResMut<Assets<Particle2dEffect>>,
) {
    commands.insert_resource(VfxAssets {
        fire_mat: fire.add(FireParticleMaterial {
            tint: LinearRgba::WHITE,
        }),
        steam_mat: steam.add(SteamParticleMaterial {
            tint: LinearRgba::WHITE,
        }),
        fire_fx: effects.add(fire_effect()),
        steam_fx: effects.add(steam_effect()),
        boom_fx: BOOM_TIERS.map(|r| {
            [
                effects.add(boom_fireball(r)),
                effects.add(boom_sparks(r)),
                effects.add(boom_smoke(r)),
            ]
        }),
    });
}

// ----------------------------------------------------------------
// Chmmr tractor steam
// ----------------------------------------------------------------

#[derive(Component)]
struct TractorSteam {
    owner: Entity,
    target: Entity,
    idle_s: f32,
}

/// One steam emitter per tractor owner, sitting on the gripped ship and
/// blowing wisps toward the owner. Lingers briefly after release so the
/// last wisps finish.
fn tractor_steam(
    mut commands: Commands,
    time: Res<Time>,
    vfx: Option<Res<VfxAssets>>,
    tractors: Query<&TractorBeam>,
    ships: Query<&Transform, (With<Ship>, Without<TractorSteam>)>,
    mut emitters: Query<(
        Entity,
        &mut TractorSteam,
        &mut Transform,
        &mut ParticleSpawnerState,
        &mut ParticleEffectInstance,
    )>,
) {
    let Some(vfx) = vfx else { return };
    let dt = time.delta_secs();
    let mut grips: Vec<(Entity, Entity)> = Vec::new();
    for tr in &tractors {
        if let Some(t) = tr.target {
            if !grips.iter().any(|(o, _)| *o == tr.owner) {
                grips.push((tr.owner, t));
            }
        }
    }
    let mut have: Vec<Entity> = Vec::new();
    for (e, mut st, mut xf, mut state, mut inst) in &mut emitters {
        if let Some((_, t)) = grips.iter().find(|(o, _)| *o == st.owner) {
            st.target = *t;
            st.idle_s = 0.0;
        } else {
            st.idle_s += dt;
        }
        if st.idle_s > STEAM_LIFE_S * 1.6 {
            commands.entity(e).despawn();
            continue;
        }
        have.push(st.owner);
        state.active = st.idle_s == 0.0;
        let (Ok(txf), Ok(oxf)) = (ships.get(st.target), ships.get(st.owner)) else {
            state.active = false;
            continue;
        };
        let from = txf.translation.truncate();
        let delta = crate::physics::min_image(oxf.translation.truncate() - from);
        let dist = delta.length();
        xf.translation = from.extend(0.44);
        xf.rotation = Quat::from_rotation_z(delta.y.atan2(delta.x));
        if let Some(fx) = inst.0.as_mut() {
            // Arrive at the Chmmr right as each wisp fades.
            fx.linear_speed = Some(Rval(dist / STEAM_LIFE_S * 0.95, 0.25));
        }
    }
    for (owner, target) in grips {
        if have.contains(&owner) {
            continue;
        }
        let at = ships
            .get(target)
            .map(|x| x.translation.truncate())
            .unwrap_or_default();
        commands.spawn((
            TractorSteam {
                owner,
                target,
                idle_s: 0.0,
            },
            ParticleSpawner(vfx.steam_mat.clone()),
            NoAutoAabb,
            NoFrustumCulling,
            ParticleEffectHandle(vfx.steam_fx.clone()),
            Transform::from_translation(at.extend(0.44)),
        ));
    }
}

// ----------------------------------------------------------------
// Arilou hyper blade flame
// ----------------------------------------------------------------

/// Emitter riding the blade at `frac` of its length.
#[derive(Component)]
struct BladeFlame {
    frac: f32,
    idle_s: f32,
}

/// Fractions along the blade where flame emitters sit. Denser toward
/// the tip, where the sweep covers the most ground per frame.
const FLAME_FRACS: [f32; 12] = [
    0.08, 0.17, 0.27, 0.37, 0.46, 0.55, 0.63, 0.71, 0.79, 0.86, 0.93, 1.0,
];

fn arilou_flame(
    mut commands: Commands,
    time: Res<Time>,
    vfx: Option<Res<VfxAssets>>,
    state: Res<UltimateState>,
    ships: Query<(&Transform, &avian2d::prelude::Rotation), (With<Ship>, Without<BladeFlame>)>,
    mut flames: Query<(
        Entity,
        &mut BladeFlame,
        &mut Transform,
        &mut ParticleSpawnerState,
        &mut ParticleEffectInstance,
        &ParticleStore,
    )>,
) {
    let Some(vfx) = vfx else { return };
    let live =
        state.phase == UltimatePhase::ArilouUnleashing && state.variant == UltimateVariant::Arilou;
    let owner = state.player_entity.and_then(|p| ships.get(p).ok());
    // Same blade direction as `tick_ultimate_beams`: the sim Rotation
    // (the render Transform's rotation isn't spun with it).
    let blade = owner.map(|(xf, rot)| {
        let dir = Vec2::new(-rot.sin, rot.cos);
        (xf.translation.truncate(), dir)
    });
    let dt = time.delta_secs();

    if flames.is_empty() {
        if live {
            for &frac in &FLAME_FRACS {
                commands.spawn((
                    BladeFlame { frac, idle_s: 0.0 },
                    ParticleSpawner(vfx.fire_mat.clone()),
                    NoAutoAabb,
                    NoFrustumCulling,
                    ParticleEffectHandle(vfx.fire_fx.clone()),
                    Transform::from_translation(Vec3::new(0.0, 0.0, 0.33)),
                ));
            }
        }
        return;
    }

    for (e, mut fl, mut xf, mut sp, mut inst, store) in &mut flames {
        let on = live && blade.is_some();
        if on {
            fl.idle_s = 0.0;
        } else {
            fl.idle_s += dt;
        }
        sp.active = on;
        if !on && (store.particles.is_empty() || fl.idle_s > 3.0) {
            commands.entity(e).despawn();
            continue;
        }
        let Some((origin, dir)) = blade else { continue };
        let d = crate::ultimate::HYPER_BEAM_LEN * fl.frac;
        xf.translation = (origin + dir * d).extend(0.33);
        xf.rotation = Quat::from_rotation_z(dir.y.atan2(dir.x));
        if let Some(fx) = inst.0.as_mut() {
            // Wider, more numerous puffs further out so the fast tip
            // still paints a continuous arc; hotter near the hilt.
            let f = fl.frac;
            fx.emission_shape = EmissionShape::Circle(10.0 + 34.0 * f);
            fx.spawn_amount = 2 + (5.0 * f) as u32;
            fx.color = Some(LinearRgba::new(1.0, 1.0, 1.0, 1.0 - 0.3 * f));
            fx.scale_curve = Some(
                MultiCurve::new()
                    .with_point(22.0 + 14.0 * f, 0.0, None)
                    .with_point(40.0 + 30.0 * f, 0.35, Some(EaseFunction::QuadraticOut))
                    .with_point(16.0, 1.0, None),
            );
        }
    }
}

// ----------------------------------------------------------------
// Explosions
// ----------------------------------------------------------------

/// Representative radius of each explosion size tier.
const BOOM_TIERS: [f32; 3] = [10.0, 22.0, 42.0];

fn boom_base(r: f32) -> Particle2dEffect {
    Particle2dEffect {
        // One burst: the timer finishes on the first tick and the
        // `OneShot` tag stops the spawner after it.
        spawn_rate: 0.0001,
        spawn_amount: 1,
        emission_shape: EmissionShape::Circle(r * 0.3),
        lifetime: Rval(0.5, 0.4),
        linear_speed: Some(Rval(r * 2.0, 0.7)),
        linear_acceleration: None,
        direction: Some(Rval(Vec2::X, 1.0)),
        angular_speed: Some(Rval(3.0, 1.0)),
        angular_acceleration: None,
        scale: Some(Rval(r, 0.3)),
        color: None,
        gravity_direction: None,
        gravity_speed: None,
        linear_damp: Some(Rval(3.0, 0.3)),
        angular_damp: None,
        scale_curve: None,
        color_curve: None,
        attractors: None,
        relative_positioning: None,
    }
}

/// Rolling fireball: hot puffs flung out that swell, cool and shrink.
fn boom_fireball(r: f32) -> Particle2dEffect {
    Particle2dEffect {
        spawn_amount: (10.0 + r * 0.6) as u32,
        lifetime: Rval(0.35 + r * 0.008, 0.4),
        color: Some(LinearRgba::new(1.0, 1.0, 1.0, 1.0)),
        scale_curve: Some(
            MultiCurve::new()
                .with_point(r * 0.9, 0.0, None)
                .with_point(r * 1.7, 0.3, Some(EaseFunction::QuadraticOut))
                .with_point(r * 0.5, 1.0, None),
        ),
        ..boom_base(r)
    }
}

/// White-hot sparks shooting out fast and burning down.
fn boom_sparks(r: f32) -> Particle2dEffect {
    Particle2dEffect {
        spawn_amount: (12.0 + r * 0.7) as u32,
        emission_shape: EmissionShape::Circle(r * 0.15),
        lifetime: Rval(0.3 + r * 0.006, 0.5),
        linear_speed: Some(Rval(140.0 + r * 9.0, 0.5)),
        linear_damp: Some(Rval(2.5, 0.4)),
        // Heat above 1 keeps them white-yellow.
        color: Some(LinearRgba::new(1.0, 1.0, 1.0, 1.4)),
        scale_curve: Some(
            MultiCurve::new()
                .with_point(4.0 + r * 0.12, 0.0, None)
                .with_point(1.5, 1.0, None),
        ),
        ..boom_base(r)
    }
}

/// Dark smoke left behind, drifting out and thinning.
fn boom_smoke(r: f32) -> Particle2dEffect {
    let smoke = |a: f32| LinearRgba::new(0.16, 0.13, 0.12, a);
    Particle2dEffect {
        spawn_amount: (6.0 + r * 0.25) as u32,
        emission_shape: EmissionShape::Circle(r * 0.5),
        lifetime: Rval(0.9 + r * 0.012, 0.3),
        linear_speed: Some(Rval(r * 1.1, 0.6)),
        linear_damp: Some(Rval(2.0, 0.3)),
        angular_speed: Some(Rval(1.2, 1.0)),
        scale_curve: Some(MultiCurve::new().with_point(r * 0.8, 0.0, None).with_point(
            r * 2.6,
            1.0,
            Some(EaseFunction::QuadraticOut),
        )),
        color_curve: Some(
            MultiCurve::new()
                .with_point(smoke(0.0), 0.0, None)
                .with_point(smoke(0.55), 0.2, None)
                .with_point(smoke(0.0), 1.0, None),
        ),
        ..boom_base(r)
    }
}

/// Recent bursts, so a rollback re-simulating an explosion (which
/// re-adds its entity) doesn't burst twice at the same spot.
#[derive(Resource, Default)]
struct RecentBooms(Vec<(Vec2, f32)>);

/// Every KABOOM sprite (asteroids, shots, ships — they all go through
/// `spawn_asteroid_explosion`) also gets a particle burst: fireball,
/// sparks and smoke, sized to the explosion.
fn explosion_bursts(
    mut commands: Commands,
    time: Res<Time<Real>>,
    vfx: Option<Res<VfxAssets>>,
    mut recent: ResMut<RecentBooms>,
    booms: Query<(&Transform, &Sprite), Added<crate::ship::AsteroidExplosion>>,
) {
    let Some(vfx) = vfx else { return };
    let now = time.elapsed_secs();
    recent.0.retain(|(_, t)| now - *t < 0.5);
    for (xf, sprite) in &booms {
        let at = xf.translation.truncate();
        if recent.0.iter().any(|(p, _)| p.distance_squared(at) < 9.0) {
            continue;
        }
        recent.0.push((at, now));
        let r = sprite.custom_size.map(|s| s.x / 3.0).unwrap_or(24.0);
        let tier = if r < 14.0 {
            0
        } else if r < 30.0 {
            1
        } else {
            2
        };
        let [fire, sparks, smoke] = &vfx.boom_fx[tier];
        commands.spawn((
            ParticleSpawner(vfx.steam_mat.clone()),
            NoAutoAabb,
            NoFrustumCulling,
            ParticleEffectHandle(smoke.clone()),
            OneShot::Despawn,
            Transform::from_translation(at.extend(0.14)),
        ));
        for fx in [fire, sparks] {
            commands.spawn((
                ParticleSpawner(vfx.fire_mat.clone()),
                NoAutoAabb,
                NoFrustumCulling,
                ParticleEffectHandle(fx.clone()),
                OneShot::Despawn,
                Transform::from_translation(at.extend(0.16)),
            ));
        }
    }
}
