//! Spathi hyper combo: Panicked Retreat.
//!
//!   panic   0.5 s  paused: the Eluder shudders, sweating magenta sparks.
//!   bolt    1.7 s  time runs: it flees from the nearest enemy, weaving, and
//!                  spills two streams of missiles that braid round each other
//!                  like ribbons. Half a second later each missile stops
//!                  dancing and hunts: it turns tightly and aims ahead of the
//!                  enemy (1 damage).
//!
//! Counterplay: the ribbons show where the missiles are before they turn, and
//! they are small enough to shoot; a hard turn as they arrive shakes some off.
//!
//! Sim: `flee`, `ribbons`, `hunt`. Everything else is drawing.
use super::stage::*;
use super::warp::Kind;
use super::*;
use crate::ship::{Invisible, Planet, Projectile, ShipPhysicsDerived};

pub(super) const PANIC_S: f32 = 0.5;
pub(super) const BOLT_S: f32 = 1.7;
/// Top speed while fleeing, times the ship's normal top speed.
const FLEE: f32 = 1.8;
/// A pair of missiles every this many ticks.
const EVERY: u32 = 10;
const DAMAGE: i32 = 1;
/// How long a missile dances before it homes (ticks).
const DANCE: u32 = 34;
/// The hunt: speed, and the fastest turn (rad/s).
const HUNT: f32 = 760.0;
const TURN: f32 = 5.0;
const LIFE_S: f32 = 4.2;

/// A missile still in its ribbon (rolled back).
#[derive(Component, Clone, Copy, Debug)]
pub struct Ribbon {
    axis: Vec2,
    side: f32,
    age: u32,
    slot: usize,
}

/// A missile after its dance, hunting for this player (rolled back).
#[derive(Component, Clone, Copy, Debug)]
pub struct Hunter(usize);

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (flee, ribbons, hunt)
            .chain()
            .after(crate::ship::apply_player_input)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw.after(super::sync_ultimate_fx));
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<Ribbon>().rollback_component::<Hunter>();
}

fn ribbon_velocity(r: &Ribbon) -> Vec2 {
    let t = r.age as f32 * DT;
    // Slow back-drift, with a sideways swing that makes the two strands cross.
    r.axis * 190.0 + r.axis.perp() * r.side * 430.0 * (t * 9.0).cos()
}

#[allow(clippy::type_complexity)]
fn flee(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(&Ship, &Position, Has<Invisible>)>,
    planets: Query<(&Position, &Planet), Without<Ship>>,
    mut me: Query<(&mut Rotation, &mut LinearVelocity, &ShipPhysicsDerived), With<Ship>>,
) {
    if state.variant != UltimateVariant::Spathi || state.phase != UltimatePhase::SpathiBarrage {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship, pos, _)) = ships.get(p1) else { return };
    let Ok((mut rot, mut vel, derived)) = me.get_mut(p1) else { return };
    let at = pos.0;
    if state.phase_ticks == 0 {
        state.spa_dir = nearest_enemy(ships.iter(), ship.player_slot, at)
            .and_then(|d| (-d).try_normalize())
            .unwrap_or(Vec2::new(-rot.sin, rot.cos));
    }
    // Veer round a planet in the way: even a coward looks ahead.
    for (pp, planet) in &planets {
        let d = crate::physics::min_image(pp.0 - at);
        let ahead = d.dot(state.spa_dir);
        let off = d.perp_dot(state.spa_dir);
        if ahead > 0.0 && ahead < 520.0 && off.abs() < planet.radius + 90.0 {
            let turn = if off >= 0.0 { 3.2 } else { -3.2 };
            state.spa_dir = Vec2::from_angle(turn * DT).rotate(state.spa_dir);
        }
    }
    let t = state.phase_ticks as f32 * DT;
    let dir = Vec2::from_angle(0.38 * (t * 7.5).sin()).rotate(state.spa_dir);
    vel.0 = dir * derived.speed_max * FLEE;
    *rot = Rotation::radians(dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2);
    if state.phase_ticks % EVERY != 0 {
        return;
    }
    for side in [-1.0_f32, 1.0] {
        let r = Ribbon { axis: -state.spa_dir, side, age: 0, slot: ship.player_slot };
        let v = ribbon_velocity(&r);
        let from = at - dir * 34.0;
        commands.spawn((
            Projectile { owner: p1, damage: DAMAGE, lifetime: LIFE_S },
            r,
            HyperTail { look: 1, len: 105.0, width: 15.0 },
            Sprite {
                image: assets.load("ships/spael/sprites/shot_a01.png"),
                color: Color::srgb(1.0, 0.75, 0.9),
                custom_size: Some(Vec2::splat(12.0)),
                ..default()
            },
            Transform::from_translation(from.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle(6.0),
            Sensor,
            Mass(0.5),
            Position(from),
            Rotation::radians(v.y.atan2(v.x) - std::f32::consts::FRAC_PI_2),
            LinearVelocity(v),
            AngularVelocity::ZERO,
            CollisionEventsEnabled,
        ));
    }
}

fn ribbons(mut commands: Commands, mut q: Query<(Entity, &mut Ribbon, &mut LinearVelocity, &mut Rotation)>) {
    for (e, mut r, mut v, mut rot) in &mut q {
        r.age += 1;
        v.0 = ribbon_velocity(&r);
        *rot = Rotation::radians(v.0.y.atan2(v.0.x) - std::f32::consts::FRAC_PI_2);
        if r.age >= DANCE {
            v.0 = v.0.normalize_or(r.axis) * HUNT;
            commands
                .entity(e)
                .try_remove::<Ribbon>()
                .try_insert(Hunter(r.slot));
        }
    }
}

/// Turn towards where the nearest enemy will be.
#[allow(clippy::type_complexity)]
fn hunt(
    mut q: Query<(&Hunter, &Position, &mut LinearVelocity, &mut Rotation), Without<Ship>>,
    ships: Query<(&Ship, &Position, &LinearVelocity, Has<Invisible>)>,
) {
    for (h, pos, mut vel, mut rot) in &mut q {
        let foe = ships
            .iter()
            .filter(|(s, _, _, hidden)| !hidden && crate::ship::hostile(s.player_slot, h.0))
            .map(|(s, p, v, _)| (crate::physics::min_image(p.0 - pos.0), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), v.0))
            .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        let Some((to, _, _, v)) = foe else { continue };
        let ahead = to + v * (to.length() / HUNT).min(0.7);
        if let (Some(dir), Some(want)) = (vel.0.try_normalize(), ahead.try_normalize()) {
            let turn = dir.angle_to(want).clamp(-TURN * DT, TURN * DT);
            vel.0 = Vec2::from_angle(turn).rotate(dir) * HUNT;
            *rot = Rotation::radians(vel.0.y.atan2(vel.0.x) - std::f32::consts::FRAC_PI_2);
        }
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
    dancing: Query<&Position, With<Ribbon>>,
) {
    use crate::fxlab::Ember;
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let on = matches!(phase, UltimatePhase::SpathiLockOn | UltimatePhase::SpathiBarrage);
    let ship = stage.state.player_entity.and_then(|e| ships.get(e).ok()).map(|(p, r)| (p.0, Vec2::new(-r.sin, r.cos)));
    if let (true, Some(key), Some((at, fwd))) = (on, stage.state.key(), ship) {
        let at = stage.place(at);
        let t = stage.t();
        let now = stage.now();
        if phase == UltimatePhase::SpathiLockOn {
            let k = (t / PANIC_S).clamp(0.0, 1.0);
            let quiver = Vec2::new((now * 91.0).sin(), (now * 77.0).cos()) * 5.0 * k;
            stage.quad(&mut fx.pool, 0, &PANIC, Quad::round(at + quiver, 0.3, 130.0 + 90.0 * k, FLARE, 0.5 + 0.9 * k));
            stage.warp.lens(Kind::Haze, at, 210.0, 9.0 * k, 0.0);
            stage.warp.lens(Kind::Lens, at, 260.0, -26.0 * k, 0.0);
            stage.warp.grade(Vec3::new(1.15, 0.6, 1.1), 0.45 * k, 0.55 * k);
            stage.warp.split(5.0 * k);
            stage.shake(0.35 * k);
        } else {
            if fx.cues.first(key, 1) {
                stage.warp.shock(at, 760.0, 0.6, 46.0);
                stage.burst(at, 110, 900.0, &PANIC, 5);
                stage.light(at, PANIC.mid, 600.0, 2.4, 0.2);
                stage.shake(0.6);
            }
            let k = (t / BOLT_S).clamp(0.0, 1.0);
            let ease = (1.0 - k).min(0.25) * 4.0;
            // Speed cone: a long flame streaming off the fleeing hull.
            let tail = 270.0 * ease;
            if tail > 20.0 {
                stage.quad(&mut fx.pool, 0, &PANIC, Quad {
                    seed: 3.0,
                    ..Quad::between(at + fwd * 34.0, at - fwd * tail, 0.28, 92.0, COMET, 1.0)
                });
            }
            for (i, back) in [60.0, 190.0].into_iter().enumerate() {
                stage.warp.lens(Kind::Haze, at - fwd * back, 150.0 - 20.0 * i as f32, 9.0 * ease, 0.0);
            }
            stage.warp.grade(Vec3::new(1.15, 0.72, 1.1), 0.2 * ease, 0.35 * ease);
            stage.warp.split(4.0 * ease);
        }
    }
    // Glitter falling out of the ribbons while they dance.
    let list: Vec<Vec2> = dancing.iter().map(|p| stage.place(p.0)).collect();
    if !list.is_empty() {
        let mid = list.iter().copied().sum::<Vec2>() / list.len() as f32;
        stage.warp.lens(Kind::Swirl, mid, 260.0, 0.22, 0.0);
        fx.emit += stage.dt() * 110.0;
        while fx.emit >= 1.0 {
            fx.emit -= 1.0;
            fx.n = fx.n.wrapping_add(1);
            let r = |k: u32| hypers::h01(fx.n, k);
            let p = list[(r(1) * list.len() as f32) as usize % list.len()];
            let c = if r(2) < 0.4 { PANIC.core } else { PANIC.mid } * 1.2;
            stage.ember(p, Vec2::from_angle(r(3) * std::f32::consts::TAU) * 50.0 * r(4), Ember {
                life: 0.4 + 0.5 * r(5),
                size0: 4.0 + 5.0 * r(6),
                size1: 1.0,
                col0: LinearRgba::new(c.x, c.y, c.z, 1.0),
                col1: LinearRgba::new(0.4, 0.1, 0.8, 0.0),
                damp: 1.0,
                z: 0.45,
                ..default()
            });
        }
    }
    stage.sweep(&mut fx.pool);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_two_strands_cross() {
        // Integrate both strands: they part, meet again and swap sides.
        let run = |side: f32, n: u32| {
            let mut r = Ribbon { axis: Vec2::Y, side, age: 0, slot: 0 };
            let mut x = 0.0;
            for _ in 0..n {
                r.age += 1;
                x += ribbon_velocity(&r).x * DT;
            }
            x
        };
        let early = run(1.0, 11) - run(-1.0, 11);
        let late = run(1.0, 32) - run(-1.0, 32);
        assert!(early.abs() > 60.0 && early.signum() != late.signum(), "{early} {late}");
    }
}
