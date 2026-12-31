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
//! Explosions: five size tiers x six colour palettes (fireball, sparks,
//! a lopsided jet, flash, embers, shockwave ring, smoke), coloured
//! after the shot that caused them. Laser impacts throw sparks.
//! `?boomlab=1` shows the whole range.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy_enoki::prelude::*;


pub struct VfxPlugin;

impl Plugin for VfxPlugin {
    fn build(&self, app: &mut App) {
        if app.get_sub_app(bevy::render::RenderApp).is_some() {
            app.add_plugins((
                EnokiPlugin,
                Particle2dMaterialPlugin::<FireParticleMaterial>::default(),
                Particle2dMaterialPlugin::<SteamParticleMaterial>::default(),
                Particle2dMaterialPlugin::<BoomParticleMaterial>::default(),
                Particle2dMaterialPlugin::<RingParticleMaterial>::default(),
            ));
        } else {
            // Headless (no renderer, e.g. the `train_env` binary): enoki's
            // plugins need the render sub-app, so only register the asset
            // types `setup_vfx` fills in.
            app.init_asset::<Particle2dEffect>()
                .init_asset::<FireParticleMaterial>()
                .init_asset::<SteamParticleMaterial>()
                .init_asset::<BoomParticleMaterial>()
                .init_asset::<RingParticleMaterial>();
        }
        app.add_systems(Startup, setup_vfx)
        .init_resource::<RecentBooms>()
        .init_resource::<ShotColors>()
        .init_resource::<LaserHits>()
        .add_systems(Update, boom_lab)
        .add_systems(
            PostUpdate,
            (explosion_bursts, laser_sparks, track_shot_colors)
                .chain()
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

/// Explosion / spark puff with a colour palette (see vfx_boom.wgsl).
#[derive(AsBindGroup, Asset, TypePath, Clone)]
pub struct BoomParticleMaterial {
    #[uniform(0)]
    pal: BoomPalette,
}

impl Particle2dMaterial for BoomParticleMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/vfx_boom.wgsl".into()
    }
}

/// Shockwave ring (see vfx_ring.wgsl).
#[derive(AsBindGroup, Asset, TypePath, Clone)]
pub struct RingParticleMaterial {
    #[uniform(0)]
    pal: BoomPalette,
}

impl Particle2dMaterial for RingParticleMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/vfx_ring.wgsl".into()
    }
}

#[derive(Clone, Copy, bevy::render::render_resource::ShaderType)]
struct BoomPalette {
    deep: Vec4,
    mid: Vec4,
    hot: Vec4,
    core: Vec4,
}

/// Explosion colour themes: deep, mid, hot, core.
pub const PALETTE_NAMES: [&str; 6] = ["fire", "plasma", "acid", "violet", "crimson", "gold"];
const PALETTES: [[[f32; 3]; 4]; 6] = [
    // fire
    [[0.85, 0.12, 0.02], [1.0, 0.5, 0.06], [1.0, 0.86, 0.35], [1.0, 1.0, 0.92]],
    // plasma
    [[0.04, 0.14, 0.9], [0.1, 0.55, 1.0], [0.5, 0.88, 1.0], [0.92, 0.98, 1.0]],
    // acid
    [[0.08, 0.45, 0.04], [0.35, 0.9, 0.1], [0.78, 1.0, 0.35], [0.96, 1.0, 0.85]],
    // violet
    [[0.42, 0.04, 0.72], [0.82, 0.24, 1.0], [1.0, 0.6, 1.0], [1.0, 0.93, 1.0]],
    // crimson
    [[0.6, 0.02, 0.06], [1.0, 0.14, 0.14], [1.0, 0.55, 0.5], [1.0, 0.9, 0.88]],
    // gold
    [[0.7, 0.38, 0.02], [1.0, 0.74, 0.1], [1.0, 0.95, 0.5], [1.0, 1.0, 0.95]],
];

fn palette(i: usize) -> BoomPalette {
    let v = |c: [f32; 3]| Vec4::new(c[0], c[1], c[2], 1.0);
    let p = PALETTES[i];
    BoomPalette { deep: v(p[0]), mid: v(p[1]), hot: v(p[2]), core: v(p[3]) }
}

/// Classify a colour into a palette by hue; greys and whites fall back
/// to `fallback`.
pub fn palette_for_color(c: Color, fallback: u8) -> u8 {
    let h = Hsva::from(c);
    if h.saturation < 0.28 || h.value < 0.15 {
        return fallback;
    }
    match h.hue {
        x if !(12.0..345.0).contains(&x) => 4,
        x if x < 42.0 => 0,
        x if x < 68.0 => 5,
        x if x < 165.0 => 2,
        x if x < 255.0 => 1,
        _ => 3,
    }
}

#[derive(Resource)]
pub(crate) struct VfxAssets {
    fire_mat: Handle<FireParticleMaterial>,
    steam_mat: Handle<SteamParticleMaterial>,
    boom_mats: Vec<Handle<BoomParticleMaterial>>,
    ring_mats: Vec<Handle<RingParticleMaterial>>,
    /// Per size tier.
    tiers: Vec<BoomTier>,
    /// Laser impact: hot spray (pointed back up the beam) + glow.
    spark_spray: Handle<Particle2dEffect>,
    spark_glow: Handle<Particle2dEffect>,
}

struct BoomTier {
    fireball: Handle<Particle2dEffect>,
    sparks: Handle<Particle2dEffect>,
    jet: Handle<Particle2dEffect>,
    smoke: Handle<Particle2dEffect>,
    flash: Option<Handle<Particle2dEffect>>,
    embers: Option<Handle<Particle2dEffect>>,
    ring: Option<Handle<Particle2dEffect>>,
}

fn setup_vfx(
    mut commands: Commands,
    mut fire: ResMut<Assets<FireParticleMaterial>>,
    mut steam: ResMut<Assets<SteamParticleMaterial>>,
    mut boom: ResMut<Assets<BoomParticleMaterial>>,
    mut ring: ResMut<Assets<RingParticleMaterial>>,
    mut effects: ResMut<Assets<Particle2dEffect>>,
) {
    let tiers = BOOM_TIERS
        .iter()
        .enumerate()
        .map(|(i, &r)| BoomTier {
            fireball: effects.add(boom_fireball(r)),
            sparks: effects.add(boom_sparks(r)),
            jet: effects.add(boom_jet(r)),
            smoke: effects.add(boom_smoke(r)),
            flash: (i >= 1).then(|| effects.add(boom_flash(r))),
            embers: (i >= 2).then(|| effects.add(boom_embers(r))),
            ring: (i >= 3).then(|| effects.add(boom_ring(r))),
        })
        .collect();
    commands.insert_resource(VfxAssets {
        fire_mat: fire.add(FireParticleMaterial {
            tint: LinearRgba::WHITE,
        }),
        steam_mat: steam.add(SteamParticleMaterial {
            tint: LinearRgba::WHITE,
        }),
        boom_mats: (0..PALETTES.len())
            .map(|i| boom.add(BoomParticleMaterial { pal: palette(i) }))
            .collect(),
        ring_mats: (0..PALETTES.len())
            .map(|i| ring.add(RingParticleMaterial { pal: palette(i) }))
            .collect(),
        tiers,
        spark_spray: effects.add(spark_spray()),
        spark_glow: effects.add(spark_glow()),
    });
}

// ----------------------------------------------------------------
// Explosions
// ----------------------------------------------------------------

/// Representative radius of each explosion size tier: a pinprick hit,
/// a light hit, a solid hit, a heavy hit, a ship / big-warhead blast.
pub const BOOM_TIERS: [f32; 5] = [7.0, 12.0, 20.0, 30.0, 44.0];

fn tier_for_radius(r: f32) -> usize {
    match r {
        x if x < 9.5 => 0,
        x if x < 16.0 => 1,
        x if x < 25.0 => 2,
        x if x < 37.0 => 3,
        _ => 4,
    }
}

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
        spawn_amount: (6.0 + r * 0.6) as u32,
        lifetime: Rval(0.3 + r * 0.009, 0.4),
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
        spawn_amount: (8.0 + r * 0.7) as u32,
        emission_shape: EmissionShape::Circle(r * 0.15),
        lifetime: Rval(0.25 + r * 0.007, 0.5),
        linear_speed: Some(Rval(110.0 + r * 9.0, 0.5)),
        linear_damp: Some(Rval(2.5, 0.4)),
        // r < 0.5 = spark body; heat above 1 keeps them white-hot.
        color: Some(LinearRgba::new(0.0, 1.0, 1.0, 1.4)),
        scale_curve: Some(
            MultiCurve::new()
                .with_point(5.0 + r * 0.16, 0.0, None)
                .with_point(2.0, 1.0, None),
        ),
        ..boom_base(r)
    }
}

/// A lopsided spray of sparks in one cone, so not every blast is round.
fn boom_jet(r: f32) -> Particle2dEffect {
    Particle2dEffect {
        spawn_amount: (5.0 + r * 0.5) as u32,
        direction: Some(Rval(Vec2::X, 0.12)),
        linear_speed: Some(Rval(160.0 + r * 10.0, 0.45)),
        ..boom_sparks(r)
    }
}

/// One bright flash at the centre, gone in a blink.
fn boom_flash(r: f32) -> Particle2dEffect {
    Particle2dEffect {
        spawn_amount: 1,
        emission_shape: EmissionShape::Point,
        lifetime: Rval(0.12 + r * 0.002, 0.1),
        linear_speed: None,
        angular_speed: None,
        color: Some(LinearRgba::new(0.0, 1.0, 1.0, 1.6)),
        scale_curve: Some(
            MultiCurve::new()
                .with_point(r * 1.6, 0.0, None)
                .with_point(r * 3.2, 1.0, Some(EaseFunction::QuadraticOut)),
        ),
        ..boom_base(r)
    }
}

/// Slow glowing embers that hang around after a big blast.
fn boom_embers(r: f32) -> Particle2dEffect {
    Particle2dEffect {
        spawn_amount: (r * 0.5) as u32,
        emission_shape: EmissionShape::Circle(r * 0.6),
        lifetime: Rval(0.9 + r * 0.01, 0.4),
        linear_speed: Some(Rval(r * 1.6, 0.8)),
        linear_damp: Some(Rval(1.2, 0.4)),
        color: Some(LinearRgba::new(0.0, 1.0, 1.0, 0.9)),
        scale_curve: Some(MultiCurve::new().with_point(6.0, 0.0, None).with_point(2.0, 1.0, None)),
        ..boom_base(r)
    }
}

/// Expanding shockwave ring.
fn boom_ring(r: f32) -> Particle2dEffect {
    Particle2dEffect {
        spawn_amount: 1,
        emission_shape: EmissionShape::Point,
        lifetime: Rval(0.45 + r * 0.004, 0.0),
        linear_speed: None,
        angular_speed: None,
        color: Some(LinearRgba::new(1.0, 1.0, 1.0, 1.0)),
        scale_curve: Some(
            MultiCurve::new()
                .with_point(r * 0.6, 0.0, None)
                .with_point(r * 5.0, 1.0, Some(EaseFunction::QuadraticOut)),
        ),
        ..boom_base(r)
    }
}

/// Dark smoke left behind, drifting out and thinning.
fn boom_smoke(r: f32) -> Particle2dEffect {
    let smoke = |a: f32| LinearRgba::new(0.16, 0.13, 0.12, a);
    Particle2dEffect {
        spawn_amount: (4.0 + r * 0.25) as u32,
        emission_shape: EmissionShape::Circle(r * 0.5),
        lifetime: Rval(0.8 + r * 0.013, 0.3),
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

/// Laser impact: sparks thrown back off the surface in a cone.
fn spark_spray() -> Particle2dEffect {
    Particle2dEffect {
        spawn_amount: 10,
        emission_shape: EmissionShape::Point,
        lifetime: Rval(0.28, 0.5),
        direction: Some(Rval(Vec2::X, 0.3)),
        linear_speed: Some(Rval(300.0, 0.6)),
        linear_damp: Some(Rval(3.0, 0.3)),
        color: Some(LinearRgba::new(0.0, 1.0, 1.0, 1.6)),
        scale_curve: Some(MultiCurve::new().with_point(9.0, 0.0, None).with_point(2.5, 1.0, None)),
        ..boom_base(6.0)
    }
}

/// Laser impact: a small hot glow on the surface.
fn spark_glow() -> Particle2dEffect {
    Particle2dEffect {
        spawn_amount: 1,
        emission_shape: EmissionShape::Point,
        lifetime: Rval(0.1, 0.2),
        linear_speed: None,
        color: Some(LinearRgba::new(0.0, 1.0, 1.0, 1.3)),
        scale_curve: Some(MultiCurve::new().with_point(30.0, 0.0, None).with_point(14.0, 1.0, None)),
        ..boom_base(6.0)
    }
}

/// Palette override for an explosion (index into `PALETTES`). Without
/// it the palette comes from the shot that just died there, else fire.
#[derive(Component, Clone, Copy)]
pub struct BoomStyle(pub u8);

/// Recent bursts, so a rollback re-simulating an explosion (which
/// re-adds its entity) doesn't burst twice at the same spot.
#[derive(Resource, Default)]
pub(crate) struct RecentBooms(Vec<(Vec2, f32)>);

/// Where shots were last frame (sim space) and what palette each one reads as, so
/// the explosion a shot leaves behind can take its colour.
#[derive(Resource, Default)]
pub(crate) struct ShotColors {
    shots: Vec<(Vec2, u8, Option<crate::ship::ShipClass>)>,
    by_image: std::collections::HashMap<AssetId<Image>, u8>,
}

/// Mean colour of an image, weighted towards its saturated pixels.
/// Explosion theme for a shot sprite. Each opaque pixel votes for its
/// own palette (greys and dull pixels vote for fire, the default): an
/// energy theme wins only when one colour clearly dominates. Averaging
/// instead turned two-tone art purple (the Earthling missile's red tip
/// plus blue band read as violet).
fn image_palette(img: &Image) -> u8 {
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return 0;
    }
    let mut votes = [0.0_f32; PALETTES.len()];
    let mut total = 0.0;
    for y in (0..h).step_by((h / 16).max(1) as usize) {
        for x in (0..w).step_by((w / 16).max(1) as usize) {
            let Ok(c) = img.get_color_at(x, y) else { return 0 };
            let a = c.to_srgba().alpha;
            if a < 0.3 {
                continue;
            }
            let hsv = Hsva::from(c);
            let p = palette_for_color(c, 0) as usize;
            // Saturated, bright pixels carry the theme; dull ones count
            // a little toward plain fire.
            let wt = a * if p == 0 { 0.35 } else { 0.2 + hsv.saturation * hsv.value };
            votes[p.min(PALETTES.len() - 1)] += wt;
            total += wt;
        }
    }
    if total <= 0.0 {
        return 0;
    }
    let (best, v) = votes
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, v)| (i, *v))
        .unwrap_or((0, 0.0));
    if v / total >= 0.6 { best as u8 } else { 0 }
}

fn track_shot_colors(
    images: Res<Assets<Image>>,
    mut colors: ResMut<ShotColors>,
    shots: Query<(&avian2d::prelude::Position, &Sprite, &crate::ship::Projectile)>,
    owners: Query<&crate::ship::ShipClass>,
) {
    let ShotColors { shots: list, by_image } = &mut *colors;
    list.clear();
    for (xf, sprite, proj) in &shots {
        let id = sprite.image.id();
        let base = match by_image.get(&id) {
            Some(p) => *p,
            None => match images.get(id) {
                Some(img) => {
                    let p = image_palette(img);
                    by_image.insert(id, p);
                    p
                }
                None => 0,
            },
        };
        // A tinted sprite reads as its tint.
        let pal = palette_for_color(sprite.color, base);
        list.push((xf.0, pal, owners.get(proj.owner).ok().copied()));
    }
}

/// Every KABOOM sprite (asteroids, shots, ships — they all go through
/// `spawn_asteroid_explosion`) also gets a particle burst sized to the
/// explosion (five tiers) and coloured after the shot that caused it.
pub(crate) fn explosion_bursts(
    mut commands: Commands,
    time: Res<Time<Real>>,
    vfx: Option<Res<VfxAssets>>,
    mut recent: ResMut<RecentBooms>,
    colors: Res<ShotColors>,
    mut booms: Query<
        (&mut Transform, &mut Sprite, Option<&BoomStyle>),
        (Added<crate::ship::AsteroidExplosion>, Without<crate::starfield::PrimaryCamera>),
    >,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    mut wrecks: ResMut<crate::fxlab::Wrecks>,
) {
    let focus = camera.single().ok().map(|t| t.translation.truncate());
    let Some(vfx) = vfx else { return };
    let now = time.elapsed_secs();
    recent.0.retain(|(_, t)| now - *t < 0.5);
    for (mut xf, mut sprite, style) in &mut booms {
        // Spawned in arena coordinates: match shot colours there, then
        // move the KABOOM (and its burst) to the copy nearest the camera.
        let at = xf.translation.truncate();
        let r = sprite.custom_size.map(|s| s.x / 3.0).unwrap_or(24.0);
        // Every hit is remembered for a moment, so a ship's death blast
        // can size itself by the shot that killed it.
        wrecks.note_hit(at, r, now);
        // Ship deaths get their own blast (fxlab::death_shows); don't stack
        // a weapon-impact blast or a plain burst on top.
        if wrecks.near(at) {
            sprite.color = Color::NONE;
            continue;
        }
        let shown =focus.map_or(at, |f| crate::physics::nearest_image(at, f));
        xf.translation.x = shown.x;
        xf.translation.y = shown.y;
        let shot = colors
            .shots
            .iter()
            .map(|(p, c, k)| (p.distance_squared(at), *c, *k))
            .filter(|(d, _, _)| *d < 45.0 * 45.0)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let pal = match style {
            Some(s) => s.0 as usize,
            None => shot.map_or(0, |(_, c, _)| c as usize),
        }
        .min(PALETTES.len() - 1);
        // Every shot hit gets its weapon's look, sized by damage.
        let styled = if style.is_none() {
            shot.and_then(|s| s.2).map(|c| (crate::fxlab::impact_style(c), crate::fxlab::impact_scale(r)))
        } else {
            None
        };
        if pal != 0 {
            // Pull the KABOOM sprite toward the theme.
            let m = PALETTES[pal][2];
            sprite.color = Color::srgb(0.35 + m[0] * 0.65, 0.35 + m[1] * 0.65, 0.35 + m[2] * 0.65);
        }
        if recent.0.iter().any(|(p, _)| p.distance_squared(at) < 9.0) {
            continue;
        }
        recent.0.push((at, now));
        if let Some((st, scale)) = styled {
            // The styled blast replaces the flipbook KABOOM.
            sprite.color = Color::NONE;
            // Same weapon, a little different every time.
            let h = crate::rng::mix64(((at.x.to_bits() as u64) << 32) | at.y.to_bits() as u64);
            let jitter = 0.8 + (h & 0xff) as f32 / 255.0 * 0.45;
            crate::fxlab::spawn_show(&mut commands, st, shown, scale * jitter);
            continue;
        }
        let tier = tier_for_radius(r);
        spawn_boom(&mut commands, &vfx, shown, tier, pal);
        if tier >= 3 {
            let m = PALETTES[pal][1];
            crate::fxlab::spawn_light(&mut commands, shown, Vec3::from(m), r * 7.0, 1.2 + tier as f32 * 0.4);
        }
    }
}

pub(crate) fn spawn_boom(commands: &mut Commands, vfx: &VfxAssets, at: Vec2, tier: usize, pal: usize) {
    let t = &vfx.tiers[tier];
    // Render-only variety; no sim RNG.
    let h = crate::rng::mix64(((at.x.to_bits() as u64) << 32) | at.y.to_bits() as u64);
    let unit = |k: u32| ((h >> k) & 0xffff) as f32 / 65535.0;
    let spin = Quat::from_rotation_z(unit(0) * std::f32::consts::TAU);
    let fx = |commands: &mut Commands, h: &Handle<Particle2dEffect>, z: f32| {
        commands.spawn((
            ParticleSpawner(vfx.boom_mats[pal].clone()),
            NoAutoAabb,
            NoFrustumCulling,
            ParticleEffectHandle(h.clone()),
            OneShot::Despawn,
            Transform::from_translation(at.extend(z)).with_rotation(spin),
        ));
    };
    commands.spawn((
        ParticleSpawner(vfx.steam_mat.clone()),
        NoAutoAabb,
        NoFrustumCulling,
        ParticleEffectHandle(t.smoke.clone()),
        OneShot::Despawn,
        Transform::from_translation(at.extend(0.14)),
    ));
    fx(commands, &t.fireball, 0.16);
    fx(commands, &t.sparks, 0.165);
    if tier >= 1 && unit(16) < 0.5 {
        fx(commands, &t.jet, 0.165);
    }
    if let Some(h) = &t.flash {
        fx(commands, h, 0.17);
    }
    if let Some(h) = &t.embers {
        fx(commands, h, 0.165);
    }
    if let Some(h) = &t.ring {
        commands.spawn((
            ParticleSpawner(vfx.ring_mats[pal].clone()),
            NoAutoAabb,
            NoFrustumCulling,
            ParticleEffectHandle(h.clone()),
            OneShot::Despawn,
            Transform::from_translation(at.extend(0.13)),
        ));
    }
}

// ----------------------------------------------------------------
// Laser impact sparks
// ----------------------------------------------------------------

/// Laser segments drawn this frame (sim space). Laser code pushes here;
/// `laser_sparks` throws sparks where a beam ends on something.
#[derive(Resource, Default)]
pub struct LaserHits {
    hits: Vec<(Vec2, Vec2, Color, bool)>,
    /// Last spark time per impact cell, to rate-limit continuous beams.
    recent: Vec<(Vec2, f32)>,
}

impl LaserHits {
    /// A drawn laser line from `from` to `to`; sparks only if `to`
    /// lands on a body.
    pub fn line(&mut self, from: Vec2, to: Vec2, color: Color) {
        self.hits.push((from, to, color, false));
    }
    /// A laser known to have hit something at `to`.
    pub fn hit(&mut self, from: Vec2, to: Vec2, color: Color) {
        self.hits.push((from, to, color, true));
    }
}

fn laser_sparks(
    mut commands: Commands,
    time: Res<Time<Real>>,
    vfx: Option<Res<VfxAssets>>,
    mut lasers: ResMut<LaserHits>,
    bodies: Query<&avian2d::prelude::ColliderAabb>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    // Hits arrive in arena coordinates; draw them at the wrapped copy
    // nearest the camera, like every body (`apply_toroidal_render_offset`).
    let focus = camera.single().ok().map(|t| t.translation.truncate());
    let image = |p: Vec2| focus.map_or(p, |f| crate::physics::nearest_image(p, f));
    let Some(vfx) = vfx else {
        lasers.hits.clear();
        return;
    };
    let now = time.elapsed_secs();
    let LaserHits { hits, recent } = &mut *lasers;
    recent.retain(|(_, t)| now - *t < 0.07);
    let inside = |aabb: &avian2d::prelude::ColliderAabb, p: Vec2, pad: f32| {
        let c = aabb.center();
        let h = aabb.size() * 0.5 + Vec2::splat(pad);
        let d = crate::physics::min_image(p - c);
        d.x.abs() < h.x && d.y.abs() < h.y
    };
    for (from, to, color, confirmed) in hits.drain(..) {
        if recent.iter().any(|(p, _)| p.distance_squared(to) < 64.0) {
            continue;
        }
        if !confirmed {
            let on_body = bodies.iter().any(|b| {
                b.size().max_element() < 1500.0 && inside(b, to, 5.0) && !inside(b, from, 0.0)
            });
            if !on_body {
                continue;
            }
        }
        recent.push((to, now));
        let back = crate::physics::min_image(from - to);
        let ang = back.y.atan2(back.x);
        let pal = palette_for_color(color, 5) as usize;
        let xf = Transform::from_translation(image(to).extend(0.17)).with_rotation(Quat::from_rotation_z(ang));
        for h in [&vfx.spark_spray, &vfx.spark_glow] {
            commands.spawn((
                ParticleSpawner(vfx.boom_mats[pal].clone()),
                NoAutoAabb,
                NoFrustumCulling,
                ParticleEffectHandle(h.clone()),
                OneShot::Despawn,
                xf,
            ));
        }
    }
}

// ----------------------------------------------------------------
// Explosion lab: `?boomlab=1` loops every palette x size tier, plus
// laser sparks, in a grid around the camera.
// ----------------------------------------------------------------

fn boom_lab(
    mut commands: Commands,
    time: Res<Time<Real>>,
    vfx: Option<Res<VfxAssets>>,
    assets: Res<AssetServer>,
    camera: Query<(&Transform, &Projection), With<crate::starfield::PrimaryCamera>>,
    mut lasers: ResMut<LaserHits>,
    mut next: Local<f32>,
    mut enabled: Local<Option<bool>>,
) {
    if !*enabled.get_or_insert_with(|| crate::physics::url_param("boomlab").is_some()) {
        return;
    }
    let Some(_vfx) = vfx else { return };
    let Ok((cam, proj)) = camera.single() else { return };
    let c = cam.translation.truncate();
    let now = time.elapsed_secs();
    let cols = PALETTES.len();
    // Fill the view: 6 palette columns x (5 size rows + a spark row).
    let area = match proj {
        Projection::Orthographic(o) => o.area.size(),
        _ => Vec2::new(900.0, 600.0),
    };
    // Rows spaced by explosion size so neighbours don't overlap.
    let dx = (area.x / (cols as f32 + 0.4)).max(BOOM_TIERS[4] * 4.0);
    let mut row_y = [0.0f32; 6];
    for i in 1..6 {
        let prev = BOOM_TIERS[i - 1];
        let cur = BOOM_TIERS.get(i).copied().unwrap_or(14.0);
        row_y[i] = row_y[i - 1] - (prev + cur) * 2.0 - 12.0;
    }
    let origin = c + Vec2::new(-dx * (cols as f32 - 1.0) * 0.5, -row_y[5] * 0.5);
    let dy = 60.0;
    // Laser sparks along the bottom row, continuous.
    for i in 0..cols {
        let to = origin + Vec2::new(i as f32 * dx, row_y[5]);
        let m = PALETTES[i][1];
        lasers.hit(to + Vec2::new(-dx * 0.6, dy * 0.4), to, Color::srgb(m[0], m[1], m[2]));
    }
    if now < *next {
        return;
    }
    *next = now + 2.6;
    for (row, &r) in BOOM_TIERS.iter().enumerate() {
        for col in 0..cols {
            let at = origin + Vec2::new(col as f32 * dx, row_y[row]);
            let e = crate::ship::spawn_explosion_entity(&mut commands, &assets, at, r);
            commands.entity(e).insert(BoomStyle(col as u8));
        }
    }
}
