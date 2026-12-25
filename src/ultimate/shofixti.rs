//! Shofixti hyper combo: the Glory comet.
//!
//! The most dramatic combo in the game, for the weakest ship:
//!
//! 1. **Overload** (frozen, 2.4 s): the Scout glows red- then white-hot,
//!    shedding embers, while the screen shakes harder than anywhere else
//!    in the game ("Warning. System overload.").
//! 2. **Comet** (time running, 0.75 s): it becomes a white-hot comet with
//!    a long wild tail and flies at ridiculous speed into the planet along
//!    a gentle arc (a quadratic Bézier whose control point sits ~18% of
//!    the distance off to one side). It smashes any asteroid in its way.
//! 3. **Impact** (frozen freeze-frame, 0.45 s): a blinding flash swells
//!    over the planet while everything holds still.
//! 4. **Burst** (time running): the planet shatters into 50 shards cut
//!    from its own texture. 42 burst out in a wide fan and then curve
//!    toward the enemy for a second, each at its own spot around where the
//!    enemy will be, so they rake a whole patch of space; the rest fly
//!    everywhere. A shard that touches an enemy ship deals 2-3 damage and
//!    explodes; shards and asteroids destroy each other. After that second
//!    they fly straight: change course late and the pattern misses.
//! 5. **Aftermath** (time running, 3.4 s): the Scout is gone from sight and
//!    can't act or be hit, but isn't counted dead until this ends, so the
//!    shards get to land before the round is decided. If they finish the
//!    last enemy, both ships die together (a draw).
//!
//! The planet is gone while the shards fly and re-forms 13 s later (it
//! fades back in), so the gravity well returns for the rest of the match.
//! Removing and restoring it is sim state: the planet entity is
//! `sim_despawn`ed and re-spawned from [`PlanetShatter`] (a rolled-back
//! resource) on a fixed tick. With no planet in the arena the comet hits
//! the nearest enemy instead and the burst throws asteroid-coloured
//! shards from there.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, h01, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KZER};
use super::{render_phase_t, render_pos, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateState, UltimateVariant, DT};
use super::warp::Kind;
use crate::fxlab::{spawn_ember, Ember, FxKit, ShotFx};
use crate::rollback::{SimDespawnExt, SimTick};
use crate::ship::{Planet, Ship};

pub(super) const SHOSC_OVERLOAD_S: f32 = 2.4;
pub(super) const SHOSC_COMET_S: f32 = 0.75;
pub(super) const SHOSC_IMPACT_S: f32 = 0.45;
/// Time running after the burst, before the cinematic lets go.
pub(super) const SHOSC_BURST_S: f32 = 0.6;
/// The shards hunt; the Scout is counted dead when this is over.
pub(super) const SHOSC_AFTERMATH_S: f32 = 3.4;

const SHARDS: usize = 50;
/// Of which this many are thrown toward nearby enemies.
const AIMED_SHARDS: usize = 42;
/// Enemies within this range of the impact draw aimed shards.
const AIM_RANGE: f32 = 4000.0;
/// Half-width of the fan they burst out in (radians).
const AIM_FAN: f32 = 1.1;
/// How long they curve toward the enemy, and how sharply (rad/s).
const SEEK_S: f32 = 1.1;
const SEEK_TURN: f32 = 2.6;
/// Radius of the patch round the enemy they rake.
const RAKE: f32 = 420.0;
const SHARD_SPEED_MIN: f32 = 350.0;
const SHARD_SPEED_MAX: f32 = 1250.0;
/// Shards never expire: they drift round the arena until they hit
/// something (an enemy ship or an asteroid). They are swept with the other
/// sim entities when the match ends.
const SHARD_LIFE_S: f32 = f32::INFINITY;
/// The planet comes back this long after it shatters.
const REFORM_S: f32 = 13.0;
/// ...fading in over this long.
const REFORM_FADE_S: f32 = 1.5;
/// Sideways offset of the comet's arc, as a fraction of the distance.
const ARC: f32 = 0.18;

/// The shattered planet, waiting to re-form (rolled back).
#[derive(Resource, Default, Clone)]
pub struct PlanetShatter {
    pub gone: Option<GonePlanet>,
    /// Sim tick the planet last re-formed on (drives its fade-in).
    pub reformed_tick: Option<u64>,
}

#[derive(Clone)]
pub struct GonePlanet {
    pub pos: Vec2,
    pub planet: Planet,
    pub image: Option<String>,
    pub reform_tick: u64,
}

/// A shard of the shattered planet: a sensor that hurts enemy ships.
#[derive(Component, Debug, Clone)]
pub struct PlanetShard {
    pub owner_slot: usize,
    pub damage: i32,
    pub life_s: f32,
    /// Seconds left curving toward the nearest enemy.
    pub seek_s: f32,
    /// The spot it aims for, relative to that enemy.
    pub miss: Vec2,
}

/// Is the Scout out of sight (shattered with its planet, not yet dead)?
pub(super) fn vanished(state: &UltimateState) -> bool {
    state.variant == UltimateVariant::Shofixti
        && matches!(state.phase, UltimatePhase::ShofixtiNova | UltimatePhase::ShofixtiAftermath)
}

pub(super) fn build(app: &mut App) {
    app.init_resource::<PlanetShatter>()
        .init_resource::<ShoscFx>()
        .add_systems(OnEnter(crate::AppState::InMatch), reset_shatter.before(crate::ship::spawn_match))
        .add_systems(OnEnter(crate::AppState::Resetting), reset_shatter)
        .add_systems(
            FixedUpdate,
            mute_vanished
                .in_set(crate::input::SlotInputProducerSet)
                .after(crate::input::gather_slot_inputs)
                .after(crate::detcheck::scripted_inputs)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(
            FixedUpdate,
            (tick_shosc_comet, tick_shosc_burst, tick_planet_shards, handle_shard_hits, hold_vanished, tick_planet_reform)
                .chain()
                .run_if(crate::netcode::role_is_authoritative)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, (drive_shosc_fx, tick_shocks, fade_shards_and_planet).after(super::sync_ultimate_fx));
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_resource::<PlanetShatter>().rollback_component::<PlanetShard>();
}

fn reset_shatter(mut s: ResMut<PlanetShatter>) {
    *s = PlanetShatter::default();
}

/// The vanished Scout takes no orders.
fn mute_vanished(state: Res<UltimateState>, ships: Query<&Ship>, mut inputs: ResMut<crate::input::SlotInputs>) {
    if !vanished(&state) {
        return;
    }
    let Some(slot) = state.player_entity.and_then(|e| ships.get(e).ok()).map(|s| s.player_slot.min(3)) else { return };
    inputs.held[slot] = default();
    inputs.just_pressed[slot] = default();
}

/// Keep the vanished Scout still, untouchable and on its last crew member
/// until the aftermath ends (`exit_cinematic` then ends it) or until no
/// enemy is left to hit, when it goes with them.
#[allow(clippy::type_complexity)]
fn hold_vanished(
    state: Res<UltimateState>,
    mut commands: Commands,
    mut ships: Query<(Entity, &Ship, &mut crate::ship::Crew, &mut LinearVelocity, &mut AngularVelocity, Has<super::Swallowed>)>,
) {
    if !vanished(&state) {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Some(slot) = ships.get(p1).ok().map(|s| s.1.player_slot) else { return };
    let enemy_left = ships.iter().any(|(_, s, c, ..)| c.current > 0 && crate::ship::hostile(s.player_slot, slot));
    let Ok((_, _, mut crew, mut v, mut w, held)) = ships.get_mut(p1) else { return };
    if !held {
        // Its collision layers are emptied while it wears this (`zfp`).
        commands.entity(p1).try_insert(super::Swallowed { by: p1 });
    }
    v.0 = Vec2::ZERO;
    w.0 = 0.0;
    let left = i32::from(enemy_left);
    if crew.current != left {
        crew.current = left;
    }
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

/// Point and tangent on the comet's arc at `u` (0..1), relative to its
/// start (`from`, `ctrl`, `to` are sim positions; the path is built with
/// minimum-image offsets).
fn bezier(state: &UltimateState, u: f32) -> (Vec2, Vec2) {
    let (a, c, b) = (Vec2::ZERO, state.shosc_ctrl - state.shosc_from, state.shosc_to - state.shosc_from);
    let p = a * (1.0 - u) * (1.0 - u) + c * 2.0 * u * (1.0 - u) + b * u * u;
    let d = (c - a) * 2.0 * (1.0 - u) + (b - c) * 2.0 * u;
    (state.shosc_from + p, d)
}

/// The comet's progress along its arc after `t` seconds: it kicks off
/// fast and still speeds up.
fn comet_u(t: f32) -> f32 {
    (t / SHOSC_COMET_S).clamp(0.0, 1.0).powf(1.3)
}

/// Comet (FixedUpdate): on the first tick, aim the arc at the planet's
/// near surface (or the nearest enemy without a planet); then fly the
/// Scout along it, smashing asteroids it passes through.
#[allow(clippy::type_complexity)]
fn tick_shosc_comet(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    rand: crate::rng::SimRand,
    mut ships: Query<(Entity, &Ship, &mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity)>,
    planets: Query<(Entity, &Position, &Planet), Without<Ship>>,
    asteroids: Query<(Entity, &Position), (With<crate::ship::Asteroid>, Without<Ship>)>,
) {
    if state.variant != UltimateVariant::Shofixti || state.phase != UltimatePhase::ShofixtiComet {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    if state.phase_ticks == 0 {
        let Ok((_, firer, pos, ..)) = ships.get(p1) else { return };
        let (from, slot) = (pos.0, firer.player_slot);
        let planet = planets
            .iter()
            .map(|(e, p, pl)| (crate::physics::min_image(p.0 - from).length_squared(), p.0.x, p.0.y, e, p.0, pl.radius))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2)));
        let (delta, stop_short, planet_e) = match planet {
            Some((_, _, _, e, p, r)) => (crate::physics::min_image(p - from), r * 0.85, Some(e)),
            None => {
                let enemy = ships
                    .iter()
                    .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
                    .map(|(_, s, p, ..)| (crate::physics::min_image(p.0 - from), s.player_slot, crate::rng::ship_key(s.player_slot, p.0)))
                    .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
                    .map(|t| t.0);
                (enemy.unwrap_or(Vec2::Y * 900.0), 20.0, None)
            }
        };
        let len = delta.length().max(1.0);
        let to = delta * ((len - stop_short).max(len * 0.5) / len);
        let mut rng = rand.keyed(crate::rng::salt("shosc_comet"), crate::rng::ship_key(slot, from));
        let side = if rng.bool() { 1.0 } else { -1.0 };
        state.shosc_from = from;
        state.shosc_to = from + to;
        state.shosc_ctrl = from + to * 0.5 + to.perp().normalize_or_zero() * side * ARC * len;
        state.shosc_planet = planet_e;
    }
    let (p, d) = bezier(&state, comet_u((state.phase_ticks + 1) as f32 * DT));
    let Ok((_, _, mut pos, mut rot, mut vel, mut av)) = ships.get_mut(p1) else { return };
    pos.0 = wrap_pos(p);
    *rot = Rotation::radians((-d.x).atan2(d.y));
    vel.0 = Vec2::ZERO;
    av.0 = 0.0;
    for (e, ap) in &asteroids {
        if crate::physics::min_image(ap.0 - p).length() < 50.0 {
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ap.0, 24.0);
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
        }
    }
}

/// Burst (FixedUpdate, first tick): shatter the planet into shards, take
/// it out of the sim until it re-forms, and end the Scout.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn tick_shosc_burst(
    state: Res<UltimateState>,
    tick: Res<SimTick>,
    mut shatter: ResMut<PlanetShatter>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    rand: crate::rng::SimRand,
    ships: Query<(Entity, &Ship, &Position)>,
    planets: Query<(&Position, &Planet, Option<&Sprite>), Without<Ship>>,
) {
    if state.variant != UltimateVariant::Shofixti || state.phase != UltimatePhase::ShofixtiNova || state.phase_ticks != 0 {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, firer, fpos)) = ships.get(p1) else { return };
    let slot = firer.player_slot;
    let planet = state.shosc_planet.and_then(|e| planets.get(e).ok().map(|p| (e, p)));
    let (centre, radius, image) = match planet {
        Some((e, (pp, pl, sprite))) => {
            let path = sprite.and_then(|s| assets.get_path(&s.image)).map(|p| p.path().to_string_lossy().into_owned());
            shatter.gone = Some(GonePlanet {
                pos: pp.0,
                planet: pl.clone(),
                image: path.clone(),
                reform_tick: tick.0 + (REFORM_S / DT) as u64,
            });
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
            (pp.0, pl.radius, path)
        }
        None => (fpos.0, 40.0, None),
    };
    // Enemies near enough to draw aimed shards, in a stable order.
    let mut enemies: Vec<(usize, u64, Vec2)> = ships
        .iter()
        .filter(|(e, s, _)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
        .map(|(_, s, p)| (s.player_slot, crate::rng::ship_key(s.player_slot, p.0), crate::physics::min_image(p.0 - centre)))
        .filter(|t| t.2.length() < AIM_RANGE)
        .collect();
    enemies.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut rng = rand.keyed(crate::rng::salt("shosc_shards"), crate::rng::pos_key(centre));
    let image = image.map(|p| assets.load::<Image>(p));
    for i in 0..SHARDS {
        let base = if i < AIMED_SHARDS && !enemies.is_empty() {
            // A wide fan toward the enemy; `tick_planet_shards` curves them in.
            let d = enemies[i % enemies.len()].2;
            d.y.atan2(d.x) + rng.signed_unit() * AIM_FAN
        } else {
            rng.f32() * std::f32::consts::TAU
        };
        let dir = Vec2::from_angle(base);
        let aimed = i < AIMED_SHARDS && !enemies.is_empty();
        // Fast enough to arrive before the aftermath ends.
        let speed_min = if aimed { 750.0 } else { SHARD_SPEED_MIN };
        // Denser near the enemy, thinning out to the edge of the patch.
        let miss = Vec2::from_angle(rng.f32() * std::f32::consts::TAU) * rng.f32().powf(0.7) * RAKE;
        let speed = speed_min + rng.f32() * (SHARD_SPEED_MAX - speed_min);
        let size = 12.0 + rng.f32() * 18.0;
        let spin = (2.0 + rng.f32() * 9.0) * if rng.bool() { 1.0 } else { -1.0 };
        let at = wrap_pos(centre + dir * radius * (0.2 + 0.6 * rng.f32()));
        // A piece of the planet's own picture (its texture is 200×200).
        let cut = Vec2::new(100.0, 100.0) + Vec2::from_angle(rng.f32() * std::f32::consts::TAU) * rng.f32() * 60.0;
        let sprite = match &image {
            Some(img) => Sprite {
                image: img.clone(),
                rect: Some(Rect::from_center_size(cut, Vec2::splat(size * 1.6))),
                custom_size: Some(Vec2::splat(size)),
                ..default()
            },
            None => Sprite {
                image: assets.load(format!("asteroids/astero{:02}.png", 1 + i % 64)),
                color: Color::srgb(0.9, 0.6, 0.4),
                custom_size: Some(Vec2::splat(size)),
                ..default()
            },
        };
        commands.spawn((
            PlanetShard { owner_slot: slot, damage: if size > 24.0 { 3 } else { 2 }, life_s: SHARD_LIFE_S, seek_s: if aimed { SEEK_S } else { 0.0 }, miss },
            ShotFx { color: Vec3::new(2.0, 0.9, 0.35), flash: 0.0, tracer: size * 0.7, smoke: true },
            sprite,
            Transform::from_translation(at.extend(0.48)),
            RigidBody::Dynamic,
            Collider::circle(size * 0.42),
            Sensor,
            Mass(0.5),
            Position(at),
            Rotation::radians(base),
            LinearVelocity(dir * speed),
            AngularVelocity(spin),
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ));
    }
}

/// Curve seeking shards toward their spot round the nearest enemy, leading
/// it. Count shards down; spent ones vanish (they fade on the render side).
/// With `SHARD_LIFE_S` infinite this never fires, but keeps a finite
/// lifetime easy to restore.
#[allow(clippy::type_complexity)]
fn tick_planet_shards(
    mut commands: Commands,
    mut q: Query<(Entity, &mut PlanetShard, &Position, &mut LinearVelocity), Without<Ship>>,
    ships: Query<(&Ship, &Position, &LinearVelocity), Without<crate::ship::Invisible>>,
) {
    for (e, mut s, pos, mut vel) in &mut q {
        if s.seek_s > 0.0 {
            s.seek_s -= DT;
            let target = ships
                .iter()
                .filter(|(ship, ..)| crate::ship::hostile(ship.player_slot, s.owner_slot))
                .map(|(ship, p, v)| (crate::physics::min_image(p.0 - pos.0), ship.player_slot, crate::rng::ship_key(ship.player_slot, p.0), v.0))
                .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            let speed = vel.0.length();
            if let (Some((d, _, _, tv)), true) = (target, speed > 1.0) {
                let d = d + s.miss;
                let lead = super::intercept_time(d, tv, speed).unwrap_or(0.0).min(2.5);
                let aim = d + tv * lead;
                let turn = vel.0.angle_to(aim).clamp(-SEEK_TURN * DT, SEEK_TURN * DT);
                if turn.is_finite() {
                    vel.0 = Vec2::from_angle(turn).rotate(vel.0);
                }
            }
        }
        s.life_s -= DT;
        if s.life_s <= 0.0 {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
        }
    }
}

/// A shard touching an enemy ship hurts it (shield-scaled) and explodes;
/// a shard and an asteroid destroy each other. Ships on the Scout's side
/// are never hit.
#[allow(clippy::too_many_arguments)]
fn handle_shard_hits(
    mut commands: Commands,
    mut reader: MessageReader<CollisionStart>,
    shards: Query<(&PlanetShard, &Position)>,
    ships: Query<&Ship>,
    asteroids: Query<&Position, With<crate::ship::Asteroid>>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
    assets: Res<AssetServer>,
) {
    let mut gone = bevy::platform::collections::HashSet::<Entity>::default();
    for ev in reader.read() {
        let (shard_e, other) = if shards.contains(ev.collider1) {
            (ev.collider1, ev.collider2)
        } else if shards.contains(ev.collider2) {
            (ev.collider2, ev.collider1)
        } else {
            continue;
        };
        if gone.contains(&shard_e) || gone.contains(&other) {
            continue;
        }
        let Ok((shard, spos)) = shards.get(shard_e) else { continue };
        if let Ok(ship) = ships.get(other) {
            if !crate::ship::hostile(ship.player_slot, shard.owner_slot) {
                continue;
            }
            let factor = shields.get(other).map(|s| s.damage_factor).unwrap_or(1.0);
            let dmg = ((shard.damage as f32 * factor).round() as i32).max(0);
            if let Ok(mut crew) = crews.get_mut(other) {
                crew.current = (crew.current - dmg).max(0);
            }
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, spos.0, 22.0);
        } else if let Ok(ap) = asteroids.get(other) {
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ap.0, 24.0);
            gone.insert(other);
            if let Ok(mut ec) = commands.get_entity(other) {
                ec.sim_despawn();
            }
        } else {
            continue;
        }
        gone.insert(shard_e);
        if let Ok(mut ec) = commands.get_entity(shard_e) {
            ec.sim_despawn();
        }
    }
}

/// Bring the planet back on its tick (same body as `ship::spawn_planet`).
fn tick_planet_reform(tick: Res<SimTick>, mut shatter: ResMut<PlanetShatter>, mut commands: Commands, assets: Res<AssetServer>) {
    let Some(g) = shatter.gone.as_ref().filter(|g| tick.0 >= g.reform_tick).cloned() else { return };
    let visual = g.planet.radius * 2.0;
    commands.spawn((
        Sprite {
            image: assets.load(g.image.unwrap_or_else(|| "ui/planet_01.png".to_string())),
            color: Color::WHITE.with_alpha(0.0),
            custom_size: Some(Vec2::splat(visual)),
            ..default()
        },
        Transform::from_translation(g.pos.extend(0.05)),
        RigidBody::Static,
        Collider::circle(g.planet.radius),
        Restitution::new(0.4),
        Friction::new(0.0),
        Position(g.pos),
        CollisionEventsEnabled,
        CollidingEntities::default(),
        g.planet,
    ));
    shatter.gone = None;
    shatter.reformed_tick = Some(tick.0);
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct ShoscFx {
    key: Option<(Entity, u64)>,
    glow: Option<(Entity, Handle<HyperBeamMaterial>)>,
    tail: Option<(Entity, Handle<HyperBeamMaterial>)>,
    flash: Option<(Entity, Handle<HyperBeamMaterial>)>,
    /// One-shots done this cinematic: sounds (bits 0-3), burst (4).
    done: u8,
    emit: f32,
    n: u32,
    /// Where the impact happened (render space).
    impact_at: Vec2,
}

const HOT: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 1.0, 1.0),
    mid: Vec3::new(1.0, 0.75, 0.35),
    edge: Vec3::new(1.0, 0.25, 0.05),
    body_r: 0.42,
    ..KZER
};

/// A self-running shockwave ring / flash (outlives the cinematic, which
/// ends as soon as the Scout dies).
#[derive(Component)]
struct ShoscShock {
    age: f32,
    life: f32,
    size0: f32,
    size1: f32,
    peak: f32,
    style: f32,
    mat: Handle<HyperBeamMaterial>,
}

fn spawn_shock(commands: &mut Commands, meshes: &UltimateMeshes, mats: &mut Assets<HyperBeamMaterial>, at: Vec2, style: f32, size: (f32, f32), life: f32, peak: f32, z: f32) {
    let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
    commands.spawn((
        HyperBeamQuad,
        Mesh2d(meshes.quad.clone()),
        MeshMaterial2d(mat.clone()),
        Transform::from_translation(at.extend(z)).with_scale(Vec3::splat(size.0)),
        ShoscShock { age: 0.0, life, size0: size.0, size1: size.1, peak, style, mat },
    ));
}

fn tick_shocks(mut commands: Commands, time: Res<Time<Real>>, mut mats: ResMut<Assets<HyperBeamMaterial>>, mut q: Query<(Entity, &mut ShoscShock, &mut Transform)>) {
    let dt = time.delta_secs().min(0.05);
    let now = time.elapsed_secs();
    for (e, mut s, mut xf) in &mut q {
        s.age += dt;
        if s.age >= s.life {
            commands.entity(e).try_despawn();
            continue;
        }
        let k = s.age / s.life;
        let grow = 1.0 - (1.0 - k).powi(3);
        let size = s.size0 + (s.size1 - s.size0) * grow;
        xf.scale = Vec3::new(size, size, 1.0);
        if let Some(m) = mats.get_mut(&s.mat) {
            m.u = beam_uniform(&HOT, s.style, now, s.peak * (1.0 - k).powf(1.5), 1.0, 7.0, 0.0);
        }
    }
}

fn play(commands: &mut Commands, assets: &AssetServer, path: &'static str) {
    commands.spawn((AudioPlayer::<AudioSource>(assets.load(path)), PlaybackSettings::DESPAWN));
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn drive_shosc_fx(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<ShoscFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    ships: Query<&Position, With<Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<HyperBeamQuad>)>,
    mut quads: Query<(&mut Transform, &mut Visibility), (With<HyperBeamQuad>, Without<ShoscShock>)>,
    kit: Option<Res<FxKit>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
    mut wrecks: Option<ResMut<crate::fxlab::Wrecks>>,
    mut warp: ResMut<super::warp::Warp>,
) {
    use std::f32::consts::TAU;
    let phase = state.phase;
    let active = state.variant == UltimateVariant::Shofixti
        && matches!(
            phase,
            UltimatePhase::ShofixtiCharging | UltimatePhase::ShofixtiComet | UltimatePhase::ShofixtiImpact | UltimatePhase::ShofixtiNova | UltimatePhase::ShofixtiAftermath
        );
    let key = state.key();
    if !active || fx.key != key {
        let f = &mut *fx;
        for (e, _) in f.glow.take().into_iter().chain(f.tail.take()).chain(f.flash.take()) {
            commands.entity(e).try_despawn();
        }
        *fx = ShoscFx::default();
        if !active {
            return;
        }
        fx.key = key;
    }
    let Some(p1) = state.player_entity else { return };
    // Its own death blast would double the impact: skip it.
    if matches!(phase, UltimatePhase::ShofixtiImpact | UltimatePhase::ShofixtiNova | UltimatePhase::ShofixtiAftermath) {
        if let Some(w) = wrecks.as_mut() {
            w.suppress(p1);
        }
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let ship_at = ships.get(p1).ok().map(|p| render_pos(p.0, focus));
    let t = render_phase_t(&state, &clock);
    let now = time.elapsed_secs();
    let dt = time.delta_secs().min(0.05);
    let mut quad = |z: f32, mats: &mut Assets<HyperBeamMaterial>| {
        let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
        let e = commands
            .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_xyz(0.0, 0.0, z), Visibility::Hidden))
            .id();
        (e, mat)
    };
    if fx.glow.is_none() {
        fx.glow = Some(quad(0.66, &mut mats));
    }
    if fx.tail.is_none() {
        fx.tail = Some(quad(0.64, &mut mats));
    }
    if fx.flash.is_none() {
        fx.flash = Some(quad(0.7, &mut mats));
    }
    let (glow_e, glow_m) = fx.glow.clone().unwrap();
    let (tail_e, tail_m) = fx.tail.clone().unwrap();
    let (flash_e, flash_m) = fx.flash.clone().unwrap();
    let hide = |e: Entity, quads: &mut Query<(&mut Transform, &mut Visibility), (With<HyperBeamQuad>, Without<ShoscShock>)>| {
        if let Ok((_, mut v)) = quads.get_mut(e) {
            *v = Visibility::Hidden;
        }
    };

    // Sounds, once each per cinematic.
    let once = |bit: u8, fx: &mut ShoscFx| {
        let new = fx.done & (1 << bit) == 0;
        fx.done |= 1 << bit;
        new
    };
    match phase {
        UltimatePhase::ShofixtiCharging => {
            if once(0, &mut fx) {
                play(&mut commands, &assets, "ultimate/shosc_overload.wav");
            }
            if t >= 0.15 && once(1, &mut fx) {
                play(&mut commands, &assets, "ultimate/shosc_warning.wav");
            }
        }
        UltimatePhase::ShofixtiComet => {
            if once(2, &mut fx) {
                play(&mut commands, &assets, "ultimate/shosc_comet.wav");
            }
        }
        UltimatePhase::ShofixtiImpact => {
            if once(3, &mut fx) {
                play(&mut commands, &assets, "ultimate/shosc_shatter.wav");
            }
        }
        _ => {}
    }

    let Some(kit) = kit else { return };
    let white = LinearRgba::new(3.0, 3.0, 3.0, 1.0);
    match phase {
        // ---- Overload: red-hot to white-hot, the hardest shake there is.
        UltimatePhase::ShofixtiCharging => {
            let Some(at) = ship_at else { return };
            let k = (t / SHOSC_OVERLOAD_S).clamp(0.0, 1.0);
            if let Some(s) = shake.as_mut() {
                s.pin(0.3 + 0.6 * k * k);
            }
            // Space itself sags toward the overloading hull.
            warp.lens(Kind::Haze, at, 160.0 + 260.0 * k, 4.0 + 12.0 * k, 0.0);
            warp.lens(Kind::Lens, at, 220.0 + 380.0 * k, -50.0 * k * k, 0.0);
            warp.grade(Vec3::new(1.35, 0.72, 0.5), 0.55 * k, 0.65 * k);
            warp.split(7.0 * k * k);
            let look = BeamSpec {
                core: Vec3::new(1.0, 0.6 + 0.4 * k, 0.4 + 0.6 * k),
                mid: Vec3::new(1.0, 0.25 + 0.5 * k, 0.05 + 0.3 * k),
                edge: Vec3::new(0.9, 0.08 + 0.2 * k, 0.02),
                ..HOT
            };
            if let Ok((mut xf, mut v)) = quads.get_mut(glow_e) {
                *v = Visibility::Visible;
                let flick = 1.0 + 0.15 * (now * 47.0).sin() + 0.1 * (now * 83.0).sin();
                let s = (70.0 + 330.0 * k * k) * flick;
                xf.translation = at.extend(0.66);
                xf.rotation = Quat::from_rotation_z(now * 2.0);
                xf.scale = Vec3::new(s, s, 1.0);
            }
            if let Some(m) = mats.get_mut(&glow_m) {
                m.u = beam_uniform(&look, 2.0, now, 0.8 + 2.6 * k, 1.0, 5.0, 0.0);
            }
            hide(tail_e, &mut quads);
            hide(flash_e, &mut quads);
            // Embers peeling off, faster and hotter as it builds.
            fx.emit += dt * (80.0 + 520.0 * k);
            while fx.emit >= 1.0 {
                fx.emit -= 1.0;
                fx.n = fx.n.wrapping_add(1);
                let a = h01(fx.n, 1) * TAU;
                let r = 14.0 + 20.0 * h01(fx.n, 2);
                let c0 = LinearRgba::new(2.0, 0.6 + 1.4 * k, 0.2 + 1.2 * k, 1.0);
                spawn_ember(&mut commands, &kit, at + Vec2::from_angle(a) * r, Vec2::from_angle(a) * (60.0 + 260.0 * h01(fx.n, 3) * (0.4 + k)), Ember {
                    life: 0.4 + 0.5 * h01(fx.n, 4),
                    size0: 3.0 + 6.0 * h01(fx.n, 5),
                    size1: 1.0,
                    col0: c0,
                    col1: LinearRgba::new(0.8, 0.1, 0.02, 0.0),
                    damp: 1.2,
                    stretch: 0.02,
                    z: 0.67,
                    ..default()
                });
            }
            if (now * 20.0) as u32 % 2 == 0 {
                crate::fxlab::spawn_light_decay(&mut commands, at, look.mid, 180.0 + 300.0 * k, 0.6 + 2.0 * k, 0.05);
            }
        }
        // ---- Comet: white-hot, with a long wild tail.
        UltimatePhase::ShofixtiComet => {
            let Some(at) = ship_at else { return };
            if let Some(s) = shake.as_mut() {
                s.pin(0.7);
            }
            warp.lens(Kind::Haze, at, 190.0, 14.0, 0.0);
            warp.grade(Vec3::new(1.3, 0.8, 0.55), 0.4, 0.5);
            warp.split(9.0);
            let (_, d) = bezier(&state, comet_u(t));
            let dir = d.normalize_or(Vec2::Y);
            let speed = d.length() / SHOSC_COMET_S;
            if let Ok((mut xf, mut v)) = quads.get_mut(glow_e) {
                *v = Visibility::Visible;
                let s = 110.0 * (1.0 + 0.08 * (now * 51.0).sin());
                xf.translation = at.extend(0.66);
                xf.scale = Vec3::new(s, s, 1.0);
            }
            if let Some(m) = mats.get_mut(&glow_m) {
                m.u = beam_uniform(&HOT, 2.0, now, 3.2, 1.0, 5.0, 0.0);
            }
            // The tail: a teardrop, its round head over the comet and its
            // point streaming back, growing in smoothly over the first 0.3 s.
            let g = {
                let x = (t / 0.3).clamp(0.0, 1.0);
                x * x * (3.0 - 2.0 * x)
            };
            let tail_len = 50.0 + 290.0 * g;
            if let Ok((mut xf, mut v)) = quads.get_mut(tail_e) {
                *v = Visibility::Visible;
                let w = (34.0 + 40.0 * g) * (1.0 + 0.04 * (now * 37.0).sin());
                // The head's centre (half a width in from the quad's front)
                // sits on the ship.
                xf.translation = (at - dir * (tail_len * 0.5 - w * 0.5)).extend(0.64);
                xf.rotation = Quat::from_rotation_z((-dir).y.atan2((-dir).x) - std::f32::consts::FRAC_PI_2);
                xf.scale = Vec3::new(w, tail_len, 1.0);
                if let Some(m) = mats.get_mut(&tail_m) {
                    m.u = beam_uniform(&HOT, 6.0, now, 0.3 + 1.4 * g, tail_len / w, 2.0, 0.2);
                }
            }
            hide(flash_e, &mut quads);
            // Embers left behind: a trail as long as the flight, wild.
            fx.emit += dt * 900.0;
            let side = dir.perp();
            while fx.emit >= 1.0 {
                fx.emit -= 1.0;
                fx.n = fx.n.wrapping_add(1);
                let back = h01(fx.n, 1) * speed * dt * 1.5;
                let off = (h01(fx.n, 2) - 0.5) * 50.0;
                let hotness = h01(fx.n, 3);
                let c0 = if hotness < 0.3 { white } else if hotness < 0.7 { LinearRgba::new(2.4, 1.4, 0.4, 1.0) } else { LinearRgba::new(2.0, 0.5, 0.1, 1.0) };
                let smoke = h01(fx.n, 9) < 0.12;
                spawn_ember(&mut commands, &kit, at - dir * back + side * off, side * (h01(fx.n, 4) - 0.5) * 420.0 - dir * 120.0, if smoke {
                    Ember {
                        life: 1.2 + 0.8 * h01(fx.n, 5),
                        size0: 30.0,
                        size1: 120.0,
                        col0: LinearRgba::new(0.5, 0.3, 0.2, 0.35),
                        col1: LinearRgba::new(0.1, 0.1, 0.1, 0.0),
                        damp: 0.8,
                        spin: (h01(fx.n, 6) - 0.5) * 2.0,
                        fade_in: 0.1,
                        smoke: Some((h01(fx.n, 7) * 4.0) as u8),
                        z: 0.3,
                        ..default()
                    }
                } else {
                    Ember {
                        life: 0.5 + 0.8 * h01(fx.n, 5),
                        size0: 8.0 + 22.0 * h01(fx.n, 6),
                        size1: 2.0,
                        col0: c0,
                        col1: LinearRgba::new(0.8, 0.12, 0.02, 0.0),
                        damp: 1.4,
                        stretch: 0.01,
                        z: 0.63,
                        ..default()
                    }
                });
            }
            crate::fxlab::spawn_light_decay(&mut commands, at, Vec3::new(1.0, 0.8, 0.5), 320.0, 2.5, 0.04);
            fx.impact_at = at;
        }
        // ---- Impact: freeze-frame, a blinding flash swelling over the planet.
        UltimatePhase::ShofixtiImpact => {
            let at = ship_at.unwrap_or(fx.impact_at);
            fx.impact_at = at;
            let k = (t / SHOSC_IMPACT_S).clamp(0.0, 1.0);
            if let Some(s) = shake.as_mut() {
                s.pin(1.1);
            }
            warp.lens(Kind::Lens, at, 700.0, 70.0 * k.sqrt(), 0.0);
            warp.grade(Vec3::new(1.3, 0.95, 0.7), 0.5, 0.4);
            warp.flash(0.45 * (1.0 - k));
            warp.split(14.0);
            hide(tail_e, &mut quads);
            hide(glow_e, &mut quads);
            if let Ok((mut xf, mut v)) = quads.get_mut(flash_e) {
                *v = Visibility::Visible;
                let s = 300.0 + 800.0 * k.sqrt();
                xf.translation = at.extend(0.7);
                xf.rotation = Quat::from_rotation_z(now * 0.5);
                xf.scale = Vec3::new(s, s, 1.0);
            }
            if let Some(m) = mats.get_mut(&flash_m) {
                m.u = beam_uniform(&HOT, 2.0, now, 2.6 * (1.0 - 0.3 * k), 1.0, 9.0, 0.0);
            }
            crate::fxlab::spawn_light_decay(&mut commands, at, Vec3::ONE, 900.0, 3.0, 0.05);
        }
        // ---- Burst: shockwaves and a storm of debris (fire-and-forget,
        // since the cinematic ends with the Scout).
        UltimatePhase::ShofixtiNova | UltimatePhase::ShofixtiAftermath => {
            let since = if phase == UltimatePhase::ShofixtiNova { t } else { SHOSC_BURST_S + t };
            let ease = (1.0 - since / (SHOSC_BURST_S + SHOSC_AFTERMATH_S)).clamp(0.0, 1.0);
            warp.grade(Vec3::new(1.25, 0.85, 0.65), 0.45 * ease, 0.4 * ease);
            warp.split(10.0 * (1.0 - since / 1.2).max(0.0));
            warp.flash(0.4 * (1.0 - since / 0.25).max(0.0));
            // The planet's molten heart lingers, cooling.
            warp.lens(Kind::Haze, fx.impact_at, 320.0, 13.0 * ease, 0.0);
            fx.emit += dt * 90.0 * ease;
            while fx.emit >= 1.0 {
                fx.emit -= 1.0;
                fx.n = fx.n.wrapping_add(1);
                let dir = Vec2::from_angle(h01(fx.n, 1) * TAU);
                spawn_ember(&mut commands, &kit, fx.impact_at + dir * 110.0 * h01(fx.n, 2), dir * (30.0 + 90.0 * h01(fx.n, 3)), Ember {
                    life: 0.7 + 0.9 * h01(fx.n, 4),
                    size0: 6.0 + 12.0 * h01(fx.n, 5),
                    size1: 1.0,
                    col0: LinearRgba::new(2.2, 0.9 * ease + 0.3, 0.2, 1.0),
                    col1: LinearRgba::new(0.7, 0.08, 0.02, 0.0),
                    damp: 0.8,
                    z: 0.45,
                    ..default()
                });
            }
            hide(tail_e, &mut quads);
            hide(glow_e, &mut quads);
            hide(flash_e, &mut quads);
            if once(4, &mut fx) {
                let at = fx.impact_at;
                warp.shock(at, 3000.0, 1.5, 110.0);
                warp.shock(at, 1700.0, 1.1, 70.0);
                if let Some(s) = shake.as_mut() {
                    s.pin(1.1);
                }
                spawn_shock(&mut commands, &meshes, &mut mats, at, 2.0, (1100.0, 1900.0), 0.6, 2.6, 0.7);
                spawn_shock(&mut commands, &meshes, &mut mats, at, 5.0, (250.0, 4200.0), 1.1, 3.0, 0.69);
                spawn_shock(&mut commands, &meshes, &mut mats, at, 5.0, (150.0, 2600.0), 1.4, 2.0, 0.69);
                crate::fxlab::spawn_light_decay(&mut commands, at, Vec3::new(1.0, 0.85, 0.6), 1600.0, 4.0, 0.35);
                for i in 0..420u32 {
                    fx.n = fx.n.wrapping_add(1);
                    let dir = Vec2::from_angle(h01(fx.n, i) * TAU);
                    let fast = h01(fx.n, i + 5);
                    let smoke = i % 7 == 0;
                    spawn_ember(&mut commands, &kit, at + dir * 60.0 * h01(fx.n, 3), dir * (200.0 + 1700.0 * fast), if smoke {
                        Ember {
                            life: 1.6 + 1.2 * h01(fx.n, 4),
                            size0: 50.0,
                            size1: 200.0,
                            col0: LinearRgba::new(0.55, 0.32, 0.2, 0.45),
                            col1: LinearRgba::new(0.1, 0.1, 0.1, 0.0),
                            damp: 1.6,
                            spin: (h01(fx.n, 6) - 0.5) * 2.0,
                            fade_in: 0.05,
                            smoke: Some((h01(fx.n, 7) * 4.0) as u8),
                            z: 0.31,
                            ..default()
                        }
                    } else {
                        Ember {
                            life: 0.5 + 1.1 * h01(fx.n, 4),
                            size0: 6.0 + 18.0 * h01(fx.n, 6),
                            size1: 1.0,
                            col0: if fast > 0.6 { white } else { LinearRgba::new(2.4, 1.0, 0.3, 1.0) },
                            col1: LinearRgba::new(0.9, 0.15, 0.03, 0.0),
                            damp: 1.1,
                            stretch: 0.012,
                            z: 0.65,
                            ..default()
                        }
                    });
                }
            }
        }
        _ => {}
    }
}

/// Shards fade out at the end of their life; the re-formed planet fades
/// back in.
fn fade_shards_and_planet(
    tick: Res<SimTick>,
    shatter: Res<PlanetShatter>,
    mut shards: Query<(&PlanetShard, &mut Sprite), Without<Planet>>,
    mut planets: Query<&mut Sprite, (With<Planet>, Without<PlanetShard>)>,
) {
    for (s, mut sp) in &mut shards {
        let a = (s.life_s / 0.6).clamp(0.0, 1.0);
        sp.color = sp.color.with_alpha(a);
    }
    if let Some(t0) = shatter.reformed_tick {
        let a = ((tick.0.saturating_sub(t0)) as f32 * DT / REFORM_FADE_S).clamp(0.0, 1.0);
        for mut sp in &mut planets {
            if sp.color.alpha() < 1.0 || a < 1.0 {
                sp.color = sp.color.with_alpha(a);
            }
        }
    }
}
