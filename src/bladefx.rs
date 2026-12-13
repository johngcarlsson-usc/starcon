//! Arilou hyper-blade light trail, with an in-match tuning panel ("FX"
//! button or F2) for comparing looks:
//!
//! - **Classic**: the original smeared copies of the blade mesh
//!   (spawned by `ultimate::tick_ultimate_beams`).
//! - **A · Smoke**: light painted into a CPU density grid that is
//!   pushed along curl noise, blurred and dimmed every frame.
//! - **B · Fluid**: a small CPU fluid simulation (stable fluids); the
//!   blade stirs the "air" and the glow rides the eddies.
//! - **C · Noise**: no memory; a shader works out how long ago the
//!   blade passed each point and dissolves that into wisps.
//!
//! Everything here is render-only (Update, plain entities, `Time<Real>`).
//! Ultimates are disabled online, and the only things the panel changes
//! in the cinematic (spin speed, whether the classic smear spawns) are
//! local-only too.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dPlugin};
use avian2d::prelude::{Position, Rotation};

use crate::ship::Ship;
use crate::ultimate::{UltimatePhase, UltimateState, UltimateVariant};
use crate::AppState;

// ----------------------------------------------------------------
// Settings
// ----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BladeStyle {
    Classic,
    Smoke,
    Fluid,
    Noise,
}

impl BladeStyle {
    const ALL: [BladeStyle; 4] = [Self::Classic, Self::Smoke, Self::Fluid, Self::Noise];
    fn name(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Smoke => "A · Smoke",
            Self::Fluid => "B · Fluid",
            Self::Noise => "C · Noise",
        }
    }
    fn code(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Param {
    Spin,
    Life,
    Turb,
    Bright,
    Streaks,
}

impl Param {
    const ALL: [Param; 5] = [Self::Spin, Self::Life, Self::Turb, Self::Bright, Self::Streaks];
    /// (label, min, max, step)
    fn spec(self) -> (&'static str, f32, f32, f32) {
        match self {
            Self::Spin => ("Spin", 4.0, 30.0, 1.0),
            Self::Life => ("Trail life", 0.2, 4.0, 0.1),
            Self::Turb => ("Turbulence", 0.0, 3.0, 0.1),
            Self::Bright => ("Brightness", 0.2, 3.0, 0.1),
            Self::Streaks => ("Streaks", 0.0, 1.0, 0.1),
        }
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct BladeFx {
    pub style: BladeStyle,
    pub spin: f32,
    pub life: f32,
    pub turb: f32,
    pub bright: f32,
    pub streaks: f32,
}

impl Default for BladeFx {
    fn default() -> Self {
        Self { style: BladeStyle::Smoke, spin: 14.0, life: 1.0, turb: 1.0, bright: 1.0, streaks: 0.6 }
    }
}

impl BladeFx {
    fn get(&self, p: Param) -> f32 {
        match p {
            Param::Spin => self.spin,
            Param::Life => self.life,
            Param::Turb => self.turb,
            Param::Bright => self.bright,
            Param::Streaks => self.streaks,
        }
    }
    fn set(&mut self, p: Param, v: f32) {
        let (_, lo, hi, step) = p.spec();
        let v = ((v / step).round() * step).clamp(lo, hi);
        match p {
            Param::Spin => self.spin = v,
            Param::Life => self.life = v,
            Param::Turb => self.turb = v,
            Param::Bright => self.bright = v,
            Param::Streaks => self.streaks = v,
        }
    }
    fn encode(&self) -> String {
        format!(
            "{},{},{},{},{},{}",
            self.style.code(),
            self.spin,
            self.life,
            self.turb,
            self.bright,
            self.streaks
        )
    }
    fn decode(s: &str) -> Option<Self> {
        let s = s.replace("%2C", ",").replace("%2c", ",");
        let v: Vec<f32> = s.split(',').filter_map(|x| x.parse().ok()).collect();
        if v.len() != 6 {
            return None;
        }
        let mut fx = Self {
            style: *BladeStyle::ALL.get(v[0] as usize)?,
            ..default()
        };
        for (p, val) in Param::ALL.iter().zip(&v[1..]) {
            fx.set(*p, *val);
        }
        Some(fx)
    }
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
const PREF_KEY: &str = "starcon.bladefx";

#[cfg(target_arch = "wasm32")]
fn load_pref() -> Option<String> {
    web_sys::window()?.local_storage().ok().flatten()?.get_item(PREF_KEY).ok().flatten()
}
#[cfg(target_arch = "wasm32")]
fn save_pref(v: &str) {
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.set_item(PREF_KEY, v);
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn load_pref() -> Option<String> {
    std::env::var("STARCON_BLADEFX").ok()
}
#[cfg(not(target_arch = "wasm32"))]
fn save_pref(_v: &str) {}

// Cheap global reads for the cinematic code in ultimate.rs.
static SPIN_BITS: AtomicU32 = AtomicU32::new(0x4160_0000); // 14.0
static CLASSIC: AtomicBool = AtomicBool::new(false);
static TEST_ULT: AtomicBool = AtomicBool::new(false);

/// Arilou blade spin speed (rad/s) chosen in the FX panel.
pub fn spin() -> f32 {
    f32::from_bits(SPIN_BITS.load(Ordering::Relaxed))
}
/// Whether the classic mesh-smear trail should be spawned.
pub fn classic_trail() -> bool {
    CLASSIC.load(Ordering::Relaxed)
}
/// One-shot "fire the ultimate for slot 0" request from the panel.
pub fn take_test_request() -> bool {
    TEST_ULT.swap(false, Ordering::Relaxed)
}

fn publish(fx: &BladeFx) {
    SPIN_BITS.store(fx.spin.to_bits(), Ordering::Relaxed);
    CLASSIC.store(fx.style == BladeStyle::Classic, Ordering::Relaxed);
}

// ----------------------------------------------------------------
// Plugin
// ----------------------------------------------------------------

pub struct BladeFxPlugin;

impl Plugin for BladeFxPlugin {
    fn build(&self, app: &mut App) {
        // `?bladefx=style,spin,life,turb,bright,streaks` overrides the saved
        // choice (handy for screenshots / sharing a look).
        let fx = crate::physics::url_param("bladefx")
            .and_then(|s| BladeFx::decode(&s))
            .or_else(|| load_pref().and_then(|s| BladeFx::decode(&s)))
            .unwrap_or_default();
        publish(&fx);
        app.insert_resource(fx)
            .init_resource::<FxPanelOpen>()
            .init_resource::<TrailState>()
            .add_plugins(Material2dPlugin::<BladeTrailMaterial>::default())
            .add_systems(OnEnter(AppState::InMatch), spawn_fx_ui)
            .add_systems(OnExit(AppState::InMatch), (despawn_fx_ui, end_trail))
            .add_systems(
                Update,
                (
                    toggle_fx_key,
                    handle_fx_buttons,
                    apply_fx_visibility,
                    update_fx_labels,
                    persist_fx,
                    drive_trail,
                )
                    .run_if(in_state(AppState::InMatch)),
            );
    }
}

// ----------------------------------------------------------------
// Trail material
// ----------------------------------------------------------------

#[derive(ShaderType, Clone, Copy, Default, Debug)]
pub struct TrailParams {
    a: Vec4,
    b: Vec4,
    c: Vec4,
    d: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct BladeTrailMaterial {
    #[uniform(0)]
    p: TrailParams,
    #[texture(1)]
    #[sampler(2)]
    field: Handle<Image>,
}

impl Material2d for BladeTrailMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/blade_trail.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

// ----------------------------------------------------------------
// CPU field (styles A and B)
// ----------------------------------------------------------------

/// Grid cells per side.
const N: usize = 192;
/// Blade length (matches ultimate.rs HYPER_BEAM_LEN).
const BLADE_LEN: f32 = 380.0;
/// Half the side of the trail quad, world units.
const HALF: f32 = BLADE_LEN * 1.45;

fn hash(ix: i32, iy: i32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(374_761_393) ^ (iy as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0x00ff_ffff) as f32 / 16_777_216.0
}

fn noise(x: f32, y: f32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i32, fy as i32);
    let (tx, ty) = (x - fx, y - fy);
    let (ux, uy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let a = hash(ix, iy) + (hash(ix + 1, iy) - hash(ix, iy)) * ux;
    let b = hash(ix, iy + 1) + (hash(ix + 1, iy + 1) - hash(ix, iy + 1)) * ux;
    a + (b - a) * uy
}

fn fbm(mut x: f32, mut y: f32, oct: u32) -> f32 {
    let (mut v, mut a) = (0.0, 0.5);
    for _ in 0..oct {
        v += a * noise(x, y);
        x = x * 2.03 + 1.7;
        y = y * 2.03 + 9.2;
        a *= 0.5;
    }
    v
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn streak(r_norm: f32, t: f32, amount: f32) -> f32 {
    let s = smoothstep(0.38, 0.78, fbm(r_norm * 20.0, t * 0.25, 4)) + 0.12;
    0.55 + (s - 0.55) * amount
}

/// Bilinear sample of a cell-centred grid at fractional cell coords.
fn sample(g: &[f32], x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (N - 1) as f32);
    let y = y.clamp(0.0, (N - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(N - 1), (y0 + 1).min(N - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    let a = g[y0 * N + x0] + (g[y0 * N + x1] - g[y0 * N + x0]) * tx;
    let b = g[y1 * N + x0] + (g[y1 * N + x1] - g[y1 * N + x0]) * tx;
    a + (b - a) * ty
}

#[inline]
fn at(x: usize, y: usize) -> usize {
    y * N + x
}

/// Blade geometry for one frame, in cell units relative to the grid.
struct Sweep {
    /// Blade origin, fractional cell coords.
    ox: f32,
    oy: f32,
    th0: f32,
    th1: f32,
    sgn: f32,
    spin: f32,
    len: f32,
    strength: f32,
}

impl Sweep {
    /// Coverage 0..1 of cell centre (x, y): the arc swept since last
    /// frame (fading behind the blade like motion blur) plus a soft
    /// line on the current blade.
    fn weight(&self, x: f32, y: f32) -> f32 {
        let (dx, dy) = (x - self.ox, y - self.oy);
        let r = (dx * dx + dy * dy).sqrt();
        if r > self.len + 3.0 || r < 3.0 {
            return 0.0;
        }
        let a = dy.atan2(dx);
        let span = (self.th1 - self.th0).abs();
        let back = (self.sgn * (self.th1 - a)).rem_euclid(std::f32::consts::TAU);
        let mut w = 0.0;
        if back <= span && r <= self.len {
            w = (-(back / self.spin.max(0.5)) / 0.03).exp();
        }
        // Distance to the current blade segment.
        let (bx, by) = (self.th1.cos() * self.len, self.th1.sin() * self.len);
        let h = ((dx * bx + dy * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
        let (ex, ey) = (dx - bx * h, dy - by * h);
        let d2 = ex * ex + ey * ey;
        w.max((-d2 / 1.6).exp()) * self.strength
    }

    fn cells(&self) -> (usize, usize, usize, usize) {
        let r = self.len + 4.0;
        let lo = |c: f32| (c - r).floor().max(0.0) as usize;
        let hi = |c: f32| ((c + r).ceil() as usize).min(N - 1);
        (lo(self.ox), hi(self.ox), lo(self.oy), hi(self.oy))
    }
}

#[derive(Default)]
struct Field {
    d: Vec<f32>,
    tmp: Vec<f32>,
    u: Vec<f32>,
    v: Vec<f32>,
    u2: Vec<f32>,
    v2: Vec<f32>,
    p: Vec<f32>,
    div: Vec<f32>,
    curl: Vec<f32>,
}

impl Field {
    fn reset(&mut self) {
        for g in [
            &mut self.d, &mut self.tmp, &mut self.u, &mut self.v, &mut self.u2, &mut self.v2,
            &mut self.p, &mut self.div, &mut self.curl,
        ] {
            g.clear();
            g.resize(N * N, 0.0);
        }
    }

    fn inject(&mut self, sw: &Sweep, t: f32, fx: &BladeFx, amount: f32, stir: bool) {
        let (x0, x1, y0, y1) = sw.cells();
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                let w = sw.weight(cx, cy);
                if w <= 0.001 {
                    continue;
                }
                let (dx, dy) = (cx - sw.ox, cy - sw.oy);
                let r = (dx * dx + dy * dy).sqrt();
                let i = at(x, y);
                self.d[i] = (self.d[i] + w * amount * streak(r / (N as f32 / 2.0), t, fx.streaks)).min(2.0);
                if stir && r > 0.5 {
                    // Tangential push along the swing, ~1/3 of tip speed.
                    let k = sw.sgn * sw.spin * 0.32 * w;
                    self.u[i] += -dy * k;
                    self.v[i] += dx * k;
                }
            }
        }
    }

    /// Style A: advect along curl noise + swirl, blur, fade.
    fn step_smoke(&mut self, dt: f32, t: f32, fx: &BladeFx, ox: f32, oy: f32) {
        // Coarse curl-noise velocity grid (cells/s), bilinearly sampled.
        const M: usize = 33;
        let mut vel = [[0.0f32; 2]; M * M];
        let half = N as f32 / 2.0;
        for j in 0..M {
            for i in 0..M {
                // Normalised position, -1..1 across the grid.
                let px = i as f32 / (M - 1) as f32 * 2.0 - 1.0;
                let py = j as f32 / (M - 1) as f32 * 2.0 - 1.0;
                let (nx, ny) = (px * 1.6 + t * 0.15, py * 1.6 + t * 0.15);
                let e = 0.02;
                let dn = fbm(nx, ny + e, 3) - fbm(nx, ny - e, 3);
                let de = fbm(nx + e, ny, 3) - fbm(nx - e, ny, 3);
                let (mut vx, mut vy) = (dn / (2.0 * e), -de / (2.0 * e));
                vx *= 0.22 * fx.turb;
                vy *= 0.22 * fx.turb;
                // Swirl along the spin + gentle outward drift (relative
                // to the blade origin).
                let (rx, ry) = (px - (ox / half - 1.0), py - (oy / half - 1.0));
                let r = (rx * rx + ry * ry).sqrt().max(0.05);
                let sw = fx.spin * 0.02 * (-r * 1.5).exp();
                vx += -ry / r * sw * 1.0f32.copysign(fx.spin) + rx * 0.08;
                vy += rx / r * sw * 1.0f32.copysign(fx.spin) + ry * 0.08;
                vel[j * M + i] = [vx * half, vy * half];
            }
        }
        let decay = (-dt / fx.life.max(0.05)).exp();
        let g = (M - 1) as f32 / (N - 1) as f32;
        for y in 0..N {
            for x in 0..N {
                let (gx, gy) = (x as f32 * g, y as f32 * g);
                let (i0, j0) = ((gx as usize).min(M - 2), (gy as usize).min(M - 2));
                let (tx, ty) = (gx - i0 as f32, gy - j0 as f32);
                let lerp2 = |k: usize| {
                    let a = vel[j0 * M + i0][k] + (vel[j0 * M + i0 + 1][k] - vel[j0 * M + i0][k]) * tx;
                    let b = vel[(j0 + 1) * M + i0][k]
                        + (vel[(j0 + 1) * M + i0 + 1][k] - vel[(j0 + 1) * M + i0][k]) * tx;
                    a + (b - a) * ty
                };
                let (qx, qy) = (x as f32 - lerp2(0) * dt, y as f32 - lerp2(1) * dt);
                let s = sample(&self.d, qx, qy) * 0.6
                    + (sample(&self.d, qx + 1.0, qy)
                        + sample(&self.d, qx - 1.0, qy)
                        + sample(&self.d, qx, qy + 1.0)
                        + sample(&self.d, qx, qy - 1.0))
                        * 0.1;
                self.tmp[at(x, y)] = s * decay;
            }
        }
        std::mem::swap(&mut self.d, &mut self.tmp);
    }

    /// Style B: stable-fluids step (vorticity, projection, advection).
    fn step_fluid(&mut self, dt: f32, fx: &BladeFx) {
        let idx = |x: i32, y: i32| at(x.clamp(0, N as i32 - 1) as usize, y.clamp(0, N as i32 - 1) as usize);
        // Vorticity confinement.
        for y in 0..N as i32 {
            for x in 0..N as i32 {
                self.curl[idx(x, y)] = 0.5
                    * (self.v[idx(x + 1, y)] - self.v[idx(x - 1, y)] - self.u[idx(x, y + 1)]
                        + self.u[idx(x, y - 1)]);
            }
        }
        let k = 8.0 + fx.turb * 14.0;
        for y in 0..N as i32 {
            for x in 0..N as i32 {
                let c = self.curl[idx(x, y)];
                let mut fx_ = self.curl[idx(x, y + 1)].abs() - self.curl[idx(x, y - 1)].abs();
                let mut fy_ = self.curl[idx(x + 1, y)].abs() - self.curl[idx(x - 1, y)].abs();
                let l = (fx_ * fx_ + fy_ * fy_).sqrt() + 1e-4;
                fx_ = fx_ / l * k * c;
                fy_ = -fy_ / l * k * c;
                let i = idx(x, y);
                self.u[i] = (self.u[i] + fx_ * dt).clamp(-1000.0, 1000.0);
                self.v[i] = (self.v[i] + fy_ * dt).clamp(-1000.0, 1000.0);
            }
        }
        // Projection.
        for y in 0..N as i32 {
            for x in 0..N as i32 {
                self.div[idx(x, y)] = 0.5
                    * (self.u[idx(x + 1, y)] - self.u[idx(x - 1, y)] + self.v[idx(x, y + 1)]
                        - self.v[idx(x, y - 1)]);
            }
        }
        for p in self.p.iter_mut() {
            *p *= 0.8;
        }
        for _ in 0..20 {
            for y in 0..N as i32 {
                for x in 0..N as i32 {
                    self.tmp[idx(x, y)] = (self.p[idx(x - 1, y)]
                        + self.p[idx(x + 1, y)]
                        + self.p[idx(x, y - 1)]
                        + self.p[idx(x, y + 1)]
                        - self.div[idx(x, y)])
                        * 0.25;
                }
            }
            std::mem::swap(&mut self.p, &mut self.tmp);
        }
        for y in 0..N as i32 {
            for x in 0..N as i32 {
                let i = idx(x, y);
                self.u[i] -= self.p[idx(x + 1, y)] - self.p[idx(x - 1, y)];
                self.v[i] -= self.p[idx(x, y + 1)] - self.p[idx(x, y - 1)];
            }
        }
        // Advect velocity, then dye.
        let vd = 1.0 / (1.0 + 0.6 * dt);
        let dd = 1.0 / (1.0 + dt / fx.life.max(0.05));
        for y in 0..N {
            for x in 0..N {
                let i = at(x, y);
                let (qx, qy) = (x as f32 - self.u[i] * dt, y as f32 - self.v[i] * dt);
                self.u2[i] = sample(&self.u, qx, qy) * vd;
                self.v2[i] = sample(&self.v, qx, qy) * vd;
                self.tmp[i] = sample(&self.d, qx, qy) * dd;
            }
        }
        std::mem::swap(&mut self.u, &mut self.u2);
        std::mem::swap(&mut self.v, &mut self.v2);
        std::mem::swap(&mut self.d, &mut self.tmp);
    }

    fn write_image(&self, bytes: &mut [u8]) {
        // Image row 0 is the top; grid row 0 is the bottom.
        for y in 0..N {
            let row = N - 1 - y;
            for x in 0..N {
                let v = (self.d[at(x, y)] * 0.5).clamp(0.0, 1.0);
                let o = (row * N + x) * 4;
                bytes[o] = (v * 255.0) as u8;
                bytes[o + 1] = 0;
                bytes[o + 2] = 0;
                bytes[o + 3] = 255;
            }
        }
    }
}

// ----------------------------------------------------------------
// Trail driver
// ----------------------------------------------------------------

#[derive(Component)]
struct TrailQuad;

#[derive(Resource, Default)]
struct TrailState {
    entity: Option<Entity>,
    material: Option<Handle<BladeTrailMaterial>>,
    image: Option<Handle<Image>>,
    style: Option<BladeStyle>,
    field: Field,
    anchor: Vec2,
    /// Unwrapped blade angle (rad).
    theta: f32,
    last_raw: Option<f32>,
    spin_est: f32,
    active_s: f32,
    since_end: f32,
    theta_start: f32,
    clock: f32,
    was_live: bool,
}

fn end_trail(mut commands: Commands, mut st: ResMut<TrailState>) {
    retire(&mut commands, &mut st);
}

fn retire(commands: &mut Commands, st: &mut TrailState) {
    if let Some(e) = st.entity.take() {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }
    st.style = None;
    st.was_live = false;
}

fn phase_alpha(state: &UltimateState) -> f32 {
    let p = (state.phase_timer_s / 1.6).clamp(0.0, 1.0);
    if p < 0.08 {
        p / 0.08
    } else if p > 0.85 {
        ((1.0 - p) / 0.15).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

#[allow(clippy::too_many_arguments)]
fn drive_trail(
    mut commands: Commands,
    time: Res<Time<Real>>,
    fx: Res<BladeFx>,
    ult: Res<UltimateState>,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    mut st: ResMut<TrailState>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<BladeTrailMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let dt = time.delta_secs().clamp(0.001, 0.05);
    st.clock += dt;
    let owner = ult.player_entity.and_then(|e| ships.get(e).ok());
    let live = ult.phase == UltimatePhase::ArilouUnleashing
        && ult.variant == UltimateVariant::Arilou
        && owner.is_some();

    // Start a fresh trail at the beginning of each combo.
    if live && !st.was_live {
        retire(&mut commands, &mut st);
        if fx.style != BladeStyle::Classic {
            let (pos, _) = owner.unwrap();
            st.anchor = pos.0;
            st.field.reset();
            st.theta = 0.0;
            st.last_raw = None;
            st.spin_est = fx.spin;
            st.active_s = 0.0;
            st.since_end = 0.0;
            st.style = Some(fx.style);
            let image = st.image.get_or_insert_with(|| {
                let mut img = Image::new_fill(
                    Extent3d { width: N as u32, height: N as u32, depth_or_array_layers: 1 },
                    TextureDimension::D2,
                    &[0, 0, 0, 255],
                    TextureFormat::Rgba8Unorm,
                    RenderAssetUsages::default(),
                );
                img.sampler = ImageSampler::linear();
                images.add(img)
            });
            let image = image.clone();
            let mat = mats.add(BladeTrailMaterial { p: TrailParams::default(), field: image });
            let e = commands
                .spawn((
                    TrailQuad,
                    Mesh2d(meshes.add(Rectangle::new(HALF * 2.0, HALF * 2.0))),
                    MeshMaterial2d(mat.clone()),
                    Transform::from_translation(st.anchor.extend(0.29)),
                ))
                .id();
            st.entity = Some(e);
            st.material = Some(mat);
        }
    }
    st.was_live = live;
    let Some(style) = st.style else { return };

    // Blade pose.
    let mut on = 0.0;
    let mut origin = st.anchor;
    let th0 = st.theta;
    if let Some((pos, rot)) = owner {
        origin = pos.0;
        if live {
            let raw = rot.cos.atan2(-rot.sin);
            // The blade turns at the panel's spin speed (the cinematic
            // forces it), so predict from that and snap to the nearest
            // turn of the measured angle. Measuring frame-to-frame alone
            // aliases when frames are slow (> half a turn per frame).
            st.spin_est = fx.spin;
            if st.last_raw.is_some() {
                let predicted = st.theta + fx.spin * dt;
                let k = ((predicted - raw) / std::f32::consts::TAU).round();
                st.theta = raw + k * std::f32::consts::TAU;
            } else {
                st.theta = raw;
                st.theta_start = raw;
            }
            st.last_raw = Some(raw);
            on = phase_alpha(&ult);
        }
    }
    if live {
        st.active_s += dt;
    } else {
        st.since_end += dt;
    }
    let th1 = st.theta;
    let th0 = if st.last_raw.is_some() && live { th0 } else { th1 };

    // CPU field styles.
    if matches!(style, BladeStyle::Smoke | BladeStyle::Fluid) {
        let cell = HALF * 2.0 / N as f32;
        let rel = (origin - st.anchor) / cell + Vec2::splat(N as f32 / 2.0);
        // Sub-step so a slow frame still paints a smooth arc instead of
        // one big wedge.
        let sweep = (th1 - th0).clamp(-std::f32::consts::TAU, std::f32::consts::TAU);
        let max_steps = if style == BladeStyle::Smoke { 8 } else { 4 };
        let steps = ((sweep.abs() / 0.15).ceil() as usize).clamp(1, max_steps);
        let sdt = dt / steps as f32;
        let fxv = *fx;
        let t0 = st.clock - dt;
        let field = &mut st.field;
        for k in 0..steps {
            let a = th1 - sweep * (1.0 - k as f32 / steps as f32);
            let b = th1 - sweep * (1.0 - (k + 1) as f32 / steps as f32);
            let sw = Sweep {
                ox: rel.x,
                oy: rel.y,
                th0: a,
                th1: b,
                sgn: 1.0,
                spin: fx.spin,
                len: BLADE_LEN / cell,
                strength: on,
            };
            let t = t0 + sdt * (k + 1) as f32;
            if style == BladeStyle::Smoke {
                if on > 0.0 {
                    field.inject(&sw, t, &fxv, 0.5, false);
                }
                field.step_smoke(sdt, t, &fxv, sw.ox, sw.oy);
            } else {
                if on > 0.0 {
                    field.inject(&sw, t, &fxv, 0.45, true);
                }
                field.step_fluid(sdt, &fxv);
            }
        }
        if let Some(h) = st.image.clone() {
            if let Some(img) = images.get_mut(&h) {
                if let Some(data) = img.data.as_mut() {
                    st.field.write_image(data);
                }
            }
        }
    }

    // Shader parameters.
    if let Some(h) = st.material.clone() {
        if let Some(m) = mats.get_mut(&h) {
            let off = (origin - st.anchor) / HALF;
            let style_code = match style {
                BladeStyle::Smoke => 1.0,
                BladeStyle::Fluid => 2.0,
                _ => 3.0,
            };
            m.p = TrailParams {
                // Style C assumes a steady spin; use the average the blade
                // actually achieved so frame drops can't desync it.
                a: Vec4::new(
                    th1,
                    if st.active_s > 0.2 { ((th1 - st.theta_start) / st.active_s).abs().max(1.0) } else { fx.spin },
                    st.active_s,
                    st.since_end,
                ),
                b: Vec4::new(on, BLADE_LEN / HALF, fx.life, fx.turb),
                c: Vec4::new(st.clock % 1000.0, style_code, 0.0, fx.bright),
                d: Vec4::new(if st.spin_est < 0.0 { -1.0 } else { 1.0 }, off.x, off.y, fx.streaks),
            };
        }
    }

    // Retire once it has faded out.
    if !live && st.since_end > fx.life * 4.0 + 1.0 {
        retire(&mut commands, &mut st);
    }
}

// ----------------------------------------------------------------
// Tuning panel
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct FxPanelOpen(bool);

#[derive(Component)]
struct FxUiRoot;

#[derive(Component)]
struct FxPanel;

#[derive(Component, Clone, Copy, PartialEq)]
enum FxButton {
    Toggle,
    PrevStyle,
    NextStyle,
    Dec(Param),
    Inc(Param),
    Test,
}

#[derive(Component, Clone, Copy)]
enum FxLabel {
    Style,
    Value(Param),
}

const PANEL_BG: Color = Color::srgba(0.05, 0.07, 0.12, 0.92);
const ROW_BG: Color = Color::srgba(0.15, 0.25, 0.45, 0.85);
const BORDER: Color = Color::srgba(0.55, 0.75, 1.0, 0.80);

fn toggle_fx_key(keys: Res<ButtonInput<KeyCode>>, mut open: ResMut<FxPanelOpen>) {
    if keys.just_pressed(KeyCode::F2) {
        open.0 = !open.0;
    }
}

fn small_button(parent: &mut ChildSpawnerCommands, b: FxButton, label: &str, w: f32) {
    parent
        .spawn((
            Button,
            b,
            Node {
                width: Val::Px(w),
                height: Val::Px(36.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(ROW_BG),
            BorderColor::all(BORDER),
        ))
        .with_children(|t| {
            t.spawn((
                Text::new(label),
                TextFont::from_font_size(17.0),
                TextColor(Color::WHITE),
            ));
        });
}

fn row(panel: &mut ChildSpawnerCommands, dec: FxButton, inc: FxButton, label: FxLabel) {
    panel
        .spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|r| {
            small_button(r, dec, "<", 40.0);
            r.spawn((
                Text::new(""),
                label,
                TextFont::from_font_size(15.0),
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.95)),
                Node { width: Val::Px(176.0), justify_content: JustifyContent::Center, ..default() },
                TextLayout::new_with_justify(Justify::Center),
            ));
            small_button(r, inc, ">", 40.0);
        });
}

fn spawn_fx_ui(mut commands: Commands, mut open: ResMut<FxPanelOpen>) {
    open.0 = false;
    commands.spawn((FxUiRoot, Node::default())).with_children(|root| {
        root.spawn((
            Button,
            FxButton::Toggle,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(16.0),
                left: Val::Px(100.0),
                width: Val::Px(40.0),
                height: Val::Px(30.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.4, 0.4, 0.4, 0.30)),
            BorderColor::all(BORDER),
        ))
        .with_children(|b| {
            b.spawn((
                Text::new("FX"),
                TextFont::from_font_size(15.0),
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.95)),
            ));
        });
        root.spawn((
            FxPanel,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(54.0),
                left: Val::Px(16.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                padding: UiRect::all(Val::Px(12.0)),
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                ..default()
            },
            BackgroundColor(PANEL_BG),
            BorderColor::all(BORDER),
        ))
        .with_children(|panel| {
            panel.spawn((
                Text::new("Arilou blade trail"),
                TextFont::from_font_size(18.0),
                TextColor(Color::srgba(0.8, 0.9, 1.0, 0.95)),
            ));
            row(panel, FxButton::PrevStyle, FxButton::NextStyle, FxLabel::Style);
            for p in Param::ALL {
                row(panel, FxButton::Dec(p), FxButton::Inc(p), FxLabel::Value(p));
            }
            small_button(panel, FxButton::Test, "Test combo", 280.0);
            panel.spawn((
                Text::new(
                    "Fly the Arilou, then press Test combo (or the ultimate chord). \
                     Hold < > to scrub. Saved in this browser. F2 opens / closes.",
                ),
                TextFont::from_font_size(13.0),
                TextColor(Color::srgba(0.75, 0.85, 0.95, 0.9)),
                Node { width: Val::Px(280.0), ..default() },
            ));
        });
    });
}

fn despawn_fx_ui(mut commands: Commands, q: Query<Entity, With<FxUiRoot>>) {
    for e in &q {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }
}

fn handle_fx_buttons(
    time: Res<Time<Real>>,
    buttons: Query<(&Interaction, &FxButton)>,
    mut open: ResMut<FxPanelOpen>,
    mut fx: ResMut<BladeFx>,
    mut held: Local<(Option<usize>, f32)>,
) {
    let mut pressed_now: Option<(usize, FxButton)> = None;
    for (k, (i, b)) in buttons.iter().enumerate() {
        if matches!(i, Interaction::Pressed) {
            pressed_now = Some((k, *b));
        }
    }
    let Some((k, b)) = pressed_now else {
        *held = (None, 0.0);
        return;
    };
    // Fire on press, then auto-repeat the < > buttons while held.
    let fire = if held.0 != Some(k) {
        *held = (Some(k), 0.0);
        true
    } else {
        held.1 += time.delta_secs();
        let repeatable = matches!(b, FxButton::Dec(_) | FxButton::Inc(_));
        if repeatable && held.1 > 0.4 {
            held.1 -= 0.07;
            true
        } else {
            false
        }
    };
    if !fire {
        return;
    }
    let idx = BladeStyle::ALL.iter().position(|s| *s == fx.style).unwrap_or(0);
    match b {
        FxButton::Toggle => open.0 = !open.0,
        FxButton::PrevStyle => fx.style = BladeStyle::ALL[(idx + 3) % 4],
        FxButton::NextStyle => fx.style = BladeStyle::ALL[(idx + 1) % 4],
        FxButton::Dec(p) => {
            let v = fx.get(p) - p.spec().3;
            fx.set(p, v);
        }
        FxButton::Inc(p) => {
            let v = fx.get(p) + p.spec().3;
            fx.set(p, v);
        }
        FxButton::Test => TEST_ULT.store(true, Ordering::Relaxed),
    }
}

fn apply_fx_visibility(open: Res<FxPanelOpen>, mut q: Query<&mut Visibility, With<FxPanel>>) {
    if !open.is_changed() {
        return;
    }
    for mut v in &mut q {
        *v = if open.0 { Visibility::Visible } else { Visibility::Hidden };
    }
}

fn update_fx_labels(fx: Res<BladeFx>, mut q: Query<(&FxLabel, &mut Text)>) {
    for (l, mut t) in &mut q {
        let s = match *l {
            FxLabel::Style => format!("Style: {}", fx.style.name()),
            FxLabel::Value(p) => {
                let (name, _, _, step) = p.spec();
                let v = fx.get(p);
                match p {
                    Param::Spin => format!("{name}: {v:.0} rad/s"),
                    Param::Life => format!("{name}: {v:.1} s"),
                    _ if step < 1.0 => format!("{name}: {v:.1}"),
                    _ => format!("{name}: {v}"),
                }
            }
        };
        if t.0 != s {
            t.0 = s;
        }
    }
}

fn persist_fx(fx: Res<BladeFx>) {
    if fx.is_changed() && !fx.is_added() {
        publish(&fx);
        save_pref(&fx.encode());
    }
}
