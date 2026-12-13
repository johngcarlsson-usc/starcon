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
//! Currently: a fireball / sparks / smoke burst on every explosion.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy_enoki::prelude::*;


pub struct VfxPlugin;

impl Plugin for VfxPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            EnokiPlugin,
            Particle2dMaterialPlugin::<FireParticleMaterial>::default(),
            Particle2dMaterialPlugin::<SteamParticleMaterial>::default(),
        ))
        .add_systems(Startup, setup_vfx)
        .init_resource::<RecentBooms>()
        .add_systems(
            PostUpdate,
            explosion_bursts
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
    /// Explosion bursts per size tier (small, medium, large):
    /// (fireball, sparks, smoke).
    boom_fx: [[Handle<Particle2dEffect>; 3]; 3],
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
