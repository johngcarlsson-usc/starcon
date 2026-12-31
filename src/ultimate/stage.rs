//! Shared staging for the shader-drawn combos (render only): one system
//! parameter with everything a renderer needs, a pool of additive quads that
//! are re-placed every frame, once-per-cinematic cues, and glowing tails for
//! combo shots.
use super::hypers::{look_uniform, HyperBeamMaterial, HyperBeamQuad};
use super::warp::Warp;
use super::*;
use crate::fxlab::{spawn_ember, Ember, FxKit};
use bevy::ecs::system::SystemParam;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy)]
pub(super) struct Look {
    pub core: Vec3,
    pub mid: Vec3,
    pub edge: Vec3,
}

const fn look(core: [f32; 3], mid: [f32; 3], edge: [f32; 3]) -> Look {
    Look { core: Vec3::from_array(core), mid: Vec3::from_array(mid), edge: Vec3::from_array(edge) }
}

/// Yehat: royal gold on deep blue.
pub(super) const ROYAL: Look = look([1.0, 0.95, 0.8], [1.0, 0.68, 0.22], [0.22, 0.38, 1.0]);
/// Spathi: panicky magenta and violet.
pub(super) const PANIC: Look = look([1.0, 0.92, 0.98], [1.0, 0.3, 0.62], [0.5, 0.12, 0.95]);
/// Chenjesu: ice and violet.
pub(super) const ICE: Look = look([0.95, 0.98, 1.0], [0.4, 0.66, 1.0], [0.42, 0.24, 1.0]);
/// Pkunk: phoenix fire.
pub(super) const PHOENIX: Look = look([1.0, 0.95, 0.75], [1.0, 0.55, 0.12], [0.95, 0.14, 0.22]);
/// Slylandro: lightning.
pub(super) const STORM: Look = look([0.9, 0.97, 1.0], [0.3, 0.62, 1.0], [0.3, 0.2, 1.0]);
/// Androsynth: acid green and violet.
pub(super) const ACID: Look = look([0.93, 1.0, 0.8], [0.42, 1.0, 0.3], [0.5, 0.16, 0.95]);
/// Sigma guns: hot white and red.
const PULSE: Look = look([1.0, 0.95, 0.9], [1.0, 0.3, 0.16], [0.95, 0.05, 0.12]);
const TAILS: [Look; 4] = [ROYAL, PANIC, ICE, PULSE];

/// Shader styles (see `hyper_beam.wgsl`).
pub(super) const FLARE: f32 = 2.0;
pub(super) const THREAD: f32 = 3.0;
pub(super) const COMET: f32 = 6.0;
pub(super) const STAR: f32 = 10.0;
pub(super) const CRYSTAL: f32 = 11.0;
pub(super) const BIRD: f32 = 12.0;
pub(super) const FIREWALL: f32 = 13.0;
pub(super) const BLOOM: f32 = 14.0;
pub(super) const VINE: f32 = 15.0;
pub(super) const GOUT: f32 = 16.0;
pub(super) const PORTAL: f32 = 17.0;
pub(super) const FIREBALL: f32 = 18.0;
pub(super) const SPILL: f32 = 19.0;

/// One quad to draw this frame.
pub(super) struct Quad {
    pub at: Vec2,
    pub z: f32,
    pub rot: f32,
    pub size: Vec2,
    pub style: f32,
    pub glow: f32,
    pub seed: f32,
    /// Style-specific parameters (`params2.zw`).
    pub p: Vec2,
    /// Phoenix: how far wingtips and tail trail behind a turn (radians).
    pub lag: Option<Vec2>,
}

impl Quad {
    pub fn round(at: Vec2, z: f32, size: f32, style: f32, glow: f32) -> Self {
        Self { at, z, rot: 0.0, size: Vec2::splat(size), style, glow, seed: 1.0, p: Vec2::ZERO, lag: None }
    }
    /// A beam from `a` to `b`.
    pub fn between(a: Vec2, b: Vec2, z: f32, width: f32, style: f32, glow: f32) -> Self {
        let d = b - a;
        Self {
            at: (a + b) * 0.5,
            z,
            rot: d.y.atan2(d.x) - std::f32::consts::FRAC_PI_2,
            size: Vec2::new(width, d.length().max(1.0)),
            style,
            glow,
            seed: 1.0,
            p: Vec2::ZERO, lag: None,
        }
    }
}

struct Slot {
    e: Entity,
    mat: Handle<HyperBeamMaterial>,
    used: bool,
}

/// Quads by key. Whatever a frame doesn't ask for is removed by
/// [`Stage::sweep`], so a rollback or an early exit leaves nothing behind.
#[derive(Default)]
pub(super) struct Pool(HashMap<u32, Slot>);

/// Cues already given, by (cinematic, cue).
#[derive(Default)]
pub(super) struct Cues {
    order: VecDeque<((Entity, u64), u32)>,
    seen: HashSet<((Entity, u64), u32)>,
}

impl Cues {
    /// True the first time this cue comes up in this cinematic.
    pub fn first(&mut self, key: (Entity, u64), cue: u32) -> bool {
        if !self.seen.insert((key, cue)) {
            return false;
        }
        self.order.push_back((key, cue));
        if self.order.len() > 64 {
            if let Some(old) = self.order.pop_front() {
                self.seen.remove(&old);
            }
        }
        true
    }
}

#[derive(SystemParam)]
pub(super) struct Stage<'w, 's> {
    pub state: Res<'w, UltimateState>,
    clock: Res<'w, UltRenderClock>,
    time: Res<'w, Time<Real>>,
    pub commands: Commands<'w, 's>,
    meshes: Res<'w, UltimateMeshes>,
    mats: ResMut<'w, Assets<HyperBeamMaterial>>,
    camera: Query<'w, 's, &'static Transform, With<crate::starfield::PrimaryCamera>>,
    kit: Option<Res<'w, FxKit>>,
    shake: Option<ResMut<'w, crate::fxlab::Shake>>,
    pub warp: ResMut<'w, Warp>,
}

impl Stage<'_, '_> {
    pub fn t(&self) -> f32 {
        render_phase_t(&self.state, &self.clock)
    }
    /// Seconds past the last sim tick (to draw moving things smoothly).
    pub fn frac(&self) -> f32 {
        self.clock.frac()
    }
    pub fn now(&self) -> f32 {
        self.time.elapsed_secs()
    }
    pub fn dt(&self) -> f32 {
        self.time.delta_secs().min(0.05)
    }
    /// Where a sim position is drawn.
    pub fn place(&self, p: Vec2) -> Vec2 {
        render_pos(p, self.camera.single().ok().map(|c| c.translation.truncate()))
    }
    pub fn shake(&mut self, level: f32) {
        if let Some(s) = self.shake.as_mut() {
            s.pin(level);
        }
    }
    pub fn light(&mut self, at: Vec2, color: Vec3, radius: f32, peak: f32, decay: f32) {
        crate::fxlab::spawn_light_decay(&mut self.commands, at, color, radius, peak, decay);
    }
    pub fn ember(&mut self, at: Vec2, vel: Vec2, e: Ember) {
        if let Some(kit) = self.kit.as_ref() {
            spawn_ember(&mut self.commands, kit, at, vel, e);
        }
    }
    /// A ring of sparks thrown outward.
    pub fn burst(&mut self, at: Vec2, n: u32, speed: f32, look: &Look, seed: u32) {
        for i in 0..n {
            let r = |k: u32| hypers::h01(seed.wrapping_mul(977).wrapping_add(i), k);
            let dir = Vec2::from_angle(r(1) * std::f32::consts::TAU);
            let c = if r(2) < 0.35 { look.core } else { look.mid };
            self.ember(at + dir * 12.0 * r(3), dir * speed * (0.25 + 0.75 * r(4)), Ember {
                life: 0.4 + 0.8 * r(5),
                size0: 5.0 + 11.0 * r(6),
                size1: 1.0,
                col0: rgba(c * 1.25, 1.0),
                col1: rgba(look.edge, 0.0),
                damp: 1.6,
                stretch: 0.014,
                z: 0.65,
                ..default()
            });
        }
    }
    pub fn quad(&mut self, pool: &mut Pool, key: u32, look: &Look, q: Quad) {
        let u = look_uniform(
            [look.core, look.mid, look.edge],
            Vec4::new(self.time.elapsed_secs(), q.glow, q.style, q.lag.map_or(q.size.y / q.size.x.max(1.0), |l| l.y)),
            Vec4::new(q.seed, q.lag.map_or(0.42, |l| l.x), q.p.x, q.p.y),
        );
        let xf = Transform::from_translation(q.at.extend(q.z))
            .with_rotation(Quat::from_rotation_z(q.rot))
            .with_scale(q.size.extend(1.0));
        if let Some(slot) = pool.0.get_mut(&key) {
            slot.used = true;
            if let Some(m) = self.mats.get_mut(&slot.mat) {
                m.u = u;
            }
            self.commands.entity(slot.e).try_insert(xf);
            return;
        }
        let mat = self.mats.add(HyperBeamMaterial::new(u));
        let e = self
            .commands
            .spawn((HyperBeamQuad, Mesh2d(self.meshes.quad.clone()), MeshMaterial2d(mat.clone()), xf))
            .id();
        pool.0.insert(key, Slot { e, mat, used: true });
    }
    /// Remove the quads this frame didn't use.
    pub fn sweep(&mut self, pool: &mut Pool) {
        let commands = &mut self.commands;
        pool.0.retain(|_, s| {
            if !s.used {
                commands.entity(s.e).try_despawn();
            }
            std::mem::take(&mut s.used)
        });
    }
}

pub(super) fn rgba(c: Vec3, a: f32) -> LinearRgba {
    LinearRgba::new(c.x, c.y, c.z, a)
}

/// The nearest visible enemy of `slot` as an offset from `at` (ties by slot
/// then ship key, never query order).
pub(super) fn nearest_enemy<'a>(
    ships: impl Iterator<Item = (&'a Ship, &'a Position, bool)>,
    slot: usize,
    at: Vec2,
) -> Option<Vec2> {
    ships
        .filter(|(s, _, hidden)| !hidden && crate::ship::hostile(s.player_slot, slot))
        .map(|(s, p, _)| {
            let d = crate::physics::min_image(p.0 - at);
            (d.length_squared(), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), d)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
        .map(|t| t.3)
}

/// A glowing comet tail on a combo shot. The sim only carries it; drawing is
/// all on the render side.
#[derive(Component, Clone, Copy, Debug)]
pub struct HyperTail {
    /// 0 Yehat, 1 Spathi, 2 Chenjesu, 3 Sigma.
    pub look: u8,
    pub len: f32,
    pub width: f32,
}

#[derive(Default)]
struct TailFx {
    mats: Vec<Handle<HyperBeamMaterial>>,
    quads: HashMap<Entity, Entity>,
}

#[allow(clippy::type_complexity)]
fn draw_tails(mut stage: Stage, mut fx: Local<TailFx>, shots: Query<(Entity, &HyperTail, &Position, &LinearVelocity)>) {
    let fx = &mut *fx;
    if shots.is_empty() && fx.quads.is_empty() {
        return;
    }
    if fx.mats.is_empty() {
        fx.mats = TAILS
            .iter()
            .map(|_| stage.mats.add(HyperBeamMaterial::new(Default::default())))
            .collect();
    }
    let now = stage.now();
    for (i, l) in TAILS.iter().enumerate() {
        if let Some(m) = stage.mats.get_mut(&fx.mats[i]) {
            // Coloured all through: only the very head burns pale.
            let head = l.mid.lerp(l.core, 0.35) * 0.6;
            m.u = look_uniform([head, l.mid, l.edge], Vec4::new(now, 0.75, COMET, 7.0), Vec4::new(i as f32, 0.42, 0.0, 0.0));
        }
    }
    fx.quads.retain(|shot, quad| {
        let keep = shots.contains(*shot);
        if !keep {
            stage.commands.entity(*quad).try_despawn();
        }
        keep
    });
    for (shot, tail, pos, vel) in &shots {
        let dir = vel.0.normalize_or(Vec2::Y);
        let at = stage.place(pos.0);
        // Slow shots pull their tails in.
        let len = tail.len * (vel.0.length() / 500.0).clamp(0.25, 1.4);
        let back = -dir;
        let xf = Transform::from_translation((at + back * (len - tail.width) * 0.5).extend(0.46))
            .with_rotation(Quat::from_rotation_z(back.y.atan2(back.x) - std::f32::consts::FRAC_PI_2))
            .with_scale(Vec3::new(tail.width, len, 1.0));
        match fx.quads.get(&shot) {
            Some(q) => {
                stage.commands.entity(*q).try_insert(xf);
            }
            None => {
                let mat = fx.mats[(tail.look as usize).min(TAILS.len() - 1)].clone();
                let q = stage
                    .commands
                    .spawn((HyperBeamQuad, Mesh2d(stage.meshes.quad.clone()), MeshMaterial2d(mat), xf))
                    .id();
                fx.quads.insert(shot, q);
            }
        }
    }
}

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, draw_tails.after(super::sync_ultimate_fx));
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<HyperTail>();
}
