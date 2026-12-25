//! Pkunk hyper combo, drawing only: the two clones are reborn as phoenixes.
//! Wings of flame unfurl behind each as the reveal pan reaches it, beat while
//! it fights and shed burning feathers; when its time is up it bursts. (The
//! clones themselves are simulated in `ultimate.rs` and `ship.rs`.)
use super::stage::*;
use super::warp::Kind;
use super::*;
use crate::fxlab::Ember;

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, draw.after(super::sync_ultimate_fx));
}

#[derive(Default)]
struct Fx {
    pool: Pool,
    /// Clones on show: last place, how far unfurled, and a small id.
    birds: std::collections::HashMap<Entity, (Vec2, f32, u32)>,
    next: u32,
    /// Headings the wingtips and the tail still have, per bird.
    lags: std::collections::HashMap<Entity, Vec2>,
    emit: f32,
    sweep: f32,
    peel: f32,
    n: u32,
}

fn draw(
    mut stage: Stage,
    mut fx: Local<Fx>,
    clones: Query<(Entity, &PkunkClone, &Position, &Rotation)>,
    leader: Query<(&Position, &Rotation), (With<Ship>, Without<PkunkClone>)>,
) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let reveal = matches!(phase, UltimatePhase::PkunkSummoning | UltimatePhase::PkunkPan);
    if clones.is_empty() && fx.birds.is_empty() && !reveal {
        stage.sweep(&mut fx.pool);
        return;
    }
    let (t, now, dt) = (stage.t(), stage.now(), stage.dt());
    // Burnt out: a last burst of feathers. (Not when the match is swept.)
    let gone: Vec<(Entity, Vec2, f32)> =
        fx.birds.iter().filter(|(e, _)| !clones.contains(**e)).map(|(e, b)| (*e, b.0, b.1)).collect();
    for (e, at, open) in gone {
        fx.birds.remove(&e);
        fx.lags.remove(&e);
        if open > 0.5 && !leader.is_empty() {
            stage.warp.shock(at, 380.0, 0.5, 26.0);
            stage.burst(at, 90, 620.0, &PHOENIX, e.index_u32());
            stage.light(at, PHOENIX.mid, 480.0, 2.2, 0.25);
        }
    }
    let mut perches: Vec<(Vec2, Vec2, f32)> = Vec::new();
    for (e, clone, pos, rot) in &clones {
        let at = stage.place(pos.0);
        let fwd = Vec2::new(-rot.sin, rot.cos);
        let shown = clone_warp(&stage.state, t, clone.reveal_at_pan_t);
        let id = match fx.birds.get(&e) {
            Some(b) => b.2,
            None => {
                fx.next = fx.next.wrapping_add(1);
                fx.next
            }
        };
        let before = fx.birds.get(&e).map_or(0.0, |b| b.1);
        // Wings open over about half a second once it is revealed.
        let open = if shown > 0.0 { (before + dt * 2.2).min(1.0) } else { 0.0 };
        if before <= 0.0 && open > 0.0 {
            stage.warp.shock(at, 300.0, 0.6, 24.0);
            stage.burst(at, 70, 420.0, &PHOENIX, id);
            stage.light(at, PHOENIX.core, 420.0, 2.6, 0.25);
            stage.shake(0.35);
        }
        fx.birds.insert(e, (at, open, id));
        if open <= 0.0 {
            continue;
        }
        let life = (clone.remaining_s / clone.total_s).clamp(0.0, 1.0);
        let ease = open * open * (3.0 - 2.0 * open);
        let strength = (0.55 + 0.45 * life) * (life * 12.0).min(1.0);
        // The fire turns late: wingtips a little, the tail more.
        let heading = (-fwd.x).atan2(fwd.y);
        let wrap = |a: f32| (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let old = fx.lags.entry(e).or_insert(Vec2::splat(heading));
        old.x += wrap(heading - old.x) * (1.0 - (-dt / 0.11).exp());
        old.y += wrap(heading - old.y) * (1.0 - (-dt / 0.24).exp());
        let lag = Vec2::new(wrap(old.x - heading).clamp(-0.9, 0.9), wrap(old.y - heading).clamp(-1.3, 1.3));
        // Where the wingtips swept, fire hangs in space for a moment.
        fx.sweep += dt * lag.x.abs() * 190.0 * ease;
        while fx.sweep >= 1.0 {
            fx.sweep -= 1.0;
            fx.n = fx.n.wrapping_add(1);
            let r = |k: u32| hypers::h01(fx.n, k);
            let side = if fx.n % 2 == 0 { 1.0 } else { -1.0 };
            let arm = Vec2::from_angle(lag.x * r(8)).rotate(fwd.perp() * side * (62.0 + 42.0 * r(1)) + fwd * (8.0 - 26.0 * r(2)));
            let c = PHOENIX.mid * (0.7 + 0.5 * r(3)) * strength;
            stage.ember(at + arm, arm.normalize_or_zero() * (15.0 + 30.0 * r(4)), Ember {
                life: 0.35 + 0.4 * r(5),
                size0: 15.0 + 9.0 * r(6),
                size1: 3.0,
                col0: LinearRgba::new(c.x, c.y, c.z, 0.8),
                col1: LinearRgba::new(0.7, 0.06, 0.1, 0.0),
                damp: 1.5,
                stretch: 0.0,
                z: 0.09,
                ..default()
            });
        }
        // Loose flame peels off the wings and tail and stays behind in space.
        fx.peel += dt * 46.0 * ease;
        while fx.peel >= 1.0 {
            fx.peel -= 1.0;
            fx.n = fx.n.wrapping_add(1);
            let r = |k: u32| hypers::h01(fx.n, k);
            let out = (r(1) - 0.5) * 2.0;
            let arm = Vec2::from_angle(lag.x * out.abs()).rotate(fwd.perp() * out * 92.0 + fwd * (22.0 * (1.0 - out * out) - 50.0 * r(2)));
            let c = PHOENIX.mid.lerp(PHOENIX.edge, 0.5 * r(3)) * (0.35 + 0.3 * r(4)) * strength;
            stage.ember(at + arm, -fwd * (25.0 + 45.0 * r(5)) + arm * 0.3, Ember {
                life: 0.3 + 0.45 * r(6),
                size0: 20.0 + 18.0 * r(7),
                size1: 4.0,
                col0: LinearRgba::new(c.x, c.y, c.z, 0.55),
                col1: LinearRgba::new(0.6, 0.05, 0.05, 0.0),
                damp: 1.2,
                stretch: 0.0,
                z: 0.09,
                ..default()
            });
        }
        let beat = now * 7.5 + id as f32 * 1.7;
        stage.quad(&mut fx.pool, id, &PHOENIX, Quad {
            rot: fwd.y.atan2(fwd.x) - std::f32::consts::FRAC_PI_2,
            seed: id as f32 * 3.1,
            p: Vec2::new(ease, beat),
            lag: Some(lag),
            ..Quad::round(at - fwd * 14.0, 0.1, 240.0, BIRD, 0.64 * strength)
        });
        stage.warp.lens(Kind::Haze, at - fwd * 30.0, 130.0, 3.6 * strength * ease, 0.0);
        perches.push((at, fwd, strength));
    }
    if reveal {
        let k = if phase == UltimatePhase::PkunkSummoning {
            (t / PKUNK_SUMMON_S).clamp(0.0, 1.0)
        } else {
            1.0 - ((t / PKUNK_PAN_S - 0.75) / 0.25).clamp(0.0, 1.0)
        };
        stage.warp.grade(Vec3::new(1.35, 0.8, 0.5), 0.32 * k, 0.4 * k);
        // The Fury itself blazes up before the first clone appears.
        if let Some((p, r)) = stage.state.player_entity.and_then(|e| leader.get(e).ok()) {
            let fwd = Vec2::new(-r.sin, r.cos);
            let at = stage.place(p.0);
            stage.quad(&mut fx.pool, u32::MAX, &PHOENIX, Quad {
                rot: fwd.y.atan2(fwd.x) - std::f32::consts::FRAC_PI_2,
                p: Vec2::new(k, now * 6.0),
                lag: Some(Vec2::ZERO),
                ..Quad::round(at - fwd * 14.0, 0.1, 240.0, BIRD, 0.6 * k)
            });
            stage.warp.lens(Kind::Haze, at, 150.0, 3.6 * k, 0.0);
        }
    }
    // Burning feathers drifting off the wings.
    if !perches.is_empty() {
        fx.emit += dt * 24.0 * perches.len() as f32;
        while fx.emit >= 1.0 {
            fx.emit -= 1.0;
            fx.n = fx.n.wrapping_add(1);
            let r = |k: u32| hypers::h01(fx.n, k);
            let (at, fwd, s) = perches[fx.n as usize % perches.len()];
            let wing = (r(1) - 0.5) * 170.0;
            let c = if r(2) < 0.3 { PHOENIX.core } else { PHOENIX.mid } * (1.2 + r(3)) * s;
            stage.ember(at + fwd.perp() * wing - fwd * (10.0 + 40.0 * r(4)), -fwd * (50.0 + 90.0 * r(5)) + fwd.perp() * wing * 0.4, Ember {
                life: 0.6 + 0.9 * r(6),
                size0: 5.0 + 6.0 * r(7),
                size1: 1.5,
                col0: LinearRgba::new(c.x, c.y, c.z, 1.0),
                col1: LinearRgba::new(0.8, 0.08, 0.12, 0.0),
                damp: 1.1,
                stretch: 0.02,
                z: 0.12,
                ..default()
            });
        }
    }
    stage.sweep(&mut fx.pool);
}
