//! Chenjesu hyper combo: Crystal Resonance.
//!
//!   grow    1.0 s  paused: a cluster of giant crystals bursts out of the
//!                  Broodhome and cracks with light.
//!   shatter 2.7 s  time runs: five waves of 16 shards. Each wave flies out,
//!                  stops and hangs glinting while light leaps from shard to
//!                  shard, then darts toward the enemy (2 damage a shard).
//!
//! Counterplay: a wave aims once, at where you are when the glint ends. Move
//! across it during the glint and it misses; asteroids and shots stop shards.
//!
//! Sim: `shatter`, `facets`. Everything else is drawing.
use super::stage::*;
use super::warp::Kind;
use super::*;
use crate::ship::{Invisible, Projectile};

pub(super) const GROW_S: f32 = 1.0;
pub(super) const SHATTER_S: f32 = 2.7;
const WAVES: u32 = 5;
const EVERY: u32 = 34;
const SHARDS: u32 = 16;
const DAMAGE: i32 = 2;
/// Flight out, then the glint (ticks).
const OUT: u32 = 34;
const HANG: u32 = 20;
const OUT_SPEED: f32 = 760.0;
const DART_SPEED: f32 = 880.0;
/// Half-angle of the scatter round the enemy.
const SCATTER: f32 = 0.62;
/// The drawn cluster's size.
const CLUSTER: f32 = 430.0;

/// A shard that hasn't darted yet (rolled back).
#[derive(Component, Clone, Copy, Debug)]
pub struct Facet {
    dir: Vec2,
    slot: usize,
    /// Its place in the scatter, -1..1.
    lane: f32,
    age: u32,
    wave: u32,
    index: u32,
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (shatter, facets)
            .chain()
            .after(crate::ship::apply_player_input)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw.after(super::sync_ultimate_fx));
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<Facet>();
}

fn shatter(
    state: Res<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    rand: crate::rng::SimRand,
    ships: Query<(&Ship, &Position)>,
) {
    if state.variant != UltimateVariant::Chenjesu || state.phase != UltimatePhase::ChenjesuTempest {
        return;
    }
    let wave = state.phase_ticks / EVERY;
    if state.phase_ticks % EVERY != 0 || wave >= WAVES {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship, pos)) = ships.get(p1) else { return };
    let at = pos.0;
    // Keyed by wave too: the Broodhome may not have moved between waves.
    let key = crate::rng::ship_key(ship.player_slot, at) ^ (wave as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut rng = rand.keyed(crate::rng::salt("chenjesu_resonance"), key);
    for i in 0..SHARDS {
        // Each wave sits in the gaps of the one before.
        let a = (i as f32 + 0.5 * (wave % 2) as f32) / SHARDS as f32 * std::f32::consts::TAU;
        let dir = Vec2::from_angle(a + rng.signed_unit() * 0.05);
        let from = at + dir * 40.0;
        let lane = ((i * 7 % SHARDS) as f32 + rng.f32()) / SHARDS as f32 * 2.0 - 1.0;
        commands.spawn((
            Projectile { owner: p1, damage: DAMAGE, lifetime: 2.7 },
            Facet { dir, slot: ship.player_slot, lane, age: 0, wave, index: i },
            HyperTail { look: 2, len: 95.0, width: 14.0 },
            crate::ship::rot_shot_from(
                (0..64).map(|i| assets.load(format!("ships/chebr/sprites/shot_e_{i:02}_tga.png"))).collect(),
            ),
            Transform::from_translation(from.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle(6.0),
            Sensor,
            Mass(0.6),
            Position(from),
            Rotation::radians(a - std::f32::consts::FRAC_PI_2),
            LinearVelocity(dir * OUT_SPEED),
            AngularVelocity::ZERO,
            CollisionEventsEnabled,
        ));
    }
}

fn facets(
    mut commands: Commands,
    ships: Query<(&Ship, &Position, Has<Invisible>)>,
    mut q: Query<(Entity, &mut Facet, &Position, &mut LinearVelocity, &mut Rotation)>,
) {
    for (e, mut f, pos, mut vel, mut rot) in &mut q {
        f.age += 1;
        if f.age < OUT + HANG {
            // Ease to a stop, then drift.
            let k = (f.age as f32 / OUT as f32).min(1.0);
            vel.0 = f.dir * (OUT_SPEED * (1.0 - k) * (1.0 - k) + 12.0);
            continue;
        }
        let aim = nearest_enemy(ships.iter(), f.slot, pos.0).and_then(|d| d.try_normalize()).unwrap_or(f.dir);
        let dir = Vec2::from_angle(f.lane * SCATTER).rotate(aim);
        vel.0 = dir * DART_SPEED;
        *rot = Rotation::radians(dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2);
        commands.entity(e).try_remove::<Facet>();
    }
}

#[derive(Default)]
struct Fx {
    pool: Pool,
    cues: Cues,
}

fn draw(mut stage: Stage, mut fx: Local<Fx>, ships: Query<&Position, With<Ship>>, shards: Query<(&Facet, &Position)>) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let on = matches!(phase, UltimatePhase::ChenjesuCharging | UltimatePhase::ChenjesuTempest);
    let at = stage.state.player_entity.and_then(|e| ships.get(e).ok()).map(|p| p.0);
    if let (true, Some(key), Some(at)) = (on, stage.state.key(), at) {
        let at = stage.place(at);
        let t = stage.t();
        if phase == UltimatePhase::ChenjesuCharging {
            let k = (t / GROW_S).clamp(0.0, 1.0);
            let crack = ((k - 0.6) / 0.4).clamp(0.0, 1.0);
            stage.quad(&mut fx.pool, 0, &ICE, Quad { p: Vec2::new(k, crack * crack), ..Quad::round(at, 0.55, CLUSTER, CRYSTAL, 0.95) });
            stage.quad(&mut fx.pool, 1, &ICE, Quad::round(at, 0.2, 260.0 + 340.0 * k, FLARE, 0.12 + 0.10 * k));
            stage.warp.lens(Kind::Crystal, at, 120.0 + 420.0 * k, 15.0 * k, 58.0);
            stage.warp.grade(Vec3::new(0.7, 0.82, 1.4), 0.5 * k, 0.55 * k);
            stage.warp.split(6.0 * crack);
            stage.shake(0.15 + 0.4 * crack);
            stage.light(at, ICE.mid, 520.0, 0.3 + 0.5 * k, 0.05);
        } else {
            for w in 0..WAVES {
                let start = (w * EVERY) as f32 * DT;
                if t >= start && t < start + 0.3 && fx.cues.first(key, 10 + w) {
                    stage.warp.shock(at, 820.0, 0.75, if w == 0 { 52.0 } else { 26.0 });
                    stage.burst(at, if w == 0 { 130 } else { 36 }, 820.0, &ICE, 20 + w);
                    stage.light(at, ICE.core, 620.0, 2.2, 0.18);
                    stage.shake(if w == 0 { 0.7 } else { 0.35 });
                }
            }
            // The cluster shrinks a little with every wave it throws.
            let left = (1.0 - t / (WAVES * EVERY) as f32 / DT).clamp(0.0, 1.0);
            let pulse = (-((t / DT) % EVERY as f32) / 7.0).exp();
            stage.quad(&mut fx.pool, 0, &ICE, Quad {
                p: Vec2::new(0.35 + 0.65 * left, pulse),
                ..Quad::round(at, 0.55, CLUSTER * (0.45 + 0.55 * left), CRYSTAL, (0.4 + 0.75 * left) * (left * 6.0).min(1.0))
            });
            stage.warp.lens(Kind::Crystal, at, 520.0, 10.0 * pulse * left, 64.0);
            stage.warp.grade(Vec3::new(0.75, 0.86, 1.35), 0.12 + 0.3 * left, 0.35 * left);
            stage.warp.flash(0.10 * pulse * left);
        }
    }
    // Light leaping between the hanging shards of a wave.
    let mut hanging: Vec<(u32, u32, Vec2, f32)> = shards
        .iter()
        .filter(|(f, _)| f.age + 6 >= OUT)
        .map(|(f, p)| (f.wave, f.index, stage.place(p.0), (f.age as f32 - OUT as f32 + 6.0) / (HANG + 6) as f32))
        .collect();
    hanging.sort_by_key(|h| (h.0, h.1));
    for (i, h) in hanging.iter().enumerate() {
        let next = hanging.get(i + 1).filter(|n| n.0 == h.0).or_else(|| hanging.iter().find(|n| n.0 == h.0));
        let key = 100 + (h.0 * 2) * SHARDS + h.1 * 2;
        let glint = (h.3 * std::f32::consts::PI).sin().max(0.0);
        stage.quad(&mut fx.pool, key, &ICE, Quad { seed: h.1 as f32, ..Quad::round(h.2, 0.6, 46.0 + 26.0 * glint, FLARE, 1.5 * glint) });
        if let Some(n) = next.filter(|n| n.1 != h.1 && n.2.distance(h.2) < 420.0) {
            stage.quad(&mut fx.pool, key + 1, &ICE, Quad::between(h.2, n.2, 0.44, 24.0, THREAD, 0.8 * glint));
        }
    }
    stage.sweep(&mut fx.pool);
}
