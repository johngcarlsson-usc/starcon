//! Earthling hyper-combo wake: the lightspeed blast leaves the same
//! gaseous blue smoke as the Arilou blade (see `bladefx`), plus a
//! shock-wave ripple that spreads out from its path and makes the
//! background stars wobble like they're seen through water.
//!
//! Both live on one long grid laid along the (locked) blast direction.
//! While the ship blasts, the grid scrolls forward with it in whole
//! cells; when the blast ends it stays put and the ship coasts out of
//! the cloud. Each frame the grid is uploaded to a texture drawn by
//! `assets/shaders/earth_wake.wgsl`.
//!
//! Render-only (Update / PostUpdate, `Time<Real>`), tuned from the FX
//! panel in `bladefx` ("Earthling wake", "Ripple", "Turbulence",
//! "Brightness").

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dPlugin};
use avian2d::prelude::Position;

use crate::bladefx::{fbm, smoothstep, BladeFx};
use crate::starfield::BackgroundStar;
use crate::ultimate::{UltimatePhase, UltimateState, UltimateVariant};
use crate::AppState;

/// Cells along the blast direction.
const NL: usize = 320;
/// Cells across it.
const NW: usize = 88;
/// World units per cell.
const CELL: f32 = 12.0;
/// The ship is kept this far along the grid while it blasts.
const SHIP_U: f32 = NL as f32 * 0.86;
/// Half-width of the smoke the hull lays down, in cells.
const HULL_R: f32 = 2.2;

pub struct WakeFxPlugin;

impl Plugin for WakeFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Wake>()
            .add_plugins(Material2dPlugin::<EarthWakeMaterial>::default())
            .add_systems(OnExit(AppState::InMatch), end_wake)
            .add_systems(Update, drive_wake.run_if(in_state(AppState::InMatch)))
            .add_systems(
                Update,
                ripple_stars
                    .after(crate::starfield::tick_starfield_parallax)
                    .run_if(in_state(AppState::InMatch)),
            )
            .add_systems(
                PostUpdate,
                place_wake
                    .after(crate::starfield::apply_toroidal_render_offset)
                    .before(bevy::transform::TransformSystems::Propagate),
            );
    }
}

// ----------------------------------------------------------------
// Material
// ----------------------------------------------------------------

#[derive(ShaderType, Clone, Copy, Default, Debug)]
pub struct WakeParams {
    /// time, brightness, ripple strength, master alpha
    a: Vec4,
    /// quad size in world units (x along, y across), turbulence,
    /// grid origin distance along the blast
    b: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct EarthWakeMaterial {
    #[uniform(0)]
    p: WakeParams,
    #[texture(1)]
    #[sampler(2)]
    field: Handle<Image>,
}

impl Material2d for EarthWakeMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/earth_wake.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

// ----------------------------------------------------------------
// Grid
// ----------------------------------------------------------------

#[inline]
fn at(u: usize, v: usize) -> usize {
    v * NL + u
}

fn sample(g: &[f32], u: f32, v: f32) -> f32 {
    let u = u.clamp(0.0, (NL - 1) as f32);
    let v = v.clamp(0.0, (NW - 1) as f32);
    let (u0, v0) = (u.floor() as usize, v.floor() as usize);
    let (u1, v1) = ((u0 + 1).min(NL - 1), (v0 + 1).min(NW - 1));
    let (tu, tv) = (u - u0 as f32, v - v0 as f32);
    let a = g[at(u0, v0)] + (g[at(u1, v0)] - g[at(u0, v0)]) * tu;
    let b = g[at(u0, v1)] + (g[at(u1, v1)] - g[at(u0, v1)]) * tu;
    a + (b - a) * tv
}

#[derive(Resource, Default)]
struct Wake {
    entity: Option<Entity>,
    material: Option<Handle<EarthWakeMaterial>>,
    image: Option<Handle<Image>>,
    active: bool,
    was_blasting: bool,
    /// Smoke density.
    d: Vec<f32>,
    tmp: Vec<f32>,
    /// Ripple height field (now / previous step).
    h: Vec<f32>,
    hp: Vec<f32>,
    /// Absorbing border, 1 inside → 0 at the edges.
    mask: Vec<f32>,
    /// Unit blast direction and its left normal.
    dir: Vec2,
    nrm: Vec2,
    /// World position (unwrapped) of grid cell (0, NW/2).
    origin: Vec2,
    /// The ship's unwrapped position and its grid coords last frame.
    ship_v: Vec2,
    last_uv: Option<Vec2>,
    wave_acc: f32,
    clock: f32,
    since_end: f32,
    alpha: f32,
}

impl Wake {
    fn reset_grid(&mut self) {
        for g in [&mut self.d, &mut self.tmp, &mut self.h, &mut self.hp] {
            g.clear();
            g.resize(NL * NW, 0.0);
        }
        if self.mask.len() != NL * NW {
            self.mask = (0..NL * NW)
                .map(|i| {
                    let (u, v) = ((i % NL) as f32 + 0.5, (i / NL) as f32 + 0.5);
                    let a = (v - NW as f32 / 2.0).abs() / (NW as f32 / 2.0);
                    smoothstep(0.0, 0.14, u / NL as f32)
                        * smoothstep(1.0, 0.97, u / NL as f32)
                        * smoothstep(0.97, 0.7, a)
                })
                .collect();
        }
    }

    /// World (unwrapped) → fractional grid coords.
    fn to_uv(&self, p: Vec2) -> Vec2 {
        let r = p - self.origin;
        Vec2::new(r.dot(self.dir) / CELL, r.dot(self.nrm) / CELL + NW as f32 / 2.0)
    }

    /// Centre of the quad, unwrapped world coords.
    fn centre(&self) -> Vec2 {
        self.origin + self.dir * (NL as f32 * CELL * 0.5)
    }

    /// Slide the grid forward by `k` whole cells (content moves back).
    fn scroll(&mut self, k: usize) {
        if k == 0 {
            return;
        }
        for g in [&mut self.d, &mut self.h, &mut self.hp] {
            for v in 0..NW {
                let row = &mut g[v * NL..(v + 1) * NL];
                if k >= NL {
                    row.fill(0.0);
                } else {
                    row.copy_within(k.., 0);
                    row[NL - k..].fill(0.0);
                }
            }
        }
        self.origin += self.dir * (k as f32 * CELL);
        if let Some(uv) = self.last_uv.as_mut() {
            uv.x -= k as f32;
        }
    }

    /// Lay smoke and a ripple impulse along the hull's path a → b.
    fn emit(&mut self, a: Vec2, b: Vec2, strength: f32, t: f32, ripple: f32) {
        let ab = b - a;
        let len2 = ab.length_squared().max(1e-4);
        let r = HULL_R * 3.0;
        let (u0, u1) = ((a.x.min(b.x) - r).floor().max(0.0) as usize, ((a.x.max(b.x) + r).ceil() as usize).min(NL - 1));
        let (v0, v1) = ((a.y.min(b.y) - r).floor().max(0.0) as usize, ((a.y.max(b.y) + r).ceil() as usize).min(NW - 1));
        for v in v0..=v1 {
            for u in u0..=u1 {
                let c = Vec2::new(u as f32 + 0.5, v as f32 + 0.5);
                let h = ((c - a).dot(ab) / len2).clamp(0.0, 1.0);
                let d2 = (c - (a + ab * h)).length_squared();
                let w = (-d2 / (HULL_R * HULL_R)).exp();
                if w < 0.002 {
                    continue;
                }
                let i = at(u, v);
                // Lumpy along the path so it reads as puffs, not a tube.
                let lump = 0.55 + 0.9 * fbm(c.x * 0.09 + t * 0.4, c.y * 0.09, 3);
                self.d[i] = (self.d[i] + w * strength * lump).min(2.0);
                // Wider, softer push for the shock wave.
                let wr = (-d2 / (HULL_R * HULL_R * 4.0)).exp();
                self.h[i] -= wr * strength * ripple * 0.6;
            }
        }
    }

    fn step_smoke(&mut self, dt: f32, t: f32, fx: &BladeFx) {
        // Coarse curl-noise velocity (cells/s) + gentle sideways spread.
        const MU: usize = 41;
        const MV: usize = 13;
        let mut vel = [[0.0f32; 2]; MU * MV];
        for j in 0..MV {
            for i in 0..MU {
                let u = i as f32 / (MU - 1) as f32 * NL as f32;
                let v = j as f32 / (MV - 1) as f32 * NW as f32;
                // World-scaled noise (~1 feature per 300 units).
                let (nx, ny) = (u * CELL / 300.0 + t * 0.15, v * CELL / 300.0 - t * 0.1);
                let e = 0.02;
                let dn = fbm(nx, ny + e, 3) - fbm(nx, ny - e, 3);
                let de = fbm(nx + e, ny, 3) - fbm(nx - e, ny, 3);
                let k = 0.35 * fx.turb * 300.0 / CELL;
                let side = (v - NW as f32 / 2.0) * 0.2;
                vel[j * MU + i] = [dn / (2.0 * e) * k, -de / (2.0 * e) * k + side];
            }
        }
        let decay = (-dt / fx.wake_life.max(0.05)).exp();
        let (gu, gv) = ((MU - 1) as f32 / NL as f32, (MV - 1) as f32 / NW as f32);
        for v in 0..NW {
            for u in 0..NL {
                let i = at(u, v);
                if self.mask[i] <= 0.0 {
                    self.tmp[i] = 0.0;
                    continue;
                }
                let (fu, fv) = (u as f32 * gu, v as f32 * gv);
                let (i0, j0) = ((fu as usize).min(MU - 2), (fv as usize).min(MV - 2));
                let (tu, tv) = (fu - i0 as f32, fv - j0 as f32);
                let lerp2 = |k: usize| {
                    let a = vel[j0 * MU + i0][k] + (vel[j0 * MU + i0 + 1][k] - vel[j0 * MU + i0][k]) * tu;
                    let b = vel[(j0 + 1) * MU + i0][k]
                        + (vel[(j0 + 1) * MU + i0 + 1][k] - vel[(j0 + 1) * MU + i0][k]) * tu;
                    a + (b - a) * tv
                };
                let (qu, qv) = (u as f32 - lerp2(0) * dt, v as f32 - lerp2(1) * dt);
                let s = sample(&self.d, qu, qv) * 0.6
                    + (sample(&self.d, qu + 1.0, qv)
                        + sample(&self.d, qu - 1.0, qv)
                        + sample(&self.d, qu, qv + 1.0)
                        + sample(&self.d, qu, qv - 1.0))
                        * 0.1;
                self.tmp[i] = s * decay * self.mask[i];
            }
        }
        std::mem::swap(&mut self.d, &mut self.tmp);
    }

    /// One step of the damped wave equation (fixed rate, see caller).
    fn step_wave(&mut self) {
        const C2: f32 = 0.42;
        const DAMP: f32 = 0.985;
        for v in 1..NW - 1 {
            for u in 1..NL - 1 {
                let i = at(u, v);
                let lap = self.h[i - 1] + self.h[i + 1] + self.h[i - NL] + self.h[i + NL] - 4.0 * self.h[i];
                self.tmp[i] = (2.0 * self.h[i] - self.hp[i] + C2 * lap) * DAMP * self.mask[i];
            }
        }
        for v in 0..NW {
            self.tmp[at(0, v)] = 0.0;
            self.tmp[at(NL - 1, v)] = 0.0;
        }
        for u in 0..NL {
            self.tmp[at(u, 0)] = 0.0;
            self.tmp[at(u, NW - 1)] = 0.0;
        }
        // hp ← h, h ← new.
        std::mem::swap(&mut self.hp, &mut self.h);
        std::mem::swap(&mut self.h, &mut self.tmp);
    }

    /// Ripple slope at grid coords (cells of height per cell).
    fn slope(&self, uv: Vec2) -> Vec2 {
        Vec2::new(
            sample(&self.h, uv.x + 1.0, uv.y) - sample(&self.h, uv.x - 1.0, uv.y),
            sample(&self.h, uv.x, uv.y + 1.0) - sample(&self.h, uv.x, uv.y - 1.0),
        ) * 0.5
    }

    fn write_image(&self, bytes: &mut [u8]) {
        for v in 0..NW {
            let row = NW - 1 - v;
            for u in 0..NL {
                let i = at(u, v);
                let dens = (self.d[i] * 0.5).clamp(0.0, 1.0).sqrt();
                // Light the ripple from the upper left: crests catch it.
                let (gx, gy) = if u > 0 && u < NL - 1 && v > 0 && v < NW - 1 {
                    (self.h[i + 1] - self.h[i - 1], self.h[i + NL] - self.h[i - NL])
                } else {
                    (0.0, 0.0)
                };
                let lit = (0.5 + (gx * 0.7 + gy * 0.7) * 2.5).clamp(0.0, 1.0);
                let o = (row * NL + u) * 4;
                bytes[o] = (dens * 255.0) as u8;
                bytes[o + 1] = (lit * 255.0) as u8;
                bytes[o + 2] = 0;
                bytes[o + 3] = 255;
            }
        }
    }
}

// ----------------------------------------------------------------
// Systems
// ----------------------------------------------------------------

#[derive(Component)]
struct WakeQuad;

fn end_wake(mut commands: Commands, mut w: ResMut<Wake>) {
    retire(&mut commands, &mut w);
}

fn retire(commands: &mut Commands, w: &mut Wake) {
    if let Some(e) = w.entity.take() {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }
    w.active = false;
    w.was_blasting = false;
}

#[allow(clippy::too_many_arguments)]
fn drive_wake(
    mut commands: Commands,
    time: Res<Time<Real>>,
    fx: Res<BladeFx>,
    ult: Res<UltimateState>,
    ships: Query<&Position>,
    mut w: ResMut<Wake>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<EarthWakeMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let dt = time.delta_secs().clamp(0.001, 0.05);
    w.clock += dt;
    let ship = ult.player_entity.and_then(|e| ships.get(e).ok()).map(|p| p.0);
    let blasting = ult.variant == UltimateVariant::Earthling
        && ult.phase == UltimatePhase::EarthlingBlasting
        && ship.is_some();

    // Start a fresh wake when the blast begins (its direction is
    // locked on the first sim tick of the phase).
    if blasting && !w.was_blasting {
        if let (Some(p), Some(dir)) = (ship, ult.blast_dir) {
            retire(&mut commands, &mut w);
            w.reset_grid();
            w.dir = dir.normalize_or(Vec2::Y);
            w.nrm = Vec2::new(-w.dir.y, w.dir.x);
            w.ship_v = p;
            w.origin = p - w.dir * (SHIP_U * CELL);
            w.last_uv = None;
            w.since_end = 0.0;
            w.wave_acc = 0.0;
            w.alpha = 0.0;
            w.active = true;
            let image = w.image.get_or_insert_with(|| {
                let mut img = Image::new_fill(
                    Extent3d { width: NL as u32, height: NW as u32, depth_or_array_layers: 1 },
                    TextureDimension::D2,
                    &[0, 128, 0, 255],
                    TextureFormat::Rgba8Unorm,
                    RenderAssetUsages::default(),
                );
                img.sampler = ImageSampler::linear();
                images.add(img)
            });
            let image = image.clone();
            let mat = mats.add(EarthWakeMaterial { p: WakeParams::default(), field: image });
            let size = Vec2::new(NL as f32 * CELL, NW as f32 * CELL);
            let e = commands
                .spawn((
                    WakeQuad,
                    Mesh2d(meshes.add(Rectangle::new(size.x, size.y))),
                    MeshMaterial2d(mat.clone()),
                    Transform::from_translation(w.centre().extend(0.28))
                        .with_rotation(Quat::from_rotation_z(w.dir.y.atan2(w.dir.x))),
                ))
                .id();
            w.entity = Some(e);
            w.material = Some(mat);
        } else {
            // Direction not locked yet; try again next frame.
            return;
        }
    }
    w.was_blasting = blasting;
    if !w.active {
        return;
    }

    // Track the ship unwrapped (positions wrap round the torus).
    if let Some(p) = ship {
        w.ship_v = crate::physics::nearest_image(p, w.ship_v);
    }
    if blasting {
        w.alpha = (w.alpha + dt * 8.0).min(1.0);
        // Keep the ship near the front of the grid.
        let uv = w.to_uv(w.ship_v);
        if uv.x > SHIP_U {
            let k = (uv.x - SHIP_U).ceil() as usize;
            w.scroll(k);
        }
        let uv = w.to_uv(w.ship_v);
        let from = w.last_uv.unwrap_or(uv - Vec2::X * 0.5);
        let t = w.clock;
        let ripple = fx.ripple;
        w.emit(from, uv, 0.9, t, ripple);
        w.last_uv = Some(uv);
    } else {
        w.since_end += dt;
        w.last_uv = None;
    }

    let fxv = *fx;
    let t = w.clock;
    w.step_smoke(dt, t, &fxv);
    // Waves at a fixed 90 Hz so their speed doesn't depend on fps.
    w.wave_acc += dt;
    let mut n = 0;
    while w.wave_acc >= 1.0 / 90.0 && n < 6 {
        w.wave_acc -= 1.0 / 90.0;
        w.step_wave();
        n += 1;
    }
    if n == 6 {
        w.wave_acc = 0.0;
    }

    if let Some(h) = w.image.clone() {
        if let Some(img) = images.get_mut(&h) {
            if let Some(data) = img.data.as_mut() {
                w.write_image(data);
            }
        }
    }
    if let Some(h) = w.material.clone() {
        if let Some(m) = mats.get_mut(&h) {
            m.p = WakeParams {
                a: Vec4::new(w.clock % 1000.0, fx.bright, fx.ripple, w.alpha),
                b: Vec4::new(NL as f32 * CELL, NW as f32 * CELL, fx.turb, w.origin.dot(w.dir) % 6100.0),
            };
        }
    }

    if !blasting && w.since_end > fx.wake_life * 5.0 + 2.0 {
        retire(&mut commands, &mut w);
    }
}

/// Draw the quad at the copy of the torus nearest the camera.
fn place_wake(
    w: Res<Wake>,
    cam: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<WakeQuad>)>,
    mut q: Query<&mut Transform, With<WakeQuad>>,
) {
    let Ok(cam) = cam.single() else { return };
    let c = crate::physics::nearest_image(w.centre(), cam.translation.truncate());
    for mut xf in &mut q {
        xf.translation.x = c.x;
        xf.translation.y = c.y;
    }
}

/// Push background stars along the ripple's slope, like looking at
/// them through disturbed water.
fn ripple_stars(
    w: Res<Wake>,
    fx: Res<BladeFx>,
    mut stars: Query<&mut Transform, With<BackgroundStar>>,
) {
    if !w.active || fx.ripple <= 0.0 {
        return;
    }
    let centre = w.centre();
    let half = Vec2::new(NL as f32, NW as f32) * CELL * 0.5;
    for mut xf in &mut stars {
        let p = xf.translation.truncate();
        let c = crate::physics::nearest_image(centre, p);
        let r = p - c;
        let local = Vec2::new(r.dot(w.dir), r.dot(w.nrm));
        if local.x.abs() >= half.x || local.y.abs() >= half.y {
            continue;
        }
        let uv = Vec2::new(local.x / CELL + NL as f32 / 2.0, local.y / CELL + NW as f32 / 2.0);
        let s = w.slope(uv);
        let push = (w.dir * s.x + w.nrm * s.y) * 140.0 * w.alpha.max(0.3);
        xf.translation.x += push.x;
        xf.translation.y += push.y;
    }
}
