//! Tau Slider hyper combo: Rewind.
//!
//! After the cinematic zoom, time slows to a crawl for every hostile ship,
//! shot and asteroid (`RewindSlow`, 1 s: their motion is scaled down to
//! 12 % and the enemy's controls stutter at the same rate). Then time runs
//! backwards for them (`RewindReverse`, 3 s): they retrace up to 4.5 s of
//! recorded history (the slow-down plus 3.5 s before it), easing in and
//! out. Enemy shots fly back into the guns and are un-launched at their
//! launch point (an implosion), and because the enemy's battery is played
//! back too, the energy they cost is refunded. The Slider is outside time:
//! it flies and fires normally, its shots hit the rewinding enemy, and the
//! damage is kept (crew is never recorded or restored). `RewindResume`
//! snaps time back: the enemy carries on with the position, velocity,
//! heading and battery it had 3.5 s earlier, and the crew it has now.
//!
//! Counterplay: the reverse is capped, a ghost shows where the enemy will
//! land, the Slider's battery cannot recharge during the combo, and every
//! crew point the enemy takes off the Slider during the slow-down cuts
//! the rewind by a quarter (to half at most). The rewinding shots still
//! hurt the Slider if it flies into them.
//!
//! Sim (rolled back): a `TimeTrail` ring buffer on every ship, projectile
//! and asteroid, recorded every second gameplay tick, but only in matches
//! that contain a Tau Slider; `RewindClock` counts gameplay ticks (frozen
//! ticks don't move anything, so they are not counted); the combo's
//! numbers live in `UltimateState::rewind`. Playback sets `Position` and
//! `Rotation` before the physics step with zero velocity. Render: a
//! screen grade with VHS scanlines, a backwards clock, the Slider's
//! prismatic aura and the landing ghost (`tausl_rewind.wgsl`), afterimage
//! streaks, implosions, swirling stars, the resume clunk, and the audio:
//! slowed sinks, the music crossfaded to a reversed copy, and the tape
//! rewind, reverse cymbal and clunk sounds.

use std::collections::{HashSet, VecDeque};

use avian2d::prelude::*;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dPlugin};

use super::{
    render_phase_t, render_pos, screen, sync_ultimate_fx, UltRenderClock, UltimateMeshes,
    UltimatePhase::{self, RewindResume, RewindReverse, RewindSlow},
    UltimateState, UltimateVariant, DT,
};
use crate::fxlab::{spawn_ember, spawn_light_decay, Ember, FxKit};
use crate::input::{PlayerInput, SlotInputs};
use crate::rollback::SimDespawnExt;
use crate::ship::{hostile, Asteroid, Battery, Crew, Projectile, Ship, ShipClass};

const SLOW_TICKS: u32 = 64;
const REVERSE_TICKS: u32 = 192;
const RESUME_TICKS: u32 = 32;
pub(super) const SLOW_S: f32 = SLOW_TICKS as f32 * DT;
pub(super) const REVERSE_S: f32 = REVERSE_TICKS as f32 * DT;
pub(super) const RESUME_S: f32 = RESUME_TICKS as f32 * DT;
/// Slowest hostile time scale, reached at the end of the slow-down.
const SLOWEST: f32 = 0.12;
/// Gameplay ticks rewound at most: the slow-down plus 3.5 s.
const SPAN_MAX: u32 = SLOW_TICKS + 224;
/// One sample every this many gameplay ticks.
const EVERY: u64 = 2;
/// Samples kept (a little more than the longest rewind).
const CAP: usize = (SPAN_MAX as usize) / 2 + 8;

/// The combo's sim numbers (inside the rolled-back `UltimateState`).
#[derive(Debug, Clone, Default)]
pub(super) struct Rewind {
    /// Slider crew when the slow-down began.
    crew0: i32,
    /// Slider battery ceiling (it cannot recharge during the combo).
    batt: i32,
    /// Stutter accumulator for the enemy's controls in the slow-down.
    acc: f32,
    /// `RewindClock` when the reverse began, and the ticks rewound.
    r0: u64,
    span: u32,
}

/// Gameplay ticks run in a Slider match (rolled back).
#[derive(Resource, Debug, Clone, Default)]
pub struct RewindClock(pub u64);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sample {
    pos: Vec2,
    vel: Vec2,
    rot: f32,
    angvel: f32,
    /// Battery for ships, remaining lifetime for projectiles.
    aux: f32,
}

/// Recorded history of one body, newest sample first.
#[derive(Component, Debug, Clone, Default)]
pub struct TimeTrail {
    samples: VecDeque<Sample>,
    /// `RewindClock` of `samples[0]`.
    newest: u64,
    /// Clock of a projectile's first sample while it is still recorded.
    born: Option<u64>,
    /// Target clock while it is being rewound.
    rewinding: Option<f32>,
}

impl TimeTrail {
    fn push(&mut self, at: u64, s: Sample) {
        self.samples.push_front(s);
        self.newest = at;
        if self.samples.len() > CAP {
            self.samples.truncate(CAP);
            self.born = None;
        }
    }
    /// History at clock `at` (interpolated, clamped to what is recorded).
    pub fn sample(&self, at: f32) -> Option<Sample> {
        let n = self.samples.len();
        if n == 0 {
            return None;
        }
        let f = ((self.newest as f32 - at) / EVERY as f32).clamp(0.0, (n - 1) as f32);
        let i = f.floor() as usize;
        let j = (i + 1).min(n - 1);
        let k = f - i as f32;
        let (a, b) = (self.samples[i], self.samples[j]);
        let dr = (b.rot - a.rot + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        Some(Sample {
            pos: wrap_pos(a.pos + crate::physics::min_image(b.pos - a.pos) * k),
            vel: a.vel.lerp(b.vel, k),
            rot: a.rot + dr * k,
            angvel: a.angvel + (b.angvel - a.angvel) * k,
            aux: a.aux + (b.aux - a.aux) * k,
        })
    }
}

/// Un-launch implosions for the render (deduped there).
#[derive(Resource, Default)]
struct RewindEvents(Vec<(Vec2, u64)>);

pub(super) fn build(app: &mut App) {
    app.add_plugins(Material2dPlugin::<RewindGrade>::default())
        .init_resource::<RewindClock>()
        .init_resource::<RewindEvents>()
        .init_resource::<RwFx>()
        .add_systems(
            FixedUpdate,
            lock_enemy
                .in_set(super::SignalFilter)
                .after(crate::input::SlotInputProducerSet)
                .after(crate::ai_policy::tick_trained_pilots)
                .before(crate::ship::apply_player_input)
                .before(crate::twl::TwlSimSet)
                .run_if(in_state(crate::AppState::InMatch))
                .run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(
            FixedPostUpdate,
            tick_rewind
                .after(crate::ship::apply_ship_motion)
                .before(PhysicsSystems::First)
                .run_if(in_state(crate::AppState::InMatch))
                .run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(Update, (draw_grade, draw_audio).after(sync_ultimate_fx))
        .add_systems(
            PostUpdate,
            (draw_ghosts, draw_events)
                .after(crate::starfield::apply_toroidal_render_offset)
                .before(bevy::transform::TransformSystems::Propagate)
                .run_if(in_state(crate::AppState::InMatch)),
        );
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<TimeTrail>().rollback_resource::<RewindClock>();
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Hostile time scale `k` ticks into the slow-down.
fn slow_scale(k: u32) -> f32 {
    1.0 - (1.0 - SLOWEST) * smooth(k as f32 / SLOW_TICKS as f32)
}

/// Ticks rewound after the enemy took `lost` crew off the Slider during
/// the slow-down: a quarter less per point, half at most; always even.
fn span_for(lost: i32) -> u32 {
    let f = (1.0 - 0.25 * lost.max(0) as f32).max(0.5);
    ((SPAN_MAX as f32 * f) as u32) & !1
}

/// Fraction of the span rewound after `k` ticks of the reverse.
fn rewound(k: u32) -> f32 {
    smooth((k + 1) as f32 / REVERSE_TICKS as f32)
}

fn ours(state: &UltimateState) -> bool {
    state.variant == UltimateVariant::TauSlider && matches!(state.phase, RewindSlow | RewindReverse | RewindResume)
}

/// The Slider running the combo: (entity, slot).
fn slider(state: &UltimateState, ships: &Query<&Ship>) -> Option<(Entity, usize)> {
    let e = state.player_entity?;
    ships.get(e).ok().map(|s| (e, s.player_slot))
}

/// Enemy controls stutter in the slow-down and go dead in the reverse.
fn lock_enemy(mut state: ResMut<UltimateState>, mut inputs: ResMut<SlotInputs>, ships: Query<&Ship>) {
    if state.variant != UltimateVariant::TauSlider || !matches!(state.phase, RewindSlow | RewindReverse) {
        return;
    }
    let Some((_, me)) = slider(&state, &ships) else { return };
    let k = state.phase_ticks;
    let pass = if state.phase == RewindSlow {
        let r = &mut state.rewind;
        r.acc += slow_scale(k);
        let pass = r.acc >= 1.0;
        if pass {
            r.acc -= 1.0;
        }
        pass
    } else {
        false
    };
    if pass {
        return;
    }
    let mut slots = [false; 4];
    for s in &ships {
        if s.player_slot < 4 && hostile(me, s.player_slot) {
            slots[s.player_slot] = true;
        }
    }
    let inputs = &mut *inputs;
    for slot in (0..4).filter(|&s| slots[s]) {
        for p in [&mut inputs.held[slot], &mut inputs.just_pressed[slot], &mut inputs.just_released[slot]] {
            *p = PlayerInput { flags: p.flags, class: p.class, ..default() };
        }
    }
}

type Body<'a> = (
    Entity,
    &'a mut Position,
    &'a mut Rotation,
    &'a mut LinearVelocity,
    &'a mut AngularVelocity,
    Option<&'a mut TimeTrail>,
    Option<&'a mut Battery>,
    Option<&'a mut Projectile>,
    Has<Ship>,
);

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_rewind(
    mut commands: Commands,
    mut state: ResMut<UltimateState>,
    mut clock: ResMut<RewindClock>,
    mut events: ResMut<RewindEvents>,
    classes: Query<&ShipClass, With<Ship>>,
    ships: Query<&Ship>,
    crews: Query<&Crew>,
    mut bodies: Query<Body, Or<(With<Ship>, With<Projectile>, With<Asteroid>)>>,
) {
    if !classes.iter().any(|c| *c == ShipClass::Tausl) {
        return;
    }
    clock.0 += 1;
    let now = clock.0;
    let active = ours(&state);
    let slider = if active { slider(&state, &ships) } else { None };
    // Who time runs backwards for: hostile ships, their shots, asteroids.
    let rewinds = |e: Entity, is_ship: bool, proj: Option<&Projectile>| -> bool {
        let Some((me, slot)) = slider else { return false };
        if e == me {
            return false;
        }
        if is_ship {
            return ships.get(e).is_ok_and(|s| hostile(slot, s.player_slot));
        }
        match proj {
            Some(p) => p.owner != me && ships.get(p.owner).map_or(true, |s| hostile(slot, s.player_slot)),
            None => true,
        }
    };
    let k = state.phase_ticks;
    let phase = if active { state.phase } else { UltimatePhase::Idle };
    // Slider bookkeeping: crew at the start, the battery ceiling, the span.
    if let Some((me, _)) = slider {
        if phase == RewindSlow && k == 0 {
            state.rewind.crew0 = crews.get(me).map_or(0, |c| c.current);
            state.rewind.batt = bodies.get(me).ok().and_then(|b| b.6.map(|b| b.current)).unwrap_or(0);
        }
        if phase == RewindReverse && k == 0 {
            let lost = state.rewind.crew0 - crews.get(me).map_or(0, |c| c.current);
            state.rewind.span = span_for(lost);
            state.rewind.r0 = now;
        }
        if matches!(phase, RewindSlow | RewindReverse) {
            if let Ok((.., Some(mut b), _, _)) = bodies.get_mut(me) {
                b.current = b.current.min(state.rewind.batt);
                state.rewind.batt = b.current;
            }
        }
    }
    let target = state.rewind.r0 as f32 - state.rewind.span as f32 * rewound(k);
    let record = now % EVERY == 0 && phase != RewindReverse;
    for (e, mut pos, mut rot, mut vel, mut angvel, trail, batt, mut proj, is_ship) in &mut bodies {
        let Some(mut trail) = trail else {
            if record {
                let mut t = TimeTrail { born: proj.is_some().then_some(now), ..default() };
                let aux = batt.as_ref().map(|b| b.current as f32).or(proj.as_ref().map(|p| p.lifetime)).unwrap_or(0.0);
                t.push(now, Sample { pos: pos.0, vel: vel.0, rot: rot.as_radians(), angvel: angvel.0, aux });
                commands.entity(e).try_insert(t);
            }
            continue;
        };
        // Leaving the reverse (or the combo cut short): carry on from the
        // rewound state, with a fresh history.
        if let Some(at) = trail.rewinding.filter(|_| phase != RewindReverse) {
            if let Some(s) = trail.sample(at) {
                pos.0 = s.pos;
                *rot = Rotation::radians(s.rot);
                vel.0 = s.vel;
                angvel.0 = if is_ship { 0.0 } else { s.angvel };
            }
            trail.samples.clear();
            trail.born = None;
            trail.rewinding = None;
            continue;
        }
        let back = rewinds(e, is_ship, proj.as_deref());
        if phase == RewindReverse && back {
            if let (Some(born), Some(p)) = (trail.born, proj.as_ref()) {
                if target < born as f32 {
                    // Back in the gun: un-launched.
                    let at = trail.samples.back().map_or(pos.0, |s| s.pos);
                    events.0.push((at, crate::rng::pos_key(at) ^ born ^ (p.damage as u64) << 48));
                    commands.entity(e).sim_despawn();
                    continue;
                }
            }
            if let Some(s) = trail.sample(target) {
                pos.0 = s.pos;
                *rot = Rotation::radians(s.rot);
                vel.0 = Vec2::ZERO;
                angvel.0 = 0.0;
                if let Some(mut b) = batt {
                    b.current = (s.aux.round() as i32).clamp(0, b.max);
                } else if let Some(mut p) = proj {
                    p.lifetime = s.aux.max(p.lifetime);
                }
                trail.rewinding = Some(target);
            }
            continue;
        }
        if phase == RewindSlow && back {
            // Pre-compensate so the physics step moves it only `s` as far.
            let s = slow_scale(k);
            pos.0 -= vel.0 * (1.0 - s) * DT;
            if !is_ship {
                *rot = Rotation::radians(rot.as_radians() - angvel.0 * (1.0 - s) * DT);
            }
            if let Some(p) = proj.as_deref_mut().filter(|_| !is_ship) {
                p.lifetime += (1.0 - s) * DT;
            }
        }
        if record {
            if now - trail.newest > EVERY {
                // A gap (it sat out a reverse): start over.
                trail.samples.clear();
                trail.born = None;
            }
            let aux = batt.as_ref().map(|b| b.current as f32).or(proj.as_ref().map(|p| p.lifetime)).unwrap_or(0.0);
            trail.push(now, Sample { pos: pos.0, vel: vel.0, rot: rot.as_radians(), angvel: angvel.0, aux });
        }
    }
    if events.0.len() > 256 {
        events.0.drain(..128);
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct RewindGrade {
    /// Slider (xy) and landing ghost (zw), world render positions.
    #[uniform(0)]
    at: Vec4,
    /// Time, grade strength, resume flash, clock hand angle.
    #[uniform(1)]
    look: Vec4,
    /// Ghost alpha, aura radius, slow-down amount, view height.
    #[uniform(2)]
    more: Vec4,
}

impl Material2d for RewindGrade {
    fn fragment_shader() -> ShaderRef {
        "shaders/tausl_rewind.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Resource, Default)]
struct RwFx {
    layer: Option<(Entity, Handle<RewindGrade>)>,
    ghost: Option<Entity>,
    hands: f32,
    trail_t: f32,
    seen: HashSet<u64>,
    clunked: VecDeque<(Entity, u64)>,
    slowed: Vec<Entity>,
    music: Option<Entity>,
}

#[derive(Component)]
struct RwAfter {
    age: f32,
    life: f32,
    a0: f32,
}

#[derive(Component)]
struct RwGhost;

#[derive(Component)]
struct RwMusic;

/// Where the enemy will land: the target at the end of the reverse.
fn landing(state: &UltimateState, clock: &RewindClock, trail: &TimeTrail, slot_lost: i32) -> Option<Sample> {
    match state.phase {
        RewindSlow => trail.sample(clock.0 as f32 - span_for(slot_lost) as f32),
        RewindReverse => trail.sample(state.rewind.r0 as f32 - state.rewind.span as f32),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_grade(
    state: Res<UltimateState>,
    rclock: Res<UltRenderClock>,
    clock: Res<RewindClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<RwFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<RewindGrade>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
    camera: Query<(&Transform, &Projection), With<crate::starfield::PrimaryCamera>>,
    ships: Query<(Entity, &Ship, &Position, Option<&TimeTrail>, &Crew)>,
    mut stars: Query<&mut crate::starfield::BackgroundStar>,
) {
    let t = render_phase_t(&state, &rclock);
    let on = ours(&state);
    if !on {
        if let Some((e, _)) = fx.layer.take() {
            commands.entity(e).try_despawn();
        }
        return;
    }
    let Ok((cam, proj)) = camera.single() else { return };
    let focus = cam.translation.truncate();
    let view_h = match proj {
        Projection::Orthographic(o) => o.area.height(),
        _ => 1000.0,
    };
    let dt = time.delta_secs();
    let (grade, flash, slow) = match state.phase {
        RewindSlow => (0.55 * smooth(t / SLOW_S), 0.0, smooth(t / SLOW_S)),
        RewindReverse => (0.55 + 0.45 * smooth(t / 0.35), 0.0, 1.0),
        _ => {
            let u = (t / RESUME_S).clamp(0.0, 1.0);
            (1.0 - smooth(u * 2.0), (1.0 - u).powi(2), 0.0)
        }
    };
    // Hands race backwards during the reverse, creep during the slow-down.
    let speed = match state.phase {
        RewindSlow => 1.5 * (1.0 - slow),
        RewindReverse => -9.0 * (1.0 - (2.0 * t / REVERSE_S - 1.0).powi(2)).max(0.15),
        _ => 0.0,
    };
    fx.hands += speed * dt;
    let Some(me) = state.player_entity.and_then(|e| ships.get(e).ok()) else { return };
    let me_at = render_pos(me.2.0, Some(focus));
    let lost = state.rewind.crew0 - me.4.current;
    let ghost = ships
        .iter()
        .filter(|s| s.0 != me.0 && hostile(me.1.player_slot, s.1.player_slot))
        .min_by(|a, b| crate::physics::min_image(a.2.0 - me.2.0).length_squared().total_cmp(&crate::physics::min_image(b.2.0 - me.2.0).length_squared()))
        .and_then(|s| s.3.and_then(|tr| landing(&state, &clock, tr, lost)))
        .map(|s| render_pos(s.pos, Some(focus)));
    let (_, h) = fx.layer.get_or_insert_with(|| {
        let h = mats.add(RewindGrade::default());
        (screen::spawn(&mut commands, &meshes, h.clone()), h)
    });
    if let Some(m) = mats.get_mut(&*h) {
        let g = ghost.unwrap_or(Vec2::splat(1e6));
        m.at = Vec4::new(me_at.x, me_at.y, g.x, g.y);
        m.look = Vec4::new(time.elapsed_secs() % 1000.0, grade, flash, fx.hands);
        m.more = Vec4::new(if ghost.is_some() { 1.0 } else { 0.0 }, 62.0, slow, view_h);
    }
    // Resume: a heavy clunk.
    if state.phase == RewindResume {
        if let Some(key) = state.key() {
            if !fx.clunked.contains(&key) {
                fx.clunked.push_back(key);
                if fx.clunked.len() > 8 {
                    fx.clunked.pop_front();
                }
                if let Some(s) = shake.as_mut() {
                    s.add(0.55);
                }
                spawn_light_decay(&mut commands, me_at, Vec3::new(0.8, 0.9, 1.0), 900.0, 2.2, 0.5);
            }
        }
    }
    // Stars swirl backwards round the view.
    if state.phase == RewindReverse {
        let a = -0.55 * dt * (1.0 - (2.0 * t / REVERSE_S - 1.0).powi(2)).max(0.2);
        let (s, c) = a.sin_cos();
        for mut st in &mut stars {
            let p = st.anchor;
            st.anchor = Vec2::new(p.x * c - p.y * s, p.x * s + p.y * c);
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_ghosts(
    state: Res<UltimateState>,
    clock: Res<RewindClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<RwFx>,
    mut commands: Commands,
    kit: Option<Res<FxKit>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<RwAfter>, Without<RwGhost>)>,
    bodies: Query<(Entity, &TimeTrail, &Transform, Option<&Sprite>, Has<Ship>, Option<&Ship>), (Without<RwAfter>, Without<RwGhost>)>,
    crews: Query<&Crew>,
    mut afters: Query<(Entity, &mut RwAfter, &mut Sprite), Without<RwGhost>>,
    mut ghost: Query<(&mut Transform, &mut Sprite), (With<RwGhost>, Without<RwAfter>)>,
) {
    let dt = time.delta_secs();
    for (e, mut a, mut s) in &mut afters {
        a.age += dt;
        let k = a.age / a.life;
        if k >= 1.0 {
            commands.entity(e).try_despawn();
            continue;
        }
        s.color = s.color.with_alpha(a.a0 * (1.0 - k) * (1.0 - k));
    }
    let on = ours(&state) && matches!(state.phase, RewindSlow | RewindReverse);
    let Ok(cam) = camera.single() else { return };
    let focus = cam.translation.truncate();
    let me = state.player_entity.and_then(|e| bodies.get(e).ok()).and_then(|b| b.5.map(|s| (b.0, s.player_slot)));
    // The landing ghost: the enemy's own sprite, cool and translucent.
    let mut shown = false;
    if let (true, Some((me_e, slot))) = (on, me) {
        let lost = state.rewind.crew0 - crews.get(me_e).map_or(0, |c| c.current);
        let enemy = bodies
            .iter()
            .filter(|b| b.4 && b.0 != me_e && b.5.is_some_and(|s| hostile(slot, s.player_slot)))
            .min_by(|a, b| a.2.translation.truncate().distance_squared(focus).total_cmp(&b.2.translation.truncate().distance_squared(focus)));
        if let Some((_, tr, _, Some(sprite), ..)) = enemy {
            if let Some(s) = landing(&state, &clock, tr, lost) {
                shown = true;
                let at = render_pos(s.pos, Some(focus));
                let e = *fx.ghost.get_or_insert_with(|| commands.spawn((RwGhost, sprite.clone(), Transform::default())).id());
                if let Ok((mut gx, mut gs)) = ghost.get_mut(e) {
                    let pulse = 0.5 + 0.5 * (time.elapsed_secs() * 5.0).sin();
                    gs.image = sprite.image.clone();
                    gs.custom_size = sprite.custom_size;
                    gs.color = Color::srgba(0.55, 0.9, 1.0, 0.22 + 0.2 * pulse);
                    gx.translation = at.extend(0.6);
                    gx.rotation = Quat::from_rotation_z(s.rot);
                }
            }
        }
    }
    if !shown {
        if let Some(e) = fx.ghost.take() {
            commands.entity(e).try_despawn();
        }
    }
    if !on || state.phase != RewindReverse {
        return;
    }
    // Afterimages trail every rewinding body.
    fx.trail_t += dt;
    if fx.trail_t < 0.045 {
        return;
    }
    fx.trail_t = 0.0;
    for (_, tr, xf, sprite, is_ship, _) in &bodies {
        if tr.rewinding.is_none() {
            continue;
        }
        match sprite {
            Some(s) => {
                let mut copy = s.clone();
                copy.color = if is_ship { Color::srgba(0.6, 0.85, 1.0, 0.5) } else { Color::srgba(0.85, 0.75, 1.0, 0.45) };
                commands.spawn((
                    RwAfter { age: 0.0, life: if is_ship { 0.5 } else { 0.3 }, a0: if is_ship { 0.5 } else { 0.45 } },
                    copy,
                    Transform { translation: xf.translation.truncate().extend(0.2), ..*xf },
                ));
            }
            None => {
                if let Some(kit) = kit.as_deref() {
                    spawn_ember(&mut commands, kit, xf.translation.truncate(), Vec2::ZERO, Ember {
                        life: 0.3,
                        size0: 7.0,
                        size1: 2.0,
                        col0: LinearRgba::new(0.7, 0.9, 1.6, 0.8),
                        col1: LinearRgba::new(0.3, 0.4, 1.0, 0.0),
                        z: 0.2,
                        ..default()
                    });
                }
            }
        }
    }
}

/// Un-launch implosions: sparks rush into the muzzle and wink out.
#[allow(clippy::too_many_arguments)]
fn draw_events(
    mut fx: ResMut<RwFx>,
    mut events: ResMut<RewindEvents>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    kit: Option<Res<FxKit>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    let list = std::mem::take(&mut events.0);
    if list.is_empty() {
        return;
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let mut sounds = 0;
    for (pos, key) in list {
        if !fx.seen.insert(key) {
            continue;
        }
        let at = render_pos(pos, focus);
        spawn_light_decay(&mut commands, at, Vec3::new(0.7, 0.85, 1.0), 120.0, 1.2, 0.25);
        if sounds < 3 {
            sounds += 1;
            commands.spawn((AudioPlayer::<AudioSource>(assets.load("ultimate/tausl_unlaunch.wav")), PlaybackSettings::DESPAWN));
        }
        let Some(kit) = kit.as_deref() else { continue };
        let n = 14;
        for i in 0..n {
            let a = (i as f32 + 0.5 * (key % 7) as f32 / 7.0) / n as f32 * std::f32::consts::TAU;
            let r = 46.0 + 14.0 * ((i * 5 % 3) as f32);
            let life = 0.28;
            let dir = Vec2::from_angle(a);
            spawn_ember(&mut commands, kit, at + dir * r, -dir * r / life, Ember {
                life,
                size0: 3.0,
                size1: 7.0,
                col0: LinearRgba::new(0.6, 0.85, 1.8, 0.0),
                col1: LinearRgba::new(1.6, 1.8, 2.4, 1.0),
                stretch: 0.04,
                z: 0.55,
                ..default()
            });
        }
        spawn_ember(&mut commands, kit, at, Vec2::ZERO, Ember {
            life: 0.32,
            size0: 4.0,
            size1: 34.0,
            col0: LinearRgba::new(0.4, 0.6, 1.4, 0.0),
            col1: LinearRgba::new(1.4, 1.6, 2.2, 0.9),
            fade_in: 0.8,
            z: 0.56,
            ..default()
        });
    }
    if fx.seen.len() > 2048 {
        fx.seen.clear();
    }
}

/// Audio: slow the sinks in the slow-down, swap the music for its
/// reversed copy in the reverse, then put everything back.
#[allow(clippy::too_many_arguments)]
fn draw_audio(
    state: Res<UltimateState>,
    rclock: Res<UltRenderClock>,
    mut fx: ResMut<RwFx>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut rate: Option<ResMut<crate::audio::MusicRate>>,
    mut sinks: Query<(Entity, &mut AudioSink), Without<RwMusic>>,
    mut rev: Query<&mut AudioSink, With<RwMusic>>,
) {
    let t = render_phase_t(&state, &rclock);
    let on = ours(&state);
    let phase = if on { state.phase } else { UltimatePhase::Idle };
    let (speed, gain) = match phase {
        RewindSlow => (1.0 - 0.6 * smooth(t / SLOW_S), 1.0),
        RewindReverse => (1.0, 0.0),
        _ => (1.0, 1.0),
    };
    if let Some(r) = rate.as_mut() {
        if r.speed != speed || r.gain != gain {
            r.speed = speed;
            r.gain = gain;
        }
    }
    if phase == RewindSlow {
        for (e, s) in &mut sinks {
            s.set_speed(speed.max(0.3));
            if !fx.slowed.contains(&e) {
                fx.slowed.push(e);
            }
        }
    } else if !fx.slowed.is_empty() {
        for e in std::mem::take(&mut fx.slowed) {
            if let Ok((_, s)) = sinks.get_mut(e) {
                s.set_speed(1.0);
            }
        }
    }
    if phase == RewindReverse {
        let e = *fx.music.get_or_insert_with(|| {
            commands
                .spawn((
                    RwMusic,
                    AudioPlayer::<AudioSource>(assets.load("ultimate/tausl_music_rev.mp3")),
                    PlaybackSettings::LOOP.with_speed(0.85).with_volume(bevy::audio::Volume::Linear(0.0)),
                ))
                .id()
        });
        if let Ok(mut s) = rev.get_mut(e) {
            s.set_volume(bevy::audio::Volume::Linear((t / 0.35).min(1.0) * 0.9));
        }
    } else if let Some(e) = fx.music.take() {
        commands.entity(e).try_despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_shrinks_with_hits_but_not_below_half() {
        assert_eq!(span_for(0), SPAN_MAX);
        assert!(span_for(1) < SPAN_MAX && span_for(1) % 2 == 0);
        assert_eq!(span_for(9), span_for(2));
        assert_eq!(span_for(2), SPAN_MAX / 2);
        assert!(rewound(REVERSE_TICKS - 1) >= 0.9999);
        assert!(slow_scale(SLOW_TICKS) <= SLOWEST + 1e-4);
    }

    #[test]
    fn trail_interpolates_and_caps() {
        let mut t = TimeTrail::default();
        for i in 0..(CAP as u64 + 10) {
            t.push(i * 2, Sample { pos: Vec2::new(i as f32, 0.0), aux: i as f32, ..default() });
        }
        assert_eq!(t.samples.len(), CAP);
        let newest = t.newest as f32;
        let s = t.sample(newest - 3.0).unwrap();
        assert!((s.pos.x - (t.samples[0].pos.x - 1.5)).abs() < 1e-3);
        // Clamped at the oldest sample.
        let old = t.sample(-1e6).unwrap();
        assert_eq!(old.aux, t.samples.back().unwrap().aux);
    }
}
