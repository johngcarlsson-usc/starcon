//! Androsynth hyper combo: Acid Flood.
//!
//!   froth   0.5 s  paused: foam boils up at the Guardian's nose.
//!   spray   2.8 s  time runs and the pilot keeps flying: bubbles pour out of
//!                  the nose in a wide fan, thirty a second. Each one flies
//!                  out and slows down. One in five then hunts the enemy,
//!                  aiming ahead of it; the rest drift round it as a loose
//!                  cloud that cuts off its ways out (1 damage each).
//!
//! Counterplay: the bubbles can be shot, and a fast ship outruns them if it
//! leaves before the cloud closes.
//!
//! Sim: `spray`, `drift`. Everything else is drawing.
use super::stage::*;
use super::warp::Kind;
use super::*;
use crate::ship::{Invisible, Projectile};

pub(super) const FROTH_S: f32 = 0.5;
pub(super) const SPRAY_S: f32 = 2.8;
/// Ticks between bubbles.
const EVERY: u32 = 2;
const DAMAGE: i32 = 1;
/// One bubble in this many hunts; the others drift.
const HUNTERS: u32 = 5;
const LIFE_S: f32 = 5.0;
const DRIFT_LIFE_S: f32 = 2.9;
/// Half the fan's angle, and the speed out of the nose.
const FAN: f32 = 1.25;
const OUT: f32 = 620.0;
/// Ticks before a bubble starts to chase, and how fast it does.
const LOOSE: u32 = 22;
const CHASE: f32 = 430.0;
const DRIFT: f32 = 260.0;
/// How quickly a bubble takes a new course (1/s).
const GRIP: f32 = 3.2;
const DRIFT_GRIP: f32 = 1.2;
/// How far beside the enemy the bubbles aim at first.
const ROUND: f32 = 150.0;
const DRIFT_ROUND: f32 = 420.0;

/// A drifting bubble (rolled back).
#[derive(Component, Clone, Copy, Debug)]
pub struct Froth {
    slot: usize,
    n: u32,
    age: u32,
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (spray, drift)
            .chain()
            .after(crate::ship::apply_player_input)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw.after(super::sync_ultimate_fx));
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<Froth>();
}

fn spray(
    state: Res<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(&Ship, &Position, &Rotation, &LinearVelocity)>,
) {
    if state.variant != UltimateVariant::Androsynth || state.phase != UltimatePhase::AndSpray || state.phase_ticks % EVERY != 0 {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship, pos, rot, vel)) = ships.get(p1) else { return };
    let n = state.phase_ticks / EVERY;
    // The golden ratio spreads them evenly over the fan, never in a pattern.
    let k = (n as f32 * 0.618_034).fract() * 2.0 - 1.0;
    let dir = Vec2::from_angle(k * FAN).rotate(Vec2::new(-rot.sin, rot.cos));
    let from = pos.0 + dir * 34.0;
    let speed = OUT * (0.7 + 0.3 * (n as f32 * 0.381_966).fract());
    commands.spawn((
        Projectile { owner: p1, damage: DAMAGE, lifetime: if n % HUNTERS == 0 { LIFE_S } else { DRIFT_LIFE_S } },
        Froth { slot: ship.player_slot, n, age: 0 },
        Sprite {
            image: assets.load("ultimate/andgu_bubble.png"),
            custom_size: Some(Vec2::splat(26.0)),
            ..default()
        },
        Transform::from_translation(from.extend(0.5)),
        RigidBody::Dynamic,
        Collider::circle(11.0),
        Sensor,
        Mass(0.2),
        Position(from),
        Rotation::IDENTITY,
        LinearVelocity(vel.0 + dir * speed),
        AngularVelocity::ZERO,
        CollisionEventsEnabled,
    ));
}

#[allow(clippy::type_complexity)]
fn drift(
    mut bubbles: Query<(&mut Froth, &Position, &mut LinearVelocity), Without<Ship>>,
    ships: Query<(&Ship, &Position, &LinearVelocity, Has<Invisible>)>,
) {
    for (mut b, pos, mut vel) in &mut bubbles {
        b.age += 1;
        if b.age < LOOSE {
            vel.0 *= 1.0 - 1.6 * DT;
            continue;
        }
        // The nearest enemy (ties by slot and key, never query order).
        let foe = ships
            .iter()
            .filter(|(s, _, _, hidden)| !hidden && crate::ship::hostile(s.player_slot, b.slot))
            .map(|(s, p, v, _)| (crate::physics::min_image(p.0 - pos.0), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), v.0))
            .min_by(|x, y| x.0.length_squared().total_cmp(&y.0.length_squared()).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
        let Some((to, _, _, v)) = foe else { continue };
        let (chase, grip, round, sway) = if b.n % HUNTERS == 0 { (CHASE, GRIP, ROUND, 0.45) } else { (DRIFT, DRIFT_GRIP, DRIFT_ROUND, 1.2) };
        let lead = (to.length() / chase).min(0.8);
        let side = Vec2::from_angle(b.n as f32 * 2.399_963) * round * (1.0 - b.age as f32 / 150.0).max(0.0);
        // It wobbles on its way, as bubbles do.
        let wobble = sway * (b.age as f32 * 0.13 + b.n as f32 * 1.7).sin();
        let want = Vec2::from_angle(wobble).rotate((to + v * lead + side).normalize_or_zero()) * chase;
        vel.0 = vel.0.lerp(want, grip * DT);
    }
}

#[derive(Default)]
struct Fx {
    pool: Pool,
    cues: Cues,
    emit: f32,
    n: u32,
}

fn draw(
    mut stage: Stage,
    mut fx: Local<Fx>,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    mut bubbles: Query<(&Froth, &Position, &mut Sprite), Without<Ship>>,
) {
    use crate::fxlab::Ember;
    let fx = &mut *fx;
    let now = stage.now();
    let phase = stage.state.phase;
    let on = matches!(phase, UltimatePhase::AndFroth | UltimatePhase::AndSpray);
    let ship = stage.state.player_entity.and_then(|e| ships.get(e).ok()).map(|(p, r)| (p.0, Vec2::new(-r.sin, r.cos)));
    if let (true, Some(key), Some((at, fwd))) = (on, stage.state.key(), ship) {
        let at = stage.place(at);
        let nose = at + fwd * 34.0;
        let t = stage.t();
        if phase == UltimatePhase::AndFroth {
            let k = (t / FROTH_S).clamp(0.0, 1.0);
            stage.quad(&mut fx.pool, 0, &ACID, Quad::round(nose, 0.3, 60.0 + 150.0 * k, FLARE, 0.4 + 0.9 * k));
            stage.warp.lens(Kind::Haze, nose, 220.0, 10.0 * k, 0.0);
            stage.warp.lens(Kind::Lens, nose, 200.0, 30.0 * k, 0.0);
            stage.warp.grade(Vec3::new(0.75, 1.15, 0.7), 0.4 * k, 0.5 * k);
            stage.shake(0.25 * k);
        } else {
            if fx.cues.first(key, 1) {
                stage.warp.shock(at, 700.0, 0.6, 40.0);
                stage.burst(nose, 90, 800.0, &ACID, 11);
                stage.light(nose, ACID.mid, 560.0, 2.2, 0.2);
                stage.shake(0.5);
            }
            let ease = ((1.0 - t / SPRAY_S) * 5.0).clamp(0.0, 1.0);
            let throb = 1.0 + 0.15 * (now * 31.0).sin();
            stage.quad(&mut fx.pool, 0, &ACID, Quad::round(nose, 0.3, 120.0 * throb, FLARE, 0.9 * ease));
            stage.warp.lens(Kind::Haze, nose + fwd * 90.0, 190.0, 8.0 * ease, 0.0);
            stage.warp.grade(Vec3::new(0.8, 1.1, 0.75), 0.15 * ease, 0.3 * ease);
        }
    }
    // The bubbles swell as they leave the nose, wobble, and shed acid drops.
    let mut list: Vec<Vec2> = Vec::new();
    for (b, pos, mut s) in &mut bubbles {
        let grown = (b.age as f32 / 14.0).min(1.0);
        let size = (20.0 + (18.0 + 14.0 * hypers::h01(b.n, 3)) * grown) * (1.0 + 0.1 * (now * 7.0 + b.n as f32).sin());
        // Stretchy: it squashes one way as it swells the other.
        let squash = 0.07 * (now * 9.0 + 2.0 * b.n as f32).sin();
        s.custom_size = Some(Vec2::new(size * (1.0 + squash), size * (1.0 - squash)));
        s.color = Color::linear_rgb(1.35, 1.35, 1.35);
        list.push(stage.place(pos.0));
    }
    if list.is_empty() {
        return;
    }
    fx.emit += stage.dt() * (30.0 + 2.5 * list.len() as f32);
    while fx.emit >= 1.0 {
        fx.emit -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let r = |k: u32| hypers::h01(fx.n, k);
        let p = list[(r(1) * list.len() as f32) as usize % list.len()];
        let c = if r(2) < 0.25 { ACID.edge } else { ACID.mid };
        let out = Vec2::from_angle(r(3) * std::f32::consts::TAU);
        stage.ember(p + out * 10.0, out * 45.0 * r(4), Ember {
            life: 0.35 + 0.3 * r(5),
            size0: 7.0,
            size1: 1.0,
            col0: LinearRgba::new(c.x * 1.6, c.y * 1.6, c.z * 1.6, 0.9),
            col1: LinearRgba::new(c.x, c.y, c.z, 0.0),
            z: 0.49,
            ..default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_have_no_conflicting_queries() {
        fn check<M>(s: impl IntoSystem<(), (), M>) {
            IntoSystem::into_system(s).initialize(&mut World::new());
        }
        check(spray);
        check(drift);
        check(draw);
    }
}
