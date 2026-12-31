//! Effects lab (`?fxlab=1`): a looping showcase of very different
//! explosion styles around a few parked ships, to try looks before
//! they go into the game. Render-only (no sim state), and nothing here
//! runs unless the URL asks for it.
//!
//! Pieces:
//! - `FxBit`: a simple sprite particle (goo drop, smoke puff, shard,
//!   spark streak) with drag, an optional pull toward a point, and an
//!   optional trail of child drops.
//! - `FxGlow`: an additive disc or ring mesh with a flash envelope.
//! - `FxLight`: a point light with the same envelope. Every lit sprite
//!   (decor ships + real ships) gets an additive overlay that re-draws
//!   its own texture tinted by the summed lights, brighter on the side
//!   facing them, so big blasts visibly light up the ships around them.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, Extent3d,
    RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension,
    TextureFormat,
};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dKey, Material2dPlugin};

pub struct FxLabPlugin;

impl Plugin for FxLabPlugin {
    fn build(&self, app: &mut App) {
        let on = crate::physics::url_param("fxlab").is_some();
        app.add_plugins((
            Material2dPlugin::<FxGlowMaterial>::default(),
            Material2dPlugin::<FxLitMaterial>::default(),
        ));
        app.add_systems(Startup, setup_kit)
            .init_resource::<ShimmerRequests>()
            .add_systems(Update, (spawn_shimmers, shot_fx, tick_shows, tick_bits, tick_glows, tick_lights, tick_flash, draw_arcs).chain())
            .add_systems(Update, (ai_demo_start, demo_crew_cap, hide_hud))
            .init_resource::<Wrecks>()
            .init_resource::<Shake>()
            .add_systems(PreUpdate, unshake)
            .add_observer(wreck_removed)
            .add_systems(PostUpdate, demo_director.before(crate::starfield::apply_toroidal_render_offset))
            .add_systems(
                PostUpdate,
                wreck_disabled
                    .after(crate::starfield::apply_toroidal_render_offset)
                    .before(crate::vfx::explosion_bursts),
            )
            .add_systems(
                PostUpdate,
                (death_shows, light_sprites, apply_shake)
                    .chain()
                    .after(crate::vfx::explosion_bursts)
                    .before(bevy::transform::TransformSystems::Propagate),
            );
        // `fxdt=0.0333`: advance a fixed time per frame, so a slow
        // (software-rendered) capture still plays back at true speed.
        if let Some(dt) = crate::physics::url_param("fxdt").and_then(|v| v.parse::<f32>().ok()) {
            app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_secs_f32(dt),
            ));
        }
        if !on {
            return;
        }
        app.init_resource::<FxLabState>().add_systems(Update, run_lab.before(tick_shows));
    }
}

pub(crate) fn additive(descriptor: &mut RenderPipelineDescriptor) {
    if let Some(f) = descriptor.fragment.as_mut() {
        for t in f.targets.iter_mut().flatten() {
            t.blend = Some(BlendState {
                color: BlendComponent {
                    src_factor: BlendFactor::One,
                    dst_factor: BlendFactor::One,
                    operation: BlendOperation::Add,
                },
                alpha: BlendComponent::OVER,
            });
        }
    }
}

#[derive(Clone, Copy, ShaderType, Debug, Default)]
pub struct GlowUniform {
    color: Vec4,
    params: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct FxGlowMaterial {
    #[uniform(0)]
    u: GlowUniform,
}

impl Material2d for FxGlowMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/fx_glow.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: Material2dKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        additive(descriptor);
        Ok(())
    }
}

#[derive(Clone, Copy, ShaderType, Debug, Default)]
pub struct LitUniform {
    light: Vec4,
    dir: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct FxLitMaterial {
    #[uniform(0)]
    u: LitUniform,
    #[texture(1)]
    #[sampler(2)]
    tex: Handle<Image>,
}

impl Material2d for FxLitMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/fx_lit.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: Material2dKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        additive(descriptor);
        Ok(())
    }
}

// ----------------------------------------------------------------
// Kit: generated particle images + the quad mesh
// ----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Img {
    Dot,
    Goo,
    Smoke(u8),
    Shard,
}

#[derive(Resource)]
pub struct FxKit {
    dot: Handle<Image>,
    goo: Handle<Image>,
    smoke: [Handle<Image>; 4],
    shard: Handle<Image>,
    quad: Handle<Mesh>,
}

impl FxKit {
    fn img(&self, i: Img) -> Handle<Image> {
        match i {
            Img::Dot => self.dot.clone(),
            Img::Goo => self.goo.clone(),
            Img::Smoke(k) => self.smoke[k as usize % 4].clone(),
            Img::Shard => self.shard.clone(),
        }
    }
}

fn hash2(x: f32, y: f32, s: f32) -> f32 {
    ((x * 127.1 + y * 311.7 + s * 74.7).sin() * 43758.547).fract().abs()
}

fn vnoise(x: f32, y: f32, s: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash2(ix, iy, s);
    let b = hash2(ix + 1.0, iy, s);
    let c = hash2(ix, iy + 1.0, s);
    let d = hash2(ix + 1.0, iy + 1.0, s);
    let top = a + (b - a) * ux;
    let bot = c + (d - c) * ux;
    top + (bot - top) * uy
}

fn make_image(n: u32, f: impl Fn(f32, f32) -> [f32; 4]) -> Image {
    let mut data = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let u = (x as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let v = (y as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let c = f(u, v);
            for k in c {
                data.push((k.clamp(0.0, 1.0) * 255.0) as u8);
            }
        }
    }
    Image::new(
        Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    )
}

fn setup_kit(mut commands: Commands, mut images: ResMut<Assets<Image>>, mut meshes: ResMut<Assets<Mesh>>) {
    let dot = images.add(make_image(64, |u, v| {
        let d = (u * u + v * v).sqrt();
        let a = (1.0 - d).max(0.0).powf(1.6);
        [1.0, 1.0, 1.0, a]
    }));
    // Wet blob: hard-ish edge, a highlight up-left.
    let goo = images.add(make_image(48, |u, v| {
        let d = (u * u + v * v).sqrt();
        let a = 1.0 - ((d - 0.72) / 0.18).clamp(0.0, 1.0);
        let hl = (1.0 - ((u + 0.3).powi(2) + (v + 0.35).powi(2)).sqrt() / 0.35).max(0.0);
        let l = 0.75 + hl * 0.9 - d * 0.25;
        [l, l, l, a]
    }));
    let smoke = std::array::from_fn(|k| {
        let s = k as f32 * 13.7 + 1.0;
        images.add(make_image(96, move |u, v| {
            let mut n = 0.0;
            let mut amp = 0.5;
            let mut f = 2.2;
            for o in 0..5 {
                n += amp * vnoise(u * f + 9.0, v * f + 4.0, s + o as f32);
                amp *= 0.5;
                f *= 2.05;
            }
            let d = (u * u + v * v).sqrt();
            let body = (1.0 - d * 1.05 + (n - 0.5) * 0.9).clamp(0.0, 1.0);
            // Fade fully out before the square edge, or dark smoke shows
            // as a box over whatever is behind it.
            let edge = ((0.98 - d) / 0.3).clamp(0.0, 1.0);
            let a = body.powf(0.9) * (0.55 + n * 0.6) * edge * edge * (3.0 - 2.0 * edge);
            let l = 0.55 + n * 0.5;
            [l, l, l, a]
        }))
    });
    // Torn hull fragment: an irregular sliver with a lit edge.
    let shard = images.add(make_image(48, |u, v| {
        let inside = |x: f32, y: f32| {
            let p = [(-0.85, -0.2), (0.15, -0.75), (0.9, 0.35), (-0.1, 0.55)];
            let mut c = true;
            for i in 0..4 {
                let (ax, ay) = p[i];
                let (bx, by) = p[(i + 1) % 4];
                if (bx - ax) * (y - ay) - (by - ay) * (x - ax) < 0.0 {
                    c = false;
                }
            }
            c
        };
        if !inside(u, v) {
            return [0.0; 4];
        }
        let edge = if inside(u - 0.12, v - 0.12) { 0.0 } else { 1.0 };
        let n = vnoise(u * 6.0, v * 6.0, 3.0);
        let l = 0.45 + n * 0.3 + edge * 0.5;
        [l, l, l, 1.0]
    }));
    commands.insert_resource(FxKit { dot, goo, smoke, shard, quad: meshes.add(Rectangle::new(1.0, 1.0)) });
}

// ----------------------------------------------------------------
// Particles, glows, lights
// ----------------------------------------------------------------

#[derive(Clone, Copy)]
struct Trail {
    every: f32,
    img: Img,
    life: f32,
    size: f32,
    col0: LinearRgba,
    col1: LinearRgba,
}

#[derive(Clone, Copy)]
struct BitSpec {
    img: Img,
    life: f32,
    size0: f32,
    size1: f32,
    col0: LinearRgba,
    col1: LinearRgba,
    /// Fraction of life spent fading in from transparent.
    fade_in: f32,
    damp: f32,
    /// Stretch along velocity per unit speed (0 = round, spins instead).
    stretch: f32,
    spin: f32,
    attract: Option<(Vec2, f32)>,
    trail: Option<Trail>,
    z: f32,
}

impl Default for BitSpec {
    fn default() -> Self {
        Self {
            img: Img::Dot,
            life: 1.0,
            size0: 8.0,
            size1: 2.0,
            col0: LinearRgba::WHITE,
            col1: LinearRgba::new(1.0, 1.0, 1.0, 0.0),
            fade_in: 0.0,
            damp: 1.0,
            stretch: 0.0,
            spin: 0.0,
            attract: None,
            trail: None,
            z: 0.3,
        }
    }
}

#[derive(Component)]
struct FxBit {
    spec: BitSpec,
    vel: Vec2,
    age: f32,
    trail_acc: f32,
    angle: f32,
}

/// Flash envelope: linear rise to `peak`, then exponential decay.
#[derive(Clone, Copy)]
struct Env {
    peak: f32,
    rise: f32,
    decay: f32,
}

impl Env {
    fn at(&self, t: f32) -> f32 {
        if t < self.rise {
            self.peak * t / self.rise.max(1e-4)
        } else {
            self.peak * (-(t - self.rise) / self.decay.max(1e-4)).exp()
        }
    }
    fn done(&self, t: f32) -> bool {
        t > self.rise + self.decay * 6.0
    }
}

#[derive(Component)]
struct FxGlow {
    env: Env,
    age: f32,
    size0: f32,
    size1: f32,
    /// Seconds to grow from size0 to size1 (ease-out).
    grow: f32,
    color: Vec3,
    mat: Handle<FxGlowMaterial>,
}

#[derive(Component)]
struct FxLight {
    env: Env,
    age: f32,
    pos: Vec2,
    color: Vec3,
    radius: f32,
}

#[derive(Component)]
struct FxFlash {
    env: Env,
    age: f32,
    color: Vec3,
}

#[derive(Component)]
struct FxArc {
    from: Vec2,
    to: Vec2,
    age: f32,
    life: f32,
    color: Color,
}

#[derive(Component)]
struct FxDecor;

#[derive(Component)]
struct FxLabel;

#[derive(Component)]
struct FxLabelRoot;

/// Lit overlay of a sprite: the overlay entity + its material.
#[derive(Component)]
struct FxLitBy {
    overlay: Entity,
    mat: Handle<FxLitMaterial>,
}

#[derive(Component)]
struct FxOverlay;

struct Rng(std::cell::Cell<u64>);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(std::cell::Cell::new(seed))
    }
    fn f(&self) -> f32 {
        let v = crate::rng::mix64(self.0.get().wrapping_add(0x9e37_79b9_7f4a_7c15));
        self.0.set(v);
        (v >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    fn dir(&self) -> Vec2 {
        Vec2::from_angle(self.f() * std::f32::consts::TAU)
    }
}

struct Fx<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    kit: &'a FxKit,
    glows: &'a mut Assets<FxGlowMaterial>,
    rng: &'a Rng,
    /// Every style is authored at full (ship-death) size around its
    /// centre; `scale` shrinks it about `origin` for weapon impacts.
    origin: Vec2,
    scale: f32,
    /// Small particles left before the frame's particle budget runs out.
    budget: i32,
}

impl Fx<'_, '_, '_> {
    fn at(&self, p: Vec2) -> Vec2 {
        self.origin + (p - self.origin) * self.scale
    }

    /// Share of the small particles kept at this scale.
    fn keep(&self) -> f32 {
        self.scale.sqrt().clamp(0.18, 1.0)
    }

    fn bit(&mut self, pos: Vec2, vel: Vec2, mut spec: BitSpec) {
        let k = self.scale;
        let big = spec.size0.max(spec.size1) > 60.0;
        if !big {
            if self.rng.f() > self.keep() || self.budget <= 0 {
                return;
            }
            self.budget -= 1;
        }
        // Spread shrinks with the blast; particles shrink less, so a
        // small burst still reads.
        let sz = if big { k } else { k.sqrt() };
        spec.size0 *= sz;
        spec.size1 *= sz;
        if let Some((to, a)) = spec.attract {
            spec.attract = Some((self.at(to), a * k));
        }
        if let Some(t) = spec.trail.as_mut() {
            t.size *= k.sqrt();
            t.every /= k.sqrt().max(0.3);
        }
        let pos = self.at(pos);
        let vel = vel * k;
        let angle = self.rng.f() * std::f32::consts::TAU;
        self.commands.spawn((
            Sprite {
                image: self.kit.img(spec.img),
                color: Color::NONE,
                custom_size: Some(Vec2::splat(spec.size0)),
                ..default()
            },
            Transform::from_translation(pos.extend(spec.z)),
            FxBit { spec, vel, age: 0.0, trail_acc: 0.0, angle },
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn glow(&mut self, pos: Vec2, color: Vec3, size0: f32, size1: f32, grow: f32, mut env: Env, ring: f32, z: f32) {
        // Screen-filling glows and shock rings (hundreds of px at full
        // size) shrink faster than the rest at small scales, so a weapon
        // hit doesn't throw a ring the size of a ship's death.
        let big = |sz: f32| if sz > 400.0 { sz * self.scale * self.scale.sqrt() } else { sz * self.scale };
        let (pos, size0, size1) = (self.at(pos), big(size0), big(size1));
        env.peak *= self.scale.sqrt().max(0.5);
        let mat = self.glows.add(FxGlowMaterial {
            u: GlowUniform { color: Vec4::ZERO, params: Vec4::new(1.6, ring, 0.6, self.rng.f() * 100.0) },
        });
        self.commands.spawn((
            Mesh2d(self.kit.quad.clone()),
            MeshMaterial2d(mat.clone()),
            Transform::from_translation(pos.extend(z)).with_scale(Vec3::splat(size0)),
            FxGlow { env, age: 0.0, size0, size1, grow, color, mat },
        ));
    }

    fn light(&mut self, pos: Vec2, color: Vec3, radius: f32, mut env: Env) {
        let pos = self.at(pos);
        let radius = radius * self.scale.max(0.05);
        env.peak *= self.scale.sqrt();
        self.commands.spawn(FxLight { env, age: 0.0, pos, color, radius });
    }

    fn flash(&mut self, color: Vec3, mut env: Env) {
        // Only blasts near full size white out the screen.
        if self.scale < 0.85 {
            return;
        }
        env.peak *= self.scale * 0.6;
        self.commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            BackgroundColor(Color::NONE),
            GlobalZIndex(50),
            FxFlash { env, age: 0.0, color },
        ));
    }

    fn arc(&mut self, from: Vec2, to: Vec2, life: f32, color: Color) {
        if self.scale < 0.6 {
            return;
        }
        let from = self.at(from);
        self.commands.spawn(FxArc { from, to, age: 0.0, life, color });
    }

    /// Spray of hot streak sparks.
    fn sparks(&mut self, at: Vec2, n: usize, speed: (f32, f32), hot: LinearRgba, cool: LinearRgba, life: f32) {
        for _ in 0..n {
            let v = self.rng.dir() * self.rng.range(speed.0, speed.1);
            let s = self.rng.range(4.0, 8.0);
            let l = life * self.rng.range(0.5, 1.2);
            self.bit(at, v, BitSpec {
                life: l,
                size0: s,
                size1: 1.0,
                col0: hot,
                col1: cool,
                damp: 1.6,
                stretch: 0.018,
                z: 0.34,
                ..default()
            });
        }
    }

    /// Billowing smoke clouds.
    fn smoke(&mut self, at: Vec2, n: usize, spread: f32, size: (f32, f32), tint: LinearRgba, life: (f32, f32)) {
        for _ in 0..n {
            let p = at + self.rng.dir() * self.rng.range(0.0, spread);
            let v = (p - at).normalize_or_zero() * self.rng.range(15.0, 95.0) + self.rng.dir() * 10.0;
            let k = (self.rng.f() * 4.0) as u8;
            let s0 = self.rng.range(size.0 * 0.4, size.0);
            let mut end = tint * 0.35;
            end.alpha = 0.0;
            self.bit(p, v, BitSpec {
                img: Img::Smoke(k),
                life: self.rng.range(life.0, life.1),
                size0: s0,
                size1: self.rng.range(size.1 * 0.6, size.1),
                col0: tint,
                col1: end,
                fade_in: 0.1,
                damp: 0.7,
                spin: self.rng.range(-0.7, 0.7),
                z: 0.28 + self.rng.f() * 0.01,
                ..default()
            });
        }
    }
}

// ----------------------------------------------------------------
// The show
// ----------------------------------------------------------------

const STYLES: [(&str, &str); 6] = [
    ("BIO-SPLATTER", "goo drops with dripping trails, thick lingering smoke"),
    ("SUPERNOVA", "charge, white-out flash, shockwaves - lights up every ship"),
    ("PLASMA IMPLOSION", "sucks in, arcs to nearby hulls, then detonates"),
    ("SHRAPNEL STORM", "burning hull fragments trailing smoke"),
    ("CHAIN REACTION", "a string of blasts walking outward, then the big one"),
    ("VOID COLLAPSE", "a black hole swallows debris, then pops"),
];
const STYLE_SECS: f32 = 5.0;

#[derive(Resource, Default)]
struct FxLabState {
    started: bool,
    wait: f32,
    center: Vec2,
    t: f32,
    style: usize,
    seed: u64,
    ships: Vec<Vec2>,
}

#[allow(clippy::too_many_arguments)]
fn run_lab(
    mut commands: Commands,
    time: Res<Time<Real>>,
    kit: Option<Res<FxKit>>,
    vfx: Option<Res<crate::vfx::VfxAssets>>,
    mut glows: ResMut<Assets<FxGlowMaterial>>,
    assets: Res<AssetServer>,
    fonts: Option<Res<crate::ui_theme::UiFonts>>,
    mut st: ResMut<FxLabState>,
    camera: Query<(&Transform, &Projection), With<crate::starfield::PrimaryCamera>>,
    real_ships: Query<&Transform, (With<crate::ship::Ship>, Without<crate::starfield::PrimaryCamera>)>,
    mut label: Query<&mut Text, With<FxLabel>>,
    state: Res<State<crate::AppState>>,
) {
    let Some(kit) = kit else { return };
    if *state.get() != crate::AppState::InMatch {
        return;
    }
    let dt = time.delta_secs().min(0.05);
    if !st.started {
        // Let the camera settle on the parked ships first.
        st.wait += dt;
        if st.wait < 1.5 {
            return;
        }
        let Ok((cam, proj)) = camera.single() else { return };
        let area = match proj {
            Projection::Orthographic(o) => o.area.size(),
            _ => Vec2::new(900.0, 600.0),
        };
        st.started = true;
        st.center = cam.translation.truncate();
        st.t = -0.5;
        let c = st.center;
        let r = area.min_element() * 0.5;
        // Decor ships on a ring around the blast, facing all ways.
        let decor = [
            ("kzedr", 5u32, Vec2::new(-1.15, 0.55), 100.0),
            ("yehte", 40, Vec2::new(1.2, 0.5), 64.0),
            ("vezba", 22, Vec2::new(-1.05, -0.6), 96.0),
            ("syrpe", 55, Vec2::new(1.1, -0.62), 80.0),
            ("earcr", 12, Vec2::new(-0.45, 0.85), 80.0),
            ("kohma", 30, Vec2::new(0.5, -0.88), 100.0),
        ];
        for (code, frame, off, size) in decor {
            let p = c + off * r * 0.62;
            st.ships.push(p);
            commands.spawn((
                Sprite {
                    image: assets.load(format!("ships_hd/{code}/r{frame:02}.png")),
                    custom_size: Some(Vec2::splat(size * 0.8)),
                    ..default()
                },
                Transform::from_translation(p.extend(0.2)),
                FxDecor,
            ));
        }
        for t in &real_ships {
            st.ships.push(t.translation.truncate());
        }
        if let Some(fonts) = fonts {
            commands.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    top: Val::Px(14.0),
                    width: Val::Percent(100.0),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                GlobalZIndex(60),
                FxLabelRoot,
                children![(Text::new(""), FxLabel, fonts.display(24.0), TextColor(Color::WHITE))],
            ));
        }
        st.seed = 0x5eed;
        return;
    }
    if !st.started {
        return;
    }
    let prev = st.t;
    st.t += dt;
    if st.t >= STYLE_SECS {
        st.t -= STYLE_SECS;
        st.style = (st.style + 1) % STYLES.len();
    }
    let (t0, t1) = if st.t < prev { (-1.0, st.t) } else { (prev, st.t) };
    if let Ok(mut text) = label.single_mut() {
        let (name, desc) = STYLES[st.style];
        let s = format!("{}/{}   {name}\n{desc}", st.style + 1, STYLES.len());
        if text.0 != s {
            text.0 = s;
        }
    }
    st.seed = st.seed.wrapping_add(1);
    let rng = Rng::new(st.seed ^ ((st.style as u64) << 32));
    let c = st.center;
    let ships = st.ships.clone();
    let mut fx = Fx { commands: &mut commands, kit: &kit, glows: &mut glows, rng: &rng, origin: c, scale: 1.0, budget: 4000 };
    style_events(&mut fx, vfx.as_deref(), st.style, c, &ships, t0, t1);
}

/// Fire the events of explosion `style` centred on `c` that fall in
/// the time window (t0, t1] since it started. `ships` are nearby hulls
/// (for arcs).
#[allow(clippy::too_many_arguments)]
fn style_events(fx: &mut Fx, vfx: Option<&crate::vfx::VfxAssets>, style: usize, c: Vec2, ships: &[Vec2], t0: f32, t1: f32) {
    let at = |k: f32| t0 < k && t1 >= k;
    let boom = |fx: &mut Fx, p: Vec2, tier: usize, pal: usize| {
        if let Some(v) = vfx {
            let tier = (tier as f32 + fx.scale.log2() * 1.2).round().clamp(0.0, 4.0) as usize;
            let p = fx.at(p);
            crate::vfx::spawn_boom(fx.commands, v, p, tier, pal);
        }
    };
    let lin = LinearRgba::new;
    match style {
        // ---------------------------------------------------- splatter
        0 => {
            if at(0.0) {
                fx.glow(c, Vec3::new(0.5, 1.0, 0.2), 60.0, 300.0, 0.25, Env { peak: 2.2, rise: 0.03, decay: 0.22 }, 0.0, 0.33);
                fx.light(c, Vec3::new(0.55, 1.0, 0.25), 260.0, Env { peak: 2.4, rise: 0.02, decay: 0.3 });
                boom(fx, c, 3, 2);
                for _ in 0..90 {
                    let r = fx.rng.f();
                    let v = fx.rng.dir() * (110.0 + 480.0 * r * r);
                    let s = fx.rng.range(7.0, 19.0);
                    fx.bit(c, v, BitSpec {
                        img: Img::Goo,
                        life: fx.rng.range(1.4, 2.4),
                        size0: s,
                        size1: s * 0.45,
                        col0: lin(0.5, 1.0, 0.12, 1.0),
                        col1: lin(0.12, 0.3, 0.03, 0.0),
                        damp: 1.7,
                        stretch: 0.014,
                        trail: Some(Trail {
                            every: 0.04,
                            img: Img::Goo,
                            life: 1.6,
                            size: s * 0.5,
                            col0: lin(0.35, 0.8, 0.08, 0.9),
                            col1: lin(0.08, 0.2, 0.02, 0.0),
                        }),
                        z: 0.32,
                        ..default()
                    });
                }
                fx.smoke(c, 40, 90.0, (90.0, 300.0), lin(0.17, 0.2, 0.11, 0.85), (3.5, 5.0));
                fx.smoke(c, 14, 30.0, (60.0, 160.0), lin(0.35, 0.5, 0.15, 0.6), (1.5, 2.5));
            }
            if at(0.4) {
                let p = c + fx.rng.dir() * 60.0;
                fx.glow(p, Vec3::new(0.7, 1.0, 0.3), 30.0, 140.0, 0.2, Env { peak: 1.6, rise: 0.02, decay: 0.15 }, 0.0, 0.33);
                for _ in 0..30 {
                    let v = fx.rng.dir() * fx.rng.range(80.0, 300.0);
                    let s = fx.rng.range(5.0, 11.0);
                    fx.bit(p, v, BitSpec {
                        img: Img::Goo,
                        life: 1.5,
                        size0: s,
                        size1: s * 0.4,
                        col0: lin(0.7, 1.0, 0.25, 1.0),
                        col1: lin(0.1, 0.25, 0.03, 0.0),
                        damp: 2.0,
                        stretch: 0.014,
                        trail: Some(Trail {
                            every: 0.03,
                            img: Img::Goo,
                            life: 1.2,
                            size: s * 0.5,
                            col0: lin(0.4, 0.85, 0.1, 0.8),
                            col1: lin(0.08, 0.2, 0.02, 0.0),
                        }),
                        ..default()
                    });
                }
                fx.smoke(p, 15, 30.0, (80.0, 220.0), lin(0.24, 0.28, 0.16, 0.7), (3.0, 4.0));
            }
        }
        // ---------------------------------------------------- supernova
        1 => {
            if at(0.0) {
                fx.glow(c, Vec3::new(0.8, 0.9, 1.0), 20.0, 120.0, 0.7, Env { peak: 2.0, rise: 0.7, decay: 0.05 }, 0.0, 0.33);
                fx.light(c, Vec3::new(0.8, 0.85, 1.0), 220.0, Env { peak: 1.5, rise: 0.7, decay: 0.05 });
                for _ in 0..50 {
                    let d = fx.rng.dir();
                    let p = c + d * fx.rng.range(160.0, 320.0);
                    fx.bit(p, Vec2::ZERO, BitSpec {
                        life: 0.7,
                        size0: 3.0,
                        size1: 6.0,
                        col0: lin(0.7, 0.85, 1.0, 1.0),
                        col1: lin(1.0, 1.0, 1.0, 1.0),
                        fade_in: 0.5,
                        damp: 0.0,
                        stretch: 0.02,
                        attract: Some((c, 900.0)),
                        ..default()
                    });
                }
            }
            if at(0.7) {
                fx.flash(Vec3::new(1.0, 0.95, 0.85), Env { peak: 0.75, rise: 0.02, decay: 0.22 });
                fx.light(c, Vec3::new(1.0, 0.85, 0.6), 650.0, Env { peak: 7.0, rise: 0.02, decay: 0.5 });
                fx.glow(c, Vec3::new(1.0, 0.95, 0.85), 120.0, 650.0, 0.4, Env { peak: 3.0, rise: 0.02, decay: 0.3 }, 0.0, 0.36);
                fx.glow(c, Vec3::new(1.0, 0.55, 0.2), 400.0, 1800.0, 0.8, Env { peak: 0.6, rise: 0.05, decay: 0.3 }, 0.0, 0.35);
                fx.glow(c, Vec3::new(1.0, 0.85, 0.6), 60.0, 2600.0, 1.4, Env { peak: 2.4, rise: 0.02, decay: 0.4 }, 0.07, 0.37);
                fx.glow(c, Vec3::new(0.5, 0.7, 1.0), 40.0, 1700.0, 1.8, Env { peak: 1.4, rise: 0.1, decay: 0.45 }, 0.12, 0.37);
                fx.sparks(c, 170, (450.0, 1400.0), lin(1.0, 1.0, 0.9, 1.0), lin(1.0, 0.4, 0.08, 0.0), 1.2);
                for _ in 0..5 {
                    let p = c + fx.rng.dir() * fx.rng.range(0.0, 70.0);
                    boom(fx, p, 4, 5);
                }
                for _ in 0..70 {
                    let v = fx.rng.dir() * fx.rng.range(40.0, 260.0);
                    fx.bit(c, v, BitSpec {
                        life: fx.rng.range(2.0, 3.5),
                        size0: 5.0,
                        size1: 1.5,
                        col0: lin(1.0, 0.7, 0.25, 1.0),
                        col1: lin(0.8, 0.15, 0.02, 0.0),
                        damp: 0.8,
                        ..default()
                    });
                }
                fx.smoke(c, 30, 120.0, (160.0, 420.0), lin(0.32, 0.2, 0.14, 0.45), (3.0, 4.2));
            }
        }
        // ---------------------------------------------------- implosion
        2 => {
            if at(0.0) {
                for _ in 0..160 {
                    let d = fx.rng.dir();
                    let p = c + d * fx.rng.range(250.0, 480.0);
                    let v = d.perp() * fx.rng.range(60.0, 160.0);
                    fx.bit(p, v, BitSpec {
                        life: 1.25,
                        size0: 3.0,
                        size1: 7.0,
                        col0: lin(0.3, 0.6, 1.0, 1.0),
                        col1: lin(0.85, 0.95, 1.0, 1.0),
                        fade_in: 0.4,
                        damp: 0.2,
                        stretch: 0.02,
                        attract: Some((c, 700.0)),
                        ..default()
                    });
                }
                fx.glow(c, Vec3::new(0.35, 0.6, 1.0), 30.0, 160.0, 1.25, Env { peak: 2.2, rise: 1.25, decay: 0.05 }, 0.0, 0.33);
                fx.glow(c, Vec3::new(0.4, 0.6, 1.0), 900.0, 60.0, 1.25, Env { peak: 1.2, rise: 1.2, decay: 0.05 }, 0.05, 0.33);
                fx.light(c, Vec3::new(0.35, 0.6, 1.0), 300.0, Env { peak: 2.5, rise: 1.25, decay: 0.06 });
            }
            for (i, &s) in ships.iter().enumerate() {
                let k = 0.55 + i as f32 * 0.09;
                if at(k) {
                    fx.arc(c, s, 0.18, Color::srgb(0.6, 0.8, 1.0));
                    fx.light(s, Vec3::new(0.5, 0.75, 1.0), 120.0, Env { peak: 2.0, rise: 0.01, decay: 0.12 });
                }
            }
            if at(1.25) {
                fx.flash(Vec3::new(0.6, 0.75, 1.0), Env { peak: 0.45, rise: 0.02, decay: 0.15 });
                fx.light(c, Vec3::new(0.55, 0.6, 1.0), 620.0, Env { peak: 6.0, rise: 0.02, decay: 0.5 });
                fx.glow(c, Vec3::new(0.7, 0.85, 1.0), 80.0, 500.0, 0.3, Env { peak: 2.6, rise: 0.02, decay: 0.3 }, 0.0, 0.36);
                fx.glow(c, Vec3::new(0.45, 0.55, 1.0), 40.0, 1700.0, 0.9, Env { peak: 2.4, rise: 0.02, decay: 0.45 }, 0.1, 0.37);
                fx.glow(c, Vec3::new(0.8, 0.4, 1.0), 40.0, 1100.0, 1.2, Env { peak: 1.6, rise: 0.05, decay: 0.5 }, 0.15, 0.37);
                fx.sparks(c, 120, (300.0, 1000.0), lin(0.9, 0.97, 1.0, 1.0), lin(0.3, 0.3, 1.0, 0.0), 0.9);
                for _ in 0..3 {
                    let p = c + fx.rng.dir() * 40.0;
                    boom(fx, p, 4, 1);
                }
                for &s in ships {
                    fx.arc(c, s, 0.4, Color::srgb(0.85, 0.9, 1.0));
                }
            }
        }
        // ---------------------------------------------------- shrapnel
        3 => {
            if at(0.0) {
                boom(fx, c, 4, 0);
                fx.light(c, Vec3::new(1.0, 0.55, 0.2), 420.0, Env { peak: 4.0, rise: 0.02, decay: 0.4 });
                fx.glow(c, Vec3::new(1.0, 0.6, 0.25), 80.0, 420.0, 0.3, Env { peak: 1.8, rise: 0.02, decay: 0.3 }, 0.0, 0.36);
                for _ in 0..40 {
                    let v = fx.rng.dir() * fx.rng.range(180.0, 720.0);
                    let s = fx.rng.range(10.0, 30.0);
                    fx.bit(c, v, BitSpec {
                        img: Img::Shard,
                        life: fx.rng.range(2.4, 3.6),
                        size0: s,
                        size1: s * 0.8,
                        col0: lin(1.0, 0.6, 0.25, 1.0),
                        col1: lin(0.22, 0.22, 0.25, 0.0),
                        damp: 0.45,
                        spin: fx.rng.range(-14.0, 14.0),
                        trail: Some(Trail {
                            every: 0.025,
                            img: Img::Smoke(1),
                            life: 1.3,
                            size: 10.0 + s * 0.6,
                            col0: lin(0.95, 0.5, 0.18, 0.75),
                            col1: lin(0.18, 0.17, 0.17, 0.0),
                        }),
                        z: 0.33,
                        ..default()
                    });
                }
                fx.sparks(c, 90, (300.0, 900.0), lin(1.0, 0.95, 0.7, 1.0), lin(1.0, 0.3, 0.05, 0.0), 0.9);
                fx.smoke(c, 20, 50.0, (100.0, 260.0), lin(0.2, 0.17, 0.15, 0.7), (2.5, 3.5));
            }
            for k in [0.5f32, 0.8, 1.15] {
                if at(k) {
                    let p = c + fx.rng.dir() * fx.rng.range(120.0, 260.0);
                    boom(fx, p, 2, 0);
                    fx.light(p, Vec3::new(1.0, 0.5, 0.15), 220.0, Env { peak: 2.5, rise: 0.02, decay: 0.2 });
                }
            }
        }
        // ---------------------------------------------------- chain
        4 => {
            for i in 0..9 {
                let k = i as f32 * 0.16;
                if at(k) {
                    let a = i as f32 * 1.9;
                    let p = c + Vec2::from_angle(a) * (20.0 + i as f32 * 34.0);
                    let tier = (1 + i / 2).min(4);
                    boom(fx, p, tier, if i % 2 == 0 { 4 } else { 0 });
                    fx.light(p, Vec3::new(1.0, 0.4, 0.15), 180.0 + i as f32 * 20.0, Env { peak: 3.0, rise: 0.01, decay: 0.18 });
                    fx.glow(p, Vec3::new(1.0, 0.45, 0.2), 40.0, 200.0, 0.2, Env { peak: 1.4, rise: 0.01, decay: 0.15 }, 0.0, 0.35);
                    fx.smoke(p, 6, 20.0, (60.0, 160.0), lin(0.22, 0.16, 0.14, 0.6), (2.0, 3.0));
                }
            }
            if at(1.7) {
                fx.flash(Vec3::new(1.0, 0.6, 0.35), Env { peak: 0.4, rise: 0.02, decay: 0.18 });
                fx.light(c, Vec3::new(1.0, 0.5, 0.25), 600.0, Env { peak: 5.5, rise: 0.02, decay: 0.55 });
                fx.glow(c, Vec3::new(1.0, 0.35, 0.15), 60.0, 1500.0, 1.0, Env { peak: 2.0, rise: 0.02, decay: 0.5 }, 0.08, 0.37);
                for _ in 0..4 {
                    let p = c + fx.rng.dir() * fx.rng.range(0.0, 80.0);
                    boom(fx, p, 4, 4);
                }
                fx.sparks(c, 120, (350.0, 1100.0), lin(1.0, 0.9, 0.7, 1.0), lin(1.0, 0.15, 0.05, 0.0), 1.0);
                fx.smoke(c, 30, 90.0, (130.0, 360.0), lin(0.24, 0.15, 0.13, 0.65), (3.0, 4.0));
            }
        }
        // ---------------------------------------------------- void
        _ => {
            if at(0.0) {
                fx.bit(c, Vec2::ZERO, BitSpec {
                    life: 1.6,
                    size0: 10.0,
                    size1: 380.0,
                    col0: lin(0.0, 0.0, 0.0, 1.0),
                    col1: lin(0.0, 0.0, 0.0, 1.0),
                    fade_in: 0.05,
                    damp: 0.0,
                    z: 0.31,
                    ..default()
                });
                fx.glow(c, Vec3::new(0.7, 0.25, 1.0), 20.0, 430.0, 1.6, Env { peak: 1.6, rise: 1.5, decay: 0.08 }, 0.12, 0.33);
                fx.light(c, Vec3::new(0.6, 0.2, 1.0), 300.0, Env { peak: 1.2, rise: 1.5, decay: 0.1 });
                for _ in 0..150 {
                    let d = fx.rng.dir();
                    let p = c + d * fx.rng.range(260.0, 560.0);
                    fx.bit(p, d.perp() * fx.rng.range(80.0, 200.0), BitSpec {
                        img: if fx.rng.f() < 0.3 { Img::Shard } else { Img::Dot },
                        life: 1.6,
                        size0: fx.rng.range(4.0, 12.0),
                        size1: 1.0,
                        col0: lin(0.9, 0.5, 1.0, 1.0),
                        col1: lin(0.3, 0.05, 0.5, 0.0),
                        fade_in: 0.2,
                        damp: 0.1,
                        spin: 6.0,
                        stretch: 0.0,
                        attract: Some((c, 600.0)),
                        ..default()
                    });
                }
            }
            if at(1.6) {
                fx.bit(c, Vec2::ZERO, BitSpec {
                    life: 0.25,
                    size0: 380.0,
                    size1: 0.0,
                    col0: lin(0.0, 0.0, 0.0, 1.0),
                    col1: lin(0.0, 0.0, 0.0, 1.0),
                    damp: 0.0,
                    z: 0.31,
                    ..default()
                });
                fx.flash(Vec3::new(1.0, 0.5, 1.0), Env { peak: 0.5, rise: 0.02, decay: 0.2 });
                fx.light(c, Vec3::new(1.0, 0.35, 1.0), 650.0, Env { peak: 6.0, rise: 0.02, decay: 0.55 });
                fx.glow(c, Vec3::new(1.0, 0.6, 1.0), 100.0, 600.0, 0.3, Env { peak: 2.6, rise: 0.02, decay: 0.35 }, 0.0, 0.36);
                fx.glow(c, Vec3::new(1.0, 0.3, 0.9), 40.0, 2000.0, 1.1, Env { peak: 2.2, rise: 0.02, decay: 0.5 }, 0.06, 0.37);
                fx.sparks(c, 160, (400.0, 1300.0), lin(1.0, 0.85, 1.0, 1.0), lin(0.6, 0.1, 1.0, 0.0), 1.1);
                for _ in 0..4 {
                    let p = c + fx.rng.dir() * fx.rng.range(0.0, 60.0);
                    boom(fx, p, 4, 3);
                }
            }
        }
    }
}

fn tick_bits(
    mut commands: Commands,
    time: Res<Time<Real>>,
    kit: Option<Res<FxKit>>,
    mut bits: Query<(Entity, &mut FxBit, &mut Transform, &mut Sprite)>,
) {
    let Some(kit) = kit else { return };
    let dt = time.delta_secs().min(0.05);
    let mut trails = Vec::new();
    for (e, mut b, mut tf, mut sprite) in &mut bits {
        b.age += dt;
        let s = b.spec;
        let f = b.age / s.life;
        if f >= 1.0 {
            commands.entity(e).despawn();
            continue;
        }
        let mut pos = tf.translation.truncate();
        if let Some((to, k)) = s.attract {
            let d = to - pos;
            let dist = d.length().max(20.0);
            b.vel += d / dist * k * dt * (1.0 + 200.0 / dist);
            // Swallowed: stop at the centre.
            if dist < 22.0 {
                b.vel *= 0.5;
            }
        }
        b.vel *= (1.0 - s.damp * dt).max(0.0);
        pos += b.vel * dt;
        tf.translation = pos.extend(s.z);
        let speed = b.vel.length();
        let size = s.size0 + (s.size1 - s.size0) * f;
        if s.stretch > 0.0 && speed > 1.0 {
            tf.rotation = Quat::from_rotation_z(b.vel.y.atan2(b.vel.x));
            sprite.custom_size = Some(Vec2::new(size * (1.0 + speed * s.stretch), size));
        } else {
            b.angle += s.spin * dt;
            tf.rotation = Quat::from_rotation_z(b.angle);
            sprite.custom_size = Some(Vec2::splat(size));
        }
        let mut col = s.col0.mix(&s.col1, f);
        if s.fade_in > 0.0 {
            col.alpha *= (f / s.fade_in).min(1.0);
        }
        sprite.color = col.into();
        if let Some(tr) = s.trail {
            if speed > 40.0 {
                b.trail_acc += dt;
                while b.trail_acc >= tr.every {
                    b.trail_acc -= tr.every;
                    trails.push((pos, b.vel * 0.04, tr, b.angle));
                }
            }
        }
    }
    for (pos, vel, tr, angle) in trails {
        let is_smoke = matches!(tr.img, Img::Smoke(_));
        commands.spawn((
            Sprite {
                image: kit.img(tr.img),
                color: Color::NONE,
                custom_size: Some(Vec2::splat(tr.size)),
                ..default()
            },
            Transform::from_translation(pos.extend(0.29)),
            FxBit {
                spec: BitSpec {
                    img: tr.img,
                    life: tr.life,
                    size0: tr.size,
                    size1: if is_smoke { tr.size * 3.0 } else { tr.size * 0.6 },
                    col0: tr.col0,
                    col1: tr.col1,
                    damp: 2.0,
                    spin: if is_smoke { 0.8 } else { 0.0 },
                    z: 0.29,
                    ..default()
                },
                vel,
                age: 0.0,
                trail_acc: 0.0,
                angle,
            },
        ));
    }
}

fn tick_glows(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut mats: ResMut<Assets<FxGlowMaterial>>,
    mut glows: Query<(Entity, &mut FxGlow, &mut Transform)>,
) {
    let dt = time.delta_secs().min(0.05);
    for (e, mut g, mut tf) in &mut glows {
        g.age += dt;
        if g.env.done(g.age) {
            commands.entity(e).despawn();
            continue;
        }
        let k = (g.age / g.grow.max(1e-3)).min(1.0);
        let k = 1.0 - (1.0 - k).powi(3);
        tf.scale = Vec3::splat(g.size0 + (g.size1 - g.size0) * k);
        if let Some(m) = mats.get_mut(&g.mat) {
            m.u.color = g.color.extend(g.env.at(g.age));
        }
    }
}

fn tick_lights(mut commands: Commands, time: Res<Time<Real>>, mut lights: Query<(Entity, &mut FxLight)>) {
    let dt = time.delta_secs().min(0.05);
    for (e, mut l) in &mut lights {
        l.age += dt;
        if l.env.done(l.age) {
            commands.entity(e).despawn();
        }
    }
}

fn tick_flash(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut flashes: Query<(Entity, &mut FxFlash, &mut BackgroundColor)>,
) {
    let dt = time.delta_secs().min(0.05);
    for (e, mut f, mut bg) in &mut flashes {
        f.age += dt;
        if f.env.done(f.age) {
            commands.entity(e).despawn();
            continue;
        }
        let a = f.env.at(f.age).min(1.0);
        bg.0 = Color::srgba(f.color.x, f.color.y, f.color.z, a);
    }
}

fn draw_arcs(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut gizmos: Gizmos,
    mut arcs: Query<(Entity, &mut FxArc)>,
    mut frame: Local<u64>,
) {
    *frame += 1;
    let dt = time.delta_secs().min(0.05);
    for (e, mut a) in &mut arcs {
        a.age += dt;
        if a.age > a.life {
            commands.entity(e).despawn();
            continue;
        }
        let rng = Rng::new(*frame ^ e.to_bits());
        let d = a.to - a.from;
        let n = d.perp().normalize_or_zero();
        let len = d.length();
        // Two jagged strands, re-rolled every frame so they crackle.
        for strand in 0..2 {
            let segs = (len / 22.0).max(4.0) as usize;
            let mut prev = a.from;
            for i in 1..=segs {
                let t = i as f32 / segs as f32;
                let env = (t * std::f32::consts::PI).sin();
                let off = if i == segs { 0.0 } else { rng.range(-1.0, 1.0) * 26.0 * env };
                let p = a.from + d * t + n * off;
                let col = if strand == 0 { a.color } else { a.color.with_alpha(0.5) };
                gizmos.line_2d(prev, p, col);
                prev = p;
            }
        }
    }
}

type LitTarget = Or<(With<FxDecor>, With<crate::ship::Ship>)>;

#[allow(clippy::type_complexity)]
fn light_sprites(
    mut commands: Commands,
    kit: Option<Res<FxKit>>,
    images: Res<Assets<Image>>,
    mut mats: ResMut<Assets<FxLitMaterial>>,
    lights: Query<&FxLight>,
    targets: Query<(Entity, &Sprite, &Transform, Option<&FxLitBy>), (LitTarget, Without<FxOverlay>)>,
    mut overlays: Query<(&mut Transform, &mut Visibility), With<FxOverlay>>,
    all_overlays: Query<Entity, With<FxOverlay>>,
) {
    let Some(kit) = kit else { return };
    // A lit copy whose sprite is gone (a ship that died is disabled or
    // despawned) must go too, or the dead ship stays on screen.
    let owned: std::collections::HashSet<Entity> = targets.iter().filter_map(|t| t.3.map(|l| l.overlay)).collect();
    for o in &all_overlays {
        if !owned.contains(&o) {
            commands.entity(o).despawn();
        }
    }
    for (e, sprite, tf, lit) in &targets {
        let pos = tf.translation.truncate();
        let mut sum = Vec3::ZERO;
        let mut dir = Vec2::ZERO;
        for l in &lights {
            let d = l.pos - pos;
            let x = d.length() / l.radius;
            let fall = 1.0 / (1.0 + x * x * 2.0) * (1.0 - (x / 3.0).min(1.0));
            let i = l.env.at(l.age) * fall;
            sum += l.color * i;
            dir += d.normalize_or_zero() * i;
        }
        let strength = sum.max_element();
        let Some(lit) = lit else {
            if strength > 0.01 {
                let mat = mats.add(FxLitMaterial { u: LitUniform::default(), tex: sprite.image.clone() });
                let overlay = commands
                    .spawn((
                        Mesh2d(kit.quad.clone()),
                        MeshMaterial2d(mat.clone()),
                        Transform::from_translation(tf.translation),
                        Visibility::Hidden,
                        FxOverlay,
                    ))
                    .id();
                commands.entity(e).insert(FxLitBy { overlay, mat });
            }
            continue;
        };
        let Ok((mut otf, mut vis)) = overlays.get_mut(lit.overlay) else {
            // Its copy was cleared (e.g. the ship died and a rollback
            // revived it): make a fresh one next frame.
            commands.entity(e).remove::<FxLitBy>();
            continue;
        };
        // A cloaked (see-through) ship must not be revealed by its lit copy.
        if strength < 0.005 || sprite.color.alpha() < 0.5 {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Visible;
        let size = sprite.custom_size.unwrap_or_else(|| {
            images.get(&sprite.image).map(|i| i.size_f32()).unwrap_or(Vec2::splat(64.0))
        });
        *otf = Transform {
            translation: tf.translation + Vec3::Z * 0.001,
            rotation: tf.rotation,
            scale: (size * tf.scale.truncate()).extend(1.0),
        };
        // Direction toward the light, in the sprite's own frame.
        let local = (tf.rotation.inverse() * dir.extend(0.0)).truncate();
        let dl = local.length();
        let toward = if dl > 1e-4 { local / dl } else { Vec2::Y };
        let directional = (dl / strength.max(1e-4)).clamp(0.0, 1.0);
        if let Some(m) = mats.get_mut(&lit.mat) {
            m.u.light = sum.extend(1.0);
            m.u.dir = Vec4::new(toward.x, toward.y, directional, 0.0);
            if m.tex != sprite.image {
                m.tex = sprite.image.clone();
            }
        }
    }
}


// ----------------------------------------------------------------
// In play: styles on ship deaths and weapon impacts
// ----------------------------------------------------------------

pub const SPLATTER: usize = 0;
pub const SUPERNOVA: usize = 1;
pub const IMPLOSION: usize = 2;
pub const SHRAPNEL: usize = 3;
pub const CHAIN: usize = 4;
pub const VOID: usize = 5;

/// A style playing out at `at`, `t` seconds in.
#[derive(Component)]
struct FxShow {
    style: usize,
    scale: f32,
    at: Vec2,
    t: f32,
    seed: u64,
}

/// Play explosion `style` at `at` (render space). `scale` 1.0 is a
/// ship-death blast; weapon impacts use a fraction.
pub fn spawn_show(commands: &mut Commands, style: usize, at: Vec2, scale: f32) {
    let seed = crate::rng::mix64(((at.x.to_bits() as u64) << 32) ^ at.y.to_bits() as u64 ^ style as u64);
    commands.spawn(FxShow { style, scale, at, t: 0.0, seed });
}

/// How a ship goes up, by what it is: capital powerhouses go nova,
/// crystal/energy tech implodes, otherdimensional hulls collapse into a
/// void, living ships splatter, volatile reactors chain-react, and
/// ordinary hulls burst into burning shrapnel.
pub fn death_style(class: crate::ship::ShipClass) -> usize {
    match class.code() {
        "chmav" | "kzedr" | "kohma" => SUPERNOVA,
        // The implosion is the biggest show: only the huge Chenjesu
        // (see also the mass gate in `death_shows`).
        "chebr" => IMPLOSION,
        "slypr" | "mmrxf" => CHAIN,
        "arisk" | "orzne" => VOID,
        "mycpo" | "umgdr" | "zfpst" | "supbl" => SPLATTER,
        "shosc" | "druma" | "thrto" | "earcr" => CHAIN,
        "pkufu" | "spael" | "syrpe" | "yehte" | "ilwav" | "vuxin" | "utwju" | "meltr" | "andgu" => SHRAPNEL,
        other => {
            let h = other.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
            [SHRAPNEL, CHAIN, SHRAPNEL, CHAIN][(h % 4) as usize]
        }
    }
}

/// Death blast size from the hull's mass (TW-Light masses run 1..22)
/// and the damage of the killing hit. Either alone gives a moderate
/// blast; only a heavy hull killed by a heavy weapon goes full size.
pub fn death_scale(mass: f32, kill_damage: f32) -> f32 {
    let hull = (0.3 + mass * 0.036).clamp(0.36, 1.1);
    let hit = (0.66 + kill_damage * 0.06).clamp(0.7, 1.2);
    // Toned down: the full show only for the biggest hulls.
    hull * hit * 0.82
}

/// Screen shake for a ship's death, from its blast size: small ships
/// don't shake the screen; a capital ship under a heavy blow rattles it.
pub fn death_trauma(scale: f32) -> f32 {
    ((scale - 0.55) / 0.6).clamp(0.0, 1.0)
}

/// The look a weapon's hits take, by the firing ship's tech (all ships:
/// mapped weapons first, else the ship's own death style).
pub fn impact_style(class: crate::ship::ShipClass) -> usize {
    match class.code() {
        // Fusion blasts and nukes: a miniature nova.
        "kzedr" | "earcr" | "meltr" => SUPERNOVA,
        // Crystal and energy shot bursts (never an implosion: that's
        // for huge hulls dying).
        "chebr" | "utwju" => SHRAPNEL,
        // Howitzer rounds from *outside*.
        "orzne" => VOID,
        // Plasmoids, acid, limpets, spit.
        "mycpo" | "andgu" | "vuxin" | "zfpst" | "supbl" => SPLATTER,
        // Cannon shells, missiles, blades: shrapnel or a short chain.
        "druma" => CHAIN,
        "spael" | "kohma" | "thrto" | "pkufu" | "mmrxf" | "shosc" => SHRAPNEL,
        _ => death_style(class),
    }
}

/// Impact blast size from the hit's damage. The hit spawns its KABOOM at
/// radius `5 + 4*damage` (clamped 7..44), so recover the damage from
/// that: a 1-point pellet is a pinprick spark, a 6-point Ur-Quan fusion
/// bolt a proper fireball, the heaviest hits near half a ship death.
pub fn impact_scale(boom_radius: f32) -> f32 {
    let dmg = ((boom_radius - 5.0) / 4.0).max(0.5);
    (0.032 * dmg.powf(1.15)).clamp(0.015, 0.5)
}

#[allow(clippy::too_many_arguments)]
fn tick_shows(
    mut commands: Commands,
    time: Res<Time<Real>>,
    kit: Option<Res<FxKit>>,
    vfx: Option<Res<crate::vfx::VfxAssets>>,
    mut glows: ResMut<Assets<FxGlowMaterial>>,
    mut shows: Query<(Entity, &mut FxShow)>,
    bits: Query<(), With<FxBit>>,
    ships: Query<&Transform, With<crate::ship::Ship>>,
) {
    let Some(kit) = kit else { return };
    if shows.is_empty() {
        return;
    }
    let dt = time.delta_secs().min(0.05);
    let ship_pos: Vec<Vec2> = ships.iter().map(|t| t.translation.truncate()).collect();
    let mut budget = 2500 - bits.iter().count() as i32;
    for (e, mut show) in &mut shows {
        // Small blasts play their beats faster.
        let speed = (1.0 / show.scale.sqrt()).clamp(1.0, 2.5);
        let t0 = if show.t == 0.0 { -1.0 } else { show.t };
        show.t += dt * speed;
        let t1 = show.t;
        if t1 > 2.5 {
            commands.entity(e).despawn();
        }
        show.seed = show.seed.wrapping_add(1);
        let rng = Rng::new(show.seed);
        let near: Vec<Vec2> = ship_pos
            .iter()
            .copied()
            .filter(|p| p.distance(show.at) > 30.0 && p.distance(show.at) < 700.0)
            .collect();
        let mut fx = Fx {
            commands: &mut commands,
            kit: &kit,
            glows: &mut glows,
            rng: &rng,
            origin: show.at,
            scale: show.scale,
            budget: budget.max(0),
        };
        style_events(&mut fx, vfx.as_deref(), show.style, show.at, &near, t0, t1);
        budget = fx.budget;
    }
}

/// Ships that died since the last frame: (entity, class, arena position).
/// Filled from two places, since a dead ship is either disabled
/// (rollback can revive it) or despawned outright.
#[derive(Resource, Default)]
pub struct Wrecks {
    pending: Vec<(Entity, crate::ship::ShipClass, f32, Vec2)>,
    /// Where recent deaths happened (arena space, real time), so the
    /// plain hit burst isn't stacked on a death blast.
    recent: Vec<(Vec2, f32)>,
    /// Recent hit booms (arena position, boom radius, real time).
    hits: Vec<(Vec2, f32, f32)>,
    done: std::collections::HashSet<Entity>,
}

impl Wrecks {
    /// Never stage a death show for `e` (its death is already part of a
    /// bigger blast).
    pub fn suppress(&mut self, e: Entity) {
        self.done.insert(e);
    }
    pub fn note_hit(&mut self, at: Vec2, r: f32, now: f32) {
        self.hits.retain(|(_, _, t)| now - *t < 0.5);
        self.hits.push((at, r, now));
    }

    /// Is `at` on a ship that just died (or is dying this frame)?
    pub fn near(&self, at: Vec2) -> bool {
        let close = |p: Vec2| crate::physics::min_image(p - at).length() < 60.0;
        self.recent.iter().any(|(p, _)| close(*p)) || self.pending.iter().any(|(_, _, _, p)| close(*p))
    }

    /// Damage of the heaviest recent hit on a wreck at `at` (from its
    /// boom radius, `5 + 4*damage`); a ram or beam kill reads as 3.
    fn killing_damage(&self, at: Vec2) -> f32 {
        self.hits
            .iter()
            .filter(|(p, _, _)| crate::physics::min_image(*p - at).length() < 70.0)
            .map(|(_, r, _)| ((r - 5.0) / 4.0).max(0.5))
            .fold(None, |m: Option<f32>, d| Some(m.map_or(d, |m| m.max(d))))
            .unwrap_or(3.0)
    }
}

fn wreck_removed(
    ev: On<Remove, crate::ship::Ship>,
    q: Query<
        (&crate::ship::Ship, &crate::ship::Crew, &crate::ship::ShipClass, &Transform),
        bevy::ecs::query::Allow<bevy::ecs::entity_disabling::Disabled>,
    >,
    mut wrecks: ResMut<Wrecks>,
) {
    let e = ev.event_target();
    if let Ok((ship, crew, class, tf)) = q.get(e) {
        if crew.current <= 0 {
            wrecks.pending.push((e, *class, ship.stats.mass, tf.translation.truncate()));
        }
    }
}

fn wreck_disabled(
    ships: Query<
        (Entity, &crate::ship::Ship, &crate::ship::Crew, &crate::ship::ShipClass, &Transform),
        (
            Changed<crate::ship::Crew>,
            bevy::ecs::query::Allow<bevy::ecs::entity_disabling::Disabled>,
        ),
    >,
    mut wrecks: ResMut<Wrecks>,
) {
    for (e, ship, crew, class, tf) in &ships {
        if crew.current > 0 {
            wrecks.done.remove(&e);
        } else {
            wrecks.pending.push((e, *class, ship.stats.mass, tf.translation.truncate()));
        }
    }
}

/// A ship whose crew hits zero goes up in its class's style.
pub fn death_shows(
    mut commands: Commands,
    time: Res<Time<Real>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    mut wrecks: ResMut<Wrecks>,
    mut shake: ResMut<Shake>,
) {
    let now = time.elapsed_secs();
    let focus = camera.single().ok().map(|t| t.translation.truncate());
    let w = &mut *wrecks;
    w.recent.retain(|(_, t)| now - *t < 0.6);
    for (e, class, mass, at) in std::mem::take(&mut w.pending) {
        if !w.done.insert(e) {
            continue;
        }
        w.recent.push((at, now));
        let scale = death_scale(mass, w.killing_damage(at));
        shake.add(death_trauma(scale));
        // Implosions only for huge hulls, whatever the class says.
        let style = match death_style(class) {
            IMPLOSION if mass < 18.0 => SHRAPNEL,
            s => s,
        };
        let shown = focus.map_or(at, |f| crate::physics::nearest_image(at, f));
        spawn_show(&mut commands, style, shown, scale);
    }
}

/// Render-only camera shake. `trauma` (0..1) decays; the offset grows
/// with its square, so small knocks stay subtle and big ones violent.
#[derive(Resource, Default)]
pub struct Shake {
    trauma: f32,
    t: f32,
    applied: Vec2,
    applied_rot: f32,
}

impl Shake {
    pub fn add(&mut self, amount: f32) {
        self.trauma = (self.trauma + amount).min(1.0);
    }
    /// Hold the trauma at least at `level` — past the usual 1.0 cap (up
    /// to 1.8) for the one effect allowed to out-shake everything else
    /// (the Shofixti comet).
    pub fn pin(&mut self, level: f32) {
        self.trauma = self.trauma.max(level.min(1.8));
    }
}

/// Take last frame's shake back off the camera before anything moves it.
fn unshake(mut shake: ResMut<Shake>, mut cam: Query<&mut Transform, With<crate::starfield::PrimaryCamera>>) {
    if shake.applied == Vec2::ZERO && shake.applied_rot == 0.0 {
        return;
    }
    if let Ok(mut tf) = cam.single_mut() {
        tf.translation.x -= shake.applied.x;
        tf.translation.y -= shake.applied.y;
        tf.rotate_z(-shake.applied_rot);
    }
    shake.applied = Vec2::ZERO;
    shake.applied_rot = 0.0;
}

fn apply_shake(
    time: Res<Time<Real>>,
    mut shake: ResMut<Shake>,
    mut cam: Query<(&mut Transform, &Projection), With<crate::starfield::PrimaryCamera>>,
) {
    if shake.trauma <= 0.0 {
        return;
    }
    let dt = time.delta_secs().min(0.05);
    shake.t += dt;
    let Ok((mut tf, proj)) = cam.single_mut() else { return };
    let zoom = match proj {
        Projection::Orthographic(o) => o.scale,
        _ => 1.0,
    };
    let k = shake.trauma * shake.trauma;
    let t = shake.t * 38.0;
    // Smooth pseudo-noise: a few incommensurate sines per axis.
    let n = |a: f32, b: f32| (t * a).sin() * 0.6 + (t * b + 1.7).sin() * 0.4;
    let off = Vec2::new(n(1.0, 2.31), n(1.37, 2.91)) * 22.0 * k * zoom;
    let rot = n(0.71, 1.93) * 0.035 * k;
    tf.translation.x += off.x;
    tf.translation.y += off.y;
    tf.rotate_z(rot);
    shake.applied = off;
    shake.applied_rot = rot;
    shake.trauma = (shake.trauma - dt * 0.9).max(0.0);
}

/// Render-only dressing for a projectile: a muzzle flash where it
/// appears, then a glowing tracer streak or a smoke trail behind it.
/// Safe to put on sim entities: nothing in the sim reads it.
#[derive(Component, Clone, Copy)]
pub struct ShotFx {
    /// Hot colour of flash and tracer (linear RGB).
    pub color: Vec3,
    /// Muzzle-flash size (0 = none).
    pub flash: f32,
    /// Tracer glow size (0 = none).
    pub tracer: f32,
    /// Leave a missile's smoke trail.
    pub smoke: bool,
}

fn spawn_bit(commands: &mut Commands, kit: &FxKit, pos: Vec2, vel: Vec2, spec: BitSpec) {
    commands.spawn((
        Sprite { image: kit.img(spec.img), color: Color::NONE, custom_size: Some(Vec2::splat(spec.size0)), ..default() },
        Transform::from_translation(pos.extend(spec.z)),
        FxBit { spec, vel, age: 0.0, trail_acc: 0.0, angle: 0.0 },
    ));
}

fn shot_fx(
    mut commands: Commands,
    time: Res<Time<Real>>,
    kit: Option<Res<FxKit>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    shots: Query<(Entity, &ShotFx, &avian2d::prelude::Position, &avian2d::prelude::LinearVelocity)>,
    mut seen: Local<std::collections::HashMap<Entity, f32>>,
    mut n: Local<u32>,
) {
    let Some(kit) = kit else { return };
    let dt = time.delta_secs().min(0.05);
    let focus = camera.single().ok().map(|t| t.translation.truncate());
    let mut alive = std::collections::HashSet::new();
    for (e, fx, pos, vel) in &shots {
        alive.insert(e);
        let at = focus.map_or(pos.0, |f| crate::physics::nearest_image(pos.0, f));
        let hot = LinearRgba::new(fx.color.x, fx.color.y, fx.color.z, 1.0);
        let dir = vel.0.normalize_or(Vec2::Y);
        let acc = match seen.get_mut(&e) {
            Some(a) => a,
            None => {
                // First sight: muzzle flash plus a few sparks out the barrel.
                if fx.flash > 0.0 {
                    spawn_bit(&mut commands, &kit, at, vel.0 * 0.3, BitSpec {
                        life: 0.09, size0: fx.flash * 2.2, size1: fx.flash * 0.6,
                        col0: hot * 2.5, col1: LinearRgba::new(fx.color.x, fx.color.y * 0.6, fx.color.z * 0.3, 0.0),
                        damp: 4.0, z: 0.36, ..default()
                    });
                    for k in 0..3 {
                        *n = n.wrapping_add(1);
                        let a = (hash2(*n as f32, k as f32, 3.1) - 0.5) * 0.9;
                        let v = Vec2::from_angle(a).rotate(dir) * (220.0 + 160.0 * hash2(k as f32, *n as f32, 7.7));
                        spawn_bit(&mut commands, &kit, at, v, BitSpec {
                            life: 0.16, size0: 5.0, size1: 1.0, col0: hot * 2.0, col1: LinearRgba::new(1.0, 0.3, 0.1, 0.0),
                            damp: 3.0, stretch: 0.02, z: 0.35, ..default()
                        });
                    }
                }
                seen.insert(e, 0.0);
                seen.get_mut(&e).unwrap()
            }
        };
        *acc += dt;
        let every = if fx.smoke { 0.02 } else { 0.016 };
        while *acc >= every {
            *acc -= every;
            *n = n.wrapping_add(1);
            let j = hash2(*n as f32, 1.3, 9.1);
            if fx.tracer > 0.0 {
                spawn_bit(&mut commands, &kit, at - dir * j * 6.0, Vec2::ZERO, BitSpec {
                    life: 0.12, size0: fx.tracer, size1: fx.tracer * 0.3, col0: hot * 1.6,
                    col1: LinearRgba::new(fx.color.x, fx.color.y * 0.5, fx.color.z * 0.3, 0.0), z: 0.31, ..default()
                });
            }
            if fx.smoke {
                let k = (j * 4.0) as u8;
                let side = Vec2::new(-dir.y, dir.x) * (j - 0.5) * 18.0;
                spawn_bit(&mut commands, &kit, at - dir * 8.0, -dir * 30.0 + side, BitSpec {
                    img: Img::Smoke(k), life: 0.6, size0: 7.0, size1: 20.0,
                    col0: LinearRgba::new(0.55, 0.53, 0.5, 0.55), col1: LinearRgba::new(0.3, 0.3, 0.3, 0.0),
                    fade_in: 0.1, damp: 2.0, spin: (j - 0.5) * 3.0, z: 0.29, ..default()
                });
                spawn_bit(&mut commands, &kit, at - dir * 7.0, -dir * 60.0, BitSpec {
                    life: 0.08, size0: 9.0, size1: 3.0, col0: LinearRgba::new(2.0, 1.2, 0.4, 1.0),
                    col1: LinearRgba::new(1.0, 0.3, 0.1, 0.0), z: 0.33, ..default()
                });
            }
        }
    }
    seen.retain(|e, _| alive.contains(e));
}

/// A one-off sprite particle for effects outside this module (the hyper
/// combos): a soft dot / spark streak, or a smoke puff.
#[derive(Clone, Copy)]
pub struct Ember {
    pub life: f32,
    pub size0: f32,
    pub size1: f32,
    pub col0: LinearRgba,
    pub col1: LinearRgba,
    pub damp: f32,
    /// Stretch along velocity per unit speed (0 = round).
    pub stretch: f32,
    pub spin: f32,
    pub fade_in: f32,
    /// Pull toward a point with this strength.
    pub attract: Option<(Vec2, f32)>,
    /// Smoke puff (variant 0..3) instead of a soft dot.
    pub smoke: Option<u8>,
    pub z: f32,
}

impl Default for Ember {
    fn default() -> Self {
        let b = BitSpec::default();
        Self {
            life: b.life,
            size0: b.size0,
            size1: b.size1,
            col0: b.col0,
            col1: b.col1,
            damp: b.damp,
            stretch: 0.0,
            spin: 0.0,
            fade_in: 0.0,
            attract: None,
            smoke: None,
            z: b.z,
        }
    }
}

/// Spawn one [`Ember`] (render only).
pub fn spawn_ember(commands: &mut Commands, kit: &FxKit, pos: Vec2, vel: Vec2, e: Ember) {
    let spec = BitSpec {
        img: e.smoke.map_or(Img::Dot, Img::Smoke),
        life: e.life,
        size0: e.size0,
        size1: e.size1,
        col0: e.col0,
        col1: e.col1,
        fade_in: e.fade_in,
        damp: e.damp,
        stretch: e.stretch,
        spin: e.spin,
        attract: e.attract,
        trail: None,
        z: e.z,
    };
    let angle = hash2(pos.x, pos.y, e.life) * std::f32::consts::TAU;
    commands.spawn((
        Sprite { image: kit.img(spec.img), color: Color::NONE, custom_size: Some(Vec2::splat(spec.size0)), ..default() },
        Transform::from_translation(pos.extend(spec.z)),
        FxBit { spec, vel, age: 0.0, trail_acc: 0.0, angle },
    ));
}

/// A point light that lights up nearby hulls, with its own decay time.
pub fn spawn_light_decay(commands: &mut Commands, at: Vec2, color: Vec3, radius: f32, peak: f32, decay: f32) {
    commands.spawn(FxLight { env: Env { peak, rise: 0.01, decay }, age: 0.0, pos: at, color, radius });
}

/// Requests for a "shimmer": a sleek sheen sweeping across a hull with
/// twinkling sparkles (render space: position, heading, hull size). Used
/// by the Orz hyper roll to show something special is happening.
#[derive(Resource, Default)]
pub struct ShimmerRequests(pub Vec<(Vec2, f32, f32)>);

fn spawn_shimmers(mut commands: Commands, kit: Option<Res<FxKit>>, mut req: ResMut<ShimmerRequests>, mut n: Local<u32>) {
    let Some(kit) = kit else { return };
    for (at, heading, size) in std::mem::take(&mut req.0) {
        let fwd = Vec2::new(-heading.sin(), heading.cos());
        let side = Vec2::new(fwd.y, -fwd.x);
        let cool = LinearRgba::new(0.75, 0.95, 1.0, 0.0);
        // The sheen: a long bright streak sliding across the hull, front
        // to back, with a softer wide band behind it.
        for (k, (w, life, b)) in [(0.18, 0.32, 3.0), (0.5, 0.38, 1.1)].into_iter().enumerate() {
            spawn_bit(&mut commands, &kit, at + fwd * size * 0.55, -fwd * size * 3.2, BitSpec {
                life, size0: size * w, size1: size * w * 0.8,
                col0: LinearRgba::new(b, b, b * 1.05, 1.0), col1: cool,
                fade_in: 0.15, stretch: 0.0055 + 0.002 * k as f32, damp: 0.0, z: 0.52, ..default()
            });
        }
        let _ = side;
        // Twinkles scattered over the hull, popping in and out.
        for i in 0..14 {
            *n = n.wrapping_add(1);
            let a = hash2(*n as f32, i as f32, 1.7) * std::f32::consts::TAU;
            let r = hash2(i as f32, *n as f32, 5.3).sqrt() * size * 0.55;
            let p = at + Vec2::from_angle(a) * r;
            let s = size * (0.08 + 0.12 * hash2(*n as f32, 2.0, i as f32));
            spawn_bit(&mut commands, &kit, p, Vec2::ZERO, BitSpec {
                life: 0.25 + 0.3 * hash2(i as f32, 9.0, *n as f32), size0: s, size1: s * 0.2,
                col0: LinearRgba::new(2.6, 2.8, 3.0, 1.0), col1: cool, fade_in: 0.35, z: 0.53, ..default()
            });
        }
        // A brief soft glow over the whole hull.
        spawn_bit(&mut commands, &kit, at, Vec2::ZERO, BitSpec {
            life: 0.45, size0: size * 1.3, size1: size * 1.6,
            col0: LinearRgba::new(0.6, 0.85, 1.0, 0.7), col1: LinearRgba::new(0.3, 0.6, 1.0, 0.0),
            fade_in: 0.3, z: 0.47, ..default()
        });
    }
}

/// Plain blast light for big generic explosions, so heavy hits light up
/// nearby hulls too.
pub fn spawn_light(commands: &mut Commands, at: Vec2, color: Vec3, radius: f32, peak: f32) {
    commands.spawn(FxLight { env: Env { peak, rise: 0.02, decay: 0.2 }, age: 0.0, pos: at, color, radius });
}

/// `?aidemo=a+b+c,d+e+f`: start an AI-vs-AI fleet melee straight away
/// (for demo captures). `demohp=N` caps each ship's crew at N.
#[allow(clippy::too_many_arguments)]
fn ai_demo_start(
    mut commands: Commands,
    state: Res<State<crate::AppState>>,
    mut config: ResMut<crate::ship::MatchConfig>,
    mut next: ResMut<NextState<crate::AppState>>,
    mut done: Local<bool>,
) {
    if *done || *state.get() != crate::AppState::MainMenu {
        return;
    }
    *done = true;
    let Some(spec) = crate::physics::url_param("aidemo") else { return };
    let spec = spec.replace("%2C", ",").replace("%2B", "+").replace("%2b", "+").replace("%2c", ",");
    let find = |code: &str| crate::ship::ALL_CLASSES.iter().copied().find(|c| c.code() == code);
    let slots: Vec<crate::ship::SlotConfig> = spec
        .split(',')
        .map(|team| crate::ship::SlotConfig::fleet_ai(team.split(['+', ' ']).filter_map(find).collect()))
        .filter(|s| !s.fleet.is_empty())
        .collect();
    if slots.len() < 2 {
        return;
    }
    *config = crate::ship::MatchConfig { slots, melee: true, boss: false, invuln: false, heist: false };
    commands.insert_resource(crate::netcode::NetRole::Solo);
    commands.insert_resource(crate::netcode::LocalHandle(0));
    next.set(crate::AppState::InMatch);
}

/// `demohp=N` caps every ship's crew; `demotgt=N` caps only slot 2+
/// (the target in a staged duel), so the attacker survives.
fn demo_crew_cap(
    mut caps: Local<Option<(Option<i32>, Option<i32>)>>,
    // Changed, not Added: the ship test tops the target's crew up after spawn.
    mut ships: Query<(&crate::ship::Ship, &mut crate::ship::Crew), Changed<crate::ship::Crew>>,
) {
    let (all, tgt) = *caps.get_or_insert_with(|| {
        let p = |k| crate::physics::url_param(k).and_then(|v| v.parse().ok());
        (p("demohp"), p("demotgt"))
    });
    for (ship, mut crew) in &mut ships {
        let cap = if ship.player_slot >= 1 { tgt.or(all) } else { all };
        if let Some(n) = cap.filter(|n| crew.current > *n) {
            crew.current = n;
        }
    }
}

/// `nohud`: hide every top-level UI node (banners, panels, buttons) for
/// clean captures; effect flashes and the lab label stay.
fn hide_hud(
    mut on: Local<Option<bool>>,
    mut roots: Query<&mut Visibility, (With<Node>, Without<ChildOf>, Without<FxFlash>, Without<FxLabelRoot>)>,
) {
    if !*on.get_or_insert_with(|| crate::physics::url_param("nohud").is_some()) {
        return;
    }
    for mut v in &mut roots {
        if *v != Visibility::Hidden {
            *v = Visibility::Hidden;
        }
    }
}


/// `demozoom=W`: a capture camera that keeps the action big on screen
/// (W world units across). It frames a big blast while it plays, else
/// both ships when they're close, else whichever ship was hit last.
#[allow(clippy::type_complexity)]
fn demo_director(
    time: Res<Time<Real>>,
    windows: Query<&Window>,
    shows: Query<&FxShow>,
    ships: Query<(Entity, &avian2d::prelude::Position, &crate::ship::Crew), With<crate::ship::Ship>>,
    mut cams: Query<(&mut Transform, &mut Projection), With<crate::starfield::PrimaryCamera>>,
    mut width: Local<Option<Option<f32>>>,
    mut hurt: Local<(std::collections::HashMap<Entity, i32>, Option<Entity>)>,
) {
    let Some(w) = *width.get_or_insert_with(|| crate::physics::url_param("demozoom").and_then(|v| v.parse().ok())) else {
        return;
    };
    let Ok((mut tf, mut proj)) = cams.single_mut() else { return };
    let Ok(win) = windows.single() else { return };
    let focus = tf.translation.truncate();
    let (crew_seen, last_hit) = &mut *hurt;
    let mut pos = Vec::new();
    for (e, p, c) in &ships {
        let img = crate::physics::nearest_image(p.0, focus);
        if crew_seen.insert(e, c.current).is_some_and(|old| c.current < old) {
            *last_hit = Some(e);
        }
        pos.push((e, img));
    }
    if pos.is_empty() {
        return;
    }
    let mut span = w;
    let target = if let Some(sh) = shows.iter().filter(|s| s.scale >= 0.5).max_by(|a, b| a.scale.total_cmp(&b.scale)) {
        span = w * (0.8 + sh.scale * 0.6);
        crate::physics::nearest_image(sh.at, focus)
    } else if pos.len() >= 2 && pos[0].1.distance(pos[1].1) < w * 0.75 {
        let (a, b) = (pos[0].1, pos[1].1);
        span = (a.distance(b) * 1.6).max(w * 0.6).min(w);
        (a + b) * 0.5
    } else {
        let pick = last_hit.and_then(|h| pos.iter().find(|(e, _)| *e == h)).unwrap_or(&pos[0]);
        pick.1
    };
    let dt = time.delta_secs().min(0.1);
    let k = 1.0 - (-dt * 3.0).exp();
    let p = focus + (target - focus) * k;
    tf.translation.x = p.x;
    tf.translation.y = p.y;
    if let Projection::Orthographic(o) = &mut *proj {
        let want = span / win.width().max(1.0);
        o.scale += (want - o.scale) * k;
    }
}
